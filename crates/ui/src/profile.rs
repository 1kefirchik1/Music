//! Профиль: баннер и аватарка (фото или GIF), выбор стиля, значки.

use std::path::PathBuf;

use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui};

use crate::app::{Action, Msg, NotaApp};
use crate::media::{self, cover_uv, crop_uv, Crop, Decoded, Kind, Media, MAX_ZOOM};
use crate::theme::{self, Style};
use crate::{icons, widgets};

pub(crate) enum Slot {
    Empty,
    Loading,
    Ready(Media),
}

impl Slot {
    pub fn media(&self) -> Option<&Media> {
        match self {
            Slot::Ready(m) => Some(m),
            _ => None,
        }
    }
}

pub(crate) struct ProfileState {
    pub avatar: Slot,
    pub banner: Slot,
    pub background: Slot,
    /// Раскрыто меню баннера.
    pub menu: bool,
    avatar_rect: Option<Rect>,
    banner_rect: Option<Rect>,
    /// Открыта ли палитра своей темы, два её цвета и выбранный из них.
    pub palette_open: bool,
    palette: [egui::ecolor::Hsva; 2],
    palette_slot: usize,
    /// Открытое окно выбора положения картинки.
    pub crop: Option<CropDialog>,
    /// Строка поиска смайликов.
    badge_query: String,
}

pub(crate) struct CropDialog {
    kind: Kind,
    /// Имя файла в папке профиля.
    name: String,
    /// Картинка только что выбрана и ещё не поставлена.
    pending: bool,
    crop: Crop,
    preview: Option<(egui::TextureHandle, f32)>,
    frame: u32,
    frames: u32,
    frozen: bool,
}

impl Default for ProfileState {
    fn default() -> Self {
        Self { avatar: Slot::Empty, banner: Slot::Empty, background: Slot::Empty, menu: false,
            avatar_rect: None,
            banner_rect: None,
            palette_open: false,
            palette: [egui::ecolor::Hsva::new(0.0, 0.0, 0.0, 1.0); 2],
            palette_slot: 0,
            crop: None,
            badge_query: String::new(),
        }
    }
}

impl ProfileState {
    fn slot(&mut self, kind: Kind) -> &mut Slot {
        match kind {
            Kind::Avatar => &mut self.avatar,
            Kind::Banner => &mut self.banner,
            Kind::Background => &mut self.background,
        }
    }
}

const BANNER_H: f32 = 190.0;
const AVATAR: f32 = 104.0;

impl NotaApp {
    /// Читает сохранённые аватарку и баннер при запуске.
    pub(crate) fn load_saved_profile(&mut self) {
        for (kind, name) in [
            (Kind::Avatar, self.settings.avatar.clone()),
            (Kind::Banner, self.settings.banner.clone()),
            (Kind::Background, self.settings.background.clone()),
        ] {
            let Some(name) = name else { continue };
            let crop = self.settings.crops[kind.index()];
            *self.profile.slot(kind) = Slot::Loading;
            let em = self.emitter();
            std::thread::spawn(move || {
                let result = media::load(kind, &name, crop).map(|d| (name, d));
                em.send(Msg::Media { kind, user: false, result });
            });
        }
    }

    /// Окно выбора файла (или подсказка, если система его не умеет).
    pub(crate) fn pick_media(&mut self, kind: Kind) {
        if !self.hooks.can_pick_image() {
            self.toast("Перетащите файл в окно программы прямо на аватар или баннер", false);
            return;
        }
        let em = self.emitter();
        self.hooks.pick_image(Box::new(move |path| em.send(Msg::Picked(kind, path))));
    }

    /// Копирует и читает выбранный файл на отдельном потоке.
    pub(crate) fn import_media(&mut self, kind: Kind, path: PathBuf) {
        // Пока читается новая картинка, старая остаётся на экране.
        if matches!(self.profile.slot(kind), Slot::Empty) {
            *self.profile.slot(kind) = Slot::Loading;
        }
        let em = self.emitter();
        std::thread::spawn(move || {
            let result = media::import(kind, &path).and_then(|name| media::load(kind, &name, Crop::default()).map(|d| (name, d)));
            em.send(Msg::Media { kind, user: true, result });
        });
    }

    pub(crate) fn on_media(&mut self, kind: Kind, user: bool, result: Result<(String, Decoded), String>) {
        match result {
            Ok((name, decoded)) => {
                if user {
                    // Картинка пока только выбрана: ставится после «Готово», «Отмена» её сбросит.
                    if matches!(self.profile.slot(kind), Slot::Loading) {
                        *self.profile.slot(kind) = Slot::Empty;
                    }
                    self.open_crop(kind, name, true, Crop::default());
                } else {
                    let media = Media::new(&self.ctx, kind, decoded);
                    *self.profile.slot(kind) = Slot::Ready(media);
                }
            }
            Err(text) => {
                tracing::warn!("картинка профиля: {text}");
                if user {
                    self.toast(format!("Не получилось поставить картинку: {text}"), true);
                }
                if matches!(self.profile.slot(kind), Slot::Loading) {
                    *self.profile.slot(kind) = Slot::Empty;
                }
            }
        }
    }

    /// Положение уже поставленной картинки.
    pub(crate) fn edit_media(&mut self, kind: Kind) {
        if let Some(name) = self.saved_name(kind).clone() {
            let crop = self.settings.crops[kind.index()];
            self.open_crop(kind, name, false, crop);
        }
    }

    /// Открывает окно, где можно сдвинуть и приблизить картинку.
    pub(crate) fn open_crop(&mut self, kind: Kind, name: String, pending: bool, crop: Crop) {
        self.profile.crop = Some(CropDialog { kind, name: name.clone(), pending, crop, preview: None, frame: crop.frame.unwrap_or(0), frames: 0, frozen: crop.frame.is_some() });
        let em = self.emitter();
        let frame = crop.frame.unwrap_or(0);
        std::thread::spawn(move || em.send(Msg::CropPreview(kind, media::preview(&name, frame, true))));
    }

    pub(crate) fn on_crop_preview(&mut self, kind: Kind, result: Result<media::Preview, String>) {
        let Some(dialog) = self.profile.crop.as_mut().filter(|d| d.kind == kind) else { return };
        match result {
            Ok(media::Preview { size, rgba, frames }) => {
                if frames > 0 {
                    dialog.frames = frames;
                }
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                let tex = self.ctx.load_texture("crop-preview", image, egui::TextureOptions::LINEAR);
                dialog.preview = Some((tex, size[0] as f32 / size[1] as f32));
            }
            Err(text) => {
                tracing::warn!("предпросмотр: {text}");
                self.profile.crop = None;
            }
        }
    }

    /// Окно «Положение картинки»: тянуть мышью, колесо или ползунок меняют увеличение.
    pub(crate) fn draw_crop_dialog(&mut self, ctx: &egui::Context) {
        use egui::{Frame, Margin};
        let Some(dialog) = self.profile.crop.as_mut() else { return };
        let kind = dialog.kind;
        let (mut apply, mut cancel) = (false, false);
        let mut reload_frame = None;
        egui::Window::new("crop-dialog")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(
                Frame::new()
                    .fill(theme::card().to_opaque())
                    .stroke(Stroke::new(1.0, theme::overlay(30)))
                    .corner_radius(theme::r(14.0) as u8)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                let title = match kind {
                    Kind::Avatar => "Положение аватара",
                    Kind::Banner => "Положение баннера",
                    Kind::Background => "Положение фона",
                };
                ui.set_width(480.0);
                ui.label(RichText::new(title).size(18.0).color(theme::text()));
                ui.label(RichText::new("Тяните картинку мышью, колесом или ползунком меняйте размер.").size(13.0).color(theme::text_weak()));
                ui.add_space(10.0);
                let width = if kind == Kind::Avatar { 280.0 } else { 480.0 };
                let size = vec2(width, width / kind.aspect());
                let (outer, _) = ui.allocate_exact_size(vec2(480.0, size.y), Sense::hover());
                let frame = Rect::from_center_size(outer.center(), size);
                let r = ui.interact(frame, ui.scope_id().with("crop-drag"), Sense::click_and_drag());
                ui.painter().rect_filled(frame, theme::r(10.0), theme::hover());
                if let Some((tex, aspect)) = &dialog.preview {
                    let uv = crop_uv(*aspect, kind.aspect(), dialog.crop);
                    if r.dragged() {
                        let d = r.drag_delta();
                        let (free_x, free_y) = (1.0 - uv.width(), 1.0 - uv.height());
                        if free_x > 1e-4 {
                            dialog.crop.x = (dialog.crop.x - d.x / frame.width() * uv.width() / free_x).clamp(0.0, 1.0);
                        }
                        if free_y > 1e-4 {
                            dialog.crop.y = (dialog.crop.y - d.y / frame.height() * uv.height() / free_y).clamp(0.0, 1.0);
                        }
                    }
                    if r.hovered() {
                        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                        if scroll != 0.0 {
                            dialog.crop.zoom = (dialog.crop.zoom * (1.0 + scroll * 0.002)).clamp(1.0, MAX_ZOOM);
                            ui.input_mut(|i| i.smooth_scroll_delta = vec2(0.0, 0.0));
                        }
                        ui.ctx().set_cursor_icon(if r.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
                    }
                    let uv = crop_uv(*aspect, kind.aspect(), dialog.crop);
                    ui.painter().add(egui::Shape::image(tex.id(), frame, uv, Color32::WHITE));
                } else {
                    ui.painter().text(frame.center(), Align2::CENTER_CENTER, "Загрузка…", FontId::proportional(14.0), theme::text_weak());
                }
                if kind == Kind::Avatar {
                    ui.painter().circle_stroke(frame.center(), frame.width() / 2.0 - 1.0, Stroke::new(1.5, Color32::from_white_alpha(170)));
                }
                ui.painter().rect_stroke(frame, theme::r(10.0), Stroke::new(1.0, theme::overlay(40)), StrokeKind::Inside);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Размер  ").color(theme::text_weak()));
                    widgets::bar_slider(ui, 360.0, &mut dialog.crop.zoom, 1.0, MAX_ZOOM);
                });
                if dialog.frames > 1 {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Кадр     ").color(theme::text_weak()));
                        let mut frame = dialog.frame as f32;
                        let (changed, released) = widgets::bar_slider(ui, 360.0, &mut frame, 0.0, (dialog.frames - 1) as f32);
                        if changed {
                            dialog.frame = frame.round() as u32;
                        }
                        if released {
                            reload_frame = Some(dialog.frame);
                        }
                        ui.label(RichText::new(format!("{}/{}", dialog.frame + 1, dialog.frames)).color(theme::text_faint()));
                    });
                    ui.checkbox(&mut dialog.frozen, "Остановить GIF на этом кадре");
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if widgets::pill(ui, "Готово", true).clicked() {
                        apply = true;
                    }
                    if widgets::pill(ui, "По центру", false).clicked() {
                        dialog.crop = Crop::default();
                    }
                    if widgets::pill(ui, "Отмена", false).clicked() {
                        cancel = true;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if let (Some(frame), Some(name)) = (reload_frame, self.profile.crop.as_ref().map(|d| d.name.clone())) {
            let em = self.emitter();
            std::thread::spawn(move || em.send(Msg::CropPreview(kind, media::preview(&name, frame, false))));
        }
        let Some(dialog) = self.profile.crop.as_mut() else { return };
        if apply {
            let mut crop = dialog.crop;
            crop.frame = dialog.frozen.then_some(dialog.frame);
            let (name, pending) = (dialog.name.clone(), dialog.pending);
            self.profile.crop = None;
            let name = if pending {
                match media::commit_pending(kind, &name) {
                    Ok(name) => name,
                    Err(text) => {
                        self.toast(format!("Не получилось поставить картинку: {text}"), true);
                        return;
                    }
                }
            } else {
                name
            };
            *self.saved_name(kind) = Some(name);
            self.settings.crops[kind.index()] = crop;
            self.settings_dirty();
            self.reload_media(kind, crop);
        } else if cancel {
            if dialog.pending {
                media::discard_pending(kind);
            }
            self.profile.crop = None;
        }
    }

    /// Перечитывает картинку с новым положением.
    fn reload_media(&mut self, kind: Kind, crop: Crop) {
        let Some(name) = self.saved_name(kind).clone() else { return };
        let em = self.emitter();
        std::thread::spawn(move || {
            let result = media::load(kind, &name, crop).map(|d| (name, d));
            em.send(Msg::Media { kind, user: false, result });
        });
    }

    pub(crate) fn clear_media(&mut self, kind: Kind) {
        media::remove_files(kind);
        *self.profile.slot(kind) = Slot::Empty;
        *self.saved_name(kind) = None;
        self.settings_dirty();
    }

    fn saved_name(&mut self, kind: Kind) -> &mut Option<String> {
        match kind {
            Kind::Avatar => &mut self.settings.avatar,
            Kind::Banner => &mut self.settings.banner,
            Kind::Background => &mut self.settings.background,
        }
    }

    /// Свой фон окна: включает полупрозрачность панелей, рисует картинку под всем.
    pub(crate) fn paint_wallpaper(&mut self, ui: &mut Ui) {
        let on = self.profile.background.media().is_some() && matches!(self.screen, crate::app::Screen::Main);
        let key = (on, (self.settings.panel_opacity * 255.0) as u8);
        if key != self.wallpaper_key {
            self.wallpaper_key = key;
            if theme::set_wallpaper(on, self.settings.panel_opacity) {
                theme::apply(ui.ctx());
            }
        }
        if !on {
            return;
        }
        let ctx = ui.ctx().clone();
        let animate = self.settings.bg_anim;
        let Slot::Ready(media) = &mut self.profile.background else { return };
        let id = if animate { media.current(&ctx, Kind::Background) } else { media.still_id() };
        let rect = ui.max_rect();
        let uv = cover_uv(media.aspect(), rect.width() / rect.height().max(1.0));
        egui::Image::new((id, rect.size())).uv(uv).paint_at(ui, rect);
        let dim = (self.settings.bg_dim * 255.0) as u8;
        if dim > 0 {
            ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha(dim));
        }
    }

    /// Файлы, брошенные на окно: на аватар — аватарка, на баннер — баннер.
    pub(crate) fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let Some(path) = dropped.into_iter().find_map(|f| Some(f.path()).filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf())) else { return };
        if matches!(self.view, crate::app::View::Transfer) {
            self.transfer_read(path);
            return;
        }
        if !matches!(self.view, crate::app::View::Profile) {
            self.toast("Откройте «Профиль» и бросьте файл на аватар, баннер или просто в окно — это будет фон", false);
            return;
        }
        let pointer = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.latest_pos()));
        let over = |rect: Option<Rect>| matches!((pointer, rect), (Some(p), Some(r)) if r.contains(p));
        let kind = if over(self.profile.avatar_rect) {
            Kind::Avatar
        } else if over(self.profile.banner_rect) {
            Kind::Banner
        } else {
            Kind::Background
        };
        self.import_media(kind, path);
    }

    /// Подсвечивает места, куда можно бросить файл, пока он над окном.
    pub(crate) fn paint_drop_hint(&self, ctx: &egui::Context) {
        if !matches!(self.view, crate::app::View::Profile) || ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        #[allow(deprecated)]
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop-hint")));
        for (rect, text) in [(self.profile.banner_rect, "Баннер"), (self.profile.avatar_rect, "Аватар")] {
            if let Some(rect) = rect {
                let radius = if text == "Аватар" { rect.width() / 2.0 } else { theme::r(16.0) };
                painter.rect_filled(rect, radius, Color32::from_black_alpha(120));
                painter.rect_stroke(rect, radius, Stroke::new(2.0, theme::accent()), StrokeKind::Inside);
                painter.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(15.0), Color32::WHITE);
            }
        }
    }

    pub(crate) fn park_profile(&mut self) {
        if let Slot::Ready(m) = &mut self.profile.avatar {
            m.park();
        }
        if let Slot::Ready(m) = &mut self.profile.banner {
            m.park();
        }
        self.profile.menu = false;
    }

    // ---- страница ----

    pub(crate) fn view_profile(&mut self, ui: &mut Ui) {
        let account = self.account.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            crate::views::page_margin(ui, |ui| {
                // Отступ сверху: баннер не должен уходить под кнопки окна.
                ui.add_space(16.0);
                let width = ui.available_width();
                // Баннер.
                let (banner, _) = ui.allocate_exact_size(vec2(width, BANNER_H), Sense::hover());
                self.profile.banner_rect = Some(banner);
                self.paint_banner(ui, banner);
                self.banner_controls(ui, banner);

                // Аватарка наполовину заходит на баннер.
                let avatar = Rect::from_min_size(pos2(banner.left() + 24.0, banner.bottom() - AVATAR * 0.55), vec2(AVATAR, AVATAR));
                self.profile.avatar_rect = Some(avatar);
                self.paint_avatar(ui, avatar, account.as_ref().map(|a| a.login.as_str()).unwrap_or(""));

                // Имя справа от аватарки.
                let text_x = avatar.right() + 18.0;
                let name = account.as_ref().map_or("Гость", |a| a.login.as_str());
                let painter = ui.painter();
                let shown = if self.settings.badge.is_empty() { name.to_owned() } else { format!("{name} {}", self.settings.badge) };
                painter.text(pos2(text_x, banner.bottom() + 14.0), Align2::LEFT_TOP, shown, FontId::proportional(26.0), theme::text());
                let (plus, color) = match &account {
                    Some(a) if a.has_plus => ("Подписка Плюс", theme::accent()),
                    Some(_) => ("Без подписки: отрывки", theme::warn()),
                    None => ("", theme::text_weak()),
                };
                painter.text(pos2(text_x, banner.bottom() + 48.0), Align2::LEFT_TOP, plus, FontId::proportional(13.5), color);

                ui.add_space(AVATAR * 0.45 + 14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if widgets::pill(ui, "Сменить аватар", false).clicked() {
                        self.actions.push(Action::PickImage(Kind::Avatar));
                    }
                    if self.profile.avatar.media().is_some() && widgets::pill(ui, "Положение", false).clicked() {
                        self.actions.push(Action::EditImage(Kind::Avatar));
                    }
                    if self.profile.avatar.media().is_some() && widgets::pill(ui, "Убрать аватар", false).clicked() {
                        self.actions.push(Action::ClearImage(Kind::Avatar));
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Фото или GIF до 20 МБ. Бросьте файл на аватар или баннер, а в любое другое место окна — это будет фон.")
                        .size(12.5)
                        .color(theme::text_faint()),
                );

                ui.add_space(26.0);
                self.badge_section(ui);
                ui.add_space(24.0);
                self.integrations_section(ui);
                ui.add_space(24.0);
                self.app_icon_section(ui);
                ui.add_space(24.0);
                self.style_section(ui);
                ui.add_space(24.0);
                self.background_section(ui);
                ui.add_space(24.0);
            });
        });
    }

    fn paint_banner(&mut self, ui: &mut Ui, rect: Rect) {
        let radius = theme::r(18.0);
        let ctx = ui.ctx().clone();
        let texture = match &mut self.profile.banner {
            Slot::Ready(m) => Some((m.current(&ctx, Kind::Banner), m.aspect())),
            _ => None,
        };
        let has_image = texture.is_some();
        let painter = ui.painter();
        match texture {
            Some((id, aspect)) => {
                let uv = cover_uv(aspect, rect.width() / rect.height());
                egui::Image::new((id, rect.size()))
                    .uv(uv)
                    .corner_radius(radius)
                    .paint_at(ui, rect);
            }
            None => {
                // Без картинки — заливка из цветов стиля и несколько волн.
                let (a, b) = (theme::accent(), theme::solid_bg());
                let mix = |x: u8, y: u8| (x as f32 * 0.5 + y as f32 * 0.5) as u8;
                painter.rect_filled(rect, radius, Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b())));
                let clipped = ui.painter_at(rect);
                for layer in 0..4u8 {
                    let k = f32::from(layer);
                    let points: Vec<_> = (0..=48)
                        .map(|i| {
                            let u = i as f32 / 48.0;
                            pos2(rect.left() + rect.width() * u, rect.center().y - 14.0 + k * 20.0 + (u * 9.0 + k * 1.7).sin() * 9.0)
                        })
                        .collect();
                    clipped.add(egui::Shape::line(points, Stroke::new(2.2, theme::on_accent().gamma_multiply(0.22 - k * 0.04))));
                }
            }
        }
        if has_image {
            // Тонкая рамка поверх картинки.
            painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::overlay(20)), StrokeKind::Inside);
        }
    }

    fn banner_controls(&mut self, ui: &mut Ui, banner: Rect) {
        let size = 34.0;
        let button = Rect::from_min_size(pos2(banner.right() - size - 12.0, banner.top() + 12.0), vec2(size, size));
        let response = ui.interact(button, ui.scope_id().with("banner-menu"), Sense::click());
        ui.painter().circle_filled(button.center(), size / 2.0, Color32::from_black_alpha(if response.hovered() { 170 } else { 120 }));
        icons::more(ui.painter(), button.center(), 18.0, Color32::WHITE);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.profile.menu = !self.profile.menu;
        }
        if !self.profile.menu {
            return;
        }
        // Действия выезжают слева от кнопки.
        let has_banner = self.profile.banner.media().is_some();
        let mut right = button.left() - 8.0;
        let items: Vec<(&str, Action)> = if has_banner {
            vec![("Убрать баннер", Action::ClearImage(Kind::Banner)), ("Положение", Action::EditImage(Kind::Banner)), ("Выбрать фото или GIF…", Action::PickImage(Kind::Banner))]
        } else {
            vec![("Выбрать фото или GIF…", Action::PickImage(Kind::Banner))]
        };
        for (label, action) in items {
            let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(14.0), Color32::WHITE);
            let rect = Rect::from_min_size(pos2(right - galley.size().x - 28.0, button.top()), vec2(galley.size().x + 28.0, size));
            let r = ui.interact(rect, ui.scope_id().with(label), Sense::click());
            ui.painter().rect_filled(rect, size / 2.0, Color32::from_black_alpha(if r.hovered() { 190 } else { 140 }));
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.actions.push(action);
                self.profile.menu = false;
            }
            right = rect.left() - 8.0;
        }
    }

    fn paint_avatar(&mut self, ui: &mut Ui, rect: Rect, login: &str) {
        let ctx = ui.ctx().clone();
        let response = ui.interact(rect, ui.scope_id().with("avatar"), Sense::click());
        let texture = match &mut self.profile.avatar {
            Slot::Ready(m) => Some((m.current(&ctx, Kind::Avatar), m.aspect())),
            _ => None,
        };
        let painter = ui.painter();
        // Кольцо цвета страницы отделяет аватарку от баннера.
        painter.circle_filled(rect.center(), rect.width() / 2.0 + 5.0, theme::solid_bg());
        match texture {
            Some((id, aspect)) => {
                egui::Image::new((id, rect.size()))
                    .uv(cover_uv(aspect, 1.0))
                    .corner_radius(CornerRadius::same((rect.width() / 2.0) as u8))
                    .paint_at(ui, rect);
            }
            None => {
                painter.circle_filled(rect.center(), rect.width() / 2.0, theme::accent_dark());
                let initial = login.chars().next().map(|c| c.to_uppercase().to_string());
                match initial {
                    Some(letter) => {
                        painter.text(rect.center(), Align2::CENTER_CENTER, letter, FontId::proportional(44.0), theme::on_accent());
                    }
                    None => icons::profile(painter, rect.center(), 48.0, theme::on_accent()),
                }
            }
        }
        if response.hovered() {
            painter.circle_filled(rect.center(), rect.width() / 2.0, Color32::from_black_alpha(110));
            painter.text(rect.center(), Align2::CENTER_CENTER, "Сменить", FontId::proportional(14.0), Color32::WHITE);
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.actions.push(Action::PickImage(Kind::Avatar));
        }
    }

    fn background_section(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Фон окна").size(20.0).color(theme::text()));
        ui.add_space(6.0);
        let has = self.profile.background.media().is_some();
        let animated = self.profile.background.media().is_some_and(Media::animated);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if widgets::pill(ui, if has { "Сменить фон…" } else { "Выбрать фото или GIF…" }, true).clicked() {
                self.actions.push(Action::PickImage(Kind::Background));
            }
            if has && widgets::pill(ui, "Положение", false).clicked() {
                self.actions.push(Action::EditImage(Kind::Background));
            }
            if has && widgets::pill(ui, "Убрать фон", false).clicked() {
                self.actions.push(Action::ClearImage(Kind::Background));
            }
        });
        ui.add_space(8.0);
        if !has {
            ui.label(
                RichText::new("С фоном панели становятся полупрозрачными, а сквозь них видна картинка.")
                    .size(13.0)
                    .color(theme::text_weak()),
            );
            return;
        }
        let mut changed = false;
        ui.spacing_mut().slider_width = 280.0;
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(190.0, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new("Прозрачность панелей").color(theme::text_weak()));
            });
            let mut transparency = 1.0 - self.settings.panel_opacity;
            if ui.add(egui::Slider::new(&mut transparency, 0.0..=0.75).show_value(false)).changed() {
                self.settings.panel_opacity = 1.0 - transparency;
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(190.0, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new("Затемнение фона").color(theme::text_weak()));
            });
            if ui.add(egui::Slider::new(&mut self.settings.bg_dim, 0.0..=0.85).show_value(false)).changed() {
                changed = true;
            }
        });
        if animated && ui.checkbox(&mut self.settings.bg_anim, "Анимировать GIF на фоне").changed() {
            changed = true;
        }
        if animated || self.profile.avatar.media().is_some_and(Media::animated) || self.profile.banner.media().is_some_and(Media::animated) {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Скорость GIF").color(theme::text_weak()));
                let mut speed = self.settings.gif_speed;
                let (moved, _) = widgets::bar_slider(ui, 240.0, &mut speed, 0.25, 3.0);
                if moved {
                    self.settings.gif_speed = (speed * 20.0).round() / 20.0;
                    changed = true;
                }
                ui.label(RichText::new(format!("×{:.2}", self.settings.gif_speed)).color(theme::text_faint()));
            });
        }
        if animated {
            ui.label(
                RichText::new("Анимированный фон заметно грузит процессор: на слабом компьютере лучше отключить.")
                    .size(12.5)
                    .color(theme::text_faint()),
            );
        }
        if changed {
            self.settings_dirty();
            self.ctx.request_repaint();
        }
    }

    /// Смайлик рядом с ником: показывается в меню слева и на этой странице.
    fn badge_section(&mut self, ui: &mut Ui) {
        use crate::badges::{ANIME, SYMBOLS};
        ui.label(RichText::new("Смайлик рядом с ником").size(20.0).color(theme::text()));
        ui.add_space(8.0);
        let none = self.settings.badge.is_empty();
        if widgets::chip(ui, "Без смайлика", none).clicked() && !none {
            self.settings.badge.clear();
            self.settings_dirty();
        }
        ui.add_space(8.0);
        let mut pick: Option<&str> = None;
        let mut grid = |ui: &mut Ui, items: &[(&'static str, &'static str)], current: &str| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for (badge, name) in items {
                    let selected = current == *badge;
                    let (rect, response) = ui.allocate_exact_size(vec2(40.0, 34.0), Sense::click());
                    let fill = if selected {
                        theme::button()
                    } else if response.hovered() {
                        theme::hover()
                    } else {
                        theme::card()
                    };
                    ui.painter().rect_filled(rect, theme::r(17.0), fill);
                    let color = if selected { theme::on_button() } else { theme::text() };
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, *badge, FontId::proportional(18.0), color);
                    if response.on_hover_text(*name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !selected {
                        pick = Some(badge);
                    }
                }
            });
        };
        let current = self.settings.badge.clone();
        ui.add(
            egui::TextEdit::singleline(&mut self.profile.badge_query)
                .hint_text("Поиск: название аниме по-русски, по-английски или сокращение")
                .desired_width(420.0),
        );
        ui.add_space(8.0);
        let query = self.profile.badge_query.clone();
        if query.trim().is_empty() {
            let shown: Vec<(&str, &str)> = ANIME.iter().map(|&(e, n, _)| (e, n)).collect();
            egui::CollapsingHeader::new(RichText::new(format!("Аниме ({})", ANIME.len())).size(15.0).color(theme::text()))
                .id_salt("badges-anime")
                .default_open(true)
                .show(ui, |ui| grid(ui, &shown, &current));
            egui::CollapsingHeader::new(RichText::new(format!("Знаки и символы ({})", SYMBOLS.len())).size(15.0).color(theme::text()))
                .id_salt("badges-symbols")
                .show(ui, |ui| grid(ui, &SYMBOLS, &current));
        } else {
            let found: Vec<(&str, &str)> = ANIME.iter().filter(|&&(_, n, a)| crate::badges::matches(n, a, &query)).map(|&(e, n, _)| (e, n)).collect();
            if found.is_empty() {
                ui.label(RichText::new("Ничего не найдено").color(theme::text_weak()));
            } else {
                grid(ui, &found, &current);
            }
        }
        if let Some(badge) = pick {
            self.settings.badge = badge.to_owned();
            self.settings_dirty();
        }
    }

    /// Свой значок приложения.
    fn app_icon_section(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Значок приложения").size(20.0).color(theme::text()));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            let id = ui.scope_id().with(("app-icon-preview", crate::appicon::generation()));
            let texture = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
                let image = egui::ColorImage::from_rgba_unmultiplied([128, 128], &crate::logo_rgba(128));
                let handle = ui.ctx().load_texture("app-icon-preview", image, egui::TextureOptions::LINEAR);
                ui.ctx().data_mut(|d| d.insert_temp(id, handle.clone()));
                handle
            });
            ui.painter().image(texture.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            ui.add_space(8.0);
            if widgets::pill(ui, "Выбрать картинку…", true).clicked() {
                if self.hooks.can_pick_image() {
                    let em = self.emitter();
                    self.hooks.pick_image(Box::new(move |path| em.send(Msg::IconPicked(path))));
                } else {
                    self.toast("Выбор файла доступен только в Windows-версии", false);
                }
            }
            if crate::appicon::is_custom() && widgets::pill(ui, "Вернуть стандартный", false).clicked() {
                crate::appicon::reset();
                self.apply_app_icon();
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("Любое фото или рисунок: из центра вырежется квадрат со скруглёнными углами. Меняется значок окна, панели задач, трея и боковой панели. Файл nota.exe и ярлыки на рабочем столе остаются с обычным значком.")
                .size(12.5)
                .color(theme::text_faint()),
        );
    }

    /// Глобальные клавиши: выключаются галочкой.
    fn integrations_section(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Глобальные клавиши").size(20.0).color(theme::text()));
        ui.add_space(8.0);
        let mut changed = false;
        let mut hotkeys = self.settings.hotkeys;
        if ui.checkbox(&mut hotkeys, "Глобальные клавиши (работают, даже когда окно свёрнуто)").changed() {
            self.settings.hotkeys = hotkeys;
            changed = true;
        }
        ui.label(
            RichText::new("Ctrl+Alt+Пробел — пауза, Ctrl+Alt+← / → — трек назад и вперёд, Ctrl+Alt+↑ / ↓ — громкость, Ctrl+Alt+N — показать или спрятать окно.")
                .size(12.5)
                .color(theme::text_faint()),
        );
        if changed {
            self.apply_system();
            self.settings_dirty();
        }
    }

    /// Свои цвета: готовые сочетания и четыре цвета вручную.
    /// Палитра: два цвета выбираются кругом оттенков, а программа сама скрещивает их в четыре темы.
    fn palette_editor(&mut self, ui: &mut Ui) {
        let c = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
        let label = if self.profile.palette_open { "Закрыть палитру" } else { "Открыть палитру" };
        if widgets::chip(ui, label, self.profile.palette_open).clicked() {
            self.profile.palette_open = !self.profile.palette_open;
            if self.profile.palette_open {
                self.profile.palette = [
                    egui::ecolor::Hsva::from_srgb(self.settings.mix_a),
                    egui::ecolor::Hsva::from_srgb(self.settings.mix_b),
                ];
            }
        }
        if !self.profile.palette_open {
            ui.add_space(10.0);
            return;
        }
        ui.add_space(8.0);
        let mut apply = false;
        egui::Frame::new().fill(theme::card()).corner_radius(theme::r(14.0)).inner_margin(14.0).show(ui, |ui| {
            ui.label(RichText::new("Выбери два цвета. Программа сама скрестит их в готовую тему.").size(13.5).color(theme::text_weak()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for slot in 0..2 {
                    let rgb = self.profile.palette[slot].to_srgb();
                    let (rect, response) = ui.allocate_exact_size(vec2(96.0, 44.0), Sense::click());
                    ui.painter().rect_filled(rect, theme::r(12.0), c(rgb));
                    let picked = self.profile.palette_slot == slot;
                    let ring = if picked { Stroke::new(2.0, theme::accent()) } else { Stroke::new(1.0, theme::overlay(30)) };
                    ui.painter().rect_stroke(rect.expand(2.0), theme::r(14.0), ring, StrokeKind::Outside);
                    let ink = if theme::is_light_rgb(rgb) { Color32::from_rgb(0x1B, 0x1B, 0x22) } else { Color32::WHITE };
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("Цвет {}", slot + 1), FontId::proportional(14.0), ink);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.profile.palette_slot = slot;
                    }
                }
            });
            ui.add_space(10.0);
            let slot = self.profile.palette_slot;
            ui.spacing_mut().slider_width = 280.0;
            if egui::color_picker::color_picker_hsva_2d(ui, &mut self.profile.palette[slot], egui::color_picker::Alpha::Opaque) {
                self.settings.mix_a = self.profile.palette[0].to_srgb();
                self.settings.mix_b = self.profile.palette[1].to_srgb();
                apply = true;
            }
            ui.add_space(12.0);
            ui.label(RichText::new("Что получилось").size(14.0).color(theme::text_weak()));
            ui.add_space(4.0);
            let crossed = theme::cross(self.settings.mix_a, self.settings.mix_b);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                for (index, (bg, accent)) in crossed.into_iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(vec2(112.0, 58.0), Sense::click());
                    let picked = usize::from(self.settings.mix_mode) == index;
                    let stroke = if picked { Stroke::new(2.0, theme::accent()) } else { Stroke::new(1.0, theme::overlay(24)) };
                    ui.painter().rect_filled(rect, theme::r(12.0), c(bg));
                    ui.painter().rect_stroke(rect, theme::r(12.0), stroke, StrokeKind::Inside);
                    ui.painter().circle_filled(pos2(rect.left() + 20.0, rect.top() + 20.0), 9.0, c(accent));
                    let ink = if theme::is_light_rgb(bg) { Color32::from_rgb(0x1B, 0x1B, 0x22) } else { Color32::from_rgb(0xF2, 0xF2, 0xF6) };
                    ui.painter().text(pos2(rect.left() + 12.0, rect.bottom() - 14.0), Align2::LEFT_CENTER, theme::CROSS_NAMES[index], FontId::proportional(13.5), ink);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.settings.mix_mode = index as u8;
                        apply = true;
                    }
                }
            });
        });
        if apply {
            let (bg, accent) = theme::cross(self.settings.mix_a, self.settings.mix_b)[usize::from(self.settings.mix_mode).min(3)];
            self.settings.custom_bg = bg;
            self.settings.custom_accent = accent;
            self.settings.custom_panel = None;
            self.settings.custom_text = None;
        }
        ui.add_space(12.0);
    }

    fn custom_editor(&mut self, ui: &mut Ui) {
        let before = self.settings.custom_theme();
        self.palette_editor(ui);
        ui.label(RichText::new("Готовые сочетания").size(14.0).color(theme::text_weak()));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (name, bg, accent) in theme::COMBOS {
                let (rect, response) = ui.allocate_exact_size(vec2(112.0, 34.0), Sense::click());
                let picked = self.settings.custom_bg == bg && self.settings.custom_accent == accent;
                let stroke = if picked { Stroke::new(1.5, theme::accent()) } else { Stroke::new(1.0, theme::overlay(24)) };
                let c = |v: [u8; 3]| Color32::from_rgb(v[0], v[1], v[2]);
                ui.painter().rect_filled(rect, theme::r(17.0), c(bg));
                ui.painter().rect_stroke(rect, theme::r(17.0), stroke, egui::StrokeKind::Inside);
                ui.painter().circle_filled(pos2(rect.left() + 18.0, rect.center().y), 7.0, c(accent));
                let text_color = if theme::is_light_rgb(bg) { Color32::from_rgb(0x1B, 0x1B, 0x22) } else { Color32::from_rgb(0xF2, 0xF2, 0xF6) };
                ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(14.0), text_color);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.settings.custom_bg = bg;
                    self.settings.custom_accent = accent;
                }
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new("Свои цвета").size(14.0).color(theme::text_weak()));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
            ui.label(RichText::new("Фон").color(theme::text_weak()));
            ui.color_edit_button_srgb(&mut self.settings.custom_bg);
            ui.label(RichText::new("Акцент").color(theme::text_weak()));
            ui.color_edit_button_srgb(&mut self.settings.custom_accent);
        });
        ui.add_space(4.0);
        for (label, slot) in [("Свой цвет панелей", 0), ("Свой цвет текста", 1)] {
            let fallback = if slot == 0 { self.settings.custom_bg } else { [0xF2, 0xF2, 0xF6] };
            let value = if slot == 0 { &mut self.settings.custom_panel } else { &mut self.settings.custom_text };
            ui.horizontal(|ui| {
                let mut on = value.is_some();
                if ui.checkbox(&mut on, label).changed() {
                    *value = on.then_some(fallback);
                }
                if let Some(color) = value.as_mut() {
                    ui.color_edit_button_srgb(color);
                }
            });
        }
        ui.label(RichText::new("Если панели или текст не заданы, они подбираются сами из фона и акцента.").size(12.5).color(theme::text_faint()));
        ui.add_space(8.0);
        let after = self.settings.custom_theme();
        if after != before {
            if theme::set_custom(after) {
                theme::apply(ui.ctx());
            }
            self.settings_dirty();
        }
    }

    fn style_section(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(22.0, 26.0), Sense::hover());
            icons::settings(ui.painter(), rect.center(), 18.0, theme::text_weak());
            ui.label(RichText::new("Оформление").size(20.0).color(theme::text()));
        });
        ui.add_space(8.0);
        let current = theme::style();
        let width = ui.available_width();
        let gap = 12.0;
        let per_row = ((width + gap) / (190.0 + gap)).floor().max(1.0) as usize;
        let card_w = (width - gap * (per_row as f32 - 1.0)) / per_row as f32;
        for row in Style::ALL.chunks(per_row) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for style in row {
                    let (rect, response) = ui.allocate_exact_size(vec2(card_w, 112.0), Sense::click());
                    paint_style_card(ui, rect, *style, *style == current, response.hovered());
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && *style != current {
                        self.actions.push(Action::SetStyle(*style));
                    }
                }
            });
            ui.add_space(gap - 8.0);
        }
        ui.add_space(8.0);
        if current == Style::Custom {
            self.custom_editor(ui);
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Метка «новый» у свежих треков").size(16.0).color(theme::text()));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (value, label) in [(1u8, "NEW"), (2, "На обложке"), (3, "Звёздочка"), (4, "Подпись"), (0, "Выключить")] {
                if widgets::pill(ui, label, self.settings.new_badge == value).clicked() {
                    self.settings.new_badge = value;
                    self.settings_dirty();
                }
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new("Время года").size(16.0).color(theme::text()));
        ui.label(RichText::new("Эффект поверх окна: снег, листья, лепестки или светлячки. Стиль оформления не меняется.").size(12.5).color(theme::text_faint()));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (value, label) in crate::season::NAMES {
                if widgets::pill(ui, label, self.settings.season == value).clicked() {
                    self.settings.season = value;
                    self.settings_dirty();
                }
            }
        });
        let mut cover = self.settings.cover_accent;
        if ui.checkbox(&mut cover, "Цвет акцента под обложку играющего трека").changed() {
            self.settings.cover_accent = cover;
            self.settings_dirty();
        }
        ui.add_space(8.0);
        let own = self.icons_found;
        let (_, set_name) = icons::set_for(current.id());
        let folder = format!("icons\\{}\\", current.id());
        ui.horizontal_wrapped(|ui| {
            let text = if own == 0 {
                format!("Значки: {set_name}. Свои — PNG в папке {folder} рядом с nota.exe.")
            } else {
                format!("Значки: свои {own} из {}, остальные — {set_name} ({folder}).", icons::NAMES.len())
            };
            ui.label(RichText::new(text).size(13.0).color(theme::text_weak()));
            if widgets::pill(ui, "Перечитать", false).clicked() {
                self.actions.push(Action::ReloadIcons);
            }
        });
    }
}

/// Карточка стиля: цвета палитры и маленький макет окна.
fn paint_style_card(ui: &Ui, rect: Rect, style: Style, selected: bool, hovered: bool) {
    let p = style.palette();
    let painter = ui.painter();
    let radius = theme::r(14.0);
    painter.rect_filled(rect, radius, theme::card());
    // Макет: боковая панель, список, плеер.
    let mock = Rect::from_min_max(rect.min + vec2(10.0, 10.0), pos2(rect.max.x - 10.0, rect.min.y + 66.0));
    painter.rect_filled(mock, 8.0, p.canvas);
    let gap = if p.floating { 3.0 } else { 0.0 };
    let side = Rect::from_min_max(mock.min + vec2(gap, gap), pos2(mock.left() + mock.width() * 0.28, mock.bottom() - 10.0 - gap));
    painter.rect_filled(side, if p.floating { 5.0 } else { 0.0 }, p.sidebar);
    let main = Rect::from_min_max(pos2(side.right() + gap, mock.top() + gap), pos2(mock.right() - gap, mock.bottom() - 10.0 - gap));
    painter.rect_filled(main, if p.floating { 5.0 } else { 0.0 }, p.bg);
    let bar = Rect::from_min_max(pos2(mock.left() + gap, mock.bottom() - 10.0), pos2(mock.right() - gap, mock.bottom() - gap));
    painter.rect_filled(bar, if p.floating { 3.0 } else { 0.0 }, p.bar);
    for i in 0..3 {
        let y = main.top() + 7.0 + i as f32 * 9.0;
        painter.rect_filled(Rect::from_min_max(pos2(main.left() + 6.0, y), pos2(main.right() - 6.0 - i as f32 * 10.0, y + 4.0)), 2.0, p.card);
    }
    painter.rect_filled(Rect::from_min_max(pos2(side.left() + 5.0, side.top() + 7.0), pos2(side.right() - 5.0, side.top() + 13.0)), 3.0, p.selected);
    painter.circle_filled(pos2(bar.center().x, bar.center().y), 2.5, p.accent);
    painter.rect_filled(Rect::from_min_max(pos2(main.left() + 6.0, main.bottom() - 7.0), pos2(main.left() + 6.0 + main.width() * 0.4, main.bottom() - 4.0)), 1.5, p.accent);

    painter.text(pos2(rect.left() + 14.0, rect.bottom() - 36.0), Align2::LEFT_TOP, style.label(), FontId::proportional(15.0), theme::text());
    painter.text(pos2(rect.left() + 14.0, rect.bottom() - 18.0), Align2::LEFT_TOP, style.note(), FontId::proportional(11.5), theme::text_faint());
    for (i, color) in [p.accent, p.bg, p.text].into_iter().enumerate() {
        let c = pos2(rect.right() - 16.0 - i as f32 * 14.0, rect.bottom() - 16.0);
        painter.circle_filled(c, 5.5, color);
        painter.circle_stroke(c, 5.5, Stroke::new(1.0, theme::overlay(40)));
    }
    let stroke = if selected {
        Stroke::new(2.0, theme::accent())
    } else if hovered {
        Stroke::new(1.0, theme::overlay(50))
    } else {
        Stroke::new(1.0, theme::overlay(16))
    };
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
}
