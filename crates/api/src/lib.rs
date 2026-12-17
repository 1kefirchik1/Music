//! Всё, что знает о сервисе музыки. Остальные части работают через [`MusicApi`],
//! поэтому при изменениях на стороне Яндекса чинить нужно только этот крейт.

mod dto;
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
}
