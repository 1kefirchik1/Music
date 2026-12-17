//! Оформление: цвета, шрифты, отступы.

use eframe::egui::{self, vec2, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

pub const BG: Color32 = Color32::from_rgb(0x12, 0x12, 0x17);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x0C, 0x0C, 0x10);
pub const BAR: Color32 = Color32::from_rgb(0x17, 0x17, 0x1D);
pub const CARD: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x27);
pub const HOVER: Color32 = Color32::from_rgb(0x23, 0x23, 0x2D);
pub const SELECTED: Color32 = Color32::from_rgb(0x2B, 0x28, 0x47);
pub const ACCENT: Color32 = Color32::from_rgb(0x8B, 0x7B, 0xFF);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x6A, 0x59, 0xE6);
pub const TEXT: Color32 = Color32::from_rgb(0xEE, 0xEE, 0xF4);
pub const TEXT_WEAK: Color32 = Color32::from_rgb(0x9D, 0x9D, 0xAE);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x66, 0x66, 0x78);
pub const HEART: Color32 = Color32::from_rgb(0xFF, 0x5C, 0x8A);
pub const DANGER: Color32 = Color32::from_rgb(0xFF, 0x6E, 0x6E);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.visuals = visuals();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(14.0, 7.0);
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.scroll.floating = true;
        style.interaction.selectable_labels = false;
        let font = |size: f32| FontId::new(size, FontFamily::Proportional);
        style.text_styles.insert(TextStyle::Heading, font(28.0));
        style.text_styles.insert(TextStyle::Body, font(15.0));
        style.text_styles.insert(TextStyle::Button, font(15.0));
        style.text_styles.insert(TextStyle::Small, font(12.5));
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace));
    });
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0, Color32::from_white_alpha(18));
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = Color32::from_rgb(0x0E, 0x0E, 0x12);
    v.faint_bg_color = CARD;
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0x8B, 0x7B, 0xFF, 90);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.error_fg_color = DANGER;

    let radius = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = BG;
    w.noninteractive.weak_bg_fill = BG;
    w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(14));
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_WEAK);
    w.noninteractive.corner_radius = radius;
    w.inactive.bg_fill = CARD;
    w.inactive.weak_bg_fill = CARD;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = radius;
    w.hovered.bg_fill = HOVER;
    w.hovered.weak_bg_fill = HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(28));
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.corner_radius = radius;
    w.active.bg_fill = SELECTED;
    w.active.weak_bg_fill = SELECTED;
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    w.active.fg_stroke = Stroke::new(1.0, TEXT);
    w.active.corner_radius = radius;
    w.open.bg_fill = HOVER;
    w.open.weak_bg_fill = HOVER;
    w.open.corner_radius = radius;
    v
}

/// «3:07» или «1:02:09».
pub fn duration(ms: u64) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// «1 трек», «2 трека», «5 треков».
pub fn tracks_word(n: usize) -> String {
    let word = match (n % 100, n % 10) {
        (11..=14, _) => "треков",
        (_, 1) => "трек",
        (_, 2..=4) => "трека",
        _ => "треков",
    };
    format!("{n} {word}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(duration(187_000), "3:07");
        assert_eq!(duration(3_729_000), "1:02:09");
        assert_eq!(duration(0), "0:00");
        let words: Vec<String> = [1, 2, 5, 11, 12, 21, 22, 100, 111].map(tracks_word).into();
        assert_eq!(
            words,
            ["1 трек", "2 трека", "5 треков", "11 треков", "12 треков", "21 трек", "22 трека", "100 треков", "111 треков"]
        );
    }
}
