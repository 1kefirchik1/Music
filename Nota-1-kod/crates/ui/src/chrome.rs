//! Окно без системной шапки: перетаскиваемая полоса, кнопки «свернуть / развернуть / закрыть»
//! справа сверху и невидимые рамки по краям, за которые окно можно растягивать.

use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, Rect, ResizeDirection, Sense, Stroke, Ui, ViewportCommand};

use crate::app::NotaApp;
use crate::theme;

/// Высота полосы с кнопками.
pub(crate) const BAR_H: f32 = 34.0;
const BUTTON_W: f32 = 46.0;
/// Толщина невидимой рамки для растягивания окна.
const EDGE: f32 = 5.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn caption_button(ui: &mut Ui, glyph: Glyph, tip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(BUTTON_W, BAR_H), Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    if hovered {
        let fill = if glyph == Glyph::Close { Color32::from_rgb(0xD1, 0x34, 0x38) } else { theme::overlay(26) };
        painter.rect_filled(rect, 0.0, fill);
    }
    let color = if hovered && glyph == Glyph::Close { Color32::WHITE } else if hovered { theme::text() } else { theme::text_weak() };
    let stroke = Stroke::new(1.3, color);
    let c = rect.center();
    match glyph {
        Glyph::Minimize => {
            painter.line_segment([c + vec2(-5.0, 0.5), c + vec2(5.0, 0.5)], stroke);
        }
        Glyph::Maximize => {
            painter.rect_stroke(Rect::from_center_size(c, vec2(10.0, 10.0)), 1.0, stroke, egui::StrokeKind::Middle);
        }
        Glyph::Restore => {
            painter.rect_stroke(Rect::from_center_size(c + vec2(-1.0, 1.0), vec2(8.0, 8.0)), 1.0, stroke, egui::StrokeKind::Middle);
            painter.line_segment([c + vec2(-1.0, -5.0), c + vec2(5.0, -5.0)], stroke);
            painter.line_segment([c + vec2(5.0, -5.0), c + vec2(5.0, 3.0)], stroke);
        }
        Glyph::Close => {
            painter.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], stroke);
            painter.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], stroke);
        }
    }
    response.on_hover_text(tip)
}

impl NotaApp {
    /// Три кнопки справа сверху поверх содержимого (без отдельной шапки) и полоса для перетаскивания по всей ширине.
    /// Двойной щелчок по полосе разворачивает окно.
    pub(crate) fn window_chrome(&mut self, ctx: &egui::Context) {
        let maximized = ctx.input(|i| i.viewport().maximized == Some(true));
        let screen = ctx.content_rect();
        let buttons = Rect::from_min_size(pos2(screen.right() - BUTTON_W * 3.0, screen.top()), vec2(BUTTON_W * 3.0, BAR_H));
        let from = if matches!(self.screen, crate::app::Screen::Main) { screen.left() + 250.0 } else { screen.left() };
        let strip = Rect::from_min_max(pos2(from, screen.top()), pos2(buttons.left(), screen.top() + BAR_H));
        egui::Area::new(egui::Id::unique("window-chrome"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_clip_rect(screen);
                self.window_drag(ui, strip, maximized);
                ui.scope_builder(egui::UiBuilder::new().max_rect(buttons).layout(egui::Layout::left_to_right(egui::Align::Min)), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if caption_button(ui, Glyph::Minimize, "Свернуть").clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    }
                    let (glyph, tip) = if maximized { (Glyph::Restore, "Восстановить") } else { (Glyph::Maximize, "Развернуть") };
                    if caption_button(ui, glyph, tip).clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                    }
                    if caption_button(ui, Glyph::Close, "Закрыть").clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                });
            });
    }

    /// Область, за которую окно таскается мышью.
    pub(crate) fn window_drag(&mut self, ui: &mut Ui, rect: Rect, maximized: bool) {
        let response = ui.interact(rect, ui.scope_id().with(("window-drag", rect.min.x as i32)), Sense::click_and_drag());
        if response.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        } else if response.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    /// Невидимые рамки по краям окна: курсор меняется, перетаскивание растягивает окно.
    pub(crate) fn window_edges(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true)) {
            return;
        }
        let screen = ctx.content_rect();
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
        let (left, right) = (pos.x - screen.left() < EDGE, screen.right() - pos.x < EDGE);
        let (top, bottom) = (pos.y - screen.top() < EDGE, screen.bottom() - pos.y < EDGE);
        let (direction, cursor) = match (left, right, top, bottom) {
            (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
            (_, true, true, _) => (ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
            (true, _, _, true) => (ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
            (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
            (true, ..) => (ResizeDirection::West, CursorIcon::ResizeHorizontal),
            (_, true, ..) => (ResizeDirection::East, CursorIcon::ResizeHorizontal),
            (_, _, true, _) => (ResizeDirection::North, CursorIcon::ResizeVertical),
            (.., true) => (ResizeDirection::South, CursorIcon::ResizeVertical),
            _ => return,
        };
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}
