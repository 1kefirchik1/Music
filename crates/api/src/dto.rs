//! Форматы ответов сервера. API неофициальный, поэтому почти все поля
//! необязательны, а испорченный элемент списка пропускается, не ломая остальные.

use serde::de::{self, DeserializeOwned, Deserializer};
use serde::Deserialize;
use serde_json::Value;

use crate::models::*;

/// Идентификаторы приходят то числом, то строкой.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Id(pub String);

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::String(s) if !s.is_empty() => Ok(Id(s)),
            Value::Number(n) => Ok(Id(n.to_string())),
            other => Err(de::Error::custom(format!("неверный id: {other}"))),
        }
    }
}

pub fn lenient<T: DeserializeOwned>(values: Vec<Value>) -> Vec<T> {
    values
        .into_iter()
        .filter_map(|v| match serde_json::from_value(v) {
            Ok(item) => Some(item),
            Err(e) => {
                tracing::warn!("пропущен элемент ответа: {e}");
                None
            }
        })
        .collect()
}

/// Добавляет схему к адресу обложки вида `avatars.yandex.net/.../%%`.
fn cover_url(scheme: &str, uri: Option<String>) -> Option<String> {
    let uri = uri.filter(|u| !u.is_empty())?;
    Some(if uri.starts_with("http://") || uri.starts_with("https://") {
        uri
    } else {
        format!("{scheme}://{uri}")
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDto {
    id: Id,
    title: Option<String>,
    version: Option<String>,
    available: Option<bool>,
    #[serde(default)]
    artists: Vec<Value>,
    #[serde(default)]
    albums: Vec<Value>,
    duration_ms: Option<u64>,
    cover_uri: Option<String>,
    og_image: Option<String>,
    content_warning: Option<String>,
}

impl TrackDto {
    pub fn into_model(self, scheme: &str) -> Track {
        let artists = lenient::<ArtistDto>(self.artists)
            .into_iter()
            .map(|a| a.into_ref(scheme))
            .collect();
        let album = lenient::<AlbumDto>(self.albums).into_iter().next();
        let cover = self
            .cover_uri
            .filter(|u| !u.is_empty())
            .or(self.og_image)
            .or_else(|| album.as_ref().and_then(|a| a.cover_uri.clone()));
        let released = album.as_ref().and_then(|a| a.release_date.as_deref()).and_then(|d| d.get(..10)).map(str::to_owned);
        Track {
            id: self.id.0,
            title: self.title.unwrap_or_else(|| "Без названия".into()),
            version: self.version.filter(|v| !v.is_empty()),
            artists,
            album: album.map(|a| AlbumRef {
                id: a.id.0,
                title: a.title.unwrap_or_default(),
            }),
            duration_ms: self.duration_ms.unwrap_or(0),
            cover: cover_url(scheme, cover),
            available: self.available.unwrap_or(true),
            explicit: self.content_warning.as_deref() == Some("explicit"),
            released,
        }
    }
}

#[derive(Deserialize)]
pub struct ArtistDto {
    id: Id,
    name: Option<String>,
    cover: Option<CoverDto>,
}

#[derive(Deserialize)]
pub struct CoverDto {
    uri: Option<String>,
}

impl ArtistDto {
    fn into_ref(self, scheme: &str) -> ArtistRef {
        ArtistRef {
            id: self.id.0,
            name: self.name.unwrap_or_default(),
            cover: cover_url(scheme, self.cover.and_then(|c| c.uri)),
        }
    }

    pub fn into_model(self, scheme: &str) -> ArtistInfo {
        ArtistInfo {
            id: self.id.0,
            name: self.name.unwrap_or_default(),
            cover: cover_url(scheme, self.cover.and_then(|c| c.uri)),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDto {
    id: Id,
    title: Option<String>,
    #[serde(default)]
    artists: Vec<Value>,
    year: Option<u32>,
    release_date: Option<String>,
    track_count: Option<u32>,
    cover_uri: Option<String>,
}

impl AlbumDto {
    pub fn into_model(self, scheme: &str) -> AlbumInfo {
        AlbumInfo {
            id: self.id.0,
            title: self.title.unwrap_or_default(),
            artists: lenient::<ArtistDto>(self.artists)
                .into_iter()
                .map(|a| a.into_ref(scheme))
                .collect(),
            year: self.year,
            track_count: self.track_count.unwrap_or(0),
            cover: cover_url(scheme, self.cover_uri),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumTracksDto {
    #[serde(default)]
    pub volumes: Vec<Vec<Value>>,
}

#[derive(Deserialize, Default)]
pub struct Page {
    #[serde(default)]
    pub results: Vec<Value>,
}

#[derive(Deserialize)]
pub struct SearchDto {
    pub tracks: Option<Page>,
    pub albums: Option<Page>,
    pub artists: Option<Page>,
}

#[derive(Deserialize)]
pub struct LikesDto {
    pub library: LibraryDto,
}

#[derive(Deserialize)]
pub struct LibraryDto {
    #[serde(default)]
    pub tracks: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackShortDto {
    pub id: Id,
    pub album_id: Option<Id>,
    pub track: Option<Value>,
}

impl TrackShortDto {
    pub fn to_ref(&self) -> TrackRef {
        TrackRef {
            id: self.id.0.clone(),
            album_id: self.album_id.as_ref().map(|a| a.0.clone()),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDto {
    kind: u64,
    uid: Option<u64>,
    owner: Option<OwnerDto>,
    title: Option<String>,
    track_count: Option<u32>,
    #[serde(default)]
    pub tracks: Vec<Value>,
}

#[derive(Deserialize)]
struct OwnerDto {
    uid: u64,
}

impl PlaylistDto {
    pub fn into_info(self, me: u64) -> PlaylistInfo {
        PlaylistInfo {
            owner: self.owner.map(|o| o.uid).or(self.uid).unwrap_or(me),
            kind: self.kind,
            title: self.title.unwrap_or_else(|| "Плейлист".into()),
            track_count: self.track_count.unwrap_or(0),
        }
    }
}

#[derive(Deserialize)]
pub struct StatusDto {
    pub account: AccountDto,
    pub plus: Option<PlusDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    pub uid: Option<u64>,
    pub login: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlusDto {
    pub has_plus: Option<bool>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DownloadInfoDto {
    pub codec: String,
    pub bitrate_in_kbps: u32,
    #[serde(default)]
    pub preview: bool,
    pub download_info_url: String,
    #[serde(default)]
    pub direct: bool,
}
