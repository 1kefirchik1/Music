//! «Перенос»: списки из Spotify, SoundCloud и других сервисов превращаются в плейлист
//! Яндекс Музыки. Берутся только названия и исполнители из файла выгрузки или из
//! вставленного текста; аудио не копируется.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{self, vec2, RichText, Sense, Ui};
use ym_api::import::{self, Options, Progress, Report, WantedList};

use crate::app::{Action, Loadable, Msg, NotaApp, View};
use crate::{theme, widgets};

/// Файлы больше этого размера не читаем: это точно не список треков.
const MAX_FILE: u64 = 16 * 1024 * 1024;

pub(crate) enum Phase {
    Idle,
    Running { done: usize, total: usize, found: usize, cancel: Arc<AtomicBool> },
    Done(Report),
    Failed(String),
}

pub(crate) struct TransferState {
    pub text: String,
    pub source: String,
    pub lists: Vec<WantedList>,
    pub selected: usize,
    pub like: bool,
    pub phase: Phase,
    /// Прокрутить страницу к ходу переноса при следующем показе.
    pub scroll: bool,
}

impl Default for TransferState {
    fn default() -> Self {
        Self { text: String::new(), source: String::new(), lists: Vec::new(), selected: 0, like: false, phase: Phase::Idle, scroll: false }
    }
}

pub(crate) enum TransferMsg {
    Progress(Progress),
    Done(Result<Report, String>),
}

impl NotaApp {
    pub(crate) fn transfer_pick(&mut self) {
        if !self.hooks.can_pick_file() {
            self.toast("Перетащи файл прямо в окно программы или вставь текст", false);
            return;
        }
        let em = self.emitter();
        self.hooks.pick_list_file(Box::new(move |path| em.send(Msg::TransferPicked(path))));
    }

    /// Читает файл на отдельном потоке и присылает текст.
    pub(crate) fn transfer_read(&mut self, path: PathBuf) {
        let em = self.emitter();
        std::thread::spawn(move || {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let result = std::fs::metadata(&path)
                .map_err(|e| e.to_string())
                .and_then(|m| if m.len() > MAX_FILE { Err("файл слишком большой".to_owned()) } else { Ok(()) })
                .and_then(|()| std::fs::read(&path).map_err(|e| e.to_string()))
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
            em.send(Msg::TransferText { name, result });
        });
    }

    pub(crate) fn transfer_parse(&mut self, name: &str, text: &str) {
        let lists = import::parse(name, text);
        if lists.is_empty() {
            self.toast("Не нашёл в этом тексте ни одного трека", true);
        }
        self.transfer.source = name.to_owned();
        self.transfer.lists = lists;
        self.transfer.selected = 0;
        self.transfer.phase = Phase::Idle;
    }

    pub(crate) fn transfer_start(&mut self) {
        let Some(list) = self.transfer.lists.get(self.transfer.selected).cloned() else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        let total = list.tracks.len().min(import::MAX_TRACKS);
        self.transfer.phase = Phase::Running { done: 0, total, found: 0, cancel: cancel.clone() };
        self.transfer.scroll = true;
        let (api, em, like) = (self.api.clone(), self.emitter(), self.transfer.like);
        self.rt.spawn(async move {
            let em2 = em.clone();
            let mut progress = move |p| em2.send(Msg::Transfer(TransferMsg::Progress(p)));
            let result = import::run(&*api, &list, &Options { like }, &cancel, &mut progress).await;
            em.send(Msg::Transfer(TransferMsg::Done(result.map_err(|e| e.to_string()))));
        });
    }

    pub(crate) fn on_transfer(&mut self, msg: TransferMsg) {
        match msg {
            TransferMsg::Progress(Progress::Searching { done, total, found }) => {
                if let Phase::Running { done: d, total: t, found: f, .. } = &mut self.transfer.phase {
                    (*d, *t, *f) = (done, total, found);
                }
            }
            TransferMsg::Progress(Progress::Writing) => {}
            TransferMsg::Done(Ok(report)) => {
                // Новый плейлист и лайки появятся при следующем открытии разделов.
                self.playlists = Loadable::Idle;
                if report.liked > 0 {
                    self.liked = Loadable::Idle;
                }
                self.transfer.phase = Phase::Done(report);
                self.transfer.scroll = true;
            }
            TransferMsg::Done(Err(text)) => self.transfer.phase = Phase::Failed(text),
        }
    }

    pub(crate) fn view_transfer(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            crate::views::page_margin(ui, |ui| {
                ui.label(RichText::new("Перенос музыки").size(30.0).color(theme::text()));
                ui.label(
                    RichText::new("Плейлисты и лайки из Spotify, SoundCloud и других сервисов — в Яндекс Музыку. Копируются только названия, музыку слушаешь по своей подписке.")
                        .color(theme::text_weak()),
                );
                ui.add_space(14.0);
                self.transfer_help(ui);
                ui.add_space(14.0);

                let running = matches!(self.transfer.phase, Phase::Running { .. });
                ui.horizontal(|ui| {
                    if widgets::pill(ui, "Выбрать файл", true).clicked() && !running {
                        self.transfer_pick();
                    }
                    if !self.transfer.source.is_empty() {
                        ui.label(RichText::new(&self.transfer.source).color(theme::text_weak()));
                    }
                });
                ui.add_space(8.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.transfer.text)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text("Или вставь список: «Исполнитель - Название», по строке на трек"),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::pill(ui, "Разобрать текст", false).clicked() && !running && !self.transfer.text.trim().is_empty() {
                        let text = std::mem::take(&mut self.transfer.text);
                        self.transfer_parse("Импорт", &text);
                    }
                });

                if !self.transfer.lists.is_empty() {
                    ui.add_space(18.0);
                    self.transfer_choose(ui, running);
                }
                self.transfer_status(ui);
            });
        });
    }

    fn transfer_help(&self, ui: &mut Ui) {
        let weak = theme::text_weak();
        for (title, text) in [
            ("Spotify", "сайт Spotify → Аккаунт → Конфиденциальность → «Скачать данные» (данные аккаунта). Из архива возьми Playlist1.json (плейлисты) или YourLibrary.json (лайки). Подойдёт и CSV из Exportify."),
            ("SoundCloud и остальные", "любой текст: «Исполнитель - Название», по строке на трек. Файлы .txt, .csv, .json можно просто бросить в окно."),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(title).color(theme::text()));
                ui.label(RichText::new(text).size(13.5).color(weak));
            });
            ui.add_space(4.0);
        }
    }

    fn transfer_choose(&mut self, ui: &mut Ui, running: bool) {
        ui.label(RichText::new("Что перенести").size(14.0).color(theme::text_weak()));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (i, list) in self.transfer.lists.iter().enumerate() {
                let label = format!("{} · {}", list.name, list.tracks.len());
                if widgets::chip(ui, &label, i == self.transfer.selected).clicked() && !running {
                    self.transfer.selected = i;
                    self.transfer.phase = Phase::Idle;
                }
            }
        });
        let Some(list) = self.transfer.lists.get(self.transfer.selected) else { return };
        let total = list.tracks.len();
        let used = total.min(import::MAX_TRACKS);
        let name = list.name.clone();
        ui.add_space(8.0);
        ui.add_enabled_ui(!running, |ui| {
            ui.checkbox(&mut self.transfer.like, "Ещё добавить найденное в «Мне нравится»");
        });
        let minutes = (used as f32 * 0.7 / 60.0).ceil().max(1.0) as u32;
        let mut note = format!("{}, примерно {minutes} мин: на каждый трек уходит один запрос к Яндексу, их нельзя слать слишком часто.", theme::tracks_word(total));
        if total > used {
            note.push_str(&format!(" За раз переносятся первые {used}."));
        }
        ui.label(RichText::new(note).size(13.0).color(theme::text_faint()));
        ui.add_space(8.0);
        if !running && widgets::pill(ui, &format!("Перенести «{name}»"), true).clicked() {
            self.transfer_start();
        }
    }

    fn transfer_status(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        match &self.transfer.phase {
            Phase::Idle => {}
            Phase::Running { done, total, found, cancel } => {
                let (done, total, found, cancel) = (*done, *total, *found, cancel.clone());
                let label = ui.label(RichText::new(format!("Ищу в Яндекс Музыке: {done} из {total}, найдено {found}")).color(theme::text()));
                if std::mem::take(&mut self.transfer.scroll) {
                    label.scroll_to_me(Some(egui::Align::Center));
                }
                ui.add_space(6.0);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                ui.painter().rect_filled(rect, 4.0, theme::card());
                let fraction = if total == 0 { 0.0 } else { done as f32 / total as f32 };
                let mut bar = rect;
                bar.set_width(rect.width() * fraction.clamp(0.0, 1.0));
                ui.painter().rect_filled(bar, 4.0, theme::button());
                ui.add_space(8.0);
                if widgets::pill(ui, "Остановить и сохранить найденное", false).clicked() {
                    cancel.store(true, Ordering::Relaxed);
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            }
            Phase::Failed(text) => {
                ui.label(RichText::new(format!("Не получилось: {text}")).color(theme::danger()));
            }
            Phase::Done(report) => {
                let report = report.clone();
                let headline = match &report.playlist {
                    Some(p) => format!("Готово: плейлист «{}». Найдено: {}, не найдено: {}.", p.title, report.found, report.missing.len()),
                    None => "Ничего не нашлось в каталоге Яндекса.".to_owned(),
                };
                let label = ui.label(RichText::new(headline).size(16.0).color(theme::text()));
                if std::mem::take(&mut self.transfer.scroll) {
                    label.scroll_to_me(Some(egui::Align::Min));
                }
                if report.cancelled {
                    ui.label(RichText::new("Поиск остановлен раньше, сохранено то, что успело найтись.").color(theme::text_weak()));
                }
                if report.liked > 0 {
                    ui.label(RichText::new(format!("В «Мне нравится» добавлено: {}.", report.liked)).color(theme::text_weak()));
                }
                if let Some(p) = report.playlist.clone() {
                    ui.add_space(8.0);
                    if widgets::pill(ui, "Открыть плейлист", true).clicked() {
                        self.actions.push(Action::Open(View::Playlist(p)));
                    }
                }
                if !report.missing.is_empty() {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Не нашлось в Яндексе").size(14.0).color(theme::text_weak()));
                    egui::ScrollArea::vertical().id_salt("missing").max_height(220.0).show(ui, |ui| {
                        for line in &report.missing {
                            ui.label(RichText::new(line).size(13.5).color(theme::text_faint()));
                        }
                    });
                }
            }
        }
    }
}
