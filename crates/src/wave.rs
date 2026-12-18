//! «Моя волна»: бесконечная станция. Список подбирает сервис, программа только
//! подгружает следующие треки и сообщает сервису, что понравилось, а что пропущено.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Align2, FontId, Rect, RichText, Sense, Shape, Stroke, Ui};
use ym_api::{WaveBatch, WaveEvent, WaveSettings, WAVE_STATION};
use ym_player::{Command, Repeat, Status};

use crate::app::{Action, Failure, Msg, NotaApp};
use crate::{icons, theme, widgets};

/// Сколько треков должно оставаться в очереди, чтобы пора было просить новые.
const REFILL_AT: usize = 2;
/// Пауза после неудачной подгрузки.
const RETRY_AFTER: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fetch {
    /// Запуск волны: заменяет очередь.
    First,
    /// Подгрузка в конец очереди.
    More,
    /// Настройки изменились: будущие треки заменяются новыми.
    Reset,
}

#[derive(Default)]
pub(crate) struct WaveState {
    pub active: bool,
    pub settings: WaveSettings,
    pub fetching: bool,
    /// Защита от ответов, пришедших после перезапуска волны.
    pub token: u64,
    known: HashSet<String>,
    batch_of: HashMap<String, String>,
    current: Option<String>,
    last_position: Duration,
    last_duration: Duration,
    retry_at: Option<Instant>,
    /// Очередь отчётов: уходят по одному и в том порядке, в каком случились.
    reports: Option<tokio::sync::mpsc::UnboundedSender<(String, WaveEvent)>>,
}

pub(crate) const MOODS: [(&str, &str); 5] =
    [("all", "Любое"), ("fun", "Весёлое"), ("active", "Бодрое"), ("calm", "Спокойное"), ("sad", "Грустное")];
pub(crate) const DIVERSITY: [(&str, &str); 4] =
    [("default", "Как обычно"), ("favorite", "Любимое"), ("popular", "Популярное"), ("discover", "Незнакомое")];
pub(crate) const LANGUAGES: [(&str, &str); 3] = [("any", "Любой"), ("russian", "Русский"), ("not-russian", "Иностранный")];

impl WaveState {
    pub fn from_saved(saved: &[String; 3]) -> Self {
        Self {
            settings: WaveSettings { mood: saved[0].clone(), diversity: saved[1].clone(), language: saved[2].clone() },
            ..Self::default()
        }
    }
}

impl NotaApp {
    pub(crate) fn wave_start(&mut self) {
        let w = &mut self.wave;
        w.token += 1;
        w.active = true;
        w.known.clear();
        w.batch_of.clear();
        w.current = None;
        w.retry_at = None;
        self.wave_fetch(Fetch::First, None, true);
    }

    pub(crate) fn wave_set(&mut self, index: usize, value: &str) {
        let s = &mut self.wave.settings;
        let slot = match index {
            0 => &mut s.mood,
            1 => &mut s.diversity,
            _ => &mut s.language,
        };
        if slot == value {
            return;
        }
        *slot = value.to_owned();
        self.settings.wave = [s.mood.clone(), s.diversity.clone(), s.language.clone()];
        self.settings_dirty();
        if self.wave.active && !self.wave.fetching {
            let after = self.wave.current.clone();
            self.wave_fetch(Fetch::Reset, after, true);
        }
    }

    /// Просит у сервиса порцию треков. `save_settings` — сначала отправить настройки станции.
    fn wave_fetch(&mut self, kind: Fetch, after: Option<String>, save_settings: bool) {
        self.wave.fetching = true;
        let (api, em, token) = (self.api.clone(), self.emitter(), self.wave.token);
        let settings = self.wave.settings.clone();
        self.rt.spawn(async move {
            if save_settings {
                if let Err(e) = api.wave_settings(WAVE_STATION, &settings).await {
                    // Настройки не принялись — волна всё равно играет, просто с прежними.
                    tracing::warn!("волна: настройки не сохранились: {e}");
                }
            }
            let result = api.wave_tracks(WAVE_STATION, after.as_deref()).await.map_err(Failure::from);
            em.send(Msg::WaveBatch { token, kind, result });
        });
    }

    pub(crate) fn on_wave_batch(&mut self, token: u64, kind: Fetch, result: Result<WaveBatch, Failure>) {
        if token != self.wave.token || !self.wave.active {
            return;
        }
        self.wave.fetching = false;
        let batch = match result {
            Ok(batch) => batch,
            Err(failure) => {
                if kind == Fetch::First {
                    self.wave.active = false;
                } else {
                    self.wave.retry_at = Some(Instant::now() + RETRY_AFTER);
                }
                if let Some(text) = self.fail(failure) {
                    self.toast(format!("Моя волна: {text}"), true);
                }
                return;
            }
        };
        let known = &self.wave.known;
        let fresh: Vec<_> = batch.tracks.into_iter().filter(|t| kind != Fetch::More || !known.contains(&t.id)).collect();
        if fresh.is_empty() {
            if kind == Fetch::First {
                self.wave.active = false;
                self.toast("Волна не вернула ни одного трека. Попробуйте ещё раз чуть позже.", true);
            } else {
                self.wave.retry_at = Some(Instant::now() + RETRY_AFTER);
            }
            return;
        }
        for track in &fresh {
            self.wave.known.insert(track.id.clone());
            self.wave.batch_of.insert(track.id.clone(), batch.batch_id.clone());
        }
        match kind {
            Fetch::First => {
                // Волна играет по порядку сервиса, без перемешивания и повтора.
                if self.state.shuffle {
                    self.player.send(Command::SetShuffle(false));
                }
                let cycles = match self.state.repeat {
                    Repeat::Off => 0,
                    Repeat::One => 1,
                    Repeat::All => 2,
                };
                for _ in 0..cycles {
                    self.player.send(Command::CycleRepeat);
                }
                self.wave_feedback(batch.batch_id.clone(), WaveEvent::RadioStarted);
                self.player.send(Command::PlayTracks { tracks: fresh, start: 0 });
            }
            Fetch::More => {
                for track in fresh {
                    self.player.send(Command::AddLast(Box::new(track)));
                }
            }
            Fetch::Reset => {
                let from = self.state.queue_position + 1;
                for index in (from..self.state.queue.len()).rev() {
                    self.player.send(Command::Remove(index));
                }
                for track in fresh {
                    self.player.send(Command::AddLast(Box::new(track)));
                }
            }
        }
    }

    fn wave_feedback(&mut self, batch_id: String, event: WaveEvent) {
        let tx = self.wave.reports.get_or_insert_with(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(String, WaveEvent)>();
            let api = self.api.clone();
            self.rt.spawn(async move {
                while let Some((batch_id, event)) = rx.recv().await {
                    if let Err(e) = api.wave_feedback(WAVE_STATION, &batch_id, &event).await {
                        tracing::debug!("волна: отчёт не принят: {e}");
                    }
                }
            });
            tx
        });
        let _ = tx.send((batch_id, event));
    }

    /// Раз за проход окна: отчёты о треках и подгрузка очереди.
    pub(crate) fn sync_wave(&mut self) {
        if !self.wave.active {
            return;
        }
        let id = self.state.track.as_ref().map(|t| t.id.clone());
        // Пользователь включил что-то своё: волна заканчивается.
        let foreign = id.as_ref().is_some_and(|id| !self.wave.known.contains(id));
        if id != self.wave.current {
            if let Some(prev) = self.wave.current.take() {
                let heard = self.wave.last_position;
                let finished = !self.wave.last_duration.is_zero() && heard + Duration::from_secs(3) >= self.wave.last_duration;
                let event = if finished {
                    WaveEvent::TrackFinished { track_id: prev.clone(), seconds: heard.as_secs_f64() }
                } else {
                    WaveEvent::Skip { track_id: prev.clone(), seconds: heard.as_secs_f64() }
                };
                let batch = self.wave.batch_of.get(&prev).cloned().unwrap_or_default();
                self.wave_feedback(batch, event);
            }
            if let (Some(id), false) = (&id, foreign) {
                let batch = self.wave.batch_of.get(id).cloned().unwrap_or_default();
                self.wave_feedback(batch, WaveEvent::TrackStarted { track_id: id.clone() });
                self.wave.current = Some(id.clone());
            }
        }
        if foreign {
            self.wave.active = false;
            self.wave.current = None;
            return;
        }
        self.wave.last_position = self.state.position;
        self.wave.last_duration = self.state.duration;

        let queue = &self.state.queue;
        let remaining = queue.len().saturating_sub(self.state.queue_position + 1);
        let waiting = self.wave.retry_at.is_some_and(|t| Instant::now() < t);
        if remaining <= REFILL_AT && !queue.is_empty() && !self.wave.fetching && !waiting {
            let after = queue.last().map(|t| t.id.clone());
            self.wave_fetch(Fetch::More, after, false);
        } else if waiting {
            self.ctx.request_repaint_after(RETRY_AFTER);
        }
    }

    // ---- экран ----

    pub(crate) fn view_wave(&mut self, ui: &mut Ui) {
        let active = self.wave.active;
        let playing = active && self.state.status == Status::Playing;
        let starting = active && self.wave.fetching && self.state.queue.is_empty();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            crate::views::page_margin(ui, |ui| {
                ui.label(RichText::new("Моя волна").size(30.0).color(theme::text()));
                ui.label(
                    RichText::new("Бесконечная музыка под твой вкус: сервис подбирает треки и учитывает, что ты пропускаешь.")
                        .color(theme::text_weak()),
                );
                ui.add_space(16.0);

                // Большая карточка с волнами и кнопкой.
                let width = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(vec2(width, 250.0), Sense::hover());
                self.paint_wave_card(ui, rect, playing);
                let button = Rect::from_center_size(pos2(rect.center().x, rect.center().y - 18.0), vec2(92.0, 92.0));
                let response = ui.interact(button, ui.scope_id().with("wave-button"), Sense::click());
                let fill = if response.is_pointer_button_down_on() {
                    theme::button_down()
                } else if response.hovered() {
                    theme::button_hover()
                } else {
                    theme::button()
                };
                let painter = ui.painter();
                painter.circle_filled(button.center(), 46.0, fill);
                if starting {
                    let t = ui.input(|i| i.time) as f32;
                    let points = (0..=16)
                        .map(|i| {
                            let a = t * 6.0 + i as f32 * 0.22;
                            button.center() + vec2(a.cos(), a.sin()) * 20.0
                        })
                        .collect();
                    painter.add(Shape::line(points, Stroke::new(3.0, theme::on_button())));
                    ui.ctx().request_repaint();
                } else if playing {
                    icons::pause(painter, button.center(), 40.0, theme::on_button());
                } else if active {
                    icons::play(painter, button.center() + vec2(2.0, 0.0), 38.0, theme::on_button());
                } else {
                    icons::wave(painter, button.center(), 48.0, theme::on_button());
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !starting {
                    self.actions.push(if active { Action::Toggle } else { Action::WaveStart });
                }
                let caption = if active {
                    match &self.state.track {
                        Some(track) => format!("{} — {}", track.artist_line(), track.title),
                        None => "Подбираем треки…".to_owned(),
                    }
                } else {
                    "Нажми, чтобы включить волну".to_owned()
                };
                painter.text(
                    pos2(rect.center().x, rect.bottom() - 54.0),
                    Align2::CENTER_CENTER,
                    if active { "Играет волна" } else { "Включить волну" },
                    FontId::proportional(20.0),
                    theme::text(),
                );
                let galley = crate::list::fit(painter, &caption, FontId::proportional(14.0), theme::text_weak(), width - 48.0);
                let pos = pos2(rect.center().x - galley.size().x / 2.0, rect.bottom() - 34.0);
                painter.galley(pos, galley, theme::text_weak());

                ui.add_space(20.0);
                self.wave_chips(ui, "Настроение", 0, &MOODS);
                self.wave_chips(ui, "Новизна", 1, &DIVERSITY);
                self.wave_chips(ui, "Язык", 2, &LANGUAGES);
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Настройки применяются сразу: следующие треки подберутся заново.")
                        .size(12.5)
                        .color(theme::text_faint()),
                );
                ui.add_space(24.0);
            });
        });
    }

    fn wave_chips(&mut self, ui: &mut Ui, title: &str, index: usize, options: &[(&'static str, &'static str)]) {
        ui.label(RichText::new(title).size(13.5).color(theme::text_weak()));
        let current = match index {
            0 => self.wave.settings.mood.clone(),
            1 => self.wave.settings.diversity.clone(),
            _ => self.wave.settings.language.clone(),
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (value, label) in options {
                if widgets::chip(ui, label, current == *value).clicked() {
                    self.actions.push(Action::WaveSetting(index, value));
                }
            }
        });
        ui.add_space(8.0);
    }

    /// Фон карточки: плавные линии-волны, которые движутся, пока играет музыка.
    fn paint_wave_card(&self, ui: &Ui, rect: Rect, moving: bool) {
        let painter = ui.painter_at(rect);
        let radius = theme::r(22.0);
        painter.rect_filled(rect, radius, theme::card());
        let time = if moving { ui.input(|i| i.time) as f32 } else { 0.0 };
        if moving {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        let accent = theme::accent();
        for layer in 0..5 {
            let k = layer as f32;
            let alpha = (150.0 - k * 26.0) as u8;
            let color = egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), alpha);
            let base = rect.top() + rect.height() * (0.17 + 0.075 * k);
            let points: Vec<_> = (0..=64)
                .map(|i| {
                    let x = rect.left() + rect.width() * i as f32 / 64.0;
                    let u = i as f32 / 64.0 * std::f32::consts::TAU;
                    let y = base
                        + (u * (1.0 + k * 0.25) + time * (0.8 + k * 0.25) + k).sin() * (10.0 + k * 3.0)
                        + (u * 2.3 - time * 0.6).sin() * 5.0;
                    pos2(x, y)
                })
                .collect();
            painter.add(Shape::line(points, Stroke::new(2.0 + (4.0 - k) * 0.5, color)));
        }
        // Затемнение низа под подписи.
        let shade = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 100.0), rect.right_bottom());
        painter.rect_filled(shade, egui::CornerRadius { nw: 0, ne: 0, sw: radius as u8, se: radius as u8 }, theme::card());
    }
}
