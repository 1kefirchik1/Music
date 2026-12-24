//! Вход через OAuth Device Flow и хранение токена.
//!
//! Пароль и коды 2FA программа не видит: пользователь вводит их на странице
//! Яндекса, а приложение получает только токен и токен обновления.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const OAUTH_URL: &str = "https://oauth.yandex.ru";

// Публичные идентификаторы официального приложения Яндекс Музыки. Их же
// используют открытые библиотеки: своё OAuth-приложение доступа к музыке не даёт.
const CLIENT_ID: &str = "23cabbbdc6cd418abb4b39c32c41195d";
const CLIENT_SECRET: &str = "53bc75238f0c4d08a118e51fe9203300";
const DEVICE_NAME: &str = "YM Client";

/// Обновляем токен заранее, если до конца срока осталось меньше.
const REFRESH_AHEAD: u64 = 30 * 24 * 3600;
/// Не пытаемся обновлять заранее чаще, чем раз в час.
const REFRESH_RETRY: Duration = Duration::from_secs(3600);

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("нет связи с Яндексом: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Яндекс отклонил вход: {0}")]
    Denied(String),
    #[error("код входа устарел, запроси новый")]
    Expired,
    #[error("хранилище паролей Windows недоступно: {0}")]
    Store(String),
    #[error("нужно войти заново")]
    NotLoggedIn,
    #[error("неожиданный ответ сервера входа: {0}")]
    Protocol(String),
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Конец срока действия, секунды Unix.
    pub expires_at: u64,
}

// Токен не должен попадать в журнал даже случайно.
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    #[serde(default = "default_interval")]
    pub interval: u64,
    pub expires_in: u64,
}

fn default_interval() -> u64 {
    5
}

#[derive(Debug)]
pub enum Poll {
    Pending,
    SlowDown,
    Ready(Token),
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
    error_description: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone)]
pub struct OAuthClient {
    http: reqwest::Client,
    base: String,
}

impl OAuthClient {
    pub fn new(http: reqwest::Client, base: impl Into<String>) -> Self {
        Self {
            http,
            base: base.into(),
        }
    }

    pub async fn request_code(&self) -> Result<DeviceCode, AuthError> {
        let device_id: String = std::iter::repeat_with(fastrand::alphanumeric)
            .take(16)
            .collect();
        let response = self
            .http
            .post(format!("{}/device/code", self.base))
            .form(&[
                ("client_id", CLIENT_ID),
                ("device_id", device_id.as_str()),
                ("device_name", DEVICE_NAME),
            ])
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(AuthError::Protocol(format!("HTTP {}", response.status())));
        }
        Ok(response.json().await?)
    }

    /// Один опрос: подтвердил ли пользователь код.
    pub async fn poll_once(&self, device_code: &str) -> Result<Poll, AuthError> {
        self.token_request(&[
            ("grant_type", "device_code"),
            ("code", device_code),
            ("client_id", CLIENT_ID),
            ("client_secret", CLIENT_SECRET),
        ])
        .await
    }

    /// Ждёт подтверждения кода. Отменяется удалением future.
    pub async fn wait(&self, code: &DeviceCode) -> Result<Token, AuthError> {
        let mut interval = code.interval.max(1);
        let deadline = Instant::now() + Duration::from_secs(code.expires_in);
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            match self.poll_once(&code.device_code).await {
                Ok(Poll::Ready(token)) => return Ok(token),
                Ok(Poll::Pending) => {}
                Ok(Poll::SlowDown) => interval += 5,
                // Временный сбой сети не должен обрывать вход.
                Err(AuthError::Http(e)) => tracing::warn!("опрос входа: {e}"),
                Err(e) => return Err(e),
            }
        }
        Err(AuthError::Expired)
    }

    pub async fn refresh(&self, refresh_token: &str) -> Result<Token, AuthError> {
        let poll = self
            .token_request(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("client_id", CLIENT_ID),
                ("client_secret", CLIENT_SECRET),
            ])
            .await?;
        match poll {
            Poll::Ready(mut token) => {
                if token.refresh_token.is_none() {
                    token.refresh_token = Some(refresh_token.to_owned());
                }
                Ok(token)
            }
            _ => Err(AuthError::Protocol("обновление токена не завершено".into())),
        }
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<Poll, AuthError> {
        let response = self
            .http
            .post(format!("{}/token", self.base))
            .form(form)
            .send()
            .await?;
        let status = response.status();
        if status.is_server_error() {
            return Err(AuthError::Protocol(format!("HTTP {status}")));
        }
        let body: TokenResponse = response.json().await?;
        if let Some(access_token) = body.access_token {
            return Ok(Poll::Ready(Token {
                access_token,
                refresh_token: body.refresh_token,
                expires_at: now().saturating_add(body.expires_in.unwrap_or(365 * 24 * 3600)),
            }));
        }
        match body.error.as_deref() {
            Some("authorization_pending") => Ok(Poll::Pending),
            Some("slow_down") => Ok(Poll::SlowDown),
            Some("expired_token") => Err(AuthError::Expired),
            Some(other) => Err(AuthError::Denied(
                body.error_description.unwrap_or_else(|| other.to_owned()),
            )),
            None => Err(AuthError::Protocol(format!("HTTP {status} без токена"))),
        }
    }
}

pub trait TokenStore: Send + Sync {
    fn load(&self) -> Result<Option<Token>, AuthError>;
    fn save(&self, token: &Token) -> Result<(), AuthError>;
    fn clear(&self) -> Result<(), AuthError>;
}

/// Диспетчер учётных данных Windows (на Linux — связка ключей ядра).
pub struct KeyringStore {
    service: &'static str,
}

impl KeyringStore {
    pub fn new(service: &'static str) -> Self {
        Self { service }
    }

    fn entry(&self) -> Result<keyring::Entry, AuthError> {
        keyring::Entry::new(self.service, "oauth").map_err(|e| AuthError::Store(e.to_string()))
    }
}

impl TokenStore for KeyringStore {
    fn load(&self) -> Result<Option<Token>, AuthError> {
        match self.entry()?.get_password() {
            // Повреждённая запись равносильна отсутствию: просто войдём заново.
            Ok(json) => Ok(serde_json::from_str(&json).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AuthError::Store(e.to_string())),
        }
    }

    fn save(&self, token: &Token) -> Result<(), AuthError> {
        let json = serde_json::to_string(token).map_err(|e| AuthError::Store(e.to_string()))?;
        self.entry()?
            .set_password(&json)
            .map_err(|e| AuthError::Store(e.to_string()))
    }

    fn clear(&self) -> Result<(), AuthError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AuthError::Store(e.to_string())),
        }
    }
}

/// Хранилище только в памяти: для тестов.
#[derive(Default)]
pub struct MemoryStore(Mutex<Option<Token>>);

impl MemoryStore {
    pub fn with(token: Token) -> Self {
        Self(Mutex::new(Some(token)))
    }
}

impl TokenStore for MemoryStore {
    fn load(&self) -> Result<Option<Token>, AuthError> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, token: &Token) -> Result<(), AuthError> {
        *self.0.lock().unwrap() = Some(token.clone());
        Ok(())
    }
    fn clear(&self) -> Result<(), AuthError> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

struct State {
    token: Option<Token>,
    last_refresh_try: Option<Instant>,
}

/// Текущий вход: выдаёт действующий токен и обновляет его.
pub struct Session {
    oauth: OAuthClient,
    store: Arc<dyn TokenStore>,
    state: tokio::sync::Mutex<State>,
}

impl Session {
    pub fn new(oauth: OAuthClient, store: Arc<dyn TokenStore>) -> Self {
        let token = store.load().unwrap_or_else(|e| {
            tracing::warn!("не удалось прочитать токен: {e}");
            None
        });
        Self {
            oauth,
            store,
            state: tokio::sync::Mutex::new(State {
                token,
                last_refresh_try: None,
            }),
        }
    }

    pub fn oauth(&self) -> &OAuthClient {
        &self.oauth
    }

    pub async fn is_logged_in(&self) -> bool {
        self.state.lock().await.token.is_some()
    }

    /// Запоминает новый токен. Ошибка означает, что он проживёт только до выхода из программы.
    pub async fn set_token(&self, token: Token) -> Result<(), AuthError> {
        let mut state = self.state.lock().await;
        state.token = Some(token.clone());
        self.store.save(&token)
    }

    pub async fn logout(&self) -> Result<(), AuthError> {
        let mut state = self.state.lock().await;
        state.token = None;
        self.store.clear()
    }

    pub async fn access_token(&self) -> Result<String, AuthError> {
        let mut state = self.state.lock().await;
        let token = state.token.clone().ok_or(AuthError::NotLoggedIn)?;
        let expires_soon = token.expires_at.saturating_sub(now()) < REFRESH_AHEAD;
        let may_try = state
            .last_refresh_try
            .is_none_or(|t| t.elapsed() > REFRESH_RETRY);
        if expires_soon && may_try {
            if let Some(refresh) = &token.refresh_token {
                state.last_refresh_try = Some(Instant::now());
                match self.oauth.refresh(refresh).await {
                    Ok(new) => {
                        if let Err(e) = self.store.save(&new) {
                            tracing::warn!("не удалось сохранить обновлённый токен: {e}");
                        }
                        state.token = Some(new.clone());
                        return Ok(new.access_token);
                    }
                    Err(e) => tracing::warn!("не удалось обновить токен заранее: {e}"),
                }
            }
        }
        Ok(token.access_token)
    }

    /// Вызывается после ответа 401. `stale` — токен, с которым пришёл отказ.
    pub async fn refresh_after_unauthorized(&self, stale: &str) -> Result<String, AuthError> {
        let mut state = self.state.lock().await;
        let token = state.token.clone().ok_or(AuthError::NotLoggedIn)?;
        if token.access_token != stale {
            // Пока мы ждали, токен уже обновил другой запрос.
            return Ok(token.access_token);
        }
        let Some(refresh) = token.refresh_token else {
            return Err(AuthError::NotLoggedIn);
        };
        match self.oauth.refresh(&refresh).await {
            Ok(new) => {
                if let Err(e) = self.store.save(&new) {
                    tracing::warn!("не удалось сохранить обновлённый токен: {e}");
                }
                state.token = Some(new.clone());
                Ok(new.access_token)
            }
            Err(AuthError::Denied(_) | AuthError::Expired) => {
                state.token = None;
                let _ = self.store.clear();
                Err(AuthError::NotLoggedIn)
            }
            // Сбой сети: токен не выбрасываем.
            Err(e) => Err(e),
        }
    }
}
