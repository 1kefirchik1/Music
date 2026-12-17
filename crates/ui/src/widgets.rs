//! Мелкие элементы интерфейса: кнопки со значками, полоса перемотки, обложки.

use eframe::egui::{
    self, pos2, vec2, Color32, CursorIcon, Image, Painter, Pos2, Rect, Response, Sense, TextureId,
    Ui,
};

use crate::{icons, theme};

/// Кнопка-значок. `draw` рисует значок в центре с заданным размером и цветом.
pub fn icon_button(
    ui: &mut Ui,
    size: f32,
    tip: &str,
    active: bool,
    draw: impl FnOnce(&Painter, Pos2, f32, Color32),
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, size / 2.0, Color32::from_white_alpha(16));
        }
        let color = if active {
            theme::ACCENT
        } else if hovered {
            theme::TEXT
        } else {
            theme::TEXT_WEAK
        };
        draw(ui.painter(), rect.center(), size * 0.5, color);
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if tip.is_empty() {
        response
    } else {
        response.on_hover_text(tip)
    }
}

/// Большая круглая кнопка «играть/пауза».
pub fn play_button(ui: &mut Ui, size: f32, playing: bool, busy: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            theme::ACCENT_DARK
        } else if response.hovered() {
            Color32::from_rgb(0xA0, 0x92, 0xFF)
        } else {
            theme::ACCENT
        };
        let painter = ui.painter();
        painter.circle_filled(rect.center(), size / 2.0, fill);
        if busy {
            // Крутящаяся дуга вместо значка, пока трек загружается.
            let t = ui.input(|i| i.time) as f32;
            let points = (0..=16)
                .map(|i| {
                    let a = t * 6.0 + i as f32 * 0.22;
                    rect.center() + vec2(a.cos(), a.sin()) * size * 0.24
                })
                .collect();
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.4, Color32::WHITE)));
            ui.ctx().request_repaint();
        } else if playing {
            icons::pause(painter, rect.center(), size * 0.42, Color32::WHITE);
        } else {
            icons::play(painter, rect.center() + vec2(size * 0.02, 0.0), size * 0.4, Color32::WHITE);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[derive(Default)]
pub struct BarEvent {
    /// Пока тянут ползунок: положение от 0 до 1.
    pub dragging: Option<f32>,
    /// Отпустили или кликнули: итоговое положение от 0 до 1.
    pub released: Option<f32>,
}

/// Полоса перемотки или громкости. `loaded` — закрашенная светлее подгруженная часть.
pub fn bar(ui: &mut Ui, width: f32, value: f32, loaded: Option<f32>) -> BarEvent {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 20.0), Sense::click_and_drag());
    let mut event = BarEvent::default();
    let fraction_at = |x: f32| ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
    if let Some(pos) = response.interact_pointer_pos() {
        if response.dragged() || response.drag_started() {
            event.dragging = Some(fraction_at(pos.x));
        }
        if response.drag_stopped() || response.clicked() {
            event.released = Some(fraction_at(pos.x));
        }
    }
    if response.drag_stopped() && event.released.is_none() {
        // Курсор мог уйти за окно в момент отпускания.
        event.released = Some(event.dragging.unwrap_or(value));
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let active = response.hovered() || response.dragged();
        let rail_h = if active { 6.0 } else { 4.0 };
        let rail = Rect::from_center_size(rect.center(), vec2(rect.width(), rail_h));
        let radius = rail_h / 2.0;
        painter.rect_filled(rail, radius, Color32::from_white_alpha(28));
        let shown = event.dragging.unwrap_or(value).clamp(0.0, 1.0);
        if let Some(loaded) = loaded {
            let to = rail.left() + rail.width() * loaded.clamp(0.0, 1.0);
            painter.rect_filled(
                Rect::from_min_max(rail.min, pos2(to, rail.max.y)),
                radius,
                Color32::from_white_alpha(34),
            );
        }
        let x = rail.left() + rail.width() * shown;
        painter.rect_filled(
            Rect::from_min_max(rail.min, pos2(x.max(rail.left() + 0.1), rail.max.y)),
            radius,
            theme::ACCENT,
        );
        if active {
            painter.circle_filled(pos2(x, rect.center().y), 6.5, Color32::WHITE);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand);
    event
}

/// Обложка со скруглением; без картинки рисует заглушку с нотой.
pub fn cover(ui: &Ui, rect: Rect, texture: Option<TextureId>, radius: f32) {
    match texture {
        Some(id) => {
            Image::new((id, rect.size()))
                .corner_radius(radius)
                .paint_at(ui, rect);
        }
        None => {
            let painter = ui.painter();
            painter.rect_filled(rect, radius, theme::CARD);
            icons::note(painter, rect.center(), rect.width().min(rect.height()) * 0.5, theme::TEXT_FAINT);
        }
    }
}

/// Кнопка-«таблетка». `filled` — акцентная.
pub fn pill(ui: &mut Ui, text: &str, filled: bool) -> Response {
    let font = egui::FontId::proportional(14.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, theme::TEXT);
    let size = vec2(galley.size().x + 32.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let (fill, color) = if filled {
            let fill = if hovered { Color32::from_rgb(0xA0, 0x92, 0xFF) } else { theme::ACCENT };
            (fill, Color32::WHITE)
        } else {
            let fill = if hovered { theme::HOVER } else { theme::CARD };
            (fill, theme::TEXT)
        };
        ui.painter().rect_filled(rect, 18.0, fill);
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Вкладка: подчёркивается, когда выбрана.
pub fn tab(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let color = if selected { theme::TEXT } else { theme::TEXT_WEAK };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), egui::FontId::proportional(15.0), color);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 8.0, 32.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if selected || response.hovered() { theme::TEXT } else { theme::TEXT_WEAK };
        ui.painter()
            .galley(pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0), galley, color);
        if selected {
            let underline = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.right_bottom());
            ui.painter().rect_filled(underline, 1.0, theme::ACCENT);
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}
