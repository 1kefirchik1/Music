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
    /// Волна запускается: пока не заиграл её первый трек, прежний (чужой) трек не считается «своим выбором».
    starting_since: Option<Instant>,
    first_track: Option<String>,
    /// Откуда берётся радио: «user:onyourwave» или «track:ID».
    pub station: String,
    /// Откуда волна: 0 — обычная, 1 — по треку, 2 — аниме, 3 — по любимым трекам.
    pub source: u8,
    /// Подпись, если волна запущена по треку.
    pub label: Option<String>,
    /// Пояснение, если радио работает в запасном режиме.
    pub note: Option<String>,
    /// Прокрутка колеса параметров, пикселей от верха списка.
    wheel: f32,
    /// Поиск трека для волны.
    pub query: String,
    pub found: Vec<ym_api::Track>,
    pub searching: bool,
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
        self.wave.source = 0;
        self.wave_begin(WAVE_STATION.to_owned(), None);
    }

    /// Волна по аниме-музыке.
    pub(crate) fn wave_anime(&mut self) {
        self.wave.source = 2;
        self.wave_begin("genre:anime".to_owned(), Some("Аниме".to_owned()));
        self.toast("Волна: аниме", false);
    }

    /// Волна по случайному любимому треку; «Встряхнуть» берёт другой.
    pub(crate) fn wave_likes(&mut self) {
        if self.liked_ids.is_empty() {
            if matches!(self.liked, crate::app::Loadable::Idle | crate::app::Loadable::Failed(_)) {
                self.load_liked();
            }
            self.toast("Загружаю любимые треки. Нажми ещё раз через пару секунд.", false);
            return;
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize);
        let Some(id) = self.liked_ids.iter().nth(nanos % self.liked_ids.len()).cloned() else { return };
        let label = match &self.liked {
            crate::app::Loadable::Ready(list) => list.iter().find(|t| t.id == id).map(|t| format!("{} — {}", t.artist_line(), t.title)),
            _ => None,
        };
        self.wave.source = 3;
        self.wave_begin(format!("track:{id}"), Some(label.unwrap_or_else(|| "любимые треки".to_owned())));
    }

    pub(crate) fn wave_start_track(&mut self, track: &ym_api::Track) {
        let label = format!("{} — {}", track.artist_line(), track.title);
        self.wave.source = 1;
        self.wave_begin(format!("track:{}", track.id), Some(label));
        self.navigate(crate::app::View::Wave, false);
    }

    fn wave_begin(&mut self, station: String, label: Option<String>) {
        let w = &mut self.wave;
        w.station = station;
        w.label = label;
        w.note = None;
        w.token += 1;
        w.active = true;
        w.known.clear();
        w.batch_of.clear();
        w.current = None;
        w.retry_at = None;
        w.first_track = None;
        w.starting_since = Some(Instant::now());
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
        if self.wave.active {
            self.wave_restart();
            let label = MOODS.iter().chain(&DIVERSITY).chain(&LANGUAGES).find(|(v, _)| *v == value).map_or(value, |(_, l)| *l);
            self.toast(format!("Волна перестроена: {label}"), false);
        }
    }

    /// Запускает ту же станцию заново с текущими параметрами: очередь заменяется, играет новый трек.
    fn wave_restart(&mut self) {
        let (station, label) = (self.wave.station.clone(), self.wave.label.clone());
        self.wave_begin(station, label);
    }

    /// «Встряхнуть»: подобрать будущие треки заново (или просто включить волну).
    pub(crate) fn wave_shake(&mut self) {
        if self.wave.active && self.wave.source == 3 {
            self.wave_likes();
        } else if self.wave.active {
            self.wave_restart();
            self.toast("Волна встряхнута: подбираем новые треки", false);
        } else {
            self.wave_start();
        }
    }

    /// «Назад к привычному»: все параметры по умолчанию, одним запросом.
    pub(crate) fn wave_reset(&mut self) {
        let s = &mut self.wave.settings;
        (s.mood, s.diversity, s.language) = ("all".to_owned(), "default".to_owned(), "any".to_owned());
        self.settings.wave = [s.mood.clone(), s.diversity.clone(), s.language.clone()];
        self.settings_dirty();
        self.wave_start();
        self.toast("Обычная волна с обычными настройками", false);
    }

    /// Просит у сервиса порцию треков. `save_settings` — сначала отправить настройки станции.
    fn wave_fetch(&mut self, kind: Fetch, after: Option<String>, save_settings: bool) {
        self.wave.fetching = true;
        let (api, em, token) = (self.api.clone(), self.emitter(), self.wave.token);
        let settings = self.wave.settings.clone();
        let station = self.wave.station.clone();
        self.rt.spawn(async move {
            if save_settings {
                if let Err(e) = api.wave_settings(&station, &settings).await {
                    // Настройки не принялись — волна всё равно играет, просто с прежними.
                    tracing::warn!("волна: настройки не сохранились: {e}");
                }
            }
            let result = api.wave_tracks(&station, after.as_deref()).await.map_err(Failure::from);
            em.send(Msg::WaveBatch { token, kind, result });
        });
    }

    pub(crate) fn on_wave_batch(&mut self, token: u64, kind: Fetch, result: Result<WaveBatch, Failure>) {
        if token == self.wave.token {
            self.wave.fetching = false;
        }
        if token != self.wave.token || !self.wave.active {
            return;
        }
        let batch = match result {
            Ok(batch) => batch,
            Err(failure) => {
                if kind == Fetch::First {
                    self.wave.active = false;
                    self.wave.starting_since = None;
                } else {
                    self.wave.retry_at = Some(Instant::now() + RETRY_AFTER);
                }
                if let Some(text) = self.fail(failure) {
                    self.toast(format!("Моя волна: {text}"), true);
                }
                return;
            }
        };
        if batch.note != self.wave.note {
            if let Some(text) = &batch.note {
                self.toast(text.clone(), false);
            }
            self.wave.note = batch.note.clone();
        }
        let known = &self.wave.known;
        let fresh: Vec<_> = batch.tracks.into_iter().filter(|t| kind != Fetch::More || !known.contains(&t.id)).collect();
        if fresh.is_empty() {
            if kind == Fetch::First {
                self.wave.active = false;
                self.wave.starting_since = None;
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
                self.wave.first_track = fresh.first().map(|t| t.id.clone());
                self.player.send(Command::PlayTracks { tracks: fresh, start: 0 });
            }
            Fetch::More => {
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
        // Волна запускается: старый трек ещё играет, это не выбор пользователя.
        if let Some(since) = self.wave.starting_since {
            let arrived = self.wave.first_track.is_some() && id == self.wave.first_track;
            if arrived || since.elapsed() > Duration::from_secs(25) {
                self.wave.starting_since = None;
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(300));
                return;
            }
        }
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
                ui.add_space(4.0);

                let hero = active && (self.state.track.is_some() || starting);
                let height = if hero { 480.0 } else { 380.0 };
                let avail = ui.available_width();
                // В широком окне параметры крутятся колесом слева, в узком — идут чипами под карточкой.
                let wide = avail >= 760.0;
                let (row, _) = ui.allocate_exact_size(vec2(avail, height), Sense::hover());
                let hero_rect = if wide { Rect::from_min_max(pos2(row.left() + 300.0, row.top()), row.max) } else { row };
                if wide {
                    let wheel = Rect::from_min_max(row.min, pos2(row.left() + 280.0, row.bottom()));
                    self.wave_wheel(ui, wheel);
                }
                ui.scope_builder(egui::UiBuilder::new().max_rect(hero_rect), |ui| {
                    if hero {
                        self.wave_hero(ui, starting);
                    } else {
                        self.wave_card(ui, active, playing, starting);
                    }
                });
                if !wide {
                    ui.add_space(20.0);
                    self.wave_chips(ui, "Настроение", 0, &MOODS);
                    self.wave_chips(ui, "Новизна", 1, &DIVERSITY);
                    ui.horizontal_wrapped(|ui| {
                        if widgets::pill(ui, "Обычная волна", self.wave.source == 0 && active).clicked() {
                            self.actions.push(Action::WaveReset);
                        }
                        if widgets::pill(ui, "Аниме", self.wave.source == 2 && active).clicked() {
                            self.actions.push(Action::WaveAnime);
                        }
                        if widgets::pill(ui, "По любимым трекам", self.wave.source == 3 && active).clicked() {
                            self.actions.push(Action::WaveLikes);
                        }
                    });
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("Настройки применяются сразу: следующие треки подберутся заново.")
                            .size(12.5)
                            .color(theme::text_faint()),
                    );
                }
                self.wave_by_track(ui);
                ui.add_space(24.0);
            });
        });
    }

    /// Карточка «включить волну» (пока волна не играет): чёрный фон, мягкие пятна цвета, крупная кнопка.
    fn wave_card(&mut self, ui: &mut Ui, active: bool, playing: bool, starting: bool) {
        let width = ui.available_width();
        let height = 380.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let time = ui.input(|i| i.time) as f32;
        ui.ctx().request_repaint_after(Duration::from_millis(50));
        let painter = ui.painter_at(rect);
        let look = wave_look(0.0);
        let drift = |k: f32| vec2((time * 0.3 + k).sin() * 40.0, (time * 0.23 + k * 2.0).cos() * 26.0);
        let c = rect.center();
        glow_card(
            &painter,
            rect,
            theme::r(26.0),
            look.base,
            &[
                (c + vec2(width * 0.2, -90.0) + drift(0.0), height * 0.9, look.glows[0]),
                (c + vec2(-width * 0.05, 120.0) + drift(2.0), height * 0.7, look.glows[1]),
                (c + vec2(-width * 0.28, -60.0) + drift(4.0), height * 0.6, look.glows[2]),
            ],
        );

        painter.circle_filled(pos2(rect.left() + 34.0, rect.top() + 34.0), 4.0, theme::accent());
        painter.text(
            pos2(rect.left() + 48.0, rect.top() + 34.0),
            Align2::LEFT_CENTER,
            if active { "Играет волна" } else { "Бесконечная музыка под твой вкус" },
            FontId::proportional(13.5),
            look.ink.gamma_multiply(0.84),
        );

        let white = look.ink;
        // Заголовок подгоняется под ширину карточки, чтобы не упираться в края.
        let mut size = 84.0;
        let galley = loop {
            let galley = painter.layout_no_wrap("МОЯ ВОЛНА".to_owned(), FontId::proportional(size), white);
            if galley.size().x <= width - 56.0 || size <= 30.0 {
                break galley;
            }
            size -= 4.0;
        };
        let at = pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 138.0 - galley.size().y / 2.0);
        for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 0.0)] {
            painter.galley(at + d, galley.clone(), white);
        }
        let caption = if active {
            match &self.state.track {
                Some(track) => format!("{} — {}", track.artist_line(), track.title),
                None => "Подбираем треки…".to_owned(),
            }
        } else {
            "Сервис подбирает треки и учитывает, что ты пропускаешь".to_owned()
        };
        let galley = crate::list::fit(&painter, &caption, FontId::proportional(15.0), look.ink.gamma_multiply(0.78), width - 48.0);
        painter.galley(pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 212.0), galley, white);

        let center = pos2(rect.center().x, rect.top() + 300.0);
        let button = Rect::from_center_size(center, vec2(84.0, 84.0));
        let response = ui.interact(button, ui.scope_id().with("wave-button"), Sense::click());
        let fill = if response.hovered() { theme::accent().gamma_multiply(1.12) } else { theme::accent() };
        painter.circle_filled(center, 42.0, fill);
        if starting {
            let points = (0..=16)
                .map(|i| {
                    let a = time * 6.0 + i as f32 * 0.22;
                    center + vec2(a.cos(), a.sin()) * 18.0
                })
                .collect();
            painter.add(Shape::line(points, Stroke::new(3.0, theme::on_accent())));
        } else if playing {
            icons::pause_solid(&painter, center, 34.0, theme::on_accent());
        } else {
            icons::play_solid(&painter, center + vec2(2.0, 0.0), 34.0, theme::on_accent());
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !starting {
            self.actions.push(if active { Action::Toggle } else { Action::WaveStart });
        }
    }

    /// Колесо параметров: крутится колесом мыши или перетаскиванием, края плавно гаснут.
    fn wave_wheel(&mut self, ui: &mut Ui, rect: Rect) {
        const STEP: f32 = 82.0;
        enum Kind {
            Shake,
            Reset,
            Anime,
            Likes,
            Set(usize, &'static str),
        }
        let s = self.wave.settings.clone();
        let source = if self.wave.active { self.wave.source } else { 0 };
        // (действие, подпись сверху, название, выбрано ли, значок)
        let mut items: Vec<(Kind, &str, &str, bool, &str)> = vec![(Kind::Shake, "", "Встряхнуть Мою волну", false, "shake")];
        for (value, label) in MOODS {
            items.push((Kind::Set(0, value), "Настроение", label, s.mood == value, mood_icon(value)));
        }
        for (value, label) in DIVERSITY {
            items.push((Kind::Set(1, value), "Новизна", label, s.diversity == value, diversity_icon(value)));
        }
        // Стрелка назад разделяет настройки и источники и возвращает обычную волну.
        items.push((Kind::Reset, "", "Обычная волна", source == 0 && self.wave.active, "reset"));
        items.push((Kind::Anime, "Источник", "Аниме", source == 2, "anime"));
        items.push((Kind::Likes, "Источник", "По любимым трекам", source == 3, "likes"));

        const PAD: f32 = 36.0;
        let total = items.len() as f32 * STEP + 2.0 * PAD;
        let max_scroll = (total - rect.height()).max(0.0);
        let response = ui.interact(rect, ui.scope_id().with("wave-wheel"), Sense::click_and_drag());
        if response.hovered() {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0.0 {
                self.wave.wheel -= delta;
                // Колесо забирает прокрутку себе, страница под ним стоит.
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        if response.dragged() {
            self.wave.wheel -= response.drag_delta().y;
        }
        self.wave.wheel = self.wave.wheel.clamp(0.0, max_scroll);

        let painter = ui.painter_at(rect);
        let pointer = response.hover_pos();
        let mut clicked = None;
        for (i, (_, caption, label, selected, icon)) in items.iter().enumerate() {
            let top = rect.top() + PAD + i as f32 * STEP - self.wave.wheel;
            let row = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), STEP));
            if row.bottom() < rect.top() || row.top() > rect.bottom() {
                continue;
            }
            // Чем ближе к краю, тем бледнее.
            let edge = (row.center().y - rect.top()).min(rect.bottom() - row.center().y);
            let fade = (edge / 70.0).clamp(0.12, 1.0);
            let hovered = pointer.is_some_and(|p| row.contains(p));
            let center = pos2(row.left() + 40.0, row.center().y);
            let lively = if *selected || hovered { 1.0 } else { 0.7 };
            // Круглая подложка, а в ней линейный значок в цветах темы.
            let disc = if *selected { theme::accent().gamma_multiply(0.22 * fade) } else { theme::overlay((20.0 * lively * fade) as u8) };
            painter.circle_filled(center, 28.0, disc);
            if *selected {
                painter.circle_stroke(center, 28.0, Stroke::new(2.0, theme::accent().gamma_multiply(fade)));
            }
            let ink = if *selected { theme::accent() } else if hovered { theme::text() } else { theme::text_weak() };
            wheel_icon(&painter, icon, center, 13.0, ink.gamma_multiply(fade));
            let x = row.left() + 86.0;
            let width = row.right() - x - 6.0;
            let main = if *selected { theme::accent() } else if hovered { theme::text() } else { theme::text_weak() };
            if caption.is_empty() {
                let galley = crate::list::fit(&painter, label, FontId::proportional(16.0), main.gamma_multiply(fade), width);
                painter.galley(pos2(x, row.center().y - galley.size().y / 2.0), galley, main);
            } else {
                let small = crate::list::fit(&painter, caption, FontId::proportional(12.5), theme::text_faint().gamma_multiply(fade), width);
                let big = crate::list::fit(&painter, label, FontId::proportional(17.0), main.gamma_multiply(fade), width);
                let total_h = small.size().y + big.size().y + 2.0;
                let y = row.center().y - total_h / 2.0;
                painter.galley(pos2(x, y), small.clone(), main);
                painter.galley(pos2(x, y + small.size().y + 2.0), big, main);
            }
            let at = response.interact_pointer_pos().or(pointer);
            if response.clicked() && at.is_some_and(|p| row.contains(p)) {
                clicked = Some(i);
            }
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if let Some(i) = clicked {
            match items[i].0 {
                Kind::Shake => self.actions.push(Action::WaveShake),
                Kind::Reset => self.actions.push(Action::WaveReset),
                Kind::Anime => self.actions.push(Action::WaveAnime),
                Kind::Likes => self.actions.push(Action::WaveLikes),
                Kind::Set(index, value) => self.actions.push(Action::WaveSetting(index, value)),
            }
        }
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
}

// ---- вид «как у больших плееров»: чёрный фон, мягкие пятна цвета, крупное имя исполнителя ----

/// Скруглённая карточка с мягкими цветными пятнами. Цвет считается в каждой вершине сетки,
/// которая повторяет скруглённый прямоугольник, поэтому пятна не вылезают за углы.
fn glow_card(painter: &egui::Painter, rect: Rect, radius: f32, base: egui::Color32, blobs: &[(egui::Pos2, f32, egui::Color32)]) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let radius = radius.min(rect.width().min(rect.height()) / 2.0);
    // Контур: дуги в углах и прямые стороны с частыми точками, чтобы цвет вдоль края не терялся.
    let mut edge: Vec<egui::Pos2> = Vec::new();
    let arcs = [
        (pos2(rect.right() - radius, rect.top() + radius), 1.5 * PI),
        (pos2(rect.right() - radius, rect.bottom() - radius), 0.0),
        (pos2(rect.left() + radius, rect.bottom() - radius), FRAC_PI_2),
        (pos2(rect.left() + radius, rect.top() + radius), PI),
    ];
    for (center, start) in arcs {
        for k in 0..=12 {
            let a = start + FRAC_PI_2 * k as f32 / 12.0;
            edge.push(center + vec2(a.cos(), a.sin()) * radius);
        }
    }
    let mut dense: Vec<egui::Pos2> = Vec::new();
    for (index, &from) in edge.iter().enumerate() {
        let to = edge[(index + 1) % edge.len()];
        let steps = ((to - from).length() / 14.0).ceil().max(1.0) as u32;
        for k in 0..steps {
            dense.push(from.lerp(to, k as f32 / steps as f32));
        }
    }
    let sample = |p: egui::Pos2| {
        let mut c = [f32::from(base.r()), f32::from(base.g()), f32::from(base.b())];
        for (center, reach, color) in blobs {
            let f = (1.0 - p.distance(*center) / reach).max(0.0);
            let [r, g, b, a] = color.to_srgba_unmultiplied();
            let a = f32::from(a) / 255.0 * f;
            c[0] += (f32::from(r) - c[0]) * a;
            c[1] += (f32::from(g) - c[1]) * a;
            c[2] += (f32::from(b) - c[2]) * a;
        }
        egui::Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8)
    };
    const RINGS: usize = 10;
    let middle = rect.center();
    let n = dense.len();
    let mut mesh = egui::Mesh::default();
    // Внешнее кольцо толщиной в пиксель с нулевой прозрачностью сглаживает край.
    for &p in &dense {
        let out = p + (p - middle).normalized() * 1.0;
        mesh.colored_vertex(out, egui::Color32::TRANSPARENT);
    }
    for ring in 0..RINGS {
        let t = ring as f32 / RINGS as f32;
        for &p in &dense {
            let at = p.lerp(middle, t);
            mesh.colored_vertex(at, sample(at));
        }
    }
    let hub = (n * (RINGS + 1)) as u32;
    mesh.colored_vertex(middle, sample(middle));
    for ring in 0..=RINGS {
        for i in 0..n {
            let a = (ring * n + i) as u32;
            let b = (ring * n + (i + 1) % n) as u32;
            if ring < RINGS {
                let c = ((ring + 1) * n + i) as u32;
                let d = ((ring + 1) * n + (i + 1) % n) as u32;
                mesh.add_triangle(a, b, c);
                mesh.add_triangle(b, d, c);
            } else {
                mesh.add_triangle(a, b, hub);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Цвета карточки волны берутся из текущей темы, в том числе из своей.
struct WaveLook {
    base: egui::Color32,
    glows: [egui::Color32; 3],
    ink: egui::Color32,
    light: bool,
}

fn wave_look(shift: f32) -> WaveLook {
    let p = theme::p();
    let accent = egui::ecolor::Hsva::from(theme::accent());
    let turn = |d: f32, alpha: u8| {
        let mut c = accent;
        c.h = (c.h + d).rem_euclid(1.0);
        let c: egui::Color32 = c.into();
        egui::Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
    };
    let bg = egui::Color32::from_rgb(p.bg.r(), p.bg.g(), p.bg.b());
    let (base, ink) = if p.light {
        (bg, egui::Color32::from_rgb(0x1B, 0x1B, 0x22))
    } else {
        (bg.gamma_multiply(0.55), egui::Color32::WHITE)
    };
    WaveLook { base, glows: [turn(shift, 200), turn(shift - 0.06, 170), turn(shift + 0.07, 150)], ink, light: p.light }
}

fn pill_fill(look: &WaveLook, hover: bool) -> egui::Color32 {
    let alpha = if hover { 160 } else { 120 };
    if look.light {
        egui::Color32::from_white_alpha(alpha)
    } else {
        egui::Color32::from_black_alpha(alpha)
    }
}

fn mood_icon(value: &str) -> &'static str {
    match value {
        "fun" => "fun",
        "active" => "active",
        "calm" => "calm",
        "sad" => "sad",
        _ => "any",
    }
}

fn diversity_icon(value: &str) -> &'static str {
    match value {
        "favorite" => "favorite",
        "popular" => "popular",
        "discover" => "discover",
        _ => "default",
    }
}

/// Линейные значки колеса. Координаты от -1 до 1, `r` — половина стороны в пикселях.
fn wheel_icon(painter: &egui::Painter, name: &str, c: egui::Pos2, r: f32, col: egui::Color32) {
    use std::f32::consts::{PI, TAU};
    let pt = |x: f32, y: f32| c + vec2(x, y) * r;
    let stroke = Stroke::new(1.8, col);
    let line = |pts: Vec<egui::Pos2>, closed: bool| {
        painter.add(if closed { Shape::closed_line(pts, stroke) } else { Shape::line(pts, stroke) });
    };
    let arc = |cx: f32, cy: f32, rad: f32, from: f32, to: f32| -> Vec<egui::Pos2> {
        (0..=24)
            .map(|k| {
                let a = (from + (to - from) * k as f32 / 24.0).to_radians();
                pt(cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect()
    };
    match name {
        "shake" => icons::shuffle(painter, c, r * 1.6, col),
        "any" => {
            for (x, h) in [(-0.6, 0.4), (0.0, 0.95), (0.6, 0.65)] {
                line(vec![pt(x, -h), pt(x, h)], false);
            }
        }
        "fun" => {
            painter.circle_stroke(c, r * 0.9, stroke);
            for x in [-0.33, 0.33] {
                painter.circle_filled(pt(x, -0.22), r * 0.1, col);
            }
            line(arc(0.0, 0.05, 0.5, 25.0, 155.0), false);
        }
        "active" => line(
            vec![pt(0.25, -1.0), pt(-0.55, 0.15), pt(0.0, 0.15), pt(-0.25, 1.0), pt(0.55, -0.2), pt(0.0, -0.2)],
            true,
        ),
        "calm" => {
            for dy in [-0.35, 0.35] {
                let pts = (0..=20).map(|k| {
                    let x = -1.0 + 2.0 * k as f32 / 20.0;
                    pt(x, dy + 0.25 * (x * PI * 1.5).sin())
                });
                line(pts.collect(), false);
            }
        }
        "sad" => {
            let mut pts = vec![pt(0.0, -1.0)];
            pts.extend(arc(0.0, 0.3, 0.62, -35.0, 215.0));
            line(pts, true);
        }
        "default" => {
            painter.circle_stroke(c, r * 0.85, stroke);
            painter.circle_filled(c, r * 0.22, col);
        }
        "favorite" => {
            let pts = (0..48).map(|k| {
                let t = k as f32 / 48.0 * TAU;
                let x = 16.0 * t.sin().powi(3) / 17.0;
                let y = -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()) / 17.0;
                pt(x, y * 0.95 + 0.05)
            });
            line(pts.collect(), true);
        }
        "popular" => {
            line(vec![pt(-0.95, 0.55), pt(-0.3, -0.1), pt(0.15, 0.3), pt(0.9, -0.55)], false);
            line(vec![pt(0.45, -0.55), pt(0.9, -0.55), pt(0.9, -0.1)], false);
        }
        "discover" => line(
            vec![pt(0.0, -1.0), pt(0.22, -0.22), pt(1.0, 0.0), pt(0.22, 0.22), pt(0.0, 1.0), pt(-0.22, 0.22), pt(-1.0, 0.0), pt(-0.22, -0.22)],
            true,
        ),
        "reset" => {
            // Разворот: линия идёт вправо, делает петлю и возвращается влево со стрелкой.
            let mut pts = vec![pt(-0.55, -0.5), pt(0.2, -0.5)];
            pts.extend(arc(0.2, 0.0, 0.5, -90.0, 90.0));
            pts.push(pt(-0.9, 0.5));
            line(pts, false);
            line(vec![pt(-0.2, -0.95), pt(-0.7, -0.5), pt(-0.2, -0.05)], false);
        }
        "anime" => {
            for k in 0..5 {
                let a = -PI / 2.0 + k as f32 * TAU / 5.0;
                painter.circle_stroke(pt(0.5 * a.cos(), 0.5 * a.sin()), r * 0.38, stroke);
            }
            painter.circle_filled(c, r * 0.14, col);
        }
        "likes" => {
            line(arc(0.0, 0.1, 0.8, 180.0, 360.0), false);
            for x in [-0.8, 0.8] {
                line(vec![pt(x, 0.1), pt(x, 0.45)], false);
                painter.rect_filled(egui::Rect::from_center_size(pt(x, 0.5), vec2(r * 0.4, r * 0.7)), r * 0.15, col);
            }
        }
        _ => {}
    }
}

impl NotaApp {
    fn wave_hero(&mut self, ui: &mut Ui, starting: bool) {
        let track = self.state.track.clone();
        let playing = self.state.status == Status::Playing;
        let width = ui.available_width();
        let height = 480.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let time = if playing { ui.input(|i| i.time) as f32 } else { 0.0 };
        if playing || starting {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        let seed = track.as_ref().map_or(0, |t| t.id.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))));
        // Цвет берётся из темы, а трек лишь слегка сдвигает оттенок.
        let look = wave_look(((seed % 100) as f32 / 100.0 - 0.5) * 0.12);
        let painter = ui.painter_at(rect);
        let radius = theme::r(26.0);
        // Пятна цвета медленно плывут, пока музыка играет.
        let drift = |k: f32| vec2((time * 0.3 + k).sin() * 40.0, (time * 0.23 + k * 2.0).cos() * 26.0);
        let c = rect.center();
        glow_card(
            &painter,
            rect,
            radius,
            look.base,
            &[
                (c + vec2(0.0, -70.0) + drift(0.0), height * 0.62, look.glows[0]),
                (c + vec2(-width * 0.12, -20.0) + drift(2.0), height * 0.46, look.glows[1]),
                (c + vec2(width * 0.14, -90.0) + drift(4.0), height * 0.42, look.glows[2]),
            ],
        );

        // Подписи сверху.
        let mut top = rect.top() + 16.0;
        if let Some(label) = &self.wave.label {
            let text = match self.wave.source {
                1 => format!("Волна по треку: {label}"),
                3 => format!("Волна по любимому: {label}"),
                _ => format!("Волна: {label}"),
            };
            let galley = crate::list::fit(&painter, &text, FontId::proportional(13.5), look.ink.gamma_multiply(0.82), width - 250.0);
            painter.galley(pos2(rect.left() + 20.0, top + 8.0 - galley.size().y / 2.0), galley, look.ink);
            top += 22.0;
        }
        if let Some(note) = &self.wave.note {
            painter.text(pos2(rect.left() + 20.0, top + 8.0), Align2::LEFT_CENTER, note, FontId::proportional(13.0), theme::accent());
        }
        if self.wave.label.is_some() {
            let back = Rect::from_center_size(pos2(rect.right() - 110.0, rect.top() + 24.0), vec2(190.0, 30.0));
            let hit = ui.interact(back, ui.scope_id().with("wave-back"), Sense::click());
            let fill = if hit.hovered() { look.ink.gamma_multiply(0.18) } else { look.ink.gamma_multiply(0.10) };
            painter.rect_filled(back, 15.0, fill);
            painter.text(back.center(), Align2::CENTER_CENTER, "Обычная волна", FontId::proportional(13.5), theme::accent());
            if hit.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.actions.push(Action::WaveStart);
            }
        }

        // Крупное имя исполнителя.
        let name = match &track {
            Some(t) => t.artists.first().map_or_else(|| t.title.clone(), |a| a.name.clone()),
            None => "Подбираем…".to_owned(),
        }
        .to_uppercase();
        let mut size = 92.0;
        let white = look.ink;
        let galley = loop {
            let galley = painter.layout_no_wrap(name.clone(), FontId::proportional(size), white);
            if galley.size().x <= width - 56.0 || size <= 26.0 {
                break galley;
            }
            size -= 4.0;
        };
        let at = pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 150.0 - galley.size().y / 2.0);
        // Двойной проход делает начертание плотнее.
        for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 0.0)] {
            painter.galley(at + d, galley.clone(), white);
        }

        // Обложка трека, который поставил автор.
        let cover = Rect::from_center_size(pos2(rect.center().x, rect.top() + 272.0), vec2(96.0, 96.0));
        if let Some(track) = &track {
            let texture = track.cover.as_deref().and_then(|url| self.covers.get(url, 200));
            widgets::cover(ui, cover, texture, theme::r(10.0));
        }

        // Название трека и сердце.
        let pill_w = (width - 140.0).clamp(220.0, 440.0);
        let pill = Rect::from_center_size(pos2(rect.center().x - 24.0, rect.top() + 352.0), vec2(pill_w, 48.0));
        painter.rect_filled(pill, 24.0, pill_fill(&look, false));
        let title = track.as_ref().map_or("Подбираем треки…".to_owned(), |t| t.title.clone());
        let galley = crate::list::fit(&painter, &title, FontId::proportional(16.0), look.ink.gamma_multiply(0.92), pill_w - 36.0);
        painter.galley(pos2(pill.center().x - galley.size().x / 2.0, pill.center().y - galley.size().y / 2.0), galley, white);
        if let Some(track) = &track {
            let liked = self.liked_ids.contains(&track.id);
            let heart = Rect::from_center_size(pos2(pill.right() + 30.0, pill.center().y), vec2(48.0, 48.0));
            let hit = ui.interact(heart, ui.scope_id().with("wave-heart"), Sense::click());
            painter.circle_filled(heart.center(), 24.0, pill_fill(&look, hit.hovered()));
            let color = if liked { theme::heart() } else { look.ink.gamma_multiply(0.86) };
            icons::heart(&painter, heart.center(), 22.0, color, liked);
            if hit.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.actions.push(Action::Like { track: (**track).clone(), liked: !liked });
            }
        }

        // Кнопки управления.
        let y = rect.top() + 425.0;
        let button = |ui: &mut Ui, center: egui::Pos2, size: f32, name: &'static str| {
            let area = Rect::from_center_size(center, vec2(size, size));
            let hit = ui.interact(area, ui.scope_id().with(name), Sense::click());
            (hit.hovered(), hit.on_hover_cursor(egui::CursorIcon::PointingHand).clicked())
        };
        let dim = look.ink.gamma_multiply(0.78);
        let (_, prev) = button(ui, pos2(rect.center().x - 96.0, y), 48.0, "wave-prev");
        icons::prev(&painter, pos2(rect.center().x - 96.0, y), 26.0, dim);
        let (hover, toggle) = button(ui, pos2(rect.center().x, y), 68.0, "wave-play");
        let fill = if hover { theme::accent().gamma_multiply(1.12) } else { theme::accent() };
        painter.circle_filled(pos2(rect.center().x, y), 34.0, fill);
        if starting || self.state.status == Status::Loading {
            let t = ui.input(|i| i.time) as f32;
            let points = (0..=16).map(|i| {
                let a = t * 6.0 + i as f32 * 0.22;
                pos2(rect.center().x, y) + vec2(a.cos(), a.sin()) * 16.0
            });
            painter.add(Shape::line(points.collect(), Stroke::new(3.0, theme::on_accent())));
            ui.ctx().request_repaint();
        } else if playing {
            icons::pause_solid(&painter, pos2(rect.center().x, y), 30.0, theme::on_accent());
        } else {
            icons::play_solid(&painter, pos2(rect.center().x + 2.0, y), 30.0, theme::on_accent());
        }
        let (_, next) = button(ui, pos2(rect.center().x + 96.0, y), 48.0, "wave-next");
        icons::next(&painter, pos2(rect.center().x + 96.0, y), 26.0, dim);
        if prev {
            self.actions.push(Action::Send(Command::Previous));
        }
        if toggle && !starting {
            self.actions.push(Action::Toggle);
        }
        if next {
            self.actions.push(Action::Send(Command::Next));
        }
    }

    /// Поле «найти трек и включить волну по нему».
    fn wave_by_track(&mut self, ui: &mut Ui) {
        ui.add_space(20.0);
        ui.label(RichText::new("Волна по треку").size(18.0).color(theme::text()));
        ui.label(
            RichText::new("Найди песню, и волна подберёт музыку, похожую на неё. Так же можно из меню трека в любом списке.")
                .size(13.5)
                .color(theme::text_weak()),
        );
        ui.add_space(6.0);
        let enter = ui
            .horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.wave.query).desired_width(320.0).hint_text("Название трека или исполнитель"),
                );
                let go = widgets::pill(ui, "Найти", false).clicked();
                (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || go
            })
            .inner;
        if enter && !self.wave.query.trim().is_empty() && !self.wave.searching {
            self.wave_search();
        }
        if self.wave.searching {
            ui.label(RichText::new("Ищу…").color(theme::text_weak()));
        }
        let mut start = None;
        for track in self.wave.found.iter().take(6) {
            ui.horizontal(|ui| {
                if widgets::pill(ui, "Включить", true).clicked() {
                    start = Some(track.clone());
                }
                ui.label(RichText::new(format!("{} — {}", track.artist_line(), track.title)).color(theme::text()));
            });
        }
        if let Some(track) = start {
            self.wave.found.clear();
            self.wave_start_track(&track);
        }
    }

    pub(crate) fn wave_search(&mut self) {
        self.wave.searching = true;
        let (api, em, query) = (self.api.clone(), self.emitter(), self.wave.query.trim().to_owned());
        self.rt.spawn(async move {
            let result = api.search(&query).await.map(|r| r.tracks).map_err(Failure::from);
            em.send(Msg::WaveFound(result));
        });
    }

    pub(crate) fn on_wave_found(&mut self, result: Result<Vec<ym_api::Track>, Failure>) {
        self.wave.searching = false;
        match result {
            Ok(tracks) => {
                self.wave.found = tracks.into_iter().filter(|t| t.available).take(6).collect();
                if self.wave.found.is_empty() {
                    self.toast("Ничего не нашлось", false);
                }
            }
            Err(failure) => {
                if let Some(text) = self.fail(failure) {
                    self.toast(format!("Поиск: {text}"), true);
                }
            }
        }
    }
}
