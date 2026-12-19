//! Страница «Сейчас играет»: большая обложка и действия с треком.

use eframe::egui::{self, pos2, vec2, Rect, RichText, Sense, Stroke, Ui};

use crate::app::{Action, NotaApp};
use crate::{icons, theme, widgets};

impl NotaApp {
    pub(crate) fn view_now(&mut self, ui: &mut Ui) {
        let track = self.state.track.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            crate::views::page_margin(ui, |ui| {
                if !self.history.is_empty() && widgets::icon_button(ui, 38.0, "Назад", false, icons::back).clicked() {
                    self.actions.push(Action::Back);
                }
                let Some(track) = track else {
                    ui.add_space(40.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Сейчас ничего не играет").size(16.0).color(theme::text_weak()));
                    });
                    return;
                };
                let wide = ui.available_width() > 720.0;
                let side = if wide { 340.0 } else { (ui.available_width() - 8.0).clamp(160.0, 340.0) };
                let draw = |this: &mut Self, ui: &mut Ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                    // Мягкая тень под обложкой.
                    for i in 0..6 {
                        let grow = 3.0 + i as f32 * 4.0;
                        ui.painter().rect_filled(
                            rect.expand(grow).translate(vec2(0.0, 8.0)),
                            theme::r(18.0) + grow,
                            egui::Color32::from_black_alpha(14),
                        );
                    }
                    let texture = track.cover.as_deref().and_then(|url| this.covers.get(url, 400));
                    widgets::cover(ui, rect, texture, theme::r(18.0));
                };
                let info = |this: &mut Self, ui: &mut Ui| {
                    let mut title = track.title.clone();
                    if let Some(version) = &track.version {
                        title.push_str(&format!(" ({version})"));
                    }
                    ui.label(RichText::new(title).size(30.0).color(theme::text()));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let width = ui.available_width().min(520.0);
                        if let Some(artist) = crate::list::artist_links_inline(ui, &track.artists, egui::FontId::proportional(17.0), theme::text_weak(), width) {
                            this.actions.push(crate::list::open_artist_action(artist));
                        }
                    });
                    if let Some(album) = &track.album {
                        ui.label(RichText::new(&album.title).size(14.0).color(theme::text_faint()));
                    }
                    ui.add_space(14.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                        let liked = this.liked_ids.contains(&track.id);
                        let label = if liked { "В «Мне нравится»" } else { "Нравится" };
                        let (rect, response) = {
                            let galley = ui.painter().layout_no_wrap(label.to_owned(), egui::FontId::proportional(14.5), theme::text());
                            let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 56.0, 36.0), Sense::click());
                            let fill = if response.hovered() { theme::hover() } else { theme::card() };
                            ui.painter().rect_filled(rect, theme::r(18.0), fill);
                            let color = if liked { theme::heart() } else { theme::text_weak() };
                            icons::heart(ui.painter(), pos2(rect.left() + 22.0, rect.center().y), 17.0, color, liked);
                            ui.painter().galley(pos2(rect.left() + 40.0, rect.center().y - galley.size().y / 2.0), galley, theme::text());
                            (rect, response)
                        };
                        let _ = rect;
                        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            this.actions.push(Action::Like { track: (*track).clone(), liked: !liked });
                        }
                        if let Some(album) = &track.album {
                            if widgets::pill(ui, "К альбому", false).clicked() {
                                this.actions.push(Action::OpenAlbum {
                                    id: album.id.clone(),
                                    title: album.title.clone(),
                                    cover: track.cover.clone(),
                                });
                            }
                        }
                        if widgets::pill(ui, "Волна по треку", false).clicked() {
                            this.actions.push(Action::WaveFromTrack(Box::new((*track).clone())));
                        }
                        if let Some(artist) = track.artists.first() {
                            if widgets::pill(ui, "К исполнителю", false).clicked() {
                                this.actions.push(Action::OpenArtist { id: artist.id.clone(), name: artist.name.clone(), cover: artist.cover.clone() });
                            }
                        }
                    });
                };
                ui.add_space(8.0);
                if wide {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 32.0;
                        draw(self, ui);
                        ui.vertical(|ui| {
                            ui.add_space(side * 0.3);
                            info(self, ui);
                        });
                    });
                } else {
                    draw(self, ui);
                    ui.add_space(14.0);
                    info(self, ui);
                }
                ui.add_space(24.0);
                let _ = (Rect::NOTHING, Stroke::NONE);
            });
        });
    }
}
