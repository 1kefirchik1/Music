//! Демо-режим для отладочной сборки (`NOTA_DEMO=1`): выдуманные треки и
//! маленький локальный сервер вместо Яндекса. Нужен, чтобы проверить окно и
//! звук без аккаунта и сети. В выпускную сборку не входит.
//!
//! * `NOTA_DEMO=login` — начать с экрана входа (код подтвердится сам через пару секунд);
//! * `NOTA_DEMO_SLOW=1` — раздавать звук медленно, чтобы увидеть буферизацию.

use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use ym_api::{
    Account, AlbumInfo, AlbumRef, ApiError, ArtistInfo, ArtistRef, MusicApi, PlaylistInfo, SearchResults,
    StreamInfo, Track, TrackRef, WaveBatch, WaveEvent, WaveSettings,
};
use ym_auth::{MemoryStore, OAuthClient, Session, Token, TokenStore};

use crate::Backend;

type ApiResult<T> = ym_api::Result<T>;

/// Звук для всех демо-треков: 12 секунд простого тона.
const TONE: &[u8] = include_bytes!("../../crates/player/tests/data/tone.mp3");
const TRACK_MS: u64 = 12_000;

const ARTISTS: &[&str] = &[
    "Северный Ветер",
    "Lumen Hall",
    "Тихий Океан",
    "夜行列車",
    "Мария Белова и The Lanterns",
    "Orbit Garden",
    "Полночный Экспресс",
    "Glass Harbor",
];

const ALBUMS: &[&str] = &[
    "Первый снег",
    "Glasshouse",
    "Ночные поезда",
    "Atlas of Echoes",
    "夜明け前",
    "Сборник очень длинных названий для проверки обрезания текста",
];

/// (название, версия). По четыре трека на альбом.
const TRACKS: &[(&str, &str)] = &[
    ("Рассвет над рекой", ""),
    ("Late Night Static", ""),
    ("夜明けの電車", ""),
    ("Тёплый свет в окне", ""),
    ("Paper Moons", "Remastered"),
    ("Очень-очень длинное название трека, которое не помещается в строку списка и обязано обрезаться", ""),
    ("Spring Rain", "Speed up"),
    ("Сквозь туман", ""),
    ("Neon Lullaby", ""),
    ("Тишина", "Acoustic"),
    ("Cold Coffee", ""),
    ("Дорога домой", ""),
    ("Glass Garden", ""),
    ("Холодное лето", ""),
    ("Orbit", "Live"),
    ("Последний трамвай", ""),
    ("Blue Hour", ""),
    ("春の雨", ""),
    ("Звёзды над городом", ""),
    ("Slow Motion", "Extended mix"),
    ("Письмо без адреса", ""),
    ("Daydream Machine", ""),
    ("Ночной разговор", ""),
    ("Harbor Lights", ""),
];

/// Первая «любимая» очередь: новые сверху.
const LIKED: &[&str] = &["d3", "d1", "d8", "d5", "d12", "d2", "d16"];
/// Трек, на котором «лайк» намеренно не проходит: проверка отката сердечка.
const LIKE_FAILS: &str = "d14";
/// Трек, у которого есть только отрывок.
const PREVIEW_ONLY: &str = "d21";

async fn pause() {
    tokio::time::sleep(Duration::from_millis(120)).await;
}

pub fn backend(runtime: &tokio::runtime::Runtime, http: &reqwest::Client) -> Backend {
    let base = runtime.block_on(serve()).expect("демо-сервер не запустился");
    let logged_in = std::env::var("NOTA_DEMO").as_deref() != Ok("login");
    let store: Arc<dyn TokenStore> = if logged_in {
        Arc::new(MemoryStore::with(Token {
            access_token: "demo".into(),
            refresh_token: None,
            expires_at: 4_000_000_000,
        }))
    } else {
        Arc::new(MemoryStore::default())
    };
    let session = Arc::new(Session::new(OAuthClient::new(http.clone(), base.clone()), store));
    Backend { session, api: Arc::new(DemoApi::new(&base)) }
}

struct DemoApi {
    base: String,
    tracks: Vec<Track>,
    albums: Vec<AlbumInfo>,
    artists: Vec<ArtistInfo>,
    liked: Mutex<Vec<String>>,
    wave_batches: AtomicUsize,
    made: Mutex<Vec<(PlaylistInfo, Vec<Track>)>>,
    wave_settings: Mutex<WaveSettings>,
}

impl DemoApi {
    fn new(base: &str) -> Self {
        let artist_refs: Vec<ArtistRef> = ARTISTS
            .iter()
            .enumerate()
            .map(|(i, name)| ArtistRef { id: format!("r{}", i + 1), name: (*name).to_owned(), cover: Some(format!("{base}/cover/{}/%%", 10 + i)) })
            .collect();
        let main_artist = |album: usize| (album * 3 + 1) % artist_refs.len();

        let albums = ALBUMS
            .iter()
            .enumerate()
            .map(|(i, title)| AlbumInfo {
                id: format!("a{}", i + 1),
                title: (*title).to_owned(),
                artists: vec![artist_refs[main_artist(i)].clone()],
                year: Some(2019 + i as u32),
                track_count: 4,
                cover: Some(format!("{base}/cover/{i}/%%")),
            })
            .collect::<Vec<_>>();

        let tracks = TRACKS
            .iter()
            .enumerate()
            .map(|(i, &(title, version))| {
                let album = i / 4;
                let main = main_artist(album);
                let mut artists = vec![artist_refs[main].clone()];
                if i % 5 == 2 {
                    artists.push(artist_refs[(main + 3) % artist_refs.len()].clone());
                }
                Track {
                    id: format!("d{}", i + 1),
                    title: title.to_owned(),
                    version: (!version.is_empty()).then(|| version.to_owned()),
                    artists,
                    album: Some(AlbumRef { id: albums[album].id.clone(), title: albums[album].title.clone() }),
                    duration_ms: TRACK_MS,
                    // У одного трека обложки нет: проверяем заглушку.
                    cover: (i != 9).then(|| format!("{base}/cover/{album}/%%")),
                    available: i != 6,
                    explicit: i == 4,
                    // Пара свежих треков, чтобы увидеть метку «новый».
                    released: (i == 1 || i == 3).then(|| fresh_date(2)),
                }
            })
            .collect();

        let artists = artist_refs
            .iter()
            .enumerate()
            .map(|(i, a)| ArtistInfo {
                id: a.id.clone(),
                name: a.name.clone(),
                cover: Some(format!("{base}/cover/{}/%%", 10 + i)),
            })
            .collect();

        Self {
            base: base.to_owned(),
            tracks,
            albums,
            artists,
            liked: Mutex::new(LIKED.iter().map(|s| (*s).to_owned()).collect()),
            wave_batches: AtomicUsize::new(0),
            made: Mutex::new(Vec::new()),
            wave_settings: Mutex::new(WaveSettings::default()),
        }
    }

    fn find(&self, id: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    fn liked_tracks(&self) -> Vec<Track> {
        let liked = self.liked.lock().unwrap().clone();
        liked.iter().filter_map(|id| self.find(id).cloned()).collect()
    }
}

#[async_trait]
impl MusicApi for DemoApi {
    async fn account(&self) -> ApiResult<Account> {
        pause().await;
        Ok(Account { uid: 1, login: "demo-user".into(), has_plus: true })
    }

    async fn search(&self, query: &str) -> ApiResult<SearchResults> {
        pause().await;
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(SearchResults::default());
        }
        let has = |s: &str| s.to_lowercase().contains(&q);
        Ok(SearchResults {
            tracks: self
                .tracks
                .iter()
                .filter(|t| {
                    let hay = format!("{} {}", t.artist_line(), t.title).to_lowercase();
                    q.split_whitespace().all(|w| hay.contains(w))
                })
                .cloned()
                .collect(),
            albums: self.albums.iter().filter(|a| has(&a.title)).cloned().collect(),
            artists: self.artists.iter().filter(|a| has(&a.name)).cloned().collect(),
        })
    }

    async fn liked(&self) -> ApiResult<Vec<TrackRef>> {
        pause().await;
        Ok(self.liked_tracks().iter().map(Track::as_ref).collect())
    }

    async fn tracks(&self, refs: &[TrackRef]) -> ApiResult<Vec<Track>> {
        pause().await;
        Ok(refs.iter().filter_map(|r| self.find(&r.id).cloned()).collect())
    }

    async fn playlists(&self) -> ApiResult<Vec<PlaylistInfo>> {
        pause().await;
        let liked = self.liked.lock().unwrap().len() as u32;
        let list = |kind, title: &str, track_count| PlaylistInfo {
            owner: 1,
            kind,
            title: title.to_owned(),
            track_count,
        };
        let mut all = vec![
            list(3, "Мне нравится", liked),
            list(1001, "Утро", 8),
            list(1002, "Для работы", 12),
            list(1003, "Очень длинное название плейлиста, придуманное для проверки обрезания текста", 24),
        ];
        all.extend(self.made.lock().unwrap().iter().map(|(info, tracks)| PlaylistInfo {
            track_count: tracks.len() as u32,
            ..info.clone()
        }));
        Ok(all)
    }

    async fn create_playlist(&self, title: &str) -> ApiResult<PlaylistInfo> {
        pause().await;
        let mut made = self.made.lock().unwrap();
        let info = PlaylistInfo { owner: 1, kind: 2000 + made.len() as u64, title: title.to_owned(), track_count: 0 };
        made.push((info.clone(), Vec::new()));
        Ok(info)
    }

    async fn delete_playlist(&self, _owner: u64, kind: u64) -> ApiResult<()> {
        pause().await;
        self.made.lock().unwrap().retain(|(i, _)| i.kind != kind);
        Ok(())
    }

    async fn playlist_add(&self, _owner: u64, kind: u64, tracks: &[TrackRef]) -> ApiResult<()> {
        pause().await;
        let found: Vec<Track> = tracks.iter().filter_map(|r| self.find(&r.id).cloned()).collect();
        if let Some((_, list)) = self.made.lock().unwrap().iter_mut().find(|(i, _)| i.kind == kind) {
            list.extend(found);
        }
        Ok(())
    }

    async fn playlist_tracks(&self, _owner: u64, kind: u64) -> ApiResult<Vec<Track>> {
        pause().await;
        if let Some((_, list)) = self.made.lock().unwrap().iter().find(|(i, _)| i.kind == kind) {
            return Ok(list.clone());
        }
        Ok(match kind {
            3 => self.liked_tracks(),
            1001 => self.tracks[..8].to_vec(),
            1002 => self.tracks[8..20].to_vec(),
            _ => self.tracks.clone(),
        })
    }

    async fn album_tracks(&self, album_id: &str) -> ApiResult<Vec<Track>> {
        pause().await;
        Ok(self
            .tracks
            .iter()
            .filter(|t| t.album.as_ref().is_some_and(|a| a.id == album_id))
            .cloned()
            .collect())
    }

    async fn artist_tracks(&self, artist_id: &str) -> ApiResult<Vec<Track>> {
        pause().await;
        Ok(self
            .tracks
            .iter()
            .filter(|t| t.artists.iter().any(|a| a.id == artist_id))
            .cloned()
            .collect())
    }

    async fn set_like(&self, track: &TrackRef, liked: bool) -> ApiResult<()> {
        pause().await;
        if liked && track.id == LIKE_FAILS {
            return Err(ApiError::Status { status: 500, message: "демо: сервер отказал".into() });
        }
        let mut list = self.liked.lock().unwrap();
        list.retain(|id| *id != track.id);
        if liked {
            list.insert(0, track.id.clone());
        }
        Ok(())
    }

    async fn wave_settings(&self, _: &str, settings: &WaveSettings) -> ApiResult<()> {
        pause().await;
        *self.wave_settings.lock().unwrap() = settings.clone();
        Ok(())
    }

    async fn wave_tracks(&self, _: &str, after: Option<&str>) -> ApiResult<WaveBatch> {
        pause().await;
        // Каждая порция — пять доступных треков, со сдвигом, чтобы волна не повторялась сразу.
        let n = self.wave_batches.fetch_add(1, Ordering::Relaxed);
        let pool: Vec<&Track> = self.tracks.iter().filter(|t| t.available && t.id != PREVIEW_ONLY).collect();
        let start = (n * 5 + usize::from(after.is_some()) * 2) % pool.len();
        let tracks = (0..5).map(|i| pool[(start + i * 3) % pool.len()].clone()).collect();
        Ok(WaveBatch { tracks, batch_id: format!("demo-batch-{n}"), note: None })
    }

    async fn wave_feedback(&self, _: &str, batch_id: &str, event: &WaveEvent) -> ApiResult<()> {
        tracing::debug!(batch_id, ?event, "демо: отчёт волны");
        Ok(())
    }

    async fn stream(&self, track_id: &str) -> ApiResult<StreamInfo> {
        pause().await;
        match self.find(track_id) {
            Some(track) if track.available => Ok(StreamInfo {
                url: format!("{}/audio/{track_id}.mp3", self.base),
                bitrate_kbps: 48,
                preview: track_id == PREVIEW_ONLY,
            }),
            _ => Err(ApiError::NoStream),
        }
    }
}

// ---------------------------------------------------------------- сервер

async fn serve() -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let polls = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else { continue };
            tokio::spawn(handle(socket, polls.clone()));
        }
    });
    Ok(base)
}

async fn handle(mut socket: TcpStream, polls: Arc<AtomicUsize>) {
    let Some(request) = read_request(&mut socket).await else { return };
    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();

    let (status, kind, body): (&str, &str, Vec<u8>) = if path.starts_with("/audio/") {
        ("200 OK", "audio/mpeg", TONE.to_vec())
    } else if let Some(spec) = path.strip_prefix("/cover/") {
        ("200 OK", "image/png", cover(spec))
    } else if path.starts_with("/device/code") {
        let json = r#"{"device_code":"demo","user_code":"demo1234","verification_url":"https://example.invalid/device","interval":1,"expires_in":300}"#;
        ("200 OK", "application/json", json.as_bytes().to_vec())
    } else if path.starts_with("/token") {
        // Два раза «ещё не подтверждено», потом вход проходит.
        if polls.fetch_add(1, Ordering::SeqCst) < 2 {
            ("400 Bad Request", "application/json", br#"{"error":"authorization_pending"}"#.to_vec())
        } else {
            let json = r#"{"access_token":"demo","refresh_token":"demo-refresh","expires_in":31536000}"#;
            ("200 OK", "application/json", json.as_bytes().to_vec())
        }
    } else {
        ("404 Not Found", "text/plain", b"not found".to_vec())
    };

    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    if socket.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    let slow = path.starts_with("/audio/") && std::env::var_os("NOTA_DEMO_SLOW").is_some();
    let step = if slow { 2048 } else { 64 * 1024 };
    for chunk in body.chunks(step) {
        if socket.write_all(chunk).await.is_err() {
            return;
        }
        if slow {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    let _ = socket.shutdown().await;
}

/// Читает запрос целиком (заголовки и тело) и возвращает заголовки.
async fn read_request(socket: &mut TcpStream) -> Option<String> {
    let mut data = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        let n = socket.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") else {
            if data.len() > 16 * 1024 {
                return None;
            }
            continue;
        };
        let head = String::from_utf8_lossy(&data[..end]).into_owned();
        let length = head
            .lines()
            .find_map(|l| {
                l.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|v| v.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        if data.len() >= end + 4 + length {
            return Some(head);
        }
    }
}

/// Обложка: разноцветный градиент. `spec` — `номер/РАЗМЕРxРАЗМЕР`.
fn cover(spec: &str) -> Vec<u8> {
    let mut parts = spec.split('/');
    let number: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let size: u32 = parts
        .next()
        .and_then(|s| s.split('x').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(200)
        .clamp(16, 800);
    let hue = (number as f32 * 47.0) % 360.0;
    let image = image::RgbaImage::from_fn(size, size, |x, y| {
        let (fx, fy) = (x as f32 / size as f32, y as f32 / size as f32);
        let t = (fx + fy) / 2.0;
        let (r, g, b) = hsv(hue + 50.0 * t, 0.6, 0.9 - 0.5 * t);
        let mix = |c: f32| (c * 255.0) as u8;
        image::Rgba([mix(r), mix(g), mix(b), 255])
    });
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .expect("PNG в памяти");
    out
}

fn hsv(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    (r + m, g + m, b + m)
}

/// Дата `ГГГГ-ММ-ДД` за `days_ago` дней до сегодня (для демонстрационных данных).
fn fresh_date(days_ago: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let z = (now / 86_400) as i64 - days_ago + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}
