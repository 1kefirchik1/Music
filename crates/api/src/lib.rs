//! Всё, что знает о сервисе музыки. Остальные части работают через [`MusicApi`],
//! поэтому при изменениях на стороне Яндекса чинить нужно только этот крейт.

mod dto;
pub mod import;
mod models;
mod yandex;

use async_trait::async_trait;

pub use models::*;
pub use yandex::{YandexApi, API_URL};

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("нет связи с сервером: {0}")]
    Http(#[from] reqwest::Error),
    #[error("{0}")]
    Auth(#[from] ym_auth::AuthError),
    #[error("вход не принят, войди заново")]
    Unauthorized,
    #[error("сервер вернул ошибку {status}: {message}")]
    Status { status: u16, message: String },
    #[error("непонятный ответ сервера: {0}")]
    Decode(String),
    #[error("трек недоступен для прослушивания")]
    NoStream,
    #[error("это не поддерживается")]
    Unsupported,
}

pub type Result<T> = std::result::Result<T, ApiError>;

#[async_trait]
pub trait MusicApi: Send + Sync {
    async fn account(&self) -> Result<Account>;
    async fn search(&self, query: &str) -> Result<SearchResults>;
    /// Идентификаторы треков из «Мне нравится», новые сверху.
    async fn liked(&self) -> Result<Vec<TrackRef>>;
    /// Подробности о треках. Длинные списки запрашивайте порциями.
    async fn tracks(&self, refs: &[TrackRef]) -> Result<Vec<Track>>;
    async fn playlists(&self) -> Result<Vec<PlaylistInfo>>;
    async fn playlist_tracks(&self, owner: u64, kind: u64) -> Result<Vec<Track>>;
    async fn album_tracks(&self, album_id: &str) -> Result<Vec<Track>>;
    async fn artist_tracks(&self, artist_id: &str) -> Result<Vec<Track>>;
    async fn set_like(&self, track: &TrackRef, liked: bool) -> Result<()>;
    /// Временная ссылка на поток. Живёт около минуты.
    async fn stream(&self, track_id: &str) -> Result<StreamInfo>;

    /// Создаёт пустой личный плейлист.
    async fn create_playlist(&self, _title: &str) -> Result<PlaylistInfo> {
        Err(ApiError::Unsupported)
    }
    /// Удаляет личный плейлист целиком (треки остаются в каталоге).
    async fn delete_playlist(&self, _owner: u64, _kind: u64) -> Result<()> {
        Err(ApiError::Unsupported)
    }
    /// Дописывает треки в конец плейлиста.
    async fn playlist_add(&self, _owner: u64, _kind: u64, _tracks: &[TrackRef]) -> Result<()> {
        Err(ApiError::Unsupported)
    }
    /// Ставит «Нравится» сразу многим трекам.
    async fn like_many(&self, tracks: &[TrackRef]) -> Result<()> {
        for track in tracks {
            self.set_like(track, true).await?;
        }
        Ok(())
    }

    /// Сохраняет настройки станции (настроение, новизна, язык).
    async fn wave_settings(&self, station: &str, settings: &WaveSettings) -> Result<()>;
    /// Следующая порция треков станции. `after` — трек, который только что был.
    async fn wave_tracks(&self, station: &str, after: Option<&str>) -> Result<WaveBatch>;
    /// Сообщает станции, что случилось с треком.
    async fn wave_feedback(&self, station: &str, batch_id: &str, event: &WaveEvent) -> Result<()>;
}
