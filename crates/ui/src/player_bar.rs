//! Нижняя панель: что играет, кнопки, перемотка и громкость.

use std::time::Duration;

use eframe::egui::{self, pos2, vec2, Align, Layout, Rect, RichText, Sense, Ui, UiBuilder};
use ym_player::{Command, PlayerState, Repeat, Status};

use crate::app::{Action, NotaApp, View};
use crate::{icons, theme, widgets};

impl NotaApp {
    pub(crate) fn player_bar(&mut self, ui: &mut Ui) {
        let state = self.state.clone();
        let rect = ui.max_rect();
        let side = (rect.width() * 0.27).clamp(220.0, 360.0);
        let left = Rect::from_min_max(pos2(rect.min.x + 18.0, rect.min.y), pos2(rect.min.x + 18.0 + side, rect.max.y));
        let right = Rect::from_min_max(pos2(rect.max.x - 18.0 - side, rect.min.y), pos2(rect.max.x - 18.0, rect.max.y));
        let free = Rect::from_min_max(pos2(left.max.x + 12.0, rect.min.y), pos2(right.min.x - 12.0, rect.max.y));
        let mid = Rect::from_center_size(free.center(), vec2(free.width().min(640.0), free.height()));

        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| self.bar_track(ui, &state, left.width()));
        ui.scope_builder(UiBuilder::new().max_rect(mid), |ui| self.bar_transport(ui, &state));
        ui.scope_builder(UiBuilder::new().max_rect(right), |ui| self.bar_right(ui, &state));
    }

    fn bar_track(&mut self, ui: &mut Ui, state: &PlayerState, width: f32) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (cover_rect, cover_hit) = ui.allocate_exact_size(vec2(60.0, 60.0), Sense::click());
            if state.track.is_some() && cover_hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Открыть обложку").clicked() {
                self.actions.push(Action::Open(View::Now));
            }
            let texture = state
                .track
                .as_ref()
                .and_then(|t| t.cover.as_deref())
                .and_then(|url| self.covers.get(url, 200));
            widgets::cover(ui, cover_rect, texture, 8.0);

            let text_w = (width - 60.0 - 12.0 - 44.0 - 12.0).max(60.0);
            let Some(track) = &state.track else {
                ui.label(RichText::new("Ничего не играет").color(theme::text_faint()));
                return;
            };
            // Текст по вертикали посередине обложки.
            let block = ui.allocate_ui_with_layout(vec2(text_w, 60.0), Layout::top_down(Align::Min).with_main_justify(false).with_cross_justify(false), |ui| {
                ui.set_width(text_w);
                ui.spacing_mut().item_spacing.y = 3.0;
                let used: f32 = 15.0 * 1.3 + 3.0 + 13.0 * 1.3;
                ui.add_space(((60.0 - used) / 2.0).max(0.0));
                let mut title = track.title.clone();
                if let Some(version) = &track.version {
                    title.push_str(&format!(" ({version})"));
                }
                ui.add(egui::Label::new(RichText::new(title).size(15.0).color(theme::text())).truncate());
                if let Some(artist) = crate::list::artist_links_inline(ui, &track.artists, egui::FontId::proportional(13.0), theme::text_weak(), text_w) {
                    self.actions.push(crate::list::open_artist_action(artist));
                }
            });
            // Правая кнопка мыши по названию: скопировать название или ссылку.
            ui.interact(block.response.rect, ui.scope_id().with("bar-copy"), Sense::click()).context_menu(|ui| {
                let artists = track.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
                if ui.button("Копировать название").clicked() {
                    ui.ctx().copy_text(if artists.is_empty() { track.title.clone() } else { format!("{artists} — {}", track.title) });
                    ui.close();
                }
                if ui.button("Копировать ссылку").clicked() {
                    let link = match &track.album {
                        Some(album) => format!("https://music.yandex.ru/album/{}/track/{}", album.id, track.id),
                        None => format!("https://music.yandex.ru/track/{}", track.id),
                    };
                    ui.ctx().copy_text(link);
                    ui.close();
                }
            });
            let liked = self.liked_ids.contains(&track.id);
            let color = if liked { theme::heart() } else { theme::text_weak() };
            let tip = if liked { "Убрать из «Мне нравится»" } else { "В «Мне нравится»" };
            let response = widgets::icon_button(ui, 40.0, tip, false, |p, c, s, _| icons::heart(p, c, s * 1.05, color, liked));
            if response.clicked() {
                self.actions.push(Action::Like { track: (**track).clone(), liked: !liked });
            }
        });
    }

    fn bar_transport(&mut self, ui: &mut Ui, state: &PlayerState) {
        let has_track = state.track.is_some();
        ui.vertical(|ui| {
            ui.add_space(11.0);
            let total = 32.0 + 38.0 + 46.0 + 38.0 + 32.0 + 4.0 * 14.0;
            ui.horizontal(|ui| {
                // Одна высота ряда для всех кнопок, иначе мелкие встают выше крупных.
                ui.set_min_height(46.0);
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
                let shuffle = widgets::icon_button(ui, 32.0, "Перемешать", state.shuffle, icons::shuffle);
                if shuffle.clicked() {
                    self.actions.push(Action::Send(Command::SetShuffle(!state.shuffle)));
                }
                if widgets::icon_button(ui, 38.0, "Предыдущий", false, icons::prev).clicked() && has_track {
                    self.actions.push(Action::Send(Command::Previous));
                }
                let playing = state.status == Status::Playing;
                let loading = state.status == Status::Loading;
                let tip = if playing { "Пауза" } else { "Играть" };
                if widgets::play_button(ui, 46.0, playing, loading).on_hover_text(tip).clicked() && has_track {
                    self.actions.push(Action::Toggle);
                }
                if widgets::icon_button(ui, 38.0, "Следующий", false, icons::next).clicked() && has_track {
                    self.actions.push(Action::Send(Command::Next));
                }
                let repeat = state.repeat;
                let tip = match repeat {
                    Repeat::Off => "Повтор выключен",
                    Repeat::All => "Повторять всё",
                    Repeat::One => "Повторять трек",
                };
                let response = widgets::icon_button(ui, 32.0, tip, repeat != Repeat::Off, |p, c, s, col| {
                    icons::repeat(p, c, s, col, repeat == Repeat::One)
                });
                if response.clicked() {
                    self.actions.push(Action::Send(Command::CycleRepeat));
                }
            });

            ui.add_space(0.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let duration = state.duration.as_secs_f32();
                let fraction = if duration > 0.0 {
                    (state.position.as_secs_f32() / duration).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let shown = self.seek_preview.unwrap_or(fraction);
                let label_w = 44.0;
                ui.allocate_ui_with_layout(vec2(label_w, 20.0), Layout::right_to_left(Align::Center), |ui| {
                    let ms = (shown * duration * 1000.0) as u64;
                    ui.label(RichText::new(theme::duration(ms)).size(12.5).color(theme::text_weak()));
                });
                let bar_w = (ui.available_width() - label_w - 10.0).max(60.0);
                let event = widgets::bar(ui, bar_w, shown, has_track.then_some(state.buffered));
                if has_track && duration > 0.0 {
                    if let Some(to) = event.released {
                        self.seek_preview = None;
                        self.actions.push(Action::Send(Command::Seek(Duration::from_secs_f32(duration * to))));
                    } else {
                        self.seek_preview = event.dragging;
                    }
                }
                let total_ms = state.duration.as_millis() as u64;
                ui.label(RichText::new(theme::duration(total_ms)).size(12.5).color(theme::text_weak()));
            });
        });
    }

    fn bar_right(&mut self, ui: &mut Ui, state: &PlayerState) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let in_queue = matches!(self.view, View::Queue);
            if widgets::icon_button(ui, 38.0, "Очередь", in_queue, icons::queue).clicked() {
                self.actions.push(Action::Navigate(if in_queue { View::Liked } else { View::Queue }));
            }
            let eq = widgets::icon_button(ui, 38.0, "Эквалайзер и звук", self.sound_open, icons::equalizer);
            self.sound_button = eq.rect;
            if eq.clicked() {
                self.sound_open = !self.sound_open;
            }
            let event = widgets::bar(ui, 104.0, state.volume, None);
            if let Some(volume) = event.dragging.or(event.released) {
                self.actions.push(Action::Send(Command::SetVolume(volume)));
            }
            let muted = state.volume <= 0.0;
            let level = state.volume;
            let tip = if muted { "Включить звук" } else { "Выключить звук" };
            if widgets::icon_button(ui, 34.0, tip, false, |p, c, s, col| icons::volume(p, c, s, col, level)).clicked() {
                if muted {
                    self.actions.push(Action::Send(Command::SetVolume(self.volume_before_mute.max(0.1))));
                } else {
                    self.volume_before_mute = state.volume;
                    self.actions.push(Action::Send(Command::SetVolume(0.0)));
                }
            }
            if state.track.is_some() {
                let (text, color) = if state.preview {
                    ("Отрывок".to_owned(), theme::warn())
                } else if let Some(kbps) = state.bitrate_kbps {
                    (format!("{kbps} кбит/с"), theme::text_faint())
                } else {
                    (String::new(), theme::text_faint())
                };
                if !text.is_empty() {
                    ui.label(RichText::new(text).size(12.0).color(color));
                }
            }
        });
    }
}
