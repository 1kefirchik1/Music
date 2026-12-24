#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistRef {
    pub id: String,
    pub name: String,
    /// Фото исполнителя (адрес с `%%` вместо размера), если сервис его прислал.
    pub cover: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumRef {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub title: String,
    /// «Remastered», «Speed up» и т. п.
    pub version: Option<String>,
    pub artists: Vec<ArtistRef>,
    pub album: Option<AlbumRef>,
    pub duration_ms: u64,
    /// Адрес обложки, где `%%` заменяется на размер, например `100x100`.
    pub cover: Option<String>,
    pub available: bool,
    pub explicit: bool,
    /// Дата выхода альбома (`2026-12-18`), если сервис её прислал.
    pub released: Option<String>,
}

impl Track {
    pub fn artist_line(&self) -> String {
        self.artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn as_ref(&self) -> TrackRef {
        TrackRef {
            id: self.id.clone(),
            album_id: self.album.as_ref().map(|a| a.id.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackRef {
    pub id: String,
    pub album_id: Option<String>,
}

impl TrackRef {
    /// Вид `трек:альбом`, который понимает сервер.
    pub fn key(&self) -> String {
        match &self.album_id {
            Some(album) => format!("{}:{album}", self.id),
            None => self.id.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumInfo {
    pub id: String,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub year: Option<u32>,
    pub track_count: u32,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistInfo {
    pub id: String,
    pub name: String,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistInfo {
    pub owner: u64,
    pub kind: u64,
    pub title: String,
    pub track_count: u32,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub uid: u64,
    pub login: String,
    pub has_plus: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub albums: Vec<AlbumInfo>,
    pub artists: Vec<ArtistInfo>,
}

#[derive(Clone, Debug)]
pub struct StreamInfo {
    pub url: String,
    pub bitrate_kbps: u32,
    /// Только отрывок (обычно нет подписки Плюс).
    pub preview: bool,
}

/// Станция «Моя волна».
pub const WAVE_STATION: &str = "user:onyourwave";

/// Настройки «Моей волны»; значения те же, что в официальном клиенте.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaveSettings {
    /// `all`, `fun`, `active`, `calm`, `sad`.
    pub mood: String,
    /// `default`, `favorite`, `discover`, `popular`.
    pub diversity: String,
    /// `any`, `russian`, `not-russian`.
    pub language: String,
}

impl Default for WaveSettings {
    fn default() -> Self {
        Self { mood: "all".into(), diversity: "default".into(), language: "any".into() }
    }
}

/// Порция треков станции. `batch_id` нужен для отчётов о прослушивании.
#[derive(Clone, Debug, Default)]
pub struct WaveBatch {
    pub tracks: Vec<Track>,
    pub batch_id: String,
    /// Если радио работает не в обычном режиме, то здесь пояснение для человека.
    pub note: Option<String>,
}

/// Что произошло с треком станции: по этому сервис подбирает следующие.
#[derive(Clone, Debug, PartialEq)]
pub enum WaveEvent {
    RadioStarted,
    TrackStarted { track_id: String },
    TrackFinished { track_id: String, seconds: f64 },
    Skip { track_id: String, seconds: f64 },
}
