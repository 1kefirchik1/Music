//! Экраны: вход, боковая панель и разделы.

use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, FontId, Frame, Key, Layout, Margin, Painter, Pos2, Rect,
    Response, RichText, Sense, Stroke, Ui, UiBuilder,
};
use ym_api::{AlbumInfo, PlaylistInfo, Track};
use ym_player::Status;

use crate::app::{Action, Found, ListKey, Loadable, Login, NotaApp, Screen, SearchTab, View};
use crate::list::{self, ListCtx, ListMode};
use crate::{icons, theme, widgets, APP_NAME};

pub(crate) const PLAYER_H: f32 = 92.0;

/// Поля страницы раздела.
fn page<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .inner_margin(Margin { left: 28, right: 28, top: 22, bottom: 0 })
        .show(ui, add)
        .inner
}

/// То же, что `page`, для разделов в других файлах.
pub(crate) fn page_margin<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    page(ui, add)
}

fn message(ui: &mut Ui, text: &str, color: Color32) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(text).size(16.0).color(color));
    });
}

fn busy(ui: &mut Ui, text: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.spinner();
        ui.add_space(8.0);
        ui.label(RichText::new(text).color(theme::text_weak()));
    });
}

struct Head<'a> {
    title: &'a str,
    subtitle: String,
    cover: Option<&'a str>,
}

fn nav_item(
    ui: &mut Ui,
    selected: bool,
    label: &str,
    draw: impl FnOnce(&Painter, Pos2, f32, Color32),
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        if selected {
            ui.painter().rect_filled(rect, theme::r(10.0), theme::selected());
            // Фирменная чёрточка цвета стиля у выбранного пункта.
            let bar = Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(5.0, 22.0));
            ui.painter().rect_filled(bar, 2.5, theme::accent());
        } else if hovered {
            ui.painter().rect_filled(rect, theme::r(10.0), theme::overlay(10));
        }
        let color = if selected {
            theme::accent()
        } else if hovered {
            theme::text()
        } else {
            theme::text_weak()
        };
        draw(ui.painter(), pos2(rect.left() + 24.0, rect.center().y), 20.0, color);
        let text_color = if selected || hovered { theme::text() } else { theme::text_weak() };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(15.5), text_color);
        ui.painter()
            .galley(pos2(rect.left() + 48.0, rect.center().y - galley.size().y / 2.0), galley, text_color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Строка меню: значок, подпись и, если нужно, галочка.
fn menu_row(
    ui: &mut Ui,
    label: &str,
    icon: impl FnOnce(&Painter, Pos2, f32, Color32),
    color: Color32,
    checked: Option<bool>,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, theme::r(9.0), theme::overlay(14));
    }
    icon(ui.painter(), pos2(rect.left() + 20.0, rect.center().y), 17.0, color);
    // Справа оставляем место под галочку, а длинный текст обрезаем многоточием.
    let room = rect.width() - 40.0 - if checked.is_some() { 36.0 } else { 12.0 };
    let galley = crate::list::fit(ui.painter(), label, FontId::proportional(14.5), color, room);
    ui.painter().galley(pos2(rect.left() + 40.0, rect.center().y - galley.size().y / 2.0), galley, color);
    if let Some(on) = checked {
        let boxr = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(16.0, 16.0));
        if on {
            ui.painter().rect_filled(boxr, 4.0, theme::accent());
            let (a, b, c) = (boxr.left_center() + vec2(3.5, 0.5), boxr.center_bottom() + vec2(-1.0, -3.5), boxr.right_top() + vec2(-3.0, 4.0));
            ui.painter().add(egui::Shape::line(vec![a, b, c], Stroke::new(1.8, theme::on_accent())));
        } else {
            ui.painter().rect_stroke(boxr, 4.0, Stroke::new(1.3, theme::text_faint()), egui::StrokeKind::Inside);
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn logo(ui: &mut Ui, side: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let id = ui.scope_id().with(("nota-logo-texture", crate::appicon::generation()));
    let texture = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let image = egui::ColorImage::from_rgba_unmultiplied([128, 128], &crate::logo_rgba(128));
        let handle = ui.ctx().load_texture("nota-logo", image, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(id, handle.clone()));
        handle
    });
    ui.painter().image(texture.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
}

impl NotaApp {
    // ---- служебные экраны ----

    pub(crate) fn draw_starting(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.centered_and_justified(|ui| {
                ui.spinner();
            });
        });
    }

    pub(crate) fn draw_offline(&mut self, ui: &mut Ui) {
        let text = match &self.screen {
            Screen::Offline(text) => text.clone(),
            _ => String::new(),
        };
        egui::CentralPanel::default().show(ui, |ui| {
            let card = Rect::from_center_size(ui.max_rect().center(), vec2(460.0, 300.0));
            ui.scope_builder(UiBuilder::new().max_rect(card), |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Не получилось подключиться").size(24.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new(text).color(theme::text_weak()));
                    ui.add_space(20.0);
                    if widgets::pill(ui, "Повторить", true).clicked() {
                        self.actions.push(Action::Retry);
                    }
                    if widgets::pill(ui, "Выйти из аккаунта", false).clicked() {
                        self.actions.push(Action::Logout);
                    }
                });
            });
        });
    }

    pub(crate) fn draw_login(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            // Всё вместе в одном столбце: при маленьком окне он прокручивается,
            // а не налезает сам на себя. Высоту прошлого кадра храним, чтобы поставить по центру.
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    let width = 440.0f32.min(ui.available_width() - 32.0).max(280.0);
                    let left = ((ui.available_width() - width) / 2.0).max(0.0);
                    ui.add_space(((viewport.height() - self.login_height) / 2.0).max(16.0));
                    let block = ui.horizontal_top(|ui| {
                        ui.add_space(left);
                        // Ширина столбца ограничена именно раскладкой, иначе он центрируется по всей строке.
                        ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Center), |ui| {
                            logo(ui, 72.0);
                            ui.add_space(12.0);
                            ui.label(RichText::new(APP_NAME).size(34.0));
                            ui.label(RichText::new("Лёгкий плеер для твоей Яндекс Музыки").color(theme::text_weak()));
                            ui.add_space(24.0);
                            self.login_body(ui);
                            ui.add_space(30.0);
                            ui.label(
                                RichText::new("Пароль и код из SMS вводятся только на сайте Яндекса. Программа получает лишь токен и хранит его в диспетчере учётных данных Windows.")
                                    .size(12.0)
                                    .color(theme::text_faint()),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Неофициальный клиент, с Яндексом не связан. Подписка и каталог — твои, звук отдаёт сервис.")
                                    .size(12.0)
                                    .color(theme::text_faint()),
                            );
                            ui.add_space(16.0);
                        });
                    });
                    let height = block.response.rect.height();
                    if (height - self.login_height).abs() > 1.0 {
                        self.login_height = height;
                        ui.ctx().request_repaint();
                    }
                });
        });
    }

    fn login_body(&mut self, ui: &mut Ui) {
        match &self.login {
            Login::Idle => {
                if widgets::pill(ui, "Войти через Яндекс", true).clicked() {
                    self.actions.push(Action::BeginLogin);
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Откроется страница Яндекса: там нужно подтвердить код.").size(13.0).color(theme::text_weak()));
            }
            Login::Starting => {
                ui.spinner();
                ui.add_space(8.0);
                ui.label(RichText::new("Запрашиваем код…").color(theme::text_weak()));
            }
            Login::Waiting(code) => {
                let (user_code, url) = (code.user_code.clone(), code.verification_url.clone());
                ui.label(RichText::new("Введи этот код на странице входа:").color(theme::text_weak()));
                ui.add_space(6.0);
                Frame::new()
                    .fill(theme::card())
                    .corner_radius(theme::r(14.0) as u8)
                    .inner_margin(Margin::symmetric(28, 14))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&user_code).size(40.0).monospace().color(theme::text()));
                    });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - 330.0) / 2.0).max(0.0));
                    if widgets::pill(ui, "Скопировать код", false).clicked() {
                        ui.ctx().copy_text(user_code.clone());
                    }
                    if widgets::pill(ui, "Открыть страницу", true).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new(&url).size(12.5).color(theme::text_faint()));
                ui.add_space(14.0);
                ui.spinner();
                ui.label(RichText::new("Ждём подтверждения…").color(theme::text_weak()));
                ui.add_space(8.0);
                if widgets::pill(ui, "Отмена", false).clicked() {
                    self.actions.push(Action::CancelLogin);
                }
            }
            Login::Failed(text) => {
                ui.label(RichText::new(text).color(theme::danger()));
                ui.add_space(12.0);
                if widgets::pill(ui, "Попробовать снова", true).clicked() {
                    self.actions.push(Action::BeginLogin);
                }
            }
        }
    }

    // ---- основной экран ----

    pub(crate) fn draw_main(&mut self, ui: &mut Ui) {
        let p = theme::p();
        let floating = p.floating;
        // В «плавающем» стиле панели — скруглённые плитки с зазорами на тёмном холсте.
        let gap: i8 = if floating { 10 } else { 0 };
        let tile = |ui: &mut Ui, fill: Color32, inset: f32, fade: Option<(Color32, Side)>, add: &mut dyn FnMut(&mut Ui)| {
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, theme::r(18.0) * f32::from(u8::from(floating)), fill);
            if let Some((color, side)) = fade {
                fade_edge(ui, color, side);
            }
            ui.scope_builder(UiBuilder::new().max_rect(rect.shrink(inset)), |ui| add(ui));
        };
        egui::Panel::bottom("player")
            .exact_size(PLAYER_H + f32::from(gap))
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::canvas_or_clear()).inner_margin(Margin { left: gap, right: gap, top: 0, bottom: gap }))
            .show(ui, |ui| {
                // Со своим фоном панели одного цвета, а край размыт градиентом: без резкой полоски.
                let blend = theme::wallpaper_on() && !floating;
                let fill = if blend { theme::bg() } else { theme::bar() };
                tile(ui, fill, 0.0, blend.then(|| (theme::p().bar, Side::Top)), &mut |ui| self.player_bar(ui))
            });
        egui::Panel::left("sidebar")
            .exact_size(236.0 + f32::from(gap))
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::canvas_or_clear())
                    .inner_margin(Margin { left: gap, right: 0, top: gap, bottom: gap }),
            )
            .show(ui, |ui| {
                let blend = theme::wallpaper_on() && !floating;
                let fill = if blend { theme::bg() } else { theme::sidebar() };
                tile(ui, fill, 14.0, blend.then(|| (theme::p().sidebar, Side::Right)), &mut |ui| self.sidebar(ui))
            });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::canvas_or_clear()).inner_margin(Margin::same(gap)))
            .show(ui, |ui| tile(ui, theme::bg(), 0.0, None, &mut |ui| self.content(ui)));
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        let header = ui.cursor().min;
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            logo(ui, 34.0);
            ui.add_space(8.0);
            // Живой индикатор: столбики подпрыгивают, пока играет музыка.
            let (area, _) = ui.allocate_exact_size(vec2(26.0, 34.0), Sense::hover());
            let playing = self.state.status == Status::Playing;
            let time = ui.input(|i| i.time) as f32;
            for i in 0..4 {
                let k = i as f32;
                let level = if playing { 0.35 + 0.65 * ((time * (3.0 + k * 1.3) + k * 1.9).sin() * 0.5 + 0.5) } else { 0.28 };
                let h = 22.0 * level;
                let x = area.left() + 3.0 + k * 6.0;
                let bar = Rect::from_min_max(pos2(x, area.bottom() - 6.0 - h), pos2(x + 3.5, area.bottom() - 6.0));
                ui.painter().rect_filled(bar, 1.75, theme::accent());
            }
            if playing {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
            }
        });
        // Пустое место рядом с логотипом тоже тянет окно.
        let maximized = ui.ctx().input(|i| i.viewport().maximized == Some(true));
        let header = Rect::from_min_size(header, vec2(ui.available_width(), 34.0));
        self.window_drag(ui, header, maximized);
        ui.add_space(18.0);
        ui.spacing_mut().item_spacing.y = 3.0;

        let (is_search, is_wave, is_liked, is_lists) = (
            matches!(self.view, View::Search),
            matches!(self.view, View::Wave),
            matches!(self.view, View::Liked),
            matches!(self.view, View::Playlists | View::Playlist(_)),
        );
        if nav_item(ui, is_search, "Поиск", icons::search).clicked() {
            self.actions.push(Action::Navigate(View::Search));
        }
        if nav_item(ui, is_wave, "Моя волна", icons::wave).clicked() {
            self.actions.push(Action::Navigate(View::Wave));
        }
        if nav_item(ui, is_liked, "Мне нравится", |p, c, s, col| icons::heart(p, c, s, col, is_liked)).clicked() {
            self.actions.push(Action::Navigate(View::Liked));
        }
        if nav_item(ui, is_lists, "Плейлисты", icons::playlists).clicked() {
            self.actions.push(Action::Navigate(View::Playlists));
        }
        if nav_item(ui, matches!(self.view, View::Transfer), "Перенос", icons::refresh).clicked() {
            self.actions.push(Action::Navigate(View::Transfer));
        }

        // Нижняя часть: строка аккаунта, по нажатию открывается меню.
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(4.0);
            let Some(account) = self.account.clone() else { return };
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            if let Some(info) = self.update.clone() {
                // Значок «вышло обновление»: ведёт на страницу релиза на GitHub.
                let (pill, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                let fill = if hit.hovered() { theme::accent().gamma_multiply(1.12) } else { theme::accent() };
                ui.painter().rect_filled(pill, theme::r(12.0), fill);
                let pulse = (ui.input(|i| i.time) as f32 * 2.5).sin() * 0.5 + 0.5;
                ui.painter().circle_filled(pos2(pill.left() + 18.0, pill.center().y), 5.0 + pulse, theme::on_accent());
                let text = format!("Вышла версия {}", info.version);
                let galley = crate::list::fit(ui.painter(), &text, FontId::proportional(14.0), theme::on_accent(), pill.width() - 44.0);
                ui.painter().galley(pos2(pill.left() + 34.0, pill.center().y - galley.size().y / 2.0), galley, theme::on_accent());
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
                if hit.on_hover_text("Установить новую версию").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.update_dialog = crate::update::UpdateDialog::Ask;
                }
                ui.add_space(6.0);
            }
            let open = self.account_menu;
            let on_profile = matches!(self.view, View::Profile);
            if open || on_profile {
                ui.painter().rect_filled(rect, theme::r(12.0), theme::selected());
            } else if response.hovered() {
                ui.painter().rect_filled(rect, theme::r(12.0), theme::overlay(10));
            }
            let avatar = Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), vec2(36.0, 36.0));
            match self.profile.avatar.media() {
                Some(m) => {
                    egui::Image::new((m.still_id(), avatar.size()))
                        .uv(crate::media::cover_uv(m.aspect(), 1.0))
                        .corner_radius(18.0)
                        .paint_at(ui, avatar);
                }
                None => {
                    ui.painter().circle_filled(avatar.center(), 18.0, theme::accent_dark());
                    let initial = account.login.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                    ui.painter().text(avatar.center(), Align2::CENTER_CENTER, initial, FontId::proportional(16.0), theme::on_accent());
                }
            }
            let text_w = rect.width() - 52.0 - 34.0;
            let badge = self.settings.badge.as_str();
            let picture = !badge.is_empty() && crate::badges::has_image(ui.ctx(), badge);
            let shown = if badge.is_empty() || picture { account.login.clone() } else { format!("{} {badge}", account.login) };
            let name = crate::list::fit(ui.painter(), &shown, FontId::proportional(14.5), theme::text(), if picture { text_w - 24.0 } else { text_w });
            let (plus, color) = if account.has_plus {
                ("Подписка Плюс", theme::accent())
            } else {
                ("Без подписки: отрывки", theme::warn())
            };
            let sub = crate::list::fit(ui.painter(), plus, FontId::proportional(12.0), color, text_w);
            let x = rect.left() + 52.0;
            let top = rect.center().y - (name.size().y + sub.size().y + 2.0) / 2.0;
            let name_h = name.size().y;
            if picture {
                crate::badges::paint(ui.ctx(), ui.painter(), badge, pos2(x + name.size().x + 14.0, top + name_h / 2.0), 18.0);
            }
            ui.painter().galley(pos2(x, top), name, theme::text());
            ui.painter().galley(pos2(x, top + name_h + 2.0), sub, color);
            icons::more(ui.painter(), pos2(rect.right() - 18.0, rect.center().y), 18.0, theme::text_weak());
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                self.account_menu = !self.account_menu;
            }
            if self.account_menu {
                self.account_menu_ui(ui.ctx(), rect);
            }
        });
    }

    /// Всплывающее меню над строкой аккаунта.
    fn account_menu_ui(&mut self, ctx: &egui::Context, anchor: Rect) {
        let area = egui::Area::new(egui::Id::unique("account-menu"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(anchor.left(), anchor.top() - 8.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::p().card)
                    .stroke(Stroke::new(1.0, theme::overlay(30)))
                    .corner_radius(theme::r(14.0) as u8)
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(anchor.width() - 12.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if menu_row(ui, "Профиль и стиль", icons::profile, theme::text(), None).clicked() {
                            self.actions.push(Action::Navigate(View::Profile));
                            self.account_menu = false;
                        }
                        if self.has_tray() {
                            let on = self.settings.close_to_tray;
                            if menu_row(ui, "Закрывать в трей", icons::settings, theme::text(), Some(on)).clicked() {
                                self.actions.push(Action::SetCloseToTray(!on));
                            }
                        }
                        if menu_row(ui, "Обновления", icons::refresh, theme::text(), None).clicked() {
                            self.check_update(true);
                            self.account_menu = false;
                        }
                        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
                        ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, theme::overlay(24)));
                        if menu_row(ui, "Выйти из аккаунта", icons::back, theme::danger(), None).clicked() {
                            self.actions.push(Action::Logout);
                            self.account_menu = false;
                        }
                    });
            });
        // Нажатие в любом другом месте закрывает меню.
        let pressed = ctx.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten());
        if let Some(pos) = pressed {
            if !area.response.rect.contains(pos) && !anchor.contains(pos) {
                self.account_menu = false;
            }
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.account_menu = false;
        }
    }

    fn content(&mut self, ui: &mut Ui) {
        match self.view.clone() {
            View::Search => self.view_search(ui),
            View::Liked => self.view_liked(ui),
            View::Playlists => self.view_playlists(ui),
            View::Queue => self.view_queue(ui),
            View::Wave => self.view_wave(ui),
            View::Profile => self.view_profile(ui),
            View::Now => self.view_now(ui),
            View::Transfer => self.view_transfer(ui),
            View::Playlist(info) => {
                let subtitle = tracks_word_opt(info.track_count as usize);
                self.view_tracks(ui, &info.title, subtitle, None, ListKey::Playlist(info.owner, info.kind));
            }
            View::Album(info) => {
                let mut parts: Vec<String> = Vec::new();
                if !info.artists.is_empty() {
                    parts.push(info.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "));
                }
                if let Some(year) = info.year {
                    parts.push(year.to_string());
                }
                parts.push("Альбом".into());
                self.view_tracks(ui, &info.title, parts.join(" · "), info.cover.as_deref(), ListKey::Album(info.id.clone()));
            }
            View::Artist(info) => {
                self.view_tracks(ui, &info.name, "Популярные треки".into(), info.cover.as_deref(), ListKey::Artist(info.id.clone()));
            }
        }
    }

    /// Заголовок раздела: назад, обложка, название и кнопки запуска.
    fn header(&mut self, ui: &mut Ui, head: &Head, tracks: Option<&Arc<Vec<Track>>>, refreshable: bool) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            if !self.history.is_empty()
                && widgets::icon_button(ui, 38.0, "Назад", false, icons::back).clicked()
            {
                self.actions.push(Action::Back);
            }
            if let Some(url) = head.cover {
                let (rect, _) = ui.allocate_exact_size(vec2(112.0, 112.0), Sense::hover());
                let texture = self.covers.get(url, 200);
                let radius = if matches!(self.view, View::Artist(_)) { 56.0 } else { theme::r(12.0) };
                widgets::cover(ui, rect, texture, radius);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(head.title).size(30.0).color(theme::text()));
                ui.label(RichText::new(&head.subtitle).color(theme::text_weak()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if let Some(tracks) = tracks.filter(|t| !t.is_empty()) {
                        if widgets::pill(ui, "Слушать", true).clicked() {
                            self.actions.push(Action::Play { tracks: tracks.to_vec(), start: 0 });
                        }
                        if widgets::pill(ui, "Перемешать", false).clicked() {
                            self.actions.push(Action::PlayShuffled(tracks.to_vec()));
                        }
                    }
                    if refreshable
                        && widgets::icon_button(ui, 36.0, "Обновить", false, icons::refresh).clicked()
                    {
                        self.actions.push(Action::Refresh);
                    }
                    if let View::Playlist(info) = &self.view {
                        if self.can_delete(info) && widgets::pill(ui, "Удалить", false).clicked() {
                            self.actions.push(Action::AskDeletePlaylist(info.clone()));
                        }
                    }
                });
            });
        });
        ui.add_space(14.0);
    }

    /// Список треков с состояниями «грузится», «ошибка», «пусто».
    fn track_body(&mut self, ui: &mut Ui, data: Loadable<Arc<Vec<Track>>>, key: &str, empty: &str) {
        match data {
            Loadable::Ready(tracks) if tracks.is_empty() => message(ui, empty, theme::text_weak()),
            Loadable::Ready(tracks) => {
                let mut lc = ListCtx {
                    covers: &mut self.covers,
                    liked: &self.liked_ids,
                    current: self.state.track.as_ref().map(|t| t.id.as_str()),
                    playing: self.state.status == Status::Playing,
                    actions: &mut self.actions,
                };
                list::track_list(ui, &mut lc, key, &tracks, ListMode::Normal);
            }
            Loadable::Loading | Loadable::Idle => busy(ui, "Загружаем…"),
            Loadable::Failed(text) => {
                message(ui, &text, theme::danger());
                ui.vertical_centered(|ui| {
                    if widgets::pill(ui, "Повторить", true).clicked() {
                        self.actions.push(Action::Refresh);
                    }
                });
            }
        }
    }

    fn view_liked(&mut self, ui: &mut Ui) {
        let data = self.liked.clone();
        let loaded = match &data {
            Loadable::Ready(list) => list.len(),
            _ => 0,
        };
        let subtitle = if self.liked_total > loaded && loaded > 0 {
            format!("Загружено {loaded} из {}", self.liked_total)
        } else if self.liked_total > 0 {
            theme::tracks_word(self.liked_total)
        } else {
            String::new()
        };
        let tracks = if let Loadable::Ready(list) = &data { Some(list.clone()) } else { None };
        page(ui, |ui| {
            let head = Head { title: "Мне нравится", subtitle, cover: None };
            self.header(ui, &head, tracks.as_ref(), true);
            self.track_body(ui, data, "liked", "Здесь появятся треки, которые вы отметите сердечком");
        });
    }

    fn view_tracks(&mut self, ui: &mut Ui, title: &str, subtitle: String, cover: Option<&str>, key: ListKey) {
        let data = self.lists.get(&key).cloned().unwrap_or(Loadable::Idle);
        let tracks = if let Loadable::Ready(list) = &data { Some(list.clone()) } else { None };
        let salt = match &key {
            ListKey::Playlist(owner, kind) => format!("playlist-{owner}-{kind}"),
            ListKey::Album(id) => format!("album-{id}"),
            ListKey::Artist(id) => format!("artist-{id}"),
        };
        page(ui, |ui| {
            let head = Head { title, subtitle, cover };
            self.header(ui, &head, tracks.as_ref(), true);
            self.track_body(ui, data, &salt, "Здесь пока нет треков");
        });
    }

    fn view_playlists(&mut self, ui: &mut Ui) {
        let data = self.playlists.clone();
        page(ui, |ui| {
            let head = Head { title: "Плейлисты", subtitle: String::new(), cover: None };
            self.header(ui, &head, None, true);
            match data {
                Loadable::Ready(lists) if lists.is_empty() => message(ui, "Плейлистов пока нет", theme::text_weak()),
                Loadable::Ready(lists) => {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    egui::ScrollArea::vertical()
                        .id_salt("playlists")
                        .auto_shrink([false, false])
                        .show_rows(ui, 68.0, lists.len(), |ui, range| {
                            for i in range {
                                let p: &PlaylistInfo = &lists[i];
                                let sub = tracks_word_opt(p.track_count as usize);
                                let row = list::entity_row(ui, &mut self.covers, None, false, &p.title, &sub);
                                if row.clicked() {
                                    self.actions.push(Action::Open(View::Playlist(p.clone())));
                                }
                                if self.can_delete(p) {
                                    row.context_menu(|ui| {
                                        if ui.button("Удалить плейлист").clicked() {
                                            self.actions.push(Action::AskDeletePlaylist(p.clone()));
                                            ui.close();
                                        }
                                    });
                                }
                            }
                        });
                }
                Loadable::Loading | Loadable::Idle => busy(ui, "Загружаем…"),
                Loadable::Failed(text) => message(ui, &text, theme::danger()),
            }
        });
    }

    fn view_queue(&mut self, ui: &mut Ui) {
        let queue = self.state.queue.clone();
        let current = self.state.queue_position;
        page(ui, |ui| {
            let subtitle = if queue.is_empty() { String::new() } else { theme::tracks_word(queue.len()) };
            let head = Head { title: "Очередь", subtitle, cover: None };
            self.header(ui, &head, None, false);
            if queue.is_empty() {
                message(ui, "Очередь пуста: запустите любой трек или плейлист", theme::text_weak());
                return;
            }
            let mut lc = ListCtx {
                covers: &mut self.covers,
                liked: &self.liked_ids,
                current: self.state.track.as_ref().map(|t| t.id.as_str()),
                playing: self.state.status == Status::Playing,
                actions: &mut self.actions,
            };
            list::track_list(ui, &mut lc, "queue", &queue, ListMode::Queue { current });
        });
    }

    fn view_search(&mut self, ui: &mut Ui) {
        page(ui, |ui| {
            Frame::new()
                .fill(theme::card())
                .corner_radius(theme::r(14.0) as u8)
                .inner_margin(Margin::symmetric(16, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(22.0, 38.0), Sense::hover());
                        icons::search(ui.painter(), rect.center(), 18.0, theme::text_weak());
                        let edit = egui::TextEdit::singleline(&mut self.search.text)
                            .hint_text("Треки, альбомы, исполнители")
                            .frame(Frame::NONE)
                            .font(FontId::proportional(16.5))
                            .desired_width(f32::INFINITY);
                        // Без «растянутой» раскладки (add_sized) поле остаётся по центру строки,
                        // а не липнет к её верху.
                        let width = ui.available_width();
                        let response = ui
                            .allocate_ui_with_layout(
                                vec2(width, 38.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| ui.add(edit),
                            )
                            .inner;
                        if self.search.focus {
                            response.request_focus();
                            self.search.focus = false;
                        }
                        if response.changed() {
                            self.search.edited_at = Some(Instant::now());
                        }
                        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            self.run_search();
                        }
                    });
                });
            let query = self.search.text.trim().to_owned();
            if !query.is_empty() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.label(RichText::new("Искать ещё на:").color(theme::text_weak()));
                    let q = encode_query(&query);
                    if widgets::pill(ui, "SoundCloud", false).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://soundcloud.com/search?q={q}")));
                    }
                    if widgets::pill(ui, "Spotify", false).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://open.spotify.com/search/{q}")));
                    }
                });
            }
            ui.add_space(12.0);

            match self.search.results.clone() {
                Loadable::Idle => {
                    message(ui, "Начните вводить: найдутся треки, альбомы и исполнители", theme::text_weak());
                }
                Loadable::Loading => busy(ui, "Ищем…"),
                Loadable::Failed(text) => message(ui, &text, theme::danger()),
                Loadable::Ready(found) => self.search_results(ui, found),
            }
        });
    }

    fn search_results(&mut self, ui: &mut Ui, found: Found) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let tabs = [
                (SearchTab::Tracks, format!("Треки {}", found.tracks.len())),
                (SearchTab::Albums, format!("Альбомы {}", found.albums.len())),
                (SearchTab::Artists, format!("Исполнители {}", found.artists.len())),
            ];
            for (tab, label) in tabs {
                if widgets::tab(ui, &label, self.search.tab == tab).clicked() {
                    self.search.tab = tab;
                }
            }
        });
        ui.add_space(6.0);
        match self.search.tab {
            SearchTab::Tracks => {
                if found.tracks.is_empty() {
                    message(ui, "Треков не нашлось", theme::text_weak());
                } else {
                    let mut lc = ListCtx {
                        covers: &mut self.covers,
                        liked: &self.liked_ids,
                        current: self.state.track.as_ref().map(|t| t.id.as_str()),
                        playing: self.state.status == Status::Playing,
                        actions: &mut self.actions,
                    };
                    list::track_list(ui, &mut lc, "search-tracks", &found.tracks, ListMode::Normal);
                }
            }
            SearchTab::Albums => {
                if found.albums.is_empty() {
                    message(ui, "Альбомов не нашлось", theme::text_weak());
                    return;
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical()
                    .id_salt("search-albums")
                    .auto_shrink([false, false])
                    .show_rows(ui, 68.0, found.albums.len(), |ui, range| {
                        for i in range {
                            let album: &AlbumInfo = &found.albums[i];
                            let mut parts: Vec<String> = Vec::new();
                            if !album.artists.is_empty() {
                                parts.push(album.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "));
                            }
                            if let Some(year) = album.year {
                                parts.push(year.to_string());
                            }
                            if album.track_count > 0 {
                                parts.push(theme::tracks_word(album.track_count as usize));
                            }
                            let subtitle = parts.join(" · ");
                            if list::entity_row(ui, &mut self.covers, album.cover.as_deref(), false, &album.title, &subtitle).clicked() {
                                self.actions.push(Action::Open(View::Album(album.clone())));
                            }
                        }
                    });
            }
            SearchTab::Artists => {
                if found.artists.is_empty() {
                    message(ui, "Исполнителей не нашлось", theme::text_weak());
                    return;
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical()
                    .id_salt("search-artists")
                    .auto_shrink([false, false])
                    .show_rows(ui, 68.0, found.artists.len(), |ui, range| {
                        for i in range {
                            let artist = &found.artists[i];
                            if list::entity_row(ui, &mut self.covers, artist.cover.as_deref(), true, &artist.name, "Исполнитель").clicked() {
                                self.actions.push(Action::Open(View::Artist(artist.clone())));
                            }
                        }
                    });
            }
        }
    }

    /// Всплывающее сообщение над плеером.
    /// Можно ли удалить плейлист: только свой и не «Мне нравится».
    pub(crate) fn can_delete(&self, info: &PlaylistInfo) -> bool {
        info.kind != 3 && self.account.as_ref().is_some_and(|a| a.uid == info.owner)
    }

    /// Окно «Удалить плейлист?».
    pub(crate) fn draw_confirm_delete(&mut self, ctx: &egui::Context) {
        let Some(info) = self.confirm_delete.clone() else { return };
        let mut close = false;
        egui::Window::new("confirm-delete")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(
                Frame::new()
                    .fill(theme::card())
                    .stroke(Stroke::new(1.0, theme::overlay(30)))
                    .corner_radius(theme::r(14.0) as u8)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.label(RichText::new(format!("Удалить «{}»?", info.title)).size(18.0).color(theme::text()));
                ui.add_space(6.0);
                ui.label(RichText::new("Плейлист пропадёт из аккаунта. Сами треки останутся.").color(theme::text_weak()));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if widgets::pill(ui, "Удалить", true).clicked() {
                        self.actions.push(Action::DeletePlaylist(info.clone()));
                        close = true;
                    }
                    if widgets::pill(ui, "Отмена", false).clicked() {
                        close = true;
                    }
                });
            });
        if close || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.confirm_delete = None;
        }
    }

    pub(crate) fn draw_toast(&mut self, ui: &mut Ui) {
        let Some(toast) = &self.toast else { return };
        let now = Instant::now();
        if now >= toast.until {
            self.toast = None;
            return;
        }
        ui.ctx().request_repaint_after(toast.until - now);
        let (text, error) = (toast.text.clone(), toast.error);
        egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -(PLAYER_H + 16.0)))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                let stroke = Stroke::new(1.0, if error { theme::danger() } else { theme::overlay(30) });
                Frame::new()
                    .fill(theme::card())
                    .stroke(stroke)
                    .corner_radius(theme::r(12.0) as u8)
                    .inner_margin(Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.set_max_width(560.0);
                        ui.label(RichText::new(text).color(if error { theme::danger() } else { theme::text() }));
                    });
            });
    }
}

/// Кодирует текст для адреса: всё, кроме букв латиницы, цифр и `-_.~`, — в %XX.
pub(crate) fn encode_query(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn tracks_word_opt(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        theme::tracks_word(n)
    }
}

#[cfg(test)]
mod tests {
    use super::encode_query;

    #[test]
    fn encodes_cyrillic_and_spaces() {
        assert_eq!(encode_query("a b"), "a%20b");
        assert_eq!(encode_query("Ёж"), "%D0%81%D0%B6");
    }
}

/// С какой стороны панели цвет гаснет до прозрачного.
#[derive(Clone, Copy)]
enum Side {
    Top,
    Right,
}

/// Кладёт под панель плавный градиент: у дальнего края цвет панели, к соседней панели он гаснет.
fn fade_edge(ui: &mut Ui, color: Color32, side: Side) {
    let rect = ui.max_rect();
    let alpha = 150;
    let solid = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
    let clear = Color32::TRANSPARENT;
    let mut mesh = egui::Mesh::default();
    let (a, b, c, d) = (rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom());
    let colors = match side {
        // Сайдбар: слева цвет, справа прозрачно.
        Side::Right => [solid, clear, clear, solid],
        // Плеер: снизу цвет, сверху прозрачно.
        Side::Top => [clear, clear, solid, solid],
    };
    for (p, col) in [a, b, c, d].into_iter().zip(colors) {
        mesh.colored_vertex(p, col);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}
