//! Движок плеера в отдельном потоке. Он не зависит от окна: треки сменяются
//! и кнопки на клавиатуре работают, даже когда приложение свёрнуто в трей.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::cpal::ErrorKind;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};
use tokio::task::JoinHandle;
use ym_api::{ApiError, MusicApi, Track};
use ym_cache::{AudioCache, CachedTrack};

use crate::effects::{EffectSettings, Effects};
use crate::queue::{Queue, Repeat};
use crate::stream::StreamBuffer;

/// Сколько скачать перед стартом (около 6 секунд при 320 кбит/с).
const PREBUFFER: usize = 256 * 1024;
const TICK: Duration = Duration::from_millis(200);
/// После стольких неудач подряд не перебираем очередь дальше.
const MAX_FAILURES: u32 = 3;

#[derive(Debug)]
pub enum Command {
    PlayTracks { tracks: Vec<Track>, start: usize },
    Toggle,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    Seek(Duration),
    /// Перемотка на столько секунд вперёд (или назад).
    SeekBy(i64),
    SetVolume(f32),
    SetShuffle(bool),
    CycleRepeat,
    /// Перейти к позиции в очереди.
    Jump(usize),
    AddNext(Box<Track>),
    AddLast(Box<Track>),
    Remove(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Stopped,
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Default)]
pub struct PlayerState {
    pub status: Status,
    pub track: Option<Arc<Track>>,
    pub position: Duration,
    pub duration: Duration,
    /// Доля скачанного, от 0 до 1.
    pub buffered: f32,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Очередь в порядке проигрывания.
    pub queue: Arc<Vec<Track>>,
    pub queue_position: usize,
    pub bitrate_kbps: Option<u32>,
    pub preview: bool,
    pub error: Option<String>,
}

/// Кому сообщать об изменениях (окно, медиаклавиши). Живёт в потоке движка.
pub trait Observer {
    fn update(&mut self, state: &PlayerState);
}

#[derive(Clone, Copy)]
pub struct Options {
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
}

struct Ready {
    bitrate_kbps: u32,
    preview: bool,
}

enum LoadError {
    /// Проблема только с этим треком: можно перейти к следующему.
    Track(String),
    /// Нет сети, входа и т. п.: дальше пробовать бессмысленно.
    Fatal(String),
}

enum Message {
    Command(Command),
    Loaded {
        generation: u64,
        result: Result<Ready, LoadError>,
    },
    DeviceLost,
}

#[derive(Clone)]
pub struct PlayerHandle {
    messages: Sender<Message>,
    state: Arc<Mutex<PlayerState>>,
    effects: Arc<Effects>,
}

impl PlayerHandle {
    pub fn send(&self, command: Command) {
        let _ = self.messages.send(Message::Command(command));
    }

    /// Эквалайзер и прочая обработка звука.
    pub fn effects(&self) -> &Arc<Effects> {
        &self.effects
    }

    pub fn state(&self) -> PlayerState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Запускает движок. `observer` создаётся уже внутри его потока.
pub fn spawn(
    api: Arc<dyn MusicApi>,
    http: reqwest::Client,
    cache: Arc<AudioCache>,
    runtime: tokio::runtime::Handle,
    options: Options,
    observer: impl FnOnce(PlayerHandle) -> Box<dyn Observer> + Send + 'static,
) -> PlayerHandle {
    let (messages, inbox) = mpsc::channel();
    let state = Arc::new(Mutex::new(PlayerState {
        volume: options.volume,
        shuffle: options.shuffle,
        repeat: options.repeat,
        ..PlayerState::default()
    }));
    let effects = Effects::new(EffectSettings::default());
    let handle = PlayerHandle {
        messages: messages.clone(),
        state: state.clone(),
        effects: effects.clone(),
    };
    let for_observer = handle.clone();
    std::thread::Builder::new()
        .name("player".into())
        .spawn(move || {
            let mut queue = Queue::default();
            queue.set_shuffle(options.shuffle);
            queue.repeat = options.repeat;
            let engine = Engine {
                api,
                http,
                cache,
                runtime,
                messages,
                shared: state,
                observer: observer(for_observer),
                queue,
                queue_view: Arc::default(),
                queue_changed: false,
                output: None,
                player: None,
                current: None,
                generation: 0,
                status: Status::Stopped,
                volume: options.volume.clamp(0.0, 1.0),
                bitrate_kbps: None,
                preview: false,
                error: None,
                failures: 0,
                start_paused: false,
                resume_at: None,
                published: None,
                effects,
                applied_speed: 1.0,
            };
            engine.run(inbox);
        })
        .expect("не удалось запустить поток плеера");
    handle
}

struct Current {
    buffer: StreamBuffer,
    download: JoinHandle<()>,
}

#[derive(PartialEq)]
struct Fingerprint {
    status: Status,
    track: Option<String>,
    seconds: u64,
    volume: u32,
    shuffle: bool,
    repeat: Repeat,
    queue: usize,
    queue_position: usize,
    buffered: u32,
    error: Option<String>,
}

struct Engine {
    api: Arc<dyn MusicApi>,
    http: reqwest::Client,
    cache: Arc<AudioCache>,
    runtime: tokio::runtime::Handle,
    messages: Sender<Message>,
    shared: Arc<Mutex<PlayerState>>,
    observer: Box<dyn Observer>,
    queue: Queue,
    queue_view: Arc<Vec<Track>>,
    queue_changed: bool,
    output: Option<MixerDeviceSink>,
    player: Option<Player>,
    current: Option<Current>,
    /// Растёт с каждой загрузкой, чтобы отбрасывать опоздавшие ответы.
    generation: u64,
    status: Status,
    volume: f32,
    bitrate_kbps: Option<u32>,
    preview: bool,
    error: Option<String>,
    failures: u32,
    start_paused: bool,
    resume_at: Option<Duration>,
    published: Option<Fingerprint>,
    effects: Arc<Effects>,
    applied_speed: f32,
}

impl Engine {
    fn run(mut self, inbox: Receiver<Message>) {
        loop {
            match inbox.recv_timeout(TICK) {
                Ok(message) => {
                    self.handle(message);
                    while let Ok(message) = inbox.try_recv() {
                        self.handle(message);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.sync_speed();
            self.check_finished();
            self.publish();
        }
    }

    /// Скорость меняется из интерфейса, поэтому сверяем её каждый такт.
    fn sync_speed(&mut self) {
        let wanted = self.effects.speed();
        if (wanted - self.applied_speed).abs() > 1e-3 {
            if let Some(player) = &self.player {
                player.set_speed(wanted);
            }
            self.applied_speed = wanted;
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Command(command) => self.command(command),
            Message::Loaded { generation, result } if generation == self.generation => {
                match result {
                    Ok(ready) => self.start(ready),
                    Err(LoadError::Track(reason)) => self.skip_broken(&reason),
                    Err(LoadError::Fatal(reason)) => self.stop_with(reason),
                }
            }
            Message::Loaded { .. } => {}
            Message::DeviceLost => {
                if self.output.is_some() {
                    let position = self.position();
                    let had_track = self.current.is_some();
                    self.unload();
                    self.output = None;
                    if had_track {
                        self.status = Status::Paused;
                        self.resume_at = Some(position);
                    }
                    self.error = Some("Пропало устройство вывода звука, нажми ▶".into());
                }
            }
        }
    }

    /// Действие пользователя отменяет прошлые ошибки.
    fn fresh_start(&mut self) {
        self.failures = 0;
        self.error = None;
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::PlayTracks { tracks, start } => {
                self.fresh_start();
                self.queue.set(tracks, start);
                self.queue_changed = true;
                self.load_current(None);
            }
            Command::Toggle => match self.status {
                Status::Playing => self.pause(),
                Status::Loading => self.start_paused = !self.start_paused,
                Status::Paused | Status::Stopped => self.play(),
            },
            Command::Play => self.play(),
            Command::Pause => self.pause(),
            Command::Stop => {
                self.unload();
                self.status = Status::Stopped;
            }
            Command::Next => {
                self.fresh_start();
                if self.queue.advance(false) {
                    self.load_current(None);
                }
            }
            Command::Previous => {
                self.fresh_start();
                if self.position() > Duration::from_secs(3) || !self.queue.back() {
                    self.seek(Duration::ZERO);
                } else {
                    self.load_current(None);
                }
            }
            Command::Seek(to) => self.seek(to),
            Command::SeekBy(seconds) => {
                let now = self.position();
                let step = Duration::from_secs(seconds.unsigned_abs());
                self.seek(if seconds < 0 {
                    now.saturating_sub(step)
                } else {
                    now + step
                });
            }
            Command::SetVolume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                if let Some(player) = &self.player {
                    player.set_volume(gain(self.volume));
                }
            }
            Command::SetShuffle(on) => {
                self.queue.set_shuffle(on);
                self.queue_changed = true;
            }
            Command::CycleRepeat => self.queue.repeat = self.queue.repeat.cycle(),
            Command::Jump(position) => {
                if self.queue.jump(position) {
                    self.fresh_start();
                    self.load_current(None);
                }
            }
            Command::AddNext(track) => {
                self.queue.add_next(*track);
                self.queue_changed = true;
            }
            Command::AddLast(track) => {
                self.queue.add_last(*track);
                self.queue_changed = true;
            }
            Command::Remove(position) => {
                self.queue.remove(position);
                self.queue_changed = true;
            }
        }
    }

    fn play(&mut self) {
        match (&self.player, self.status) {
            (_, Status::Loading) => self.start_paused = false,
            (Some(player), Status::Paused) => {
                player.play();
                self.status = Status::Playing;
            }
            (Some(_), _) => {}
            (None, _) => {
                if self.queue.current().is_some() {
                    let resume = self.resume_at;
                    self.fresh_start();
                    self.load_current(resume);
                }
            }
        }
    }

    fn pause(&mut self) {
        match (&self.player, self.status) {
            (_, Status::Loading) => self.start_paused = true,
            (Some(player), Status::Playing) => {
                player.pause();
                self.status = Status::Paused;
            }
            _ => {}
        }
    }

    fn unload(&mut self) {
        // Сначала освобождаем читателя, иначе звуковой поток может ждать сеть.
        if let Some(current) = self.current.take() {
            current.download.abort();
            current.buffer.abort();
        }
        self.player = None;
        self.generation += 1;
        self.bitrate_kbps = None;
        self.preview = false;
        self.start_paused = false;
    }

    fn stop_with(&mut self, reason: String) {
        self.unload();
        self.status = Status::Stopped;
        self.error = Some(reason);
    }

    fn load_current(&mut self, resume_at: Option<Duration>) {
        self.unload();
        self.resume_at = resume_at;
        // Заведомо недоступные треки пропускаем без запросов к серверу.
        let mut checked = 0;
        while self.queue.current().is_some_and(|t| !t.available) {
            checked += 1;
            if checked > self.queue.len() || !self.queue.advance(false) {
                self.stop_with("Здесь нет доступных треков".into());
                return;
            }
        }
        let Some(track) = self.queue.current() else {
            self.status = Status::Stopped;
            return;
        };
        let buffer = StreamBuffer::new();
        let download = self.runtime.spawn(load(
            Loader {
                api: self.api.clone(),
                http: self.http.clone(),
                cache: self.cache.clone(),
                buffer: buffer.clone(),
                messages: self.messages.clone(),
                generation: self.generation,
            },
            track.id.clone(),
        ));
        self.current = Some(Current { buffer, download });
        self.status = Status::Loading;
    }

    fn open_output(&mut self) -> Result<(), String> {
        if self.output.is_some() {
            return Ok(());
        }
        let opening = Instant::now();
        let messages = self.messages.clone();
        // Звуковая подсистема иногда сыплет одной и той же ошибкой сотни раз
        // подряд: в журнал пишем её один раз, а остальные считаем.
        let mut last_logged: Option<(Instant, String)> = None;
        let mut suppressed = 0u32;
        let mut output = DeviceSinkBuilder::from_default_device()
            .and_then(|builder| {
                builder
                    .with_error_callback(move |error: rodio::CpalError| {
                        let text = error.to_string();
                        let repeated = last_logged
                            .as_ref()
                            .is_some_and(|(at, previous)| *previous == text && at.elapsed() < Duration::from_secs(2));
                        if repeated {
                            suppressed += 1;
                        } else {
                            if suppressed > 0 {
                                tracing::warn!("звук: то же сообщение ещё {suppressed} раз");
                                suppressed = 0;
                            }
                            tracing::warn!("звук: {text}");
                            last_logged = Some((Instant::now(), text));
                        }
                        if matches!(
                            error.kind(),
                            ErrorKind::DeviceNotAvailable
                                | ErrorKind::StreamInvalidated
                                | ErrorKind::HostUnavailable
                        ) {
                            let _ = messages.send(Message::DeviceLost);
                        }
                    })
                    .open_stream()
            })
            .map_err(|e| {
                tracing::warn!("устройство вывода звука: {e}");
                "Не удалось открыть устройство вывода звука. Проверь, что колонки или наушники подключены и выбраны в Windows.".to_owned()
            })?;
        output.log_on_drop(false);
        tracing::debug!("устройство вывода открыто за {} мс", opening.elapsed().as_millis());
        self.output = Some(output);
        Ok(())
    }

    /// Начало трека уже скачано: запускаем декодер.
    fn start(&mut self, ready: Ready) {
        if let Err(reason) = self.open_output() {
            self.stop_with(reason);
            return;
        }
        let (Some(output), Some(current)) = (&self.output, &self.current) else {
            return;
        };
        let mut builder = Decoder::builder()
            .with_data(current.buffer.reader())
            .with_hint("mp3");
        if let Some(length) = current.buffer.total() {
            builder = builder.with_byte_len(length);
        }
        let probing = Instant::now();
        let decoder = match builder.build() {
            Ok(decoder) => {
                tracing::debug!("декодер готов за {} мс", probing.elapsed().as_millis());
                decoder
            }
            Err(e) => {
                tracing::warn!("декодер: {e}");
                self.skip_broken("не удалось прочитать файл");
                return;
            }
        };
        let player = Player::connect_new(output.mixer());
        player.set_volume(gain(self.volume));
        if self.start_paused {
            player.pause();
        }
        player.append(self.effects.wrap(decoder));
        self.applied_speed = self.effects.speed();
        player.set_speed(self.applied_speed);
        self.status = if self.start_paused {
            Status::Paused
        } else {
            Status::Playing
        };
        self.player = Some(player);
        self.bitrate_kbps = Some(ready.bitrate_kbps);
        self.preview = ready.preview;
        if let Some(position) = self.resume_at.take() {
            self.seek(position);
        }
    }

    fn skip_broken(&mut self, reason: &str) {
        self.failures += 1;
        let title = self
            .queue
            .current()
            .map(|t| t.title.clone())
            .unwrap_or_default();
        let message = format!("«{title}»: {reason}");
        if self.failures < MAX_FAILURES && self.queue.advance(false) {
            self.load_current(None);
            self.error = Some(message);
        } else {
            self.stop_with(message);
        }
    }

    fn check_finished(&mut self) {
        let finished =
            self.status == Status::Playing && self.player.as_ref().is_some_and(Player::empty);
        if !finished {
            return;
        }
        if self.current.as_ref().is_some_and(|c| c.buffer.is_failed()) {
            self.stop_with("Связь прервалась во время загрузки трека".into());
            return;
        }
        // «Доиграл» мгновенно — значит, файл битый. Не перебираем очередь по кругу.
        if self.position() < Duration::from_secs(1) && self.duration() > Duration::from_secs(5) {
            self.skip_broken("файл не воспроизводится");
            return;
        }
        self.fresh_start();
        if self.queue.advance(true) {
            self.load_current(None);
        } else {
            self.unload();
            self.status = Status::Stopped;
        }
    }

    fn position(&self) -> Duration {
        match &self.player {
            Some(player) => player.get_pos(),
            None => self.resume_at.unwrap_or_default(),
        }
    }

    fn duration(&self) -> Duration {
        Duration::from_millis(self.queue.current().map_or(0, |t| t.duration_ms))
    }

    fn seek(&mut self, to: Duration) {
        let (Some(player), Some(current)) = (&self.player, &self.current) else {
            return;
        };
        let duration = Duration::from_millis(self.queue.current().map_or(0, |t| t.duration_ms));
        let mut to = to;
        if !duration.is_zero() {
            to = to.min(duration.saturating_sub(Duration::from_millis(500)));
            // Не прыгаем дальше скачанного, чтобы звук не замирал в ожидании сети.
            if !current.buffer.is_done() {
                let loaded = duration.mul_f32(current.buffer.progress());
                to = to.min(loaded.saturating_sub(Duration::from_secs(2)));
            }
        }
        if let Err(e) = player.try_seek(to) {
            tracing::warn!("перемотка: {e}");
        }
    }

    fn publish(&mut self) {
        if std::mem::take(&mut self.queue_changed) {
            self.queue_view = Arc::new(self.queue.ordered());
        }
        let track = self.queue.current();
        let buffered = self.current.as_ref().map_or(0.0, |c| c.buffer.progress());
        let position = self.position();
        let fingerprint = Fingerprint {
            status: self.status,
            track: track.map(|t| t.id.clone()),
            seconds: position.as_secs(),
            volume: self.volume.to_bits(),
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat,
            queue: Arc::as_ptr(&self.queue_view) as usize,
            queue_position: self.queue.position(),
            buffered: (buffered * 20.0) as u32,
            error: self.error.clone(),
        };
        let changed = self.published.as_ref() != Some(&fingerprint);
        let state = PlayerState {
            status: self.status,
            track: track.cloned().map(Arc::new),
            position,
            duration: self.duration(),
            buffered,
            volume: self.volume,
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat,
            queue: self.queue_view.clone(),
            queue_position: self.queue.position(),
            bitrate_kbps: self.bitrate_kbps,
            preview: self.preview,
            error: self.error.clone(),
        };
        *self.shared.lock().unwrap_or_else(|e| e.into_inner()) = state.clone();
        if changed {
            self.published = Some(fingerprint);
            self.observer.update(&state);
        }
    }
}

/// Шкала громкости, приближенная к тому, как её слышит ухо.
fn gain(volume: f32) -> f32 {
    volume * volume
}

struct Loader {
    api: Arc<dyn MusicApi>,
    http: reqwest::Client,
    cache: Arc<AudioCache>,
    buffer: StreamBuffer,
    messages: Sender<Message>,
    generation: u64,
}

impl Loader {
    fn report(&self, result: Result<Ready, LoadError>) {
        let _ = self.messages.send(Message::Loaded {
            generation: self.generation,
            result,
        });
    }
}

/// Скачивает трек в буфер и сообщает, когда можно начинать играть.
async fn load(loader: Loader, id: String) {
    let began = Instant::now();
    if let Some(cached) = loader.cache.get(&id) {
        loader.buffer.set_total(cached.data.len() as u64);
        loader.buffer.push(&cached.data);
        loader.buffer.finish();
        loader.report(Ok(Ready {
            bitrate_kbps: cached.bitrate_kbps,
            preview: false,
        }));
        return;
    }
    let info = match loader.api.stream(&id).await {
        Ok(info) => info,
        Err(e @ (ApiError::NoStream | ApiError::Status { status: 404, .. })) => {
            return loader.report(Err(LoadError::Track(e.to_string())));
        }
        Err(e) => return loader.report(Err(LoadError::Fatal(e.to_string()))),
    };
    tracing::debug!("ссылка на поток получена за {} мс", began.elapsed().as_millis());
    let request = loader.http.get(&info.url).send().await;
    let mut response = match request.and_then(reqwest::Response::error_for_status) {
        Ok(response) => response,
        Err(e) => {
            // В тексте ошибки есть подписанная ссылка — убираем её.
            let e = e.without_url();
            tracing::warn!("загрузка трека: {e}");
            return loader.report(Err(if e.status().is_some() {
                LoadError::Track("сервер не отдал файл".into())
            } else {
                LoadError::Fatal("Нет связи с сервером музыки".into())
            }));
        }
    };
    let total = response.content_length();
    if let Some(total) = total {
        loader.buffer.set_total(total);
    }
    let ready = || Ready {
        bitrate_kbps: info.bitrate_kbps,
        preview: info.preview,
    };
    let mut announced = false;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                loader.buffer.push(&chunk);
                // Без известной длины перемотка невозможна: ждём файл целиком.
                if !announced && total.is_some() && loader.buffer.len() >= PREBUFFER {
                    announced = true;
                    tracing::debug!("начало трека скачано за {} мс", began.elapsed().as_millis());
                    loader.report(Ok(ready()));
                }
            }
            Ok(None) => break,
            Err(e) => {
                tracing::warn!("загрузка оборвалась: {}", e.without_url());
                loader.buffer.fail();
                if !announced {
                    loader.report(Err(LoadError::Fatal("Связь прервалась".into())));
                }
                return;
            }
        }
    }
    loader.buffer.finish();
    if !announced {
        tracing::debug!("трек скачан целиком за {} мс", began.elapsed().as_millis());
        loader.report(Ok(ready()));
    }
    if !info.preview {
        if let Some(data) = loader.buffer.completed_data() {
            loader.cache.put(
                &id,
                CachedTrack {
                    data: Arc::new(data),
                    bitrate_kbps: info.bitrate_kbps,
                },
            );
        }
    }
}
