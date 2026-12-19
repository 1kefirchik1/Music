//! «Звук»: эквалайзер на 10 полос, пресеты, ширина стерео, эффект Хааса и скорость.

use eframe::egui::{self, vec2, Align, Layout, RichText, Ui};
use ym_player::{preset_name, EffectSettings, BANDS, BAND_RANGE_DB, MAX_HAAS_MS, PRESETS};

use crate::app::NotaApp;
use crate::{theme, widgets};

fn band_label(freq: f32) -> String {
    if freq >= 1000.0 {
        format!("{}к", freq / 1000.0)
    } else {
        format!("{freq}")
    }
}

impl NotaApp {
    pub(crate) fn view_sound(&mut self, ui: &mut Ui) {
        let before = self.player.effects().get();
        let mut s = before.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            crate::views::page_margin(ui, |ui| {
                ui.label(RichText::new("Звук").size(30.0).color(theme::text()));
                ui.label(
                    RichText::new("Эквалайзер работает на твоём компьютере и меняет только то, как ты слышишь музыку.")
                        .color(theme::text_weak()),
                );
                ui.add_space(14.0);
                ui.checkbox(&mut s.enabled, "Обработка звука включена");
                ui.add_space(10.0);

                ui.label(RichText::new("Пресеты").size(14.0).color(theme::text_weak()));
                ui.add_space(4.0);
                let current = preset_name(&s.bands_db);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for (name, bands) in PRESETS {
                        if widgets::chip(ui, name, current == Some(name)).clicked() {
                            s.bands_db = bands;
                            s.enabled = true;
                        }
                    }
                });

                ui.add_space(16.0);
                ui.label(RichText::new("Эквалайзер, дБ").size(14.0).color(theme::text_weak()));
                ui.add_space(6.0);
                ui.add_enabled_ui(s.enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.spacing_mut().slider_width = 150.0;
                        let width = ((ui.available_width() - 9.0 * 6.0) / 10.0).clamp(36.0, 80.0);
                        for (i, freq) in BANDS.iter().enumerate() {
                            ui.allocate_ui_with_layout(vec2(width, 200.0), Layout::top_down(Align::Center), |ui| {
                                ui.label(RichText::new(format!("{:+}", s.bands_db[i].round() as i32)).size(12.5).color(theme::text_weak()));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.add_space(((width - 18.0) / 2.0).max(0.0));
                                    ui.add(egui::Slider::new(&mut s.bands_db[i], -BAND_RANGE_DB..=BAND_RANGE_DB).vertical().show_value(false));
                                });
                                ui.label(RichText::new(band_label(*freq)).size(12.5).color(theme::text_faint()));
                            });
                        }
                    });
                    ui.add_space(10.0);
                    ui.spacing_mut().slider_width = 260.0;
                    ui.horizontal(|ui| {
                        ui.add(egui::Slider::new(&mut s.preamp_db, -BAND_RANGE_DB..=BAND_RANGE_DB).suffix(" дБ").fixed_decimals(1));
                        ui.label(RichText::new("Усиление (громче без правки полос)").color(theme::text_weak()));
                    });

                    ui.add_space(16.0);
                    ui.label(RichText::new("Пространство").size(14.0).color(theme::text_weak()));
                    ui.add_space(4.0);
                    let mut percent = s.width * 100.0;
                    ui.horizontal(|ui| {
                        ui.add(egui::Slider::new(&mut percent, 0.0..=200.0).suffix(" %").fixed_decimals(0));
                        ui.label(RichText::new("Ширина стерео (0 — моно, 100 — как в записи)").color(theme::text_weak()));
                    });
                    s.width = percent / 100.0;
                    ui.horizontal(|ui| {
                        ui.add(egui::Slider::new(&mut s.haas_ms, 0.0..=MAX_HAAS_MS).suffix(" мс").fixed_decimals(0));
                        ui.label(RichText::new("Эффект Хааса: правый канал чуть позже, звук «шире»").color(theme::text_weak()));
                    });
                });

                ui.add_space(16.0);
                ui.label(RichText::new("Скорость").size(14.0).color(theme::text_weak()));
                ui.add_space(4.0);
                ui.spacing_mut().slider_width = 260.0;
                ui.horizontal(|ui| {
                    ui.add(egui::Slider::new(&mut s.speed, 0.5..=2.0).suffix("×").fixed_decimals(2));
                    if widgets::pill(ui, "Сброс", false).clicked() {
                        s.speed = 1.0;
                    }
                });
                ui.label(RichText::new("Скорость меняет и высоту звука. Обычно держи 1×.").size(13.0).color(theme::text_faint()));

                ui.add_space(18.0);
                if widgets::pill(ui, "Сбросить всё", false).clicked() {
                    s = EffectSettings::default();
                }
            });
        });
        let s = s.clamped();
        if s != before {
            self.player.effects().set(s.clone());
            self.settings.sound = s.into();
            self.settings_dirty();
        }
    }
}
