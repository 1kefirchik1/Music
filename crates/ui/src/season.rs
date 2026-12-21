//! Сезонные украшения. Пока есть снег для стиля «Зима»: хлопья рисуются поверх окна и не мешают кликам.

use eframe::egui::{self, pos2, Color32, Id, LayerId, Order};

const FLAKES: usize = 90;

/// Простая детерминированная «случайность»: одно и то же число для одного хлопка и признака.
fn unit(index: usize, salt: u32) -> f32 {
    let mut h = (index as u32).wrapping_mul(2_654_435_761).wrapping_add(salt.wrapping_mul(40_503));
    h ^= h >> 15;
    h = h.wrapping_mul(2_246_822_519);
    h ^= h >> 13;
    (h % 10_000) as f32 / 10_000.0
}

/// Положение и размер хлопка в момент `time` в окне `width` на `height`.
fn flake(index: usize, time: f32, width: f32, height: f32) -> (egui::Pos2, f32) {
    let size = 1.2 + unit(index, 1) * 2.6;
    // Крупные падают быстрее: так возникает ощущение глубины.
    let speed = 22.0 + size * 14.0;
    let travel = height + 40.0;
    let y = (unit(index, 2) * travel + time * speed).rem_euclid(travel) - 20.0;
    let sway = (time * (0.4 + unit(index, 3) * 0.6) + unit(index, 4) * std::f32::consts::TAU).sin() * (10.0 + size * 5.0);
    (pos2(unit(index, 5) * width + sway, y), size)
}

/// Рисует снег поверх всего окна.
pub fn paint_snow(ctx: &egui::Context) {
    let rect = ctx.content_rect();
    let time = ctx.input(|i| i.time) as f32;
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("snow")));
    for index in 0..FLAKES {
        let (at, size) = flake(index, time, rect.width(), rect.height());
        let alpha = (110.0 + size * 40.0).min(230.0) as u8;
        painter.circle_filled(rect.min + at.to_vec2(), size, Color32::from_white_alpha(alpha));
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(33));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flakes_stay_in_the_window_vertically() {
        for index in 0..FLAKES {
            for step in 0..50 {
                let (at, _) = flake(index, step as f32 * 7.3, 1200.0, 800.0);
                assert!((-21.0..=821.0).contains(&at.y), "{at:?}");
            }
        }
    }
}
