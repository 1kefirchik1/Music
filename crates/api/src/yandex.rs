//! Реализация [`MusicApi`] для Яндекс Музыки. Адреса и форматы сверены с
//! открытой библиотекой MarshalX/yandex-music-api.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::time::Instant;
use ym_auth::Session;

use crate::dto::*;
use crate::{
    Account, ApiError, MusicApi, PlaylistInfo, Result, SearchResults, StreamInfo, Track, TrackRef, WaveBatch,
    WaveEvent, WaveSettings,
};

pub const API_URL: &str = "https://api.music.yandex.net";

const CLIENT_HEADER: &str = "YandexMusicAndroid/24023621";
/// Пауза между запросами, чтобы не нагружать сервер и не получить блокировку.
const MIN_GAP: Duration = Duration::from_millis(120);
const RETRIES: u32 = 2;
/// Подпись ссылки на поток: так же, как это делает официальный клиент.
const SIGN_SALT: &str = "XGRlBW9FXlekgbPrRHuSiA";

type Params<'a> = [(&'a str, String)];

/// Тело запроса.
enum Body<'a> {
    None,
    Form(&'a Params<'a>),
    Json(Value),
}

pub struct YandexApi {
    http: reqwest::Client,
    session: Arc<Session>,
    base: String,
    next_slot: tokio::sync::Mutex<Instant>,
    /// (токен, uid): uid перестаёт действовать при смене аккаунта.
    uid: tokio::sync::Mutex<Option<(String, u64)>>,
    wave: std::sync::Mutex<WaveSession>,
}

/// Как сейчас добывается радио, от лучшего способа к запасному.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum WaveMode {
    #[default]
    Sessions = 0,
    Station = 1,
    Similar = 2,
    Mix = 3,
}

impl WaveMode {
    fn note(self) -> Option<&'static str> {
        match self {
            WaveMode::Sessions => None,
            WaveMode::Station => Some("Основное радио не отвечает, играет запасной канал"),
            WaveMode::Similar => Some("Радио недоступно: играет подборка похожих треков"),
            WaveMode::Mix => Some("Радио недоступно: играет подборка из твоей музыки и исполнителя"),
        }
    }
}

/// Небольшое перемешивание без внешних библиотек: порядок важен только «на вид».
fn shuffle<T>(items: &mut [T]) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(88172645463325252, |d| d.as_nanos() as u64)
        | 1;
    for i in (1..items.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        items.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

/// Открытая сессия «Моей волны».
#[derive(Default)]
struct WaveSession {
    mode: WaveMode,
    settings: WaveSettings,
    id: Option<String>,
    /// Треки, уже отданные в этой сессии: сервер не повторяет их.
    played: Vec<String>,
}

impl YandexApi {
    pub fn new(http: reqwest::Client, session: Arc<Session>, base: impl Into<String>) -> Self {
        Self {
            http,
            session,
            base: base.into(),
            next_slot: tokio::sync::Mutex::new(Instant::now()),
            uid: tokio::sync::Mutex::new(None),
            wave: std::sync::Mutex::new(WaveSession::default()),
        }
    }

    /// `https` для настоящего сервера; `http` бывает только в тестах.
    fn scheme(&self) -> &str {
        if self.base.starts_with("http://") {
            "http"
        } else {
            "https"
        }
    }

    async fn throttle(&self) {
        let mut slot = self.next_slot.lock().await;
        tokio::time::sleep_until(*slot).await;
        *slot = Instant::now() + MIN_GAP;
    }

    /// Запрос к API с токеном, повторами и однократным обновлением токена.
    /// Возвращает содержимое поля `result`.
    async fn call(
        &self,
        method: Method,
        path: &str,
        query: &Params<'_>,
        body: Body<'_>,
    ) -> Result<Value> {
        let url = format!("{}{path}", self.base);
        let mut token = self.session.access_token().await?;
        let mut refreshed = false;
        let mut attempt = 0;
        loop {
            self.throttle().await;
            let mut request = self
                .http
                .request(method.clone(), &url)
                .header("Authorization", format!("OAuth {token}"))
                .header("X-Yandex-Music-Client", CLIENT_HEADER)
                .header("Accept-Language", "ru");
            if !query.is_empty() {
                request = request.query(query);
            }
            match &body {
                Body::None => {}
                Body::Form(form) => request = request.form(form),
                Body::Json(json) => request = request.json(json),
            }

            let response = match request.send().await {
                Ok(r) => r,
                Err(e) if attempt < RETRIES && method == Method::GET => {
                    tracing::warn!("повтор {path}: {e}");
                    attempt += 1;
                    tokio::time::sleep(Duration::from_secs(u64::from(attempt))).await;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let status = response.status();
            if status == StatusCode::UNAUTHORIZED {
                if refreshed {
                    return Err(ApiError::Unauthorized);
                }
                token = self.session.refresh_after_unauthorized(&token).await?;
                refreshed = true;
                continue;
            }
            let busy = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
            if busy && attempt < RETRIES {
                attempt += 1;
                tokio::time::sleep(Duration::from_secs(u64::from(attempt) * 2)).await;
                continue;
            }
            let body = response.bytes().await?;
            if !status.is_success() {
                return Err(ApiError::Status {
                    status: status.as_u16(),
                    message: error_message(&body),
                });
            }
            let mut json: Value =
                serde_json::from_slice(&body).map_err(|e| ApiError::Decode(e.to_string()))?;
            return Ok(match json.get_mut("result") {
                Some(result) => result.take(),
                None => json,
            });
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &Params<'_>) -> Result<T> {
        decode(self.call(Method::GET, path, query, Body::None).await?)
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, form: &Params<'_>) -> Result<T> {
        decode(self.call(Method::POST, path, &[], Body::Form(form)).await?)
    }

    async fn uid(&self) -> Result<u64> {
        let token = self.session.access_token().await?;
        if let Some((cached_token, uid)) = &*self.uid.lock().await {
            if *cached_token == token {
                return Ok(*uid);
            }
        }
        Ok(self.account().await?.uid)
    }

    fn track_list(&self, values: Vec<Value>) -> Vec<Track> {
        lenient::<TrackDto>(values)
            .into_iter()
            .map(|t| t.into_model(self.scheme()))
            .collect()
    }

    /// Радио через сессии: так работает «Моя волна» сейчас.
    async fn wave_sessions(&self, station: &str, after: Option<&str>) -> Result<WaveBatch> {
        let (settings, id, played) = {
            let wave = self.wave.lock().unwrap();
            (wave.settings.clone(), wave.id.clone(), wave.played.clone())
        };
        let mut result = Value::Null;
        if let (Some(id), Some(_)) = (id, after) {
            let body = serde_json::json!({ "queue": played });
            let next = self
                .call(Method::POST, &format!("/rotor/session/{id}/tracks"), &[], Body::Json(body))
                .await?;
            if next["unknownSession"].as_bool() != Some(true) {
                result = next;
            }
        }
        let mut opened = None;
        if result.is_null() {
            let mut seeds = vec![station.to_owned()];
            for (seed, value, default) in [
                ("settingMoodEnergy", &settings.mood, "all"),
                ("settingDiversity", &settings.diversity, "default"),
                ("settingLanguage", &settings.language, "any"),
            ] {
                if value != default {
                    seeds.push(format!("{seed}:{value}"));
                }
            }
            let body = serde_json::json!({ "seeds": seeds, "includeTracksInResponse": true });
            result = self.call(Method::POST, "/rotor/session/new", &[], Body::Json(body)).await?;
            opened = result["radioSessionId"].as_str().map(str::to_owned);
            if opened.is_none() {
                return Err(ApiError::Decode("сервер не открыл сессию радио".into()));
            }
        }
        let batch = self.wave_batch(&mut result);
        if let Some(id) = opened {
            let mut wave = self.wave.lock().unwrap();
            wave.id = Some(id);
            wave.played.clear();
        }
        Ok(batch)
    }

    /// Прежний способ: станция без сессии. Если сервис его ещё держит, подойдёт.
    async fn wave_station(&self, station: &str, after: Option<&str>) -> Result<WaveBatch> {
        let mut query = vec![("settings2", "true".to_owned())];
        if let Some(after) = after {
            query.push(("queue", after.to_owned()));
        }
        let mut result = self
            .call(Method::GET, &format!("/rotor/station/{station}/tracks"), &query, Body::None)
            .await?;
        // Отчёты по такому каналу не шлём, поэтому сессия не нужна.
        self.wave.lock().unwrap().id = None;
        Ok(self.wave_batch(&mut result))
    }

    /// Запасной вариант без радио: треки, похожие на выбранный или на лайки.
    async fn wave_similar(&self, station: &str, after: Option<&str>) -> Result<WaveBatch> {
        self.wave.lock().unwrap().id = None;
        let played: HashSet<String> = self.wave.lock().unwrap().played.iter().cloned().collect();
        let seeds: Vec<String> = match station.strip_prefix("track:") {
            Some(id) => vec![id.to_owned()],
            None => {
                let mut liked: Vec<String> = self.liked().await?.into_iter().map(|t| t.id).collect();
                shuffle(&mut liked);
                liked.truncate(4);
                liked
            }
        };
        if seeds.is_empty() {
            return Err(ApiError::Decode("нет лайков, по которым можно подобрать музыку".into()));
        }
        let mut tracks: Vec<Track> = Vec::new();
        let mut seen = played;
        for seed in seeds {
            let result: Value = self.call(Method::GET, &format!("/tracks/{seed}/similar"), &[], Body::None).await?;
            let mut values: Vec<Value> = Vec::new();
            if after.is_none() && station.starts_with("track:") {
                // Волна «по треку» начинается с самого трека.
                if !result["track"].is_null() {
                    values.push(result["track"].clone());
                }
            }
            if let Some(list) = result["similarTracks"].as_array() {
                values.extend(list.iter().cloned());
            }
            for track in self.track_list(values) {
                if track.available && seen.insert(track.id.clone()) {
                    tracks.push(track);
                }
            }
        }
        let keep = usize::from(after.is_none() && station.starts_with("track:"));
        if tracks.len() > keep {
            shuffle(&mut tracks[keep..]);
        }
        tracks.truncate(20);
        Ok(WaveBatch { tracks, batch_id: String::new(), note: None })
    }

    /// Последний запас: без радио и без «похожих». Исполнитель выбранного трека или твои лайки.
    async fn wave_mix(&self, station: &str, after: Option<&str>) -> Result<WaveBatch> {
        self.wave.lock().unwrap().id = None;
        let played: HashSet<String> = self.wave.lock().unwrap().played.iter().cloned().collect();
        let mut tracks: Vec<Track> = Vec::new();
        let mut first: Option<Track> = None;
        if let Some(id) = station.strip_prefix("track:") {
            let seed = self.tracks(&[TrackRef { id: id.to_owned(), album_id: None }]).await?;
            if let Some(seed) = seed.into_iter().next() {
                for artist in seed.artists.iter().take(2) {
                    tracks.extend(self.artist_tracks(&artist.id).await.unwrap_or_default());
                }
                if after.is_none() {
                    first = Some(seed);
                }
            }
        }
        if tracks.len() < 10 {
            let mut liked = self.liked().await.unwrap_or_default();
            shuffle(&mut liked);
            liked.truncate(30);
            if !liked.is_empty() {
                tracks.extend(self.tracks(&liked).await?);
            }
        }
        let mut seen = played;
        let mut fresh: Vec<Track> = tracks.into_iter().filter(|t| t.available && seen.insert(t.id.clone())).collect();
        shuffle(&mut fresh);
        fresh.truncate(20);
        if let Some(first) = first {
            fresh.retain(|t| t.id != first.id);
            fresh.insert(0, first);
        }
        Ok(WaveBatch { tracks: fresh, batch_id: String::new(), note: None })
    }

    fn wave_batch(&self, result: &mut Value) -> WaveBatch {
        let batch_id = result["batchId"].as_str().unwrap_or_default().to_owned();
        let items: Vec<Value> = decode(result["sequence"].take()).unwrap_or_default();
        let tracks = self.track_list(
            items
                .into_iter()
                .filter_map(|mut item| match item["track"].take() {
                    Value::Null => None,
                    track => Some(track),
                })
                .collect(),
        );
        WaveBatch { tracks, batch_id, note: None }
    }

    /// Ссылка подписана и токена не требует, поэтому сначала идём без него.
    async fn fetch_download_xml(&self, url: &str) -> Result<String> {
        let mut response = self.http.get(url).send().await?;
        let denied = matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        );
        // Токен отдаём только серверам Яндекса.
        if denied && is_yandex_url(url) {
            let token = self.session.access_token().await?;
            response = self
                .http
                .get(url)
                .header("Authorization", format!("OAuth {token}"))
                .send()
                .await?;
        }
        if !response.status().is_success() {
            return Err(ApiError::Status {
                status: response.status().as_u16(),
                message: "не удалось получить ссылку на поток".into(),
            });
        }
        Ok(response.text().await?)
    }
}

/// Текущее время в UTC, `2026-12-17T07:30:00.123Z`.
fn iso_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    iso_from_unix(now.as_secs(), now.subsec_millis())
}

fn iso_from_unix(secs: u64, millis: u32) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // Перевод числа дней в дату (алгоритм Говарда Хиннанта).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|e| ApiError::Decode(e.to_string()))
}

fn error_message(body: &[u8]) -> String {
    let json: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let error = &json["error"];
    error["message"]
        .as_str()
        .or_else(|| error["name"].as_str())
        .or_else(|| error.as_str())
        .unwrap_or("без описания")
        .to_owned()
}

fn is_yandex_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str().is_some_and(|h| {
                [".yandex.net", ".yandex.ru"]
                    .iter()
                    .any(|suffix| h.ends_with(suffix))
            })
    })
}

fn xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = xml[start..].find(&format!("</{tag}>"))? + start;
    Some(&xml[start..end])
}

/// Собирает ссылку на mp3 из XML с полями host, path, ts, s.
fn direct_link(scheme: &str, xml: &str) -> Result<String> {
    let field = |tag| xml_tag(xml, tag).ok_or_else(|| ApiError::Decode(format!("нет поля {tag}")));
    let (host, path, ts, s) = (field("host")?, field("path")?, field("ts")?, field("s")?);
    let tail = path
        .strip_prefix('/')
        .ok_or_else(|| ApiError::Decode("странный путь к файлу".into()))?;
    let sign = md5::compute(format!("{SIGN_SALT}{tail}{s}"));
    Ok(format!("{scheme}://{host}/get-mp3/{sign:x}/{ts}{path}"))
}

/// Лучший mp3: полный трек важнее отрывка, дальше — больший битрейт.
fn best_mp3(infos: Vec<DownloadInfoDto>) -> Option<DownloadInfoDto> {
    infos
        .into_iter()
        .filter(|i| i.codec == "mp3")
        .max_by_key(|i| (!i.preview, i.bitrate_in_kbps))
}

#[async_trait]
impl MusicApi for YandexApi {
    async fn account(&self) -> Result<Account> {
        let status: StatusDto = self.get("/account/status", &[]).await?;
        // Без действующего входа сервер отвечает 200, но без uid.
        let uid = status.account.uid.ok_or(ApiError::Unauthorized)?;
        let token = self.session.access_token().await?;
        *self.uid.lock().await = Some((token, uid));
        Ok(Account {
            uid,
            login: status
                .account
                .display_name
                .or(status.account.login)
                .unwrap_or_else(|| uid.to_string()),
            has_plus: status.plus.and_then(|p| p.has_plus).unwrap_or(false),
        })
    }

    async fn search(&self, query: &str) -> Result<SearchResults> {
        let found: SearchDto = self
            .get(
                "/search",
                &[
                    ("text", query.to_owned()),
                    ("type", "all".to_owned()),
                    ("page", "0".to_owned()),
                    ("nocorrect", "false".to_owned()),
                ],
            )
            .await?;
        let scheme = self.scheme();
        Ok(SearchResults {
            tracks: self.track_list(found.tracks.unwrap_or_default().results),
            albums: lenient::<AlbumDto>(found.albums.unwrap_or_default().results)
                .into_iter()
                .map(|a| a.into_model(scheme))
                .collect(),
            artists: lenient::<ArtistDto>(found.artists.unwrap_or_default().results)
                .into_iter()
                .map(|a| a.into_model(scheme))
                .collect(),
        })
    }

    async fn liked(&self) -> Result<Vec<TrackRef>> {
        let uid = self.uid().await?;
        let likes: LikesDto = self
            .get(
                &format!("/users/{uid}/likes/tracks"),
                &[("if-modified-since-revision", "0".to_owned())],
            )
            .await?;
        Ok(lenient::<TrackShortDto>(likes.library.tracks)
            .iter()
            .map(TrackShortDto::to_ref)
            .collect())
    }

    async fn tracks(&self, refs: &[TrackRef]) -> Result<Vec<Track>> {
        if refs.is_empty() {
            return Ok(Vec::new());
        }
        let mut form: Vec<(&str, String)> = refs.iter().map(|r| ("track-ids", r.key())).collect();
        form.push(("with-positions", "false".to_owned()));
        let values: Vec<Value> = self.post("/tracks", &form).await?;
        Ok(self.track_list(values))
    }

    async fn playlists(&self) -> Result<Vec<PlaylistInfo>> {
        let uid = self.uid().await?;
        let values: Vec<Value> = self.get(&format!("/users/{uid}/playlists/list"), &[]).await?;
        Ok(lenient::<PlaylistDto>(values)
            .into_iter()
            .map(|p| p.into_info(uid))
            .collect())
    }

    async fn playlist_tracks(&self, owner: u64, kind: u64) -> Result<Vec<Track>> {
        let playlist: PlaylistDto = self
            .get(&format!("/users/{owner}/playlists/{kind}"), &[])
            .await?;
        let items: Vec<TrackShortDto> = lenient(playlist.tracks);
        // Обычно треки приходят целиком, но бывает, что только номера.
        if items.iter().all(|i| i.track.is_some()) {
            Ok(self.track_list(items.into_iter().filter_map(|i| i.track).collect()))
        } else {
            let refs: Vec<TrackRef> = items.iter().map(TrackShortDto::to_ref).collect();
            let mut tracks = Vec::with_capacity(refs.len());
            for chunk in refs.chunks(200) {
                tracks.extend(self.tracks(chunk).await?);
            }
            Ok(tracks)
        }
    }

    async fn album_tracks(&self, album_id: &str) -> Result<Vec<Track>> {
        let album: AlbumTracksDto = self
            .get(&format!("/albums/{album_id}/with-tracks"), &[])
            .await?;
        Ok(self.track_list(album.volumes.into_iter().flatten().collect()))
    }

    async fn artist_tracks(&self, artist_id: &str) -> Result<Vec<Track>> {
        let mut page: Value = self
            .get(
                &format!("/artists/{artist_id}/tracks"),
                &[("page", "0".to_owned()), ("page-size", "100".to_owned())],
            )
            .await?;
        let values: Vec<Value> = decode(page["tracks"].take())?;
        Ok(self.track_list(values))
    }

    async fn set_like(&self, track: &TrackRef, liked: bool) -> Result<()> {
        let uid = self.uid().await?;
        let action = if liked { "add-multiple" } else { "remove" };
        let _: Value = self
            .post(
                &format!("/users/{uid}/likes/tracks/{action}"),
                &[("track-ids", track.key())],
            )
            .await?;
        Ok(())
    }

    async fn create_playlist(&self, title: &str) -> Result<PlaylistInfo> {
        let uid = self.uid().await?;
        let playlist: PlaylistDto = self
            .post(
                &format!("/users/{uid}/playlists/create"),
                &[("title", title.to_owned()), ("visibility", "private".to_owned())],
            )
            .await?;
        Ok(playlist.into_info(uid))
    }

    async fn delete_playlist(&self, owner: u64, kind: u64) -> Result<()> {
        let uid = self.uid().await?;
        if owner != uid {
            return Err(ApiError::Unsupported);
        }
        let _: Value = self.post(&format!("/users/{uid}/playlists/{kind}/delete"), &[]).await?;
        Ok(())
    }

    async fn playlist_add(&self, owner: u64, kind: u64, tracks: &[TrackRef]) -> Result<()> {
        // Сервер принимает правку только вместе с номером версии плейлиста.
        let current: Value = self.get(&format!("/users/{owner}/playlists/{kind}"), &[]).await?;
        let mut revision = current["revision"].as_u64().unwrap_or(0);
        let mut at = current["trackCount"].as_u64().unwrap_or(0);
        for chunk in tracks.chunks(100) {
            let items: Vec<Value> = chunk
                .iter()
                .map(|t| serde_json::json!({ "id": t.id, "albumId": t.album_id.clone().unwrap_or_default() }))
                .collect();
            let diff = serde_json::json!([{ "op": "insert", "at": at, "tracks": items }]);
            let result: Value = self
                .post(
                    &format!("/users/{owner}/playlists/{kind}/change"),
                    &[("kind", kind.to_string()), ("revision", revision.to_string()), ("diff", diff.to_string())],
                )
                .await?;
            revision = result["revision"].as_u64().unwrap_or(revision + 1);
            at += chunk.len() as u64;
        }
        Ok(())
    }

    async fn like_many(&self, tracks: &[TrackRef]) -> Result<()> {
        let uid = self.uid().await?;
        for chunk in tracks.chunks(50) {
            let keys: Vec<String> = chunk.iter().map(TrackRef::key).collect();
            let _: Value = self
                .post(&format!("/users/{uid}/likes/tracks/add-multiple"), &[("track-ids", keys.join(","))])
                .await?;
        }
        Ok(())
    }

    async fn wave_settings(&self, _station: &str, settings: &WaveSettings) -> Result<()> {
        // Настройки уходят в новую сессию радио: старая сессия больше не нужна.
        let mut wave = self.wave.lock().unwrap();
        wave.settings = settings.clone();
        wave.id = None;
        wave.played.clear();
        Ok(())
    }

    async fn wave_tracks(&self, station: &str, after: Option<&str>) -> Result<WaveBatch> {
        // Новый запуск пробует лучший способ с начала; подгрузка остаётся на том, что работает.
        let first = {
            let mut wave = self.wave.lock().unwrap();
            if after.is_none() {
                wave.mode = WaveMode::Sessions;
                wave.id = None;
                wave.played.clear();
            }
            wave.mode
        };
        let mut reasons: Vec<String> = Vec::new();
        let mut unauthorized = false;
        for mode in [WaveMode::Sessions, WaveMode::Station, WaveMode::Similar, WaveMode::Mix] {
            if (mode as u8) < (first as u8) {
                continue;
            }
            let result = match mode {
                WaveMode::Sessions => self.wave_sessions(station, after).await,
                WaveMode::Station => self.wave_station(station, after).await,
                WaveMode::Similar => self.wave_similar(station, after).await,
                WaveMode::Mix => self.wave_mix(station, after).await,
            };
            let name = match mode {
                WaveMode::Sessions => "сессии",
                WaveMode::Station => "станция",
                WaveMode::Similar => "похожие",
                WaveMode::Mix => "подборка",
            };
            match result {
                Ok(mut batch) if !batch.tracks.is_empty() => {
                    let mut wave = self.wave.lock().unwrap();
                    wave.mode = mode;
                    wave.played.extend(batch.tracks.iter().map(|t| t.id.clone()));
                    let excess = wave.played.len().saturating_sub(300);
                    wave.played.drain(..excess);
                    batch.note = mode.note().map(str::to_owned);
                    return Ok(batch);
                }
                Ok(_) => {
                    tracing::warn!("волна: {name} не вернул треков, пробую другой способ");
                    reasons.push(format!("{name}: пусто"));
                }
                Err(ApiError::Unauthorized) => {
                    unauthorized = true;
                    break;
                }
                Err(e) => {
                    tracing::warn!("волна: {name} не сработал ({e}), пробую другой способ");
                    reasons.push(format!("{name}: {e}"));
                }
            }
        }
        if unauthorized {
            return Err(ApiError::Unauthorized);
        }
        Err(ApiError::Decode(format!("волна не заработала ({})", reasons.join("; "))))
    }

    async fn wave_feedback(&self, _station: &str, batch_id: &str, event: &WaveEvent) -> Result<()> {
        let Some(id) = self.wave.lock().unwrap().id.clone() else { return Ok(()) };
        let (kind, track, seconds) = match event {
            WaveEvent::RadioStarted => ("radioStarted", None, None),
            WaveEvent::TrackStarted { track_id } => ("trackStarted", Some(track_id), None),
            WaveEvent::TrackFinished { track_id, seconds } => ("trackFinished", Some(track_id), Some(*seconds)),
            WaveEvent::Skip { track_id, seconds } => ("skip", Some(track_id), Some(*seconds)),
        };
        let mut event = serde_json::json!({ "type": kind, "timestamp": iso_now() });
        if let Some(track) = track {
            event["trackId"] = Value::String(track.clone());
        }
        if let Some(seconds) = seconds.filter(|s| *s > 0.0) {
            event["totalPlayedSeconds"] = serde_json::json!((seconds * 10.0).round() / 10.0);
        }
        let mut body = serde_json::json!({ "event": event });
        if !batch_id.is_empty() {
            body["batchId"] = Value::String(batch_id.to_owned());
        }
        self.call(Method::POST, &format!("/rotor/session/{id}/feedback"), &[], Body::Json(body))
            .await?;
        Ok(())
    }

    async fn stream(&self, track_id: &str) -> Result<StreamInfo> {
        let values: Vec<Value> = self
            .get(&format!("/tracks/{track_id}/download-info"), &[])
            .await?;
        let info = best_mp3(lenient(values)).ok_or(ApiError::NoStream)?;
        let url = if info.direct {
            info.download_info_url
        } else {
            let xml = self.fetch_download_xml(&info.download_info_url).await?;
            direct_link(self.scheme(), &xml)?
        };
        Ok(StreamInfo {
            url,
            bitrate_kbps: info.bitrate_in_kbps,
            preview: info.preview,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn signs_direct_link() {
        let xml = "<?xml version=\"1.0\"?><download-info><host>s1.example.net</host>\
                   <path>/rmusic/abc</path><ts>0005f</ts><region>-1</region><s>deadbeef</s></download-info>";
        // Подпись посчитана отдельно через hashlib в Python.
        assert_eq!(
            direct_link("https", xml).unwrap(),
            "https://s1.example.net/get-mp3/95cd5ceba72fed3875fc62d06e9a219e/0005f/rmusic/abc"
        );
        assert!(direct_link("https", "<download-info></download-info>").is_err());
    }

    fn info(codec: &str, bitrate: u32, preview: bool) -> DownloadInfoDto {
        DownloadInfoDto {
            codec: codec.into(),
            bitrate_in_kbps: bitrate,
            preview,
            download_info_url: String::new(),
            direct: false,
        }
    }

    #[test]
    fn prefers_full_track_then_bitrate() {
        let best = best_mp3(vec![
            info("mp3", 320, true),
            info("aac", 512, false),
            info("mp3", 192, false),
            info("mp3", 128, false),
        ])
        .unwrap();
        assert_eq!((best.bitrate_in_kbps, best.preview), (192, false));
        assert!(best_mp3(vec![info("aac", 192, false)]).is_none());
    }

    #[test]
    fn reads_tracks_with_mixed_id_types_and_skips_broken() {
        let values = vec![
            json!({"id": "101", "title": "A", "artists": [{"id": 7, "name": "X", "cover": {"type": "from-artist-photos", "uri": "a/p/%%"}}],
                   "albums": [{"id": 9, "title": "Al", "coverUri": "h/c/%%"}], "durationMs": 1000}),
            json!({"id": 102, "title": "B", "available": false, "version": "Remix"}),
            json!({"title": "без id"}),
        ];
        let tracks: Vec<Track> = lenient::<TrackDto>(values)
            .into_iter()
            .map(|t| t.into_model("https"))
            .collect();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].cover.as_deref(), Some("https://h/c/%%"));
        assert_eq!(tracks[0].as_ref().key(), "101:9");
        assert_eq!(tracks[0].artists[0].cover.as_deref(), Some("https://a/p/%%"));
        assert_eq!(tracks[1].artists.len(), 0);
        assert_eq!(tracks[1].id, "102");
        assert!(!tracks[1].available);
    }

    #[test]
    fn formats_utc_time() {
        assert_eq!(iso_from_unix(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_from_unix(1_782_977_400, 123), "2026-07-02T07:30:00.123Z");
        assert_eq!(iso_from_unix(951_782_400, 5), "2000-02-29T00:00:00.005Z");
    }

    #[test]
    fn token_goes_only_to_yandex() {
        assert!(is_yandex_url("https://storage.mds.yandex.net/x"));
        assert!(!is_yandex_url("http://storage.mds.yandex.net/x"));
        assert!(!is_yandex_url("https://yandex.net.example.com/x"));
        assert!(!is_yandex_url("https://evilyandex.net/x"));
    }
}
