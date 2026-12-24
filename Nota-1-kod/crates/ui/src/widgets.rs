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
                .rect_filled(rect, size / 2.0, theme::overlay(16));
        }
        let color = if active {
            theme::accent()
        } else if hovered {
            theme::text()
        } else {
            theme::text_weak()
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
            theme::button_down()
        } else if response.hovered() {
            theme::button_hover()
        } else {
            theme::button()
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
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.4, theme::on_button())));
            ui.ctx().request_repaint();
        } else if playing {
            icons::pause(painter, rect.center(), size * 0.42, theme::on_button());
        } else {
            icons::play(painter, rect.center() + vec2(size * 0.02, 0.0), size * 0.4, theme::on_button());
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
        painter.rect_filled(rail, radius, theme::overlay(28));
        let shown = event.dragging.unwrap_or(value).clamp(0.0, 1.0);
        if let Some(loaded) = loaded {
            let to = rail.left() + rail.width() * loaded.clamp(0.0, 1.0);
            painter.rect_filled(
                Rect::from_min_max(rail.min, pos2(to, rail.max.y)),
                radius,
                theme::overlay(34),
            );
        }
        let x = rail.left() + rail.width() * shown;
        painter.rect_filled(
            Rect::from_min_max(rail.min, pos2(x.max(rail.left() + 0.1), rail.max.y)),
            radius,
            theme::accent(),
        );
        if active {
            painter.circle_filled(pos2(x, rect.center().y), 6.5, theme::text());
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
            painter.rect_filled(rect, radius, theme::card());
            icons::note(painter, rect.center(), rect.width().min(rect.height()) * 0.5, theme::text_faint());
        }
    }
}

/// Кнопка-«таблетка». `filled` — акцентная.
pub fn pill(ui: &mut Ui, text: &str, filled: bool) -> Response {
    let font = egui::FontId::proportional(14.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, theme::text());
    let size = vec2(galley.size().x + 32.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let (fill, color) = if filled {
            let fill = if hovered { theme::button_hover() } else { theme::button() };
            (fill, theme::on_button())
        } else {
            let fill = if hovered { theme::hover() } else { theme::card() };
            (fill, theme::text())
        };
        ui.painter().rect_filled(rect, theme::r(18.0), fill);
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Переключатель-«чип» для настроек.
pub fn chip(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let color = if selected { theme::on_button() } else { theme::text() };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(14.5), color);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 28.0, 34.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            theme::button()
        } else if response.hovered() {
            theme::hover()
        } else {
            theme::card()
        };
        ui.painter().rect_filled(rect, theme::r(17.0), fill);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Вкладка: подчёркивается, когда выбрана.
pub fn tab(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let color = if selected { theme::text() } else { theme::text_weak() };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), egui::FontId::proportional(15.0), color);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 8.0, 32.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if selected || response.hovered() { theme::text() } else { theme::text_weak() };
        ui.painter()
            .galley(pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0), galley, color);
        if selected {
            let underline = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.right_bottom());
            ui.painter().rect_filled(underline, 1.0, theme::accent());
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Ползунок, нарисованный по цветам приложения. Возвращает `(значение изменилось, ползунок отпущен)`.
pub fn bar_slider(ui: &mut Ui, width: f32, value: &mut f32, min: f32, max: f32) -> (bool, bool) {
    let (bar, resp) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click_and_drag());
    let mut changed = false;
    if resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            let t = ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
            let new = min + t * (max - min);
            changed = (new - *value).abs() > f32::EPSILON;
            *value = new;
        }
    }
    let t = ((*value - min) / (max - min)).clamp(0.0, 1.0);
    let rail = Rect::from_center_size(bar.center(), vec2(bar.width(), 4.0));
    ui.painter().rect_filled(rail, 2.0, theme::overlay(40));
    ui.painter().rect_filled(Rect::from_min_max(rail.min, pos2(rail.left() + rail.width() * t, rail.bottom())), 2.0, theme::accent());
    ui.painter().circle_filled(pos2(rail.left() + rail.width() * t, bar.center().y), 8.0, theme::accent());
    (changed, resp.drag_stopped() || resp.clicked())
}
