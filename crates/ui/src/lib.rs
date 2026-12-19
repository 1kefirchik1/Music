//! Окно приложения на egui: вход, поиск, списки треков, плеер.

mod app;
mod covers;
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
mod views;
mod wave;
mod widgets;

use eframe::egui;
use ym_player::{Observer, PlayerState, Repeat, Status};

pub use app::{NotaApp, Services};
pub use hooks::{NoHooks, PlatformHooks, WindowCommand};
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

/// Значок приложения: скруглённый квадрат с нотой. Размер — сторона в пикселях.
pub fn logo_rgba(size: u32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    let n = size as f32;
    let samples = 4u32;
    // Фигуры в долях стороны: голова ноты, штиль, флажок.
    let head = (0.36, 0.66, 0.115);
    let stem = (0.50, 0.66, 0.50, 0.26, 0.04);
    let flag = [(0.50, 0.26, 0.70, 0.36), (0.70, 0.36, 0.76, 0.52)];
    let dist_segment = |px: f32, py: f32, (x1, y1, x2, y2): (f32, f32, f32, f32)| {
        let (dx, dy) = (x2 - x1, y2 - y1);
        let t = (((px - x1) * dx + (py - y1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((px - x1 - t * dx).powi(2) + (py - y1 - t * dy).powi(2)).sqrt()
    };
    for y in 0..size {
        for x in 0..size {
            let (mut bg, mut fg) = (0u32, 0u32);
            for sy in 0..samples {
                for sx in 0..samples {
                    let px = (x as f32 + (sx as f32 + 0.5) / samples as f32) / n;
                    let py = (y as f32 + (sy as f32 + 0.5) / samples as f32) / n;
                    // Скруглённый квадрат.
                    let r = 0.22;
                    let (cx, cy) = ((px - 0.5).abs() - (0.5 - r), (py - 0.5).abs() - (0.5 - r));
                    let inside = cx.max(0.0).hypot(cy.max(0.0)) <= r || (cx <= 0.0 || cy <= 0.0) && cx.max(cy) <= r;
                    if !inside {
                        continue;
                    }
                    bg += 1;
                    let in_head = ((px - head.0).powi(2) + (py - head.1).powi(2)).sqrt() <= head.2;
                    let in_stem = dist_segment(px, py, (stem.0, stem.1, stem.2, stem.3)) <= stem.4;
                    let in_flag = flag.iter().any(|&seg| dist_segment(px, py, seg) <= 0.045);
                    if in_head || in_stem || in_flag {
                        fg += 1;
                    }
                }
            }
            let total = (samples * samples) as f32;
            let (a, f) = (bg as f32 / total, fg as f32 / total);
            let pick = |back: u8, front: u8| -> u8 {
                if bg == 0 {
                    0
                } else {
                    let share = f / (bg as f32 / total);
                    (back as f32 * (1.0 - share) + front as f32 * share).round() as u8
                }
            };
            let i = ((y * size + x) * 4) as usize;
            out[i] = pick(0x8B, 0xFF);
            out[i + 1] = pick(0x7B, 0xFF);
            out[i + 2] = pick(0xFF, 0xFF);
            out[i + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_has_rounded_transparent_corners_and_white_note() {
        let px = logo_rgba(64);
        let at = |x: usize, y: usize| &px[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        assert_eq!(at(0, 0)[3], 0, "угол прозрачный");
        assert_eq!(at(5, 32)[3], 255, "середина края закрашена");
        assert_eq!(at(5, 32)[..3], [0x8B, 0x7B, 0xFF], "фон акцентный");
        let head = at((0.36 * 64.0) as usize, (0.66 * 64.0) as usize);
        assert_eq!(head[..3], [0xFF, 0xFF, 0xFF], "голова ноты белая");
    }
}
