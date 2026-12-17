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
        ui.label(RichText::new(text).color(theme::TEXT_WEAK));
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
            ui.painter().rect_filled(rect, 10.0, theme::SELECTED);
        } else if hovered {
            ui.painter().rect_filled(rect, 10.0, Color32::from_white_alpha(10));
        }
        let color = if selected {
            theme::ACCENT
        } else if hovered {
            theme::TEXT
        } else {
            theme::TEXT_WEAK
        };
        draw(ui.painter(), pos2(rect.left() + 24.0, rect.center().y), 20.0, color);
        let text_color = if selected || hovered { theme::TEXT } else { theme::TEXT_WEAK };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(15.5), text_color);
        ui.painter()
            .galley(pos2(rect.left() + 48.0, rect.center().y - galley.size().y / 2.0), galley, text_color);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn logo(ui: &mut Ui, side: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    ui.painter().rect_filled(rect, side * 0.28, theme::ACCENT);
    icons::note(ui.painter(), rect.center(), side * 0.56, Color32::WHITE);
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
                    ui.label(RichText::new(text).color(theme::TEXT_WEAK));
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
                            ui.label(RichText::new("Лёгкий плеер для твоей Яндекс Музыки").color(theme::TEXT_WEAK));
                            ui.add_space(24.0);
                            self.login_body(ui);
                            ui.add_space(30.0);
                            ui.label(
                                RichText::new("Пароль и код из SMS вводятся только на сайте Яндекса. Программа получает лишь токен и хранит его в диспетчере учётных данных Windows.")
                                    .size(12.0)
                                    .color(theme::TEXT_FAINT),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Неофициальный клиент, с Яндексом не связан. Подписка и каталог — твои, звук отдаёт сервис.")
                                    .size(12.0)
                                    .color(theme::TEXT_FAINT),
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
                ui.label(RichText::new("Откроется страница Яндекса: там нужно подтвердить код.").size(13.0).color(theme::TEXT_WEAK));
            }
            Login::Starting => {
                ui.spinner();
                ui.add_space(8.0);
                ui.label(RichText::new("Запрашиваем код…").color(theme::TEXT_WEAK));
            }
            Login::Waiting(code) => {
                let (user_code, url) = (code.user_code.clone(), code.verification_url.clone());
                ui.label(RichText::new("Введи этот код на странице входа:").color(theme::TEXT_WEAK));
                ui.add_space(6.0);
                Frame::new()
                    .fill(theme::CARD)
                    .corner_radius(14)
                    .inner_margin(Margin::symmetric(28, 14))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&user_code).size(40.0).monospace().color(theme::TEXT));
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
                ui.label(RichText::new(&url).size(12.5).color(theme::TEXT_FAINT));
                ui.add_space(14.0);
                ui.spinner();
                ui.label(RichText::new("Ждём подтверждения…").color(theme::TEXT_WEAK));
                ui.add_space(8.0);
                if widgets::pill(ui, "Отмена", false).clicked() {
                    self.actions.push(Action::CancelLogin);
                }
            }
            Login::Failed(text) => {
                ui.label(RichText::new(text).color(theme::DANGER));
                ui.add_space(12.0);
                if widgets::pill(ui, "Попробовать снова", true).clicked() {
                    self.actions.push(Action::BeginLogin);
                }
            }
        }
    }

    // ---- основной экран ----

    pub(crate) fn draw_main(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("player")
            .exact_size(PLAYER_H)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::BAR))
            .show(ui, |ui| self.player_bar(ui));
        egui::Panel::left("sidebar")
            .exact_size(236.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::SIDEBAR).inner_margin(Margin::same(14)))
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::BG))
            .show(ui, |ui| self.content(ui));
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            logo(ui, 34.0);
            ui.add_space(4.0);
            ui.label(RichText::new(APP_NAME).size(24.0));
        });
        ui.add_space(18.0);
        ui.spacing_mut().item_spacing.y = 3.0;

        let (is_search, is_liked, is_lists, is_queue) = (
            matches!(self.view, View::Search),
            matches!(self.view, View::Liked),
            matches!(self.view, View::Playlists | View::Playlist(_)),
            matches!(self.view, View::Queue),
        );
        if nav_item(ui, is_search, "Поиск", icons::search).clicked() {
            self.actions.push(Action::Navigate(View::Search));
        }
        if nav_item(ui, is_liked, "Мне нравится", |p, c, s, col| icons::heart(p, c, s, col, is_liked)).clicked() {
            self.actions.push(Action::Navigate(View::Liked));
        }
        if nav_item(ui, is_lists, "Плейлисты", icons::playlists).clicked() {
            self.actions.push(Action::Navigate(View::Playlists));
        }
        if nav_item(ui, is_queue, "Очередь", icons::queue).clicked() {
            self.actions.push(Action::Navigate(View::Queue));
        }

        // Нижняя часть: аккаунт и настройки.
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(4.0);
            if let Some(account) = self.account.clone() {
                if widgets::pill(ui, "Выйти из аккаунта", false).clicked() {
                    self.actions.push(Action::Logout);
                }
                if self.has_tray() {
                    let mut close_to_tray = self.settings.close_to_tray;
                    if ui.checkbox(&mut close_to_tray, "Закрытие — в трей").changed() {
                        self.actions.push(Action::SetCloseToTray(close_to_tray));
                    }
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 18.0, theme::CARD);
                    let initial = account.login.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, FontId::proportional(16.0), theme::TEXT);
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(RichText::new(&account.login).size(14.0)).truncate());
                        let (text, color) = if account.has_plus {
                            ("Подписка Плюс", theme::ACCENT)
                        } else {
                            ("Без подписки: отрывки", Color32::from_rgb(0xFF, 0xB4, 0x4D))
                        };
                        ui.label(RichText::new(text).size(12.0).color(color));
                    });
                });
            }
        });
    }

    fn content(&mut self, ui: &mut Ui) {
        match self.view.clone() {
            View::Search => self.view_search(ui),
            View::Liked => self.view_liked(ui),
            View::Playlists => self.view_playlists(ui),
            View::Queue => self.view_queue(ui),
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
                widgets::cover(ui, rect, texture, 12.0);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(head.title).size(30.0).color(theme::TEXT));
                ui.label(RichText::new(&head.subtitle).color(theme::TEXT_WEAK));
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
                });
            });
        });
        ui.add_space(14.0);
    }

    /// Список треков с состояниями «грузится», «ошибка», «пусто».
    fn track_body(&mut self, ui: &mut Ui, data: Loadable<Arc<Vec<Track>>>, key: &str, empty: &str) {
        match data {
            Loadable::Ready(tracks) if tracks.is_empty() => message(ui, empty, theme::TEXT_WEAK),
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
                message(ui, &text, theme::DANGER);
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
                Loadable::Ready(lists) if lists.is_empty() => message(ui, "Плейлистов пока нет", theme::TEXT_WEAK),
                Loadable::Ready(lists) => {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    egui::ScrollArea::vertical()
                        .id_salt("playlists")
                        .auto_shrink([false, false])
                        .show_rows(ui, 68.0, lists.len(), |ui, range| {
                            for i in range {
                                let p: &PlaylistInfo = &lists[i];
                                let sub = tracks_word_opt(p.track_count as usize);
                                if list::entity_row(ui, &mut self.covers, None, false, &p.title, &sub).clicked() {
                                    self.actions.push(Action::Open(View::Playlist(p.clone())));
                                }
                            }
                        });
                }
                Loadable::Loading | Loadable::Idle => busy(ui, "Загружаем…"),
                Loadable::Failed(text) => message(ui, &text, theme::DANGER),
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
                message(ui, "Очередь пуста: запустите любой трек или плейлист", theme::TEXT_WEAK);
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
                .fill(theme::CARD)
                .corner_radius(14)
                .inner_margin(Margin::symmetric(16, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(22.0, 38.0), Sense::hover());
                        icons::search(ui.painter(), rect.center(), 18.0, theme::TEXT_WEAK);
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
            ui.add_space(12.0);

            match self.search.results.clone() {
                Loadable::Idle => {
                    message(ui, "Начните вводить: найдутся треки, альбомы и исполнители", theme::TEXT_WEAK);
                }
                Loadable::Loading => busy(ui, "Ищем…"),
                Loadable::Failed(text) => message(ui, &text, theme::DANGER),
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
                    message(ui, "Треков не нашлось", theme::TEXT_WEAK);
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
                    message(ui, "Альбомов не нашлось", theme::TEXT_WEAK);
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
                    message(ui, "Исполнителей не нашлось", theme::TEXT_WEAK);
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
                let stroke = Stroke::new(1.0, if error { theme::DANGER } else { Color32::from_white_alpha(30) });
                Frame::new()
                    .fill(theme::CARD)
                    .stroke(stroke)
                    .corner_radius(12)
                    .inner_margin(Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.set_max_width(560.0);
                        ui.label(RichText::new(text).color(if error { theme::DANGER } else { theme::TEXT }));
                    });
            });
    }
}

fn tracks_word_opt(n: usize) -> String {
    if n == 0 {
        String::new()
    } else {
        theme::tracks_word(n)
    }
}
