//! Windows: значок в трее, медиаклавиши (SMTC) и защита от второго запуска.

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
};
use ym_player::{Command, PlayerHandle, PlayerState, Status};
use ym_ui::discord::{Activity, Presence};
use ym_ui::{PlatformHooks, SystemOptions, WindowCommand, APP_NAME};

use crate::system_win::{open_discord, Hotkeys};

const MUTEX_NAME: &str = "Local\\Nota.SingleInstance";
const SHOW_EVENT_NAME: &str = "Local\\Nota.ShowWindow";

/// Дескриптор события «показать окно» первого экземпляра (как число, чтобы передавать между потоками).
static SHOW_EVENT: OnceLock<usize> = OnceLock::new();

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `false`, если программа уже запущена: тогда первому экземпляру отправлена просьба показать окно.
pub fn claim_single_instance() -> bool {
    unsafe {
        // Дескрипторы не закрываем: они живут до конца процесса.
        let mutex = CreateMutexW(std::ptr::null(), 0, wide(MUTEX_NAME).as_ptr());
        if mutex.is_null() {
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, wide(SHOW_EVENT_NAME).as_ptr());
            if !event.is_null() {
                SetEvent(event);
            }
            return false;
        }
        let event = CreateEventW(std::ptr::null(), 0, 0, wide(SHOW_EVENT_NAME).as_ptr());
        if !event.is_null() {
            let _ = SHOW_EVENT.set(event as usize);
        }
    }
    true
}

/// Ждёт просьбу от второго запуска и передаёт её окну.
fn watch_show_requests(tx: Sender<WindowCommand>, ctx: egui::Context) {
    let Some(&event) = SHOW_EVENT.get() else { return };
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || loop {
            let result = unsafe { WaitForSingleObject(event as HANDLE, INFINITE) };
            if result != WAIT_OBJECT_0 || tx.send(WindowCommand::Show).is_err() {
                break;
            }
            ctx.request_repaint();
        })
        .ok();
}

pub struct WindowsHooks {
    tray: Option<TrayIcon>,
    controls: Option<MediaControls>,
    commands: Receiver<WindowCommand>,
    last_track: Option<String>,
    player: PlayerHandle,
    window_tx: Sender<WindowCommand>,
    ctx: egui::Context,
    hotkeys: Option<Hotkeys>,
    presence: Option<(String, Presence)>,
    /// Что уже отправлено в Discord: трек и играет ли он.
    sent_presence: Option<(String, bool)>,
}

impl WindowsHooks {
    pub fn new(cc: &eframe::CreationContext<'_>, player: PlayerHandle) -> Self {
        let ctx = cc.egui_ctx.clone();
        let (tx, commands) = mpsc::channel();
        watch_show_requests(tx.clone(), ctx.clone());
        let (window_tx, window_ctx) = (tx.clone(), ctx.clone());
        let tray = match build_tray(tx, ctx, player.clone()) {
            Ok(tray) => Some(tray),
            Err(e) => {
                tracing::warn!("значок в трее не создан: {e}");
                None
            }
        };
        let controls = build_media_controls(cc, player.clone());
        Self {
            tray,
            controls,
            commands,
            last_track: None,
            player,
            window_tx,
            ctx: window_ctx,
            hotkeys: None,
            presence: None,
            sent_presence: None,
        }
    }
}

fn build_tray(tx: Sender<WindowCommand>, ctx: egui::Context, player: PlayerHandle) -> Result<TrayIcon, String> {
    let show = MenuItem::new("Показать окно", true, None);
    let toggle = MenuItem::new("Играть / пауза", true, None);
    let previous = MenuItem::new("Предыдущий трек", true, None);
    let next = MenuItem::new("Следующий трек", true, None);
    let quit = MenuItem::new("Выход", true, None);
    let menu = Menu::new();
    menu.append_items(&[
        &show,
        &PredefinedMenuItem::separator(),
        &toggle,
        &previous,
        &next,
        &PredefinedMenuItem::separator(),
        &quit,
    ])
    .map_err(|e| e.to_string())?;

    let ids = (show.id().clone(), toggle.id().clone(), previous.id().clone(), next.id().clone(), quit.id().clone());
    let (menu_tx, menu_ctx) = (tx.clone(), ctx.clone());
    let _ = MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let id = &event.id;
        if *id == ids.0 {
            let _ = menu_tx.send(WindowCommand::Show);
        } else if *id == ids.1 {
            player.send(Command::Toggle);
        } else if *id == ids.2 {
            player.send(Command::Previous);
        } else if *id == ids.3 {
            player.send(Command::Next);
        } else if *id == ids.4 {
            let _ = menu_tx.send(WindowCommand::Quit);
        }
        menu_ctx.request_repaint();
    })));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        let left_click = matches!(
            event,
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
        );
        if left_click {
            let _ = tx.send(WindowCommand::Toggle);
            ctx.request_repaint();
        }
    }));

    let icon = Icon::from_rgba(ym_ui::logo_rgba(32), 32, 32).map_err(|e| e.to_string())?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(APP_NAME)
        .with_icon(icon)
        .build()
        .map_err(|e| e.to_string())
}

fn build_media_controls(cc: &eframe::CreationContext<'_>, player: PlayerHandle) -> Option<MediaControls> {
    let hwnd = match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => handle.hwnd.get() as *mut c_void,
        _ => return None,
    };
    let config = PlatformConfig { display_name: APP_NAME, dbus_name: "nota", hwnd: Some(hwnd) };
    let mut controls = match MediaControls::new(config) {
        Ok(controls) => controls,
        Err(e) => {
            tracing::warn!("медиаклавиши недоступны: {e}");
            return None;
        }
    };
    let attached = controls.attach(move |event| match event {
        MediaControlEvent::Play => player.send(Command::Play),
        MediaControlEvent::Pause => player.send(Command::Pause),
        MediaControlEvent::Toggle => player.send(Command::Toggle),
        MediaControlEvent::Next => player.send(Command::Next),
        MediaControlEvent::Previous => player.send(Command::Previous),
        MediaControlEvent::Stop => player.send(Command::Stop),
        MediaControlEvent::Seek(SeekDirection::Forward) => player.send(Command::SeekBy(10)),
        MediaControlEvent::Seek(SeekDirection::Backward) => player.send(Command::SeekBy(-10)),
        MediaControlEvent::SeekBy(direction, amount) => {
            let seconds = amount.as_secs() as i64;
            player.send(Command::SeekBy(if matches!(direction, SeekDirection::Forward) { seconds } else { -seconds }));
        }
        MediaControlEvent::SetPosition(MediaPosition(position)) => player.send(Command::Seek(position)),
        MediaControlEvent::SetVolume(volume) => player.send(Command::SetVolume(volume as f32)),
        _ => {}
    });
    if let Err(e) = attached {
        tracing::warn!("медиаклавиши не подключились: {e}");
        return None;
    }
    Some(controls)
}

impl PlatformHooks for WindowsHooks {
    fn configure(&mut self, options: &SystemOptions) {
        if options.hotkeys && self.hotkeys.is_none() {
            self.hotkeys = Hotkeys::start(self.player.clone(), self.window_tx.clone(), self.ctx.clone());
        } else if !options.hotkeys {
            self.hotkeys = None;
        }
        match &options.discord_app_id {
            Some(id) if self.presence.as_ref().map(|p| &p.0) != Some(id) => {
                self.presence = Some((id.clone(), Presence::spawn(id.clone(), open_discord)));
                self.sent_presence = None;
                let state = self.player.state();
                self.player_changed(&state);
            }
            None => {
                if let Some((_, presence)) = self.presence.take() {
                    presence.set(None);
                }
            }
            _ => {}
        }
    }

    fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    fn poll(&mut self) -> Vec<WindowCommand> {
        self.commands.try_iter().collect()
    }

    fn can_pick_image(&self) -> bool {
        true
    }

    fn pick_image(&mut self, done: Box<dyn FnOnce(Option<std::path::PathBuf>) + Send>) {
        // Окно выбора файла блокирует поток, поэтому живёт на своём.
        let spawned = std::thread::Builder::new().name("pick-image".into()).spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Выберите картинку или GIF")
                .add_filter("Картинки и GIF", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                .pick_file();
            done(picked);
        });
        if let Err(e) = spawned {
            tracing::warn!("окно выбора файла не открылось: {e}");
        }
    }

    fn can_pick_file(&self) -> bool {
        true
    }

    fn pick_list_file(&mut self, done: Box<dyn FnOnce(Option<std::path::PathBuf>) + Send>) {
        let spawned = std::thread::Builder::new().name("pick-list".into()).spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Выберите файл со списком треков")
                .add_filter("Списки треков", &["json", "csv", "txt"])
                .pick_file();
            done(picked);
        });
        if let Err(e) = spawned {
            tracing::warn!("окно выбора файла не открылось: {e}");
        }
    }

    fn player_changed(&mut self, state: &PlayerState) {
        if let Some((_, presence)) = &self.presence {
            let playing = state.status == Status::Playing;
            let key = state.track.as_ref().map(|t| (t.id.clone(), playing));
            if key != self.sent_presence {
                self.sent_presence = key;
                presence.set(match &state.track {
                    Some(track) if playing => Some(Activity {
                        title: track.title.clone(),
                        artist: track.artist_line(),
                        started_at: Some(ym_ui::discord::now_secs().saturating_sub(state.position.as_secs())),
                    }),
                    _ => None,
                });
            }
        }
        if let Some(tray) = &self.tray {
            let tip = match &state.track {
                Some(track) if state.status != Status::Stopped => {
                    // Windows обрезает подсказку на 127 символах.
                    let text = format!("{} — {}", track.artist_line(), track.title);
                    text.chars().take(120).collect::<String>()
                }
                _ => APP_NAME.to_owned(),
            };
            let _ = tray.set_tooltip(Some(tip));
        }
        let Some(controls) = &mut self.controls else { return };
        let Some(track) = &state.track else {
            let _ = controls.set_playback(MediaPlayback::Stopped);
            self.last_track = None;
            return;
        };
        if self.last_track.as_deref() != Some(track.id.as_str()) {
            let artist = track.artist_line();
            let album = track.album.as_ref().map(|a| a.title.clone());
            let cover = track.cover.as_ref().map(|url| url.replace("%%", "200x200"));
            let metadata = MediaMetadata {
                title: Some(&track.title),
                artist: Some(&artist),
                album: album.as_deref(),
                cover_url: cover.as_deref(),
                duration: Some(Duration::from_millis(track.duration_ms)),
            };
            if let Err(e) = controls.set_metadata(metadata) {
                tracing::warn!("метаданные для Windows: {e}");
            }
            self.last_track = Some(track.id.clone());
        }
        let progress = Some(MediaPosition(state.position));
        let playback = match state.status {
            Status::Playing | Status::Loading => MediaPlayback::Playing { progress },
            Status::Paused => MediaPlayback::Paused { progress },
            Status::Stopped => MediaPlayback::Stopped,
        };
        if let Err(e) = controls.set_playback(playback) {
            tracing::warn!("состояние для Windows: {e}");
        }
    }
}
