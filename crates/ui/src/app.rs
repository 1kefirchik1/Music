//! Состояние приложения, обмен сообщениями с фоновыми задачами и действия пользователя.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, ViewportCommand};
use tokio::task::JoinHandle;
use ym_api::{Account, AlbumInfo, ApiError, ArtistInfo, MusicApi, PlaylistInfo, SearchResults, Track, WaveBatch};
use ym_auth::{AuthError, DeviceCode, Session};
use ym_player::{Command, PlayerHandle, PlayerState, Repeat, Status};

use crate::covers::Covers;
use crate::hooks::{PlatformHooks, WindowCommand};
use crate::media::{Decoded, Kind};
use crate::profile::ProfileState;
use crate::theme::Style;
use crate::wave::{Fetch, WaveState};
use crate::settings::Settings;
use crate::{theme, APP_NAME};

/// Всё, что приложение получает снаружи.
pub struct Services {
    pub runtime: tokio::runtime::Handle,
    pub http: reqwest::Client,
    pub session: Arc<Session>,
    pub api: Arc<dyn MusicApi>,
    pub player: PlayerHandle,
    pub hooks: Box<dyn PlatformHooks>,
    pub settings: Settings,
}

#[derive(Clone)]
pub(crate) enum Loadable<T> {
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

pub(crate) struct Failure {
    pub text: String,
    /// Вход больше не действует: нужно войти заново.
    pub auth: bool,
}

impl From<ApiError> for Failure {
    fn from(e: ApiError) -> Self {
        let auth = matches!(e, ApiError::Unauthorized | ApiError::Auth(AuthError::NotLoggedIn));
        Self { text: e.to_string(), auth }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum View {
    Search,
    Liked,
    Playlists,
    Playlist(PlaylistInfo),
    Album(AlbumInfo),
    Artist(ArtistInfo),
    Queue,
    Wave,
    Profile,
    Now,
    Transfer,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum ListKey {
    Playlist(u64, u64),
    Album(String),
    Artist(String),
}

pub(crate) enum Screen {
    Starting,
    Login,
    Offline(String),
    Main,
}

pub(crate) enum Login {
    Idle,
    Starting,
    Waiting(DeviceCode),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchTab {
    Tracks,
    Albums,
    Artists,
}

#[derive(Clone)]
pub(crate) struct Found {
    pub tracks: Arc<Vec<Track>>,
    pub albums: Arc<Vec<AlbumInfo>>,
    pub artists: Arc<Vec<ArtistInfo>>,
}

pub(crate) struct SearchState {
    pub text: String,
    pub edited_at: Option<Instant>,
    pub generation: u64,
    pub results: Loadable<Found>,
    pub tab: SearchTab,
    pub focus: bool,
}

pub(crate) struct Toast {
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

pub(crate) enum Msg {
    Account(Result<Account, Failure>),
    LoginCode(Result<DeviceCode, String>),
    LoginDone(Result<(Account, Option<String>), String>),
    LikedIds(Vec<String>),
    LikedChunk { tracks: Vec<Track>, done: bool },
    LikedFailed(Failure),
    Playlists(Result<Vec<PlaylistInfo>, Failure>),
    PlaylistDeleted(PlaylistInfo, Result<(), Failure>),
    Tracks(ListKey, Result<Vec<Track>, Failure>),
    Search(u64, Result<SearchResults, Failure>),
    LikeFailed { id: String, liked: bool, text: String },
    WaveBatch { token: u64, kind: Fetch, result: Result<WaveBatch, Failure> },
    UpdateDownloaded(Result<std::path::PathBuf, String>),
    Update { manual: bool, result: Result<Option<crate::update::UpdateInfo>, String> },
    Picked(Kind, Option<std::path::PathBuf>),
    CropPreview(Kind, Result<([usize; 2], Vec<u8>), String>),
    IconPicked(Option<std::path::PathBuf>),
    IconChanged(Result<(), String>),
    TransferPicked(Option<std::path::PathBuf>),
    TransferText { name: String, result: Result<String, String> },
    Transfer(crate::transfer::TransferMsg),
    Media { kind: Kind, user: bool, result: Result<(String, Decoded), String> },
}

pub(crate) enum Action {
    Play { tracks: Vec<Track>, start: usize },
    PlayShuffled(Vec<Track>),
    Jump(usize),
    Toggle,
    Like { track: Track, liked: bool },
    AddNext(Track),
    AddLast(Track),
    RemoveFromQueue(usize),
    OpenAlbum { id: String, title: String, cover: Option<String> },
    OpenArtist { id: String, name: String, cover: Option<String> },
    Open(View),
    Navigate(View),
    Back,
    Refresh,
    AskDeletePlaylist(PlaylistInfo),
    DeletePlaylist(PlaylistInfo),
    Send(Command),
    BeginLogin,
    CancelLogin,
    Retry,
    Logout,
    SetCloseToTray(bool),
    WaveStart,
    /// Волна, похожая на выбранный трек.
    WaveFromTrack(Box<Track>),
    WaveSetting(usize, &'static str),
    WaveShake,
    WaveAnime,
    WaveLikes,
    WaveReset,
    SetStyle(Style),
    PickImage(Kind),
    ClearImage(Kind),
    EditImage(Kind),
    ReloadIcons,
}

#[derive(Clone)]
pub(crate) struct Emitter {
    tx: Sender<Msg>,
    ctx: egui::Context,
}

impl Emitter {
    pub fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
        self.ctx.request_repaint();
    }
}

pub struct NotaApp {
    pub(crate) ctx: egui::Context,
    pub(crate) rt: tokio::runtime::Handle,
    session: Arc<Session>,
    pub(crate) api: Arc<dyn MusicApi>,
    pub(crate) player: PlayerHandle,
    pub(crate) hooks: Box<dyn PlatformHooks>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub(crate) covers: Covers,
    pub(crate) settings: Settings,
    settings_changed: Option<Instant>,
    pub(crate) wave: WaveState,
    pub(crate) http: reqwest::Client,
    pub(crate) update: Option<crate::update::UpdateInfo>,
    pub(crate) transfer: crate::transfer::TransferState,
    pub(crate) profile: ProfileState,
    icon_handles: Vec<eframe::egui::TextureHandle>,
    pub(crate) icons_found: usize,
    pub(crate) account_menu: bool,
    /// Плейлист, удаление которого ждёт подтверждения.
    pub(crate) confirm_delete: Option<PlaylistInfo>,
    /// Открыта ли панель эквалайзера над плеером и где лежит её кнопка.
    pub(crate) sound_open: bool,
    pub(crate) sound_button: egui::Rect,
    pub(crate) update_dialog: crate::update::UpdateDialog,
    pub(crate) update_progress: Arc<crate::update::Progress>,
    pub(crate) wallpaper_key: (bool, u8),

    pub(crate) screen: Screen,
    pub(crate) login: Login,
    /// Высота столбца на экране входа в прошлом кадре: нужна, чтобы поставить его по центру.
    pub(crate) login_height: f32,
    login_task: Option<JoinHandle<()>>,
    pub(crate) account: Option<Account>,

    pub(crate) liked_ids: HashSet<String>,
    pub(crate) liked: Loadable<Arc<Vec<Track>>>,
    pub(crate) liked_total: usize,
    pub(crate) playlists: Loadable<Arc<Vec<PlaylistInfo>>>,
    pub(crate) lists: HashMap<ListKey, Loadable<Arc<Vec<Track>>>>,
    pub(crate) search: SearchState,

    pub(crate) view: View,
    pub(crate) history: Vec<View>,
    pub(crate) actions: Vec<Action>,
    pub(crate) toast: Option<Toast>,
    pub(crate) state: PlayerState,
    pub(crate) seek_preview: Option<f32>,
    pub(crate) volume_before_mute: f32,

    shown_key: (Option<String>, Status),
    last_error: Option<String>,
    hidden: bool,
    quitting: bool,
}

impl NotaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, services: Services) -> Self {
        let ctx = cc.egui_ctx.clone();
        crate::fonts::install(&ctx);
        theme::set_custom(services.settings.custom_theme());
        theme::set_style(&ctx, Style::from_id(&services.settings.style));
        let Services { runtime, http, session, api, player, hooks, settings } = services;
        let (tx, rx) = mpsc::channel();
        let state = player.state();
        player.effects().set((&settings.sound).into());
        let mut app = Self {
            covers: Covers::new(ctx.clone(), http.clone(), runtime.clone()),
            http,
            update: None,
            ctx,
            rt: runtime,
            session,
            api,
            player,
            hooks,
            tx,
            rx,
            wave: WaveState::from_saved(&settings.wave),
            transfer: Default::default(),
            profile: ProfileState::default(),
            icon_handles: Vec::new(),
            icons_found: 0,
            account_menu: false,
            confirm_delete: None,
            sound_open: false,
            sound_button: egui::Rect::NOTHING,
            update_dialog: crate::update::UpdateDialog::Hidden,
            update_progress: Arc::default(),
            wallpaper_key: (false, 255),
            settings,
            settings_changed: None,
            screen: Screen::Starting,
            login: Login::Idle,
            login_height: 480.0,
            login_task: None,
            account: None,
            liked_ids: HashSet::new(),
            liked: Loadable::Idle,
            liked_total: 0,
            playlists: Loadable::Idle,
            lists: HashMap::new(),
            search: SearchState {
                text: String::new(),
                edited_at: None,
                generation: 0,
                results: Loadable::Idle,
                tab: SearchTab::Tracks,
                focus: false,
            },
            view: View::Liked,
            history: Vec::new(),
            actions: Vec::new(),
            toast: None,
            state,
            seek_preview: None,
            volume_before_mute: 0.7,
            shown_key: (None, Status::Stopped),
            last_error: None,
            hidden: false,
            quitting: false,
        };
        app.reload_icons();
        app.load_saved_profile();
        app.start_session();
        app.check_update(false);
        app.apply_system();
        app
    }

    /// Передаёт системе настройки клавиш.
    pub(crate) fn apply_system(&mut self) {
        let options = crate::SystemOptions { hotkeys: self.settings.hotkeys };
        self.hooks.configure(&options);
    }

    /// Показывает текущий значок в окне, на панели задач и в трее.
    pub(crate) fn apply_app_icon(&mut self) {
        let icon = egui::IconData { rgba: crate::appicon::rgba(64), width: 64, height: 64 };
        self.ctx.send_viewport_cmd(ViewportCommand::Icon(Some(Arc::new(icon))));
        self.hooks.set_icon(crate::appicon::rgba(32), 32);
        self.ctx.request_repaint();
    }

    pub(crate) fn settings_dirty(&mut self) {
        self.settings_changed = Some(Instant::now());
    }

    pub(crate) fn reload_icons(&mut self) {
        let (handles, found) = crate::icons::load_set(&self.ctx, theme::style().id());
        self.icon_handles = handles;
        self.icons_found = found;
    }

    pub(crate) fn has_tray(&self) -> bool {
        self.hooks.has_tray()
    }

    pub(crate) fn emitter(&self) -> Emitter {
        Emitter { tx: self.tx.clone(), ctx: self.ctx.clone() }
    }

    pub(crate) fn toast(&mut self, text: impl Into<String>, error: bool) {
        let until = Instant::now() + Duration::from_secs(if error { 7 } else { 3 });
        self.toast = Some(Toast { text: text.into(), error, until });
    }

    // ---- вход ----

    fn start_session(&mut self) {
        self.screen = Screen::Starting;
        let (api, session, em) = (self.api.clone(), self.session.clone(), self.emitter());
        self.rt.spawn(async move {
            let result = if session.is_logged_in().await {
                api.account().await.map_err(Failure::from)
            } else {
                Err(Failure { text: String::new(), auth: true })
            };
            em.send(Msg::Account(result));
        });
    }

    fn begin_login(&mut self) {
        self.login = Login::Starting;
        let (session, em) = (self.session.clone(), self.emitter());
        self.rt.spawn(async move {
            let result = session.oauth().request_code().await.map_err(|e| e.to_string());
            em.send(Msg::LoginCode(result));
        });
    }

    fn on_login_code(&mut self, code: DeviceCode) {
        self.ctx.open_url(egui::OpenUrl::new_tab(&code.verification_url));
        let (session, api, em) = (self.session.clone(), self.api.clone(), self.emitter());
        let wait_for = code.clone();
        self.login = Login::Waiting(code);
        self.login_task = Some(self.rt.spawn(async move {
            let result = async {
                let token = session.oauth().wait(&wait_for).await.map_err(|e| e.to_string())?;
                // Если хранилище недоступно, вход всё равно работает до закрытия программы.
                let warning = session.set_token(token).await.err().map(|e| e.to_string());
                let account = api.account().await.map_err(|e| e.to_string())?;
                Ok((account, warning))
            }
            .await;
            em.send(Msg::LoginDone(result));
        }));
    }

    fn cancel_login(&mut self) {
        if let Some(task) = self.login_task.take() {
            task.abort();
        }
        self.login = Login::Idle;
    }

    fn logout(&mut self) {
        self.cancel_login();
        self.player.send(Command::Stop);
        let session = self.session.clone();
        self.rt.spawn(async move {
            if let Err(e) = session.logout().await {
                tracing::warn!("выход: {e}");
            }
        });
        self.show_login();
    }

    fn show_login(&mut self) {
        self.player.send(Command::Stop);
        self.wave.active = false;
        self.wave.token += 1;
        self.account = None;
        self.screen = Screen::Login;
        self.login = Login::Idle;
    }

    fn enter_main(&mut self, account: Account) {
        self.account = Some(account);
        self.wave.active = false;
        self.wave.token += 1;
        self.screen = Screen::Main;
        self.liked = Loadable::Idle;
        self.playlists = Loadable::Idle;
        self.lists.clear();
        self.history.clear();
        self.view = View::Liked;
        self.load_liked();
    }

    /// Ошибка загрузки: либо возвращаем на вход, либо отдаём текст для показа.
    pub(crate) fn fail(&mut self, failure: Failure) -> Option<String> {
        if failure.auth {
            self.show_login();
            None
        } else {
            Some(failure.text)
        }
    }

    // ---- загрузка данных ----

    pub(crate) fn load_liked(&mut self) {
        self.liked = Loadable::Loading;
        let (api, em) = (self.api.clone(), self.emitter());
        self.rt.spawn(async move {
            let refs = match api.liked().await {
                Ok(refs) => refs,
                Err(e) => return em.send(Msg::LikedFailed(e.into())),
            };
            em.send(Msg::LikedIds(refs.iter().map(|r| r.id.clone()).collect()));
            if refs.is_empty() {
                return em.send(Msg::LikedChunk { tracks: Vec::new(), done: true });
            }
            // Треки приходят порциями, чтобы список появился сразу.
            let chunks = refs.chunks(150).count();
            for (n, chunk) in refs.chunks(150).enumerate() {
                match api.tracks(chunk).await {
                    Ok(tracks) => em.send(Msg::LikedChunk { tracks, done: n + 1 == chunks }),
                    Err(e) => return em.send(Msg::LikedFailed(e.into())),
                }
            }
        });
    }

    fn load_playlists(&mut self) {
        self.playlists = Loadable::Loading;
        let (api, em) = (self.api.clone(), self.emitter());
        self.rt.spawn(async move {
            em.send(Msg::Playlists(api.playlists().await.map_err(Failure::from)));
        });
    }

    fn delete_playlist(&mut self, info: PlaylistInfo) {
        self.confirm_delete = None;
        let (api, em) = (self.api.clone(), self.emitter());
        self.rt.spawn(async move {
            let result = api.delete_playlist(info.owner, info.kind).await.map_err(Failure::from);
            em.send(Msg::PlaylistDeleted(info, result));
        });
    }

    fn load_tracks(&mut self, key: ListKey) {
        self.lists.insert(key.clone(), Loadable::Loading);
        let (api, em) = (self.api.clone(), self.emitter());
        self.rt.spawn(async move {
            let result = match &key {
                ListKey::Playlist(owner, kind) => api.playlist_tracks(*owner, *kind).await,
                ListKey::Album(id) => api.album_tracks(id).await,
                ListKey::Artist(id) => api.artist_tracks(id).await,
            };
            em.send(Msg::Tracks(key, result.map_err(Failure::from)));
        });
    }

    pub(crate) fn list_key(view: &View) -> Option<ListKey> {
        match view {
            View::Playlist(p) => Some(ListKey::Playlist(p.owner, p.kind)),
            View::Album(a) => Some(ListKey::Album(a.id.clone())),
            View::Artist(a) => Some(ListKey::Artist(a.id.clone())),
            _ => None,
        }
    }

    /// Запускает загрузку для открытого раздела, если данных ещё нет.
    fn ensure_loaded(&mut self) {
        match self.view.clone() {
            View::Liked => {
                if matches!(self.liked, Loadable::Idle | Loadable::Failed(_)) {
                    self.load_liked();
                }
            }
            View::Playlists => {
                if matches!(self.playlists, Loadable::Idle | Loadable::Failed(_)) {
                    self.load_playlists();
                }
            }
            View::Search => self.search.focus = true,
            View::Queue | View::Wave | View::Profile | View::Now | View::Transfer => {}
            other => {
                if let Some(key) = Self::list_key(&other) {
                    if matches!(self.lists.get(&key), None | Some(Loadable::Idle | Loadable::Failed(_))) {
                        self.load_tracks(key);
                    }
                }
            }
        }
    }

    fn refresh(&mut self) {
        match self.view.clone() {
            View::Liked => self.load_liked(),
            View::Playlists => self.load_playlists(),
            View::Search => self.run_search(),
            View::Queue | View::Wave | View::Profile | View::Now | View::Transfer => {}
            other => {
                if let Some(key) = Self::list_key(&other) {
                    self.load_tracks(key);
                }
            }
        }
    }

    pub(crate) fn run_search(&mut self) {
        let query = self.search.text.trim().to_owned();
        self.search.edited_at = None;
        self.search.generation += 1;
        if query.is_empty() {
            self.search.results = Loadable::Idle;
            return;
        }
        self.search.results = Loadable::Loading;
        let (generation, api, em) = (self.search.generation, self.api.clone(), self.emitter());
        self.rt.spawn(async move {
            em.send(Msg::Search(generation, api.search(&query).await.map_err(Failure::from)));
        });
    }

    pub(crate) fn navigate(&mut self, view: View, keep_history: bool) {
        if self.view == view {
            return;
        }
        if matches!(self.view, View::Profile) {
            self.park_profile();
        }
        if keep_history {
            let from = std::mem::replace(&mut self.view, view);
            self.history.push(from);
        } else {
            self.history.clear();
            self.view = view;
        }
        self.ensure_loaded();
    }

    // ---- сообщения от фоновых задач ----

    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Account(Ok(account)) => self.enter_main(account),
            Msg::Account(Err(failure)) => {
                if failure.auth {
                    self.show_login();
                } else {
                    self.screen = Screen::Offline(failure.text);
                }
            }
            Msg::LoginCode(Ok(code)) => self.on_login_code(code),
            Msg::LoginCode(Err(text)) => self.login = Login::Failed(text),
            Msg::LoginDone(Ok((account, warning))) => {
                self.login_task = None;
                if let Some(warning) = warning {
                    self.toast(
                        format!("Вход выполнен, но сохранить его не удалось ({warning}). При следующем запуске придётся войти снова."),
                        true,
                    );
                }
                self.enter_main(account);
            }
            Msg::LoginDone(Err(text)) => {
                self.login_task = None;
                self.login = Login::Failed(text);
            }
            Msg::LikedIds(ids) => {
                self.liked_total = ids.len();
                self.liked_ids = ids.into_iter().collect();
            }
            Msg::LikedChunk { tracks, done } => {
                let mut list = match std::mem::replace(&mut self.liked, Loadable::Idle) {
                    Loadable::Ready(list) => list,
                    _ => Arc::new(Vec::new()),
                };
                Arc::make_mut(&mut list).extend(tracks);
                self.liked = Loadable::Ready(list);
                if done {
                    self.liked_total = self.liked_total.max(self.liked_len());
                }
            }
            Msg::LikedFailed(failure) => {
                if let Some(text) = self.fail(failure) {
                    self.liked = Loadable::Failed(text);
                }
            }
            Msg::Playlists(result) => match result {
                Ok(list) => self.playlists = Loadable::Ready(Arc::new(list)),
                Err(failure) => {
                    if let Some(text) = self.fail(failure) {
                        self.playlists = Loadable::Failed(text);
                    }
                }
            },
            Msg::PlaylistDeleted(info, result) => match result {
                Ok(()) => {
                    if let Loadable::Ready(lists) = &self.playlists {
                        let rest: Vec<PlaylistInfo> =
                            lists.iter().filter(|p| !(p.owner == info.owner && p.kind == info.kind)).cloned().collect();
                        self.playlists = Loadable::Ready(Arc::new(rest));
                    }
                    self.lists.remove(&ListKey::Playlist(info.owner, info.kind));
                    if self.view == View::Playlist(info.clone()) {
                        self.actions.push(Action::Navigate(View::Playlists));
                    }
                    self.toast(format!("Плейлист «{}» удалён", info.title), false);
                }
                Err(failure) => {
                    if let Some(text) = self.fail(failure) {
                        self.toast(format!("Не удалось удалить: {text}"), true);
                    }
                }
            },
            Msg::Tracks(key, result) => match result {
                Ok(tracks) => {
                    self.lists.insert(key, Loadable::Ready(Arc::new(tracks)));
                }
                Err(failure) => {
                    if let Some(text) = self.fail(failure) {
                        self.lists.insert(key, Loadable::Failed(text));
                    }
                }
            },
            Msg::Search(generation, result) => {
                // Ответ на уже устаревший запрос не нужен.
                if generation != self.search.generation {
                    return;
                }
                match result {
                    Ok(found) => {
                        self.search.results = Loadable::Ready(Found {
                            tracks: Arc::new(found.tracks),
                            albums: Arc::new(found.albums),
                            artists: Arc::new(found.artists),
                        });
                    }
                    Err(failure) => {
                        if let Some(text) = self.fail(failure) {
                            self.search.results = Loadable::Failed(text);
                        }
                    }
                }
            }
            Msg::LikeFailed { id, liked, text } => {
                // Откатываем сердечко: сервер не принял изменение.
                if liked {
                    self.liked_ids.remove(&id);
                } else {
                    self.liked_ids.insert(id);
                }
                self.toast(format!("Не удалось изменить «Мне нравится»: {text}"), true);
            }
            Msg::WaveBatch { token, kind, result } => self.on_wave_batch(token, kind, result),
            Msg::Update { manual, result } => self.on_update(manual, result),
            Msg::UpdateDownloaded(result) => self.on_update_downloaded(result),
            Msg::IconPicked(path) => {
                if let Some(path) = path {
                    let em = self.emitter();
                    std::thread::spawn(move || em.send(Msg::IconChanged(crate::appicon::import(&path))));
                }
            }
            Msg::IconChanged(result) => match result {
                Ok(()) => {
                    self.apply_app_icon();
                    self.toast("Значок приложения заменён", false);
                }
                Err(text) => self.toast(format!("Не удалось сменить значок: {text}"), true),
            },
            Msg::Picked(kind, path) => {
                if let Some(path) = path {
                    self.import_media(kind, path);
                }
            }
            Msg::Media { kind, user, result } => self.on_media(kind, user, result),
            Msg::CropPreview(kind, result) => self.on_crop_preview(kind, result),
            Msg::TransferPicked(path) => {
                if let Some(path) = path {
                    self.transfer_read(path);
                }
            }
            Msg::TransferText { name, result } => match result {
                Ok(text) => self.transfer_parse(&name, &text),
                Err(e) => self.toast(format!("Не удалось прочитать файл: {e}"), true),
            },
            Msg::Transfer(msg) => self.on_transfer(msg),
        }
    }

    fn liked_len(&self) -> usize {
        match &self.liked {
            Loadable::Ready(list) => list.len(),
            _ => 0,
        }
    }

    // ---- действия пользователя ----

    fn run_actions(&mut self) {
        for action in std::mem::take(&mut self.actions) {
            self.run(action);
        }
    }

    fn run(&mut self, action: Action) {
        match action {
            Action::Play { tracks, start } => self.player.send(Command::PlayTracks { tracks, start }),
            Action::PlayShuffled(tracks) => {
                if tracks.is_empty() {
                    return;
                }
                let start = pseudo_random(tracks.len());
                self.player.send(Command::SetShuffle(true));
                self.player.send(Command::PlayTracks { tracks, start });
            }
            Action::Jump(index) => self.player.send(Command::Jump(index)),
            Action::Toggle => self.player.send(Command::Toggle),
            Action::Like { track, liked } => self.set_like(track, liked),
            Action::AddNext(track) => {
                self.player.send(Command::AddNext(Box::new(track)));
                self.toast("Сыграет следующим", false);
            }
            Action::AddLast(track) => {
                self.player.send(Command::AddLast(Box::new(track)));
                self.toast("Добавлено в очередь", false);
            }
            Action::RemoveFromQueue(index) => self.player.send(Command::Remove(index)),
            Action::OpenAlbum { id, title, cover } => {
                let info = AlbumInfo { id, title, artists: Vec::new(), year: None, track_count: 0, cover };
                self.navigate(View::Album(info), true);
            }
            Action::OpenArtist { id, name, cover } => {
                self.navigate(View::Artist(ArtistInfo { id, name, cover }), true);
            }
            Action::Open(view) => self.navigate(view, true),
            Action::Navigate(view) => self.navigate(view, false),
            Action::Back => {
                if let Some(previous) = self.history.pop() {
                    self.view = previous;
                    self.ensure_loaded();
                }
            }
            Action::Refresh => self.refresh(),
            Action::AskDeletePlaylist(info) => self.confirm_delete = Some(info),
            Action::DeletePlaylist(info) => self.delete_playlist(info),
            Action::Send(command) => self.player.send(command),
            Action::BeginLogin => self.begin_login(),
            Action::CancelLogin => self.cancel_login(),
            Action::Retry => self.start_session(),
            Action::Logout => self.logout(),
            Action::SetCloseToTray(on) => {
                self.settings.close_to_tray = on;
                self.settings_changed = Some(Instant::now());
            }
            Action::WaveStart => self.wave_start(),
            Action::WaveFromTrack(track) => self.wave_start_track(&track),
            Action::WaveSetting(index, value) => self.wave_set(index, value),
            Action::WaveShake => self.wave_shake(),
            Action::WaveAnime => self.wave_anime(),
            Action::WaveLikes => self.wave_likes(),
            Action::WaveReset => self.wave_reset(),
            Action::SetStyle(style) => {
                theme::set_style(&self.ctx, style);
                self.settings.style = style.id().to_owned();
                self.settings_dirty();
                self.reload_icons();
            }
            Action::PickImage(kind) => self.pick_media(kind),
            Action::ClearImage(kind) => self.clear_media(kind),
            Action::EditImage(kind) => self.open_crop(kind),
            Action::ReloadIcons => {
                self.reload_icons();
                self.toast("Значки перечитаны", false);
            }
        }
    }

    fn set_like(&mut self, track: Track, liked: bool) {
        let id = track.id.clone();
        if liked {
            self.liked_ids.insert(id.clone());
            if let Loadable::Ready(list) = &mut self.liked {
                if !list.iter().any(|t| t.id == id) {
                    Arc::make_mut(list).insert(0, track.clone());
                }
            }
        } else {
            self.liked_ids.remove(&id);
        }
        let (api, em) = (self.api.clone(), self.emitter());
        self.rt.spawn(async move {
            if let Err(e) = api.set_like(&track.as_ref(), liked).await {
                em.send(Msg::LikeFailed { id, liked, text: e.to_string() });
            }
        });
    }

    // ---- окно ----

    fn show_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn hide_window(&mut self, ctx: &egui::Context) {
        self.hidden = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn poll_hooks(&mut self, ctx: &egui::Context) {
        for command in self.hooks.poll() {
            match command {
                WindowCommand::Show => self.show_window(ctx),
                WindowCommand::Toggle => {
                    if self.hidden {
                        self.show_window(ctx);
                    } else {
                        self.hide_window(ctx);
                    }
                }
                WindowCommand::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && self.settings.close_to_tray
            && self.hooks.has_tray()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_window(ctx);
        }
    }

    /// Подкрашивает акцент под обложку играющего трека (если это включено).
    /// Закрывает приложение насовсем (мимо «свернуть в трей»).
    pub(crate) fn quit_app(&mut self) {
        self.quitting = true;
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn sync_cover_accent(&mut self, ctx: &egui::Context, state: &ym_player::PlayerState) {
        let wanted = if self.settings.cover_accent {
            match state.track.as_ref().and_then(|t| t.cover.as_deref()) {
                // Обложка ещё грузится: оставляем прежний цвет, не мигаем.
                Some(url) => match self.covers.color(url, 200) {
                    Some(color) => Some(color),
                    None => return,
                },
                None => None,
            }
        } else {
            None
        };
        if theme::set_cover_accent(wanted) {
            theme::apply(ctx);
            ctx.request_repaint();
        }
    }

    fn sync_player(&mut self, ctx: &egui::Context) {
        let state = self.player.state();
        self.sync_cover_accent(ctx, &state);
        if state.error != self.last_error {
            if let Some(text) = &state.error {
                let text = text.clone();
                self.toast(text, true);
            }
            self.last_error = state.error.clone();
        }
        let key = (state.track.as_ref().map(|t| t.id.clone()), state.status);
        if key != self.shown_key {
            self.hooks.player_changed(&state);
            let title = match &state.track {
                Some(track) if state.status != Status::Stopped => {
                    format!("{} — {}", track.artist_line(), track.title)
                }
                _ => APP_NAME.to_owned(),
            };
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
            self.shown_key = key;
        }
        let repeat = match state.repeat {
            Repeat::Off => 0,
            Repeat::All => 1,
            Repeat::One => 2,
        };
        let s = &mut self.settings;
        if (state.volume - s.volume).abs() > 0.001 || state.shuffle != s.shuffle || repeat != s.repeat {
            (s.volume, s.shuffle, s.repeat) = (state.volume, state.shuffle, repeat);
            self.settings_changed = Some(Instant::now());
        }
        self.state = state;
    }

    fn flush_settings(&mut self, ctx: &egui::Context) {
        if let Some(changed) = self.settings_changed {
            let wait = Duration::from_millis(1500);
            if changed.elapsed() >= wait {
                self.settings.save();
                self.settings_changed = None;
            } else {
                ctx.request_repaint_after(wait - changed.elapsed());
            }
        }
    }

    fn remember_window_size(&mut self, ctx: &egui::Context) {
        let (size, odd) = ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect.map(|r| r.size()), v.maximized == Some(true) || v.minimized == Some(true))
        });
        if let (Some(size), false) = (size, odd) {
            let new = [size.x.round(), size.y.round()];
            if self.settings.window != Some(new) && new[0] >= 400.0 && new[1] >= 300.0 {
                self.settings.window = Some(new);
                self.settings_changed = Some(Instant::now());
            }
        }
    }

    /// Горячие клавиши окна. Не срабатывают, пока набирается текст.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Key;
        if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::F)) && matches!(self.screen, Screen::Main) {
            self.navigate(View::Search, false);
            self.search.focus = true;
        }
        // Фокус остаётся на кнопке после клика и мешал бы пробелу: оставляем его только полям ввода.
        if !ctx.text_edit_focused() {
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
        }
        if ctx.text_edit_focused() || !matches!(self.screen, Screen::Main) {
            return;
        }
        let (space, left, right, ctrl) = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.modifiers.command,
            )
        });
        if space {
            self.actions.push(Action::Toggle);
        }
        if right {
            self.actions.push(Action::Send(if ctrl { Command::Next } else { Command::SeekBy(5) }));
        }
        if left {
            self.actions.push(Action::Send(if ctrl { Command::Previous } else { Command::SeekBy(-5) }));
        }
    }
}

/// Случайный индекс без лишних зависимостей: время запуска плюс адрес в куче достаточно непредсказуемы.
fn pseudo_random(len: usize) -> usize {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos()) as usize;
    let mixed = nanos.wrapping_mul(2654435761) ^ (&nanos as *const usize as usize >> 4);
    mixed % len.max(1)
}

impl eframe::App for NotaApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain();
        self.covers.poll();
        self.poll_hooks(ctx);
        self.sync_player(ctx);
        self.sync_wave();
        self.flush_settings(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.shortcuts(&ctx);
        self.handle_drops(&ctx);
        self.paint_wallpaper(ui);
        self.remember_window_size(&ctx);
        match self.screen {
            Screen::Starting => self.draw_starting(ui),
            Screen::Login => self.draw_login(ui),
            Screen::Offline(_) => self.draw_offline(ui),
            Screen::Main => self.draw_main(ui),
        }
        self.draw_confirm_delete(&ctx);
        self.draw_sound_popup(&ctx);
        self.draw_update_dialog(&ctx);
        self.draw_crop_dialog(&ctx);
        crate::list::set_new_badge(self.settings.new_badge);
        self.draw_toast(ui);
        self.paint_drop_hint(&ctx);
        if self.settings.snow && theme::style() == Style::Winter {
            crate::season::paint_snow(&ctx);
        }
        self.window_chrome(&ctx);
        self.window_edges(&ctx);
        self.run_actions();

        // Поиск запускается, когда пользователь на секунду перестал печатать.
        if let Some(edited) = self.search.edited_at {
            let debounce = Duration::from_millis(450);
            if edited.elapsed() >= debounce {
                self.run_search();
            } else {
                ctx.request_repaint_after(debounce - edited.elapsed());
            }
        }
        // Полоса времени двигается, только пока окно на экране.
        if matches!(self.state.status, Status::Playing | Status::Loading) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.settings.save();
    }
}
