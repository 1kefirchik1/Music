//! Окно приложения на egui: вход, поиск, списки треков, плеер.

mod app;
mod badges;
mod covers;
pub mod discord;
mod fonts;
mod hooks;
mod icon_assets;
mod icons;
mod list;
mod media;
mod now;
mod player_bar;
mod profile;
mod settings;
mod sound;
mod theme;
mod transfer;
mod update;
mod views;
mod wave;
mod widgets;

use eframe::egui;
use ym_player::{Observer, PlayerState, Repeat, Status};

pub use app::{NotaApp, Services};
pub use hooks::{NoHooks, PlatformHooks, SystemOptions, WindowCommand};
pub use settings::Settings;
pub use theme::Style;

pub const APP_NAME: &str = "Нота";

/// Будит окно только при заметных изменениях плеера: смена трека, паузы, ошибки.
/// Ход времени окно отслеживает само, пока оно на экране.
pub struct RepaintObserver {
    ctx: egui::Context,
    last: Option<Significant>,
}

#[derive(PartialEq)]
struct Significant {
    track: Option<String>,
    status: Status,
    shuffle: bool,
    repeat: Repeat,
    queue: (usize, usize),
    error: Option<String>,
    volume: u32,
}

impl RepaintObserver {
    pub fn new(ctx: egui::Context) -> Self {
        Self { ctx, last: None }
    }
}

impl Observer for RepaintObserver {
    fn update(&mut self, state: &PlayerState) {
        let now = Significant {
            track: state.track.as_ref().map(|t| t.id.clone()),
            status: state.status,
            shuffle: state.shuffle,
            repeat: state.repeat,
            queue: (state.queue.len(), state.queue_position),
            error: state.error.clone(),
            volume: state.volume.to_bits(),
        };
        if self.last.as_ref() != Some(&now) {
            self.last = Some(now);
            self.ctx.request_repaint();
        }
    }
}

/// Значок приложения (рисунок лежит в logo.png). Размер — сторона в пикселях.
pub fn logo_rgba(size: u32) -> Vec<u8> {
    static LOGO: &[u8] = include_bytes!("../logo.png");
    match image::load_from_memory(LOGO) {
        Ok(img) => img.resize_exact(size, size, image::imageops::FilterType::Lanczos3).to_rgba8().into_raw(),
        Err(_) => vec![0u8; (size * size * 4) as usize],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_loads_with_transparent_corners() {
        let px = logo_rgba(64);
        assert_eq!(px.len(), 64 * 64 * 4);
        assert_eq!(px[3], 0, "угол прозрачный");
        let mid = (32 * 64 + 32) * 4;
        assert_eq!(px[mid + 3], 255, "середина закрашена");
    }
}
