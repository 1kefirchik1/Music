//! Сезонные украшения поверх окна: снег, листья, лепестки, светлячки. Не зависят от стиля оформления.

use eframe::egui::{self, pos2, vec2, Color32, Id, LayerId, Order};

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

/// Времена года: 0 — выключено, 1 — зима, 2 — осень, 3 — весна, 4 — лето.
pub const NAMES: [(u8, &str); 5] = [(0, "Выключено"), (1, "Зима"), (2, "Осень"), (3, "Весна"), (4, "Лето")];

fn pick(index: usize, colors: &[Color32]) -> Color32 {
    colors[(unit(index, 6) * colors.len() as f32) as usize % colors.len()]
}

/// Рисует выбранное время года поверх всего окна. На клики не влияет.
pub fn paint(ctx: &egui::Context, season: u8) {
    if season == 0 {
        return;
    }
    let rect = ctx.content_rect();
    let time = ctx.input(|i| i.time) as f32;
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("season")));
    let leaf_colors = [Color32::from_rgb(230, 126, 34), Color32::from_rgb(211, 84, 0), Color32::from_rgb(243, 156, 18), Color32::from_rgb(192, 57, 43)];
    let petal_colors = [Color32::from_rgb(248, 187, 208), Color32::from_rgb(244, 143, 177), Color32::from_rgb(255, 224, 235)];
    for index in 0..FLAKES {
        let (at, size) = flake(index, time, rect.width(), rect.height());
        let at = rect.min + at.to_vec2();
        match season {
            1 => {
                let alpha = (110.0 + size * 40.0).min(230.0) as u8;
                painter.circle_filled(at, size, Color32::from_white_alpha(alpha));
            }
            2 | 3 => {
                // Лист или лепесток: вытянутый ромб, который кружится при падении.
                let (len, wide, spin, colors): (f32, f32, f32, &[Color32]) =
                    if season == 2 { (size * 3.2 + 3.0, 0.62, 1.4, &leaf_colors) } else { (size * 2.2 + 2.0, 0.5, 2.2, &petal_colors) };
                let angle = time * spin * (0.5 + unit(index, 7)) + unit(index, 8) * std::f32::consts::TAU;
                // Сплющивание имитирует поворот листа в воздухе.
                let flip = (time * 1.7 + unit(index, 9) * 6.0).sin().abs() * 0.7 + 0.3;
                let (s, c) = angle.sin_cos();
                let pts = [(len, 0.0), (0.0, len * wide * flip), (-len, 0.0), (0.0, -len * wide * flip)]
                    .map(|(x, y)| at + vec2(x * c - y * s, x * s + y * c));
                painter.add(egui::Shape::convex_polygon(pts.to_vec(), pick(index, colors), egui::Stroke::NONE));
            }
            _ => {
                // Лето: светлячки плывут вверх и мягко мерцают.
                let glow = 0.35 + 0.65 * (time * (0.8 + unit(index, 7)) + unit(index, 8) * 6.0).sin().abs();
                let at = pos2(at.x, rect.bottom() - (at.y - rect.top()));
                painter.circle_filled(at, size * 3.2, Color32::from_rgba_unmultiplied(255, 214, 90, (28.0 * glow) as u8));
                painter.circle_filled(at, size * 0.9 + 0.6, Color32::from_rgba_unmultiplied(255, 236, 150, (230.0 * glow) as u8));
            }
        }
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
