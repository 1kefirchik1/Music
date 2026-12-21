//! Движок целиком: поддельный каталог, локальный HTTP-сервер со звуком и, если в
//! компьютере есть звуковая карта, настоящее воспроизведение — старт, пауза,
//! перемотка, переход к следующему треку и конец очереди. Без звуковой карты
//! (например, на сервере сборки) проверки со звуком молча пропускаются.

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use ym_api::{
    Account, AlbumRef, ApiError, ArtistRef, MusicApi, PlaylistInfo, Result, SearchResults, StreamInfo, Track,
    TrackRef, WaveBatch, WaveEvent, WaveSettings,
};
use ym_cache::AudioCache;
use ym_player::{spawn, Command, Observer, Options, PlayerHandle, PlayerState, Repeat, Status};

/// Двенадцать секунд тона, mp3, 48 кбит/с.
const TONE: &[u8] = include_bytes!("data/tone.mp3");

struct Silent;

impl Observer for Silent {
    fn update(&mut self, _: &PlayerState) {}
}

/// Каталог из нескольких треков: хорошие, «битый» файл и трек без потока.
struct FakeApi {
    base: String,
}

#[async_trait]
impl MusicApi for FakeApi {
    async fn account(&self) -> Result<Account> {
        unimplemented!()
    }
    async fn search(&self, _: &str) -> Result<SearchResults> {
        unimplemented!()
    }
    async fn liked(&self) -> Result<Vec<TrackRef>> {
        unimplemented!()
    }
    async fn tracks(&self, _: &[TrackRef]) -> Result<Vec<Track>> {
        unimplemented!()
    }
    async fn playlists(&self) -> Result<Vec<PlaylistInfo>> {
        unimplemented!()
    }
    async fn playlist_tracks(&self, _: u64, _: u64) -> Result<Vec<Track>> {
        unimplemented!()
    }
    async fn album_tracks(&self, _: &str) -> Result<Vec<Track>> {
        unimplemented!()
    }
    async fn artist_tracks(&self, _: &str) -> Result<Vec<Track>> {
        unimplemented!()
    }
    async fn set_like(&self, _: &TrackRef, _: bool) -> Result<()> {
        unimplemented!()
    }
    async fn wave_settings(&self, _: &str, _: &WaveSettings) -> Result<()> {
        unimplemented!()
    }
    async fn wave_tracks(&self, _: &str, _: Option<&str>) -> Result<WaveBatch> {
        unimplemented!()
    }
    async fn wave_feedback(&self, _: &str, _: &str, _: &WaveEvent) -> Result<()> {
        unimplemented!()
    }
    async fn stream(&self, track_id: &str) -> Result<StreamInfo> {
        if track_id == "nostream" {
            return Err(ApiError::NoStream);
        }
        Ok(StreamInfo { url: format!("{}/{track_id}.mp3", self.base), bitrate_kbps: 48, preview: false })
    }
}

fn track(id: &str, available: bool) -> Track {
    Track {
        id: id.into(),
        title: format!("Трек {id}"),
        version: None,
        artists: vec![ArtistRef { id: "1".into(), name: "Исполнитель".into(), cover: None }],
        album: Some(AlbumRef { id: "1".into(), title: "Альбом".into() }),
        duration_ms: 12_000,
        cover: None,
        available,
        explicit: false,
        released: None,
    }
}

/// Маленький сервер: `/junk.mp3` отдаёт мусор, всё остальное — тон.
async fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { continue };
            tokio::spawn(async move {
                let mut data = Vec::new();
                let mut buf = [0u8; 1024];
                while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => data.extend_from_slice(&buf[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&data).into_owned();
                let junk = request.contains("/junk.mp3");
                let garbage = vec![0x5a; 40_000];
                let body: &[u8] = if junk { &garbage } else { TONE };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    base
}

struct Rig {
    // Рантайм должен жить, пока идёт тест.
    _runtime: tokio::runtime::Runtime,
    player: PlayerHandle,
}

fn rig() -> Rig {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let base = runtime.block_on(serve());
    let player = spawn(
        Arc::new(FakeApi { base }),
        reqwest::Client::new(),
        Arc::new(AudioCache::new(8 * 1024 * 1024)),
        runtime.handle().clone(),
        // Громкость ноль: проверяем ход воспроизведения, а не слушаем его.
        Options { volume: 0.0, shuffle: false, repeat: Repeat::Off },
        |_| Box::new(Silent),
    );
    Rig { _runtime: runtime, player }
}

/// Ждёт, пока условие не станет истинным; иначе падает с описанием последнего состояния.
fn wait_for(player: &PlayerHandle, what: &str, limit: Duration, check: impl Fn(&PlayerState) -> bool) -> PlayerState {
    let started = Instant::now();
    loop {
        let state = player.state();
        if check(&state) {
            return state;
        }
        assert!(
            started.elapsed() < limit,
            "не дождались: {what}; состояние: {:?} трек {:?} позиция {:?} ошибка {:?}",
            state.status,
            state.track.as_ref().map(|t| t.id.clone()),
            state.position,
            state.error
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn no_sound_card(state: &PlayerState) -> bool {
    state.error.as_deref().is_some_and(|e| e.contains("устройство вывода звука"))
}

#[test]
fn queue_of_unavailable_tracks_stops_with_a_message() {
    let rig = rig();
    rig.player.send(Command::PlayTracks { tracks: vec![track("a", false), track("b", false)], start: 0 });
    let state = wait_for(&rig.player, "остановка с сообщением", Duration::from_secs(5), |s| s.error.is_some());
    assert_eq!(state.status, Status::Stopped);
    assert!(state.error.unwrap().contains("нет доступных"));
}

#[test]
fn track_without_stream_is_reported_and_does_not_hang() {
    let rig = rig();
    rig.player.send(Command::PlayTracks { tracks: vec![track("nostream", true)], start: 0 });
    let state = wait_for(&rig.player, "сообщение о недоступном треке", Duration::from_secs(5), |s| s.error.is_some());
    assert_eq!(state.status, Status::Stopped);
    let message = state.error.unwrap();
    assert!(message.contains("Трек nostream"), "{message}");
}

#[test]
fn plays_seeks_pauses_and_walks_the_queue() {
    let rig = rig();
    rig.player.send(Command::PlayTracks { tracks: vec![track("one", true), track("two", true)], start: 0 });
    let state = wait_for(&rig.player, "старт", Duration::from_secs(10), |s| {
        s.status == Status::Playing || no_sound_card(s)
    });
    if no_sound_card(&state) {
        eprintln!("пропуск: в системе нет звуковой карты");
        return;
    }
    assert_eq!(state.track.as_ref().unwrap().id, "one");
    assert_eq!(state.bitrate_kbps, Some(48));

    // Время идёт.
    wait_for(&rig.player, "позиция больше секунды", Duration::from_secs(6), |s| {
        s.position >= Duration::from_millis(900)
    });

    // Перемотка вперёд.
    rig.player.send(Command::Seek(Duration::from_secs(8)));
    wait_for(&rig.player, "позиция после перемотки", Duration::from_secs(3), |s| {
        s.position >= Duration::from_millis(7_800) && s.track.as_ref().is_some_and(|t| t.id == "one")
    });

    // Пауза: позиция стоит на месте.
    rig.player.send(Command::Pause);
    let paused = wait_for(&rig.player, "пауза", Duration::from_secs(3), |s| s.status == Status::Paused);
    std::thread::sleep(Duration::from_millis(700));
    let later = rig.player.state();
    assert_eq!(later.status, Status::Paused);
    assert!(
        later.position.abs_diff(paused.position) < Duration::from_millis(150),
        "позиция ушла вперёд на паузе: {:?} -> {:?}",
        paused.position,
        later.position
    );
    rig.player.send(Command::Play);

    // Доиграли первый — началась вторая.
    let second = wait_for(&rig.player, "переход ко второму треку", Duration::from_secs(12), |s| {
        s.track.as_ref().is_some_and(|t| t.id == "two") && s.status == Status::Playing
    });
    assert_eq!(second.queue_position, 1);

    // Перематываем почти в конец последнего: очередь заканчивается, плеер останавливается.
    rig.player.send(Command::Seek(Duration::from_secs(11)));
    wait_for(&rig.player, "конец очереди", Duration::from_secs(8), |s| s.status == Status::Stopped);
}

#[test]
fn skips_broken_files_and_tracks_without_stream() {
    let rig = rig();
    rig.player.send(Command::PlayTracks {
        tracks: vec![track("nostream", true), track("junk", true), track("good", true)],
        start: 0,
    });
    let state = wait_for(&rig.player, "дошли до рабочего трека", Duration::from_secs(15), |s| {
        s.track.as_ref().is_some_and(|t| t.id == "good") && s.status == Status::Playing || no_sound_card(s)
    });
    if no_sound_card(&state) {
        eprintln!("пропуск: в системе нет звуковой карты");
        return;
    }
    assert_eq!(state.track.as_ref().unwrap().id, "good");
}
