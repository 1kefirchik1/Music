// В готовой программе консоль не нужна.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// Демо-режим нужен только для проверки окна без аккаунта: в отладочной сборке
// или при `--features demo`. В обычную выпускную сборку он не попадает.
#[cfg(any(debug_assertions, feature = "demo"))]
mod demo;
#[cfg(any(debug_assertions, feature = "demo"))]
mod selftest;
#[cfg(windows)]
mod system_win;
#[cfg(windows)]
mod windows;

use std::fs::{File, OpenOptions};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui;
use ym_api::{MusicApi, YandexApi};
use ym_auth::{KeyringStore, OAuthClient, Session, TokenStore};
use ym_cache::AudioCache;
use ym_player::{Options, PlayerHandle, Repeat};
use ym_ui::{NotaApp, PlatformHooks, RepaintObserver, Services, Settings, APP_NAME};

/// Сколько памяти отдаём под недавно игравшие треки (три-пять штук).
const AUDIO_CACHE_BYTES: usize = 48 * 1024 * 1024;

pub struct Backend {
    pub session: Arc<Session>,
    pub api: Arc<dyn MusicApi>,
}

fn backend(runtime: &tokio::runtime::Runtime, http: &reqwest::Client) -> Backend {
    #[cfg(any(debug_assertions, feature = "demo"))]
    if std::env::var_os("NOTA_DEMO").is_some() {
        return demo::backend(runtime, http);
    }
    let _ = runtime;
    let store: Arc<dyn TokenStore> = Arc::new(KeyringStore::new("Nota"));
    let session = Arc::new(Session::new(OAuthClient::new(http.clone(), ym_auth::OAUTH_URL), store));
    let api = Arc::new(YandexApi::new(http.clone(), session.clone(), ym_api::API_URL));
    Backend { session, api }
}

fn make_hooks(cc: &eframe::CreationContext<'_>, player: &PlayerHandle) -> Box<dyn PlatformHooks> {
    #[cfg(any(debug_assertions, feature = "demo"))]
    if let Some(hooks) = selftest::hooks(&cc.egui_ctx) {
        return hooks;
    }
    #[cfg(windows)]
    {
        Box::new(windows::WindowsHooks::new(cc, player.clone()))
    }
    #[cfg(not(windows))]
    {
        let _ = (cc, player);
        Box::new(ym_ui::NoHooks)
    }
}

fn main() -> anyhow::Result<()> {
    init_logging();

    #[cfg(windows)]
    if !windows::claim_single_instance() {
        return Ok(());
    }

    let settings = Settings::load();
    ym_ui::appicon::load_saved();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("nota-net")
        .enable_all()
        .build()?;
    let http = reqwest::Client::builder()
        .user_agent(concat!("Nota/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        // Ограничивает паузу между порциями данных, а не всю загрузку трека.
        .read_timeout(Duration::from_secs(25))
        .pool_idle_timeout(Duration::from_secs(60))
        .build()?;
    let Backend { session, api } = backend(&runtime, &http);

    let options = Options {
        volume: settings.volume,
        shuffle: settings.shuffle,
        repeat: match settings.repeat {
            1 => Repeat::All,
            2 => Repeat::One,
            _ => Repeat::Off,
        },
    };
    let cache = Arc::new(AudioCache::new(AUDIO_CACHE_BYTES));
    let handle = runtime.handle().clone();

    let [width, height] = settings.window.unwrap_or([1180.0, 760.0]);
    let icon = egui::IconData { rgba: ym_ui::logo_rgba(64), width: 64, height: 64 };
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_app_id("nota")
            .with_inner_size([width, height])
            .with_min_inner_size([860.0, 560.0])
            .with_decorations(false)
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        native,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let player = ym_player::spawn(
                api.clone(),
                http.clone(),
                cache,
                handle.clone(),
                options,
                move |_| Box::new(RepaintObserver::new(ctx)),
            );
            let hooks = make_hooks(cc, &player);
            Ok(Box::new(NotaApp::new(
                cc,
                Services { runtime: handle, http, session, api, player, hooks, settings },
            )))
        }),
    )
    // Ошибка eframe не Send, поэтому в anyhow её переносим текстом.
    .map_err(|e| anyhow::anyhow!("окно не запустилось: {e}"))?;

    // Незавершённые загрузки не должны задерживать выход.
    runtime.shutdown_timeout(Duration::from_secs(1));
    Ok(())
}

/// Журнал пишется в файл рядом с настройками: в окне программы консоли нет.
fn init_logging() {
    use tracing::Level;
    let level = match std::env::var("NOTA_LOG").as_deref() {
        Ok("trace") => Level::TRACE,
        Ok("debug") => Level::DEBUG,
        Ok("warn") => Level::WARN,
        Ok("error") => Level::ERROR,
        _ => Level::INFO,
    };
    let builder = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_target(false)
        .with_ansi(false);
    match log_file() {
        Some(file) => builder.with_writer(Mutex::new(file)).init(),
        None => builder.init(),
    }
    // Паника в любом потоке попадает в журнал, а не пропадает вместе с окном.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("паника: {info}");
        default_hook(info);
    }));
}

fn log_file() -> Option<File> {
    if cfg!(debug_assertions) {
        return None;
    }
    let dir = Settings::data_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("nota.log");
    // Старый журнал не должен расти бесконечно.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 512 * 1024) {
        let _ = std::fs::rename(&path, dir.join("nota.old.log"));
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}
