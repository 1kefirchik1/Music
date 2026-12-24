//! Списки: треки (с виртуальной прокруткой) и строки альбомов, исполнителей, плейлистов.

use std::collections::HashSet;
use std::sync::Arc;

use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, FontId, Galley, Painter, Rect, Response, Sense, Stroke, Ui};
use ym_api::Track;

use std::sync::atomic::{AtomicU8, Ordering};

use crate::app::Action;
use crate::covers::Covers;
use crate::{icons, theme, widgets};

pub const ROW_H: f32 = 60.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ListMode {
    /// Обычный список: двойной щелчок запускает список с этого трека.
    Normal,
    /// Очередь воспроизведения: щелчок переходит к треку, строку можно убрать.
    Queue { current: usize },
}

static NEW_BADGE: AtomicU8 = AtomicU8::new(1);

/// Вид метки «новый» (0 — выключена).
pub fn set_new_badge(kind: u8) {
    NEW_BADGE.store(kind, Ordering::Relaxed);
}

/// Номер дня по календарю (дней с 1970-01-01) для даты `ГГГГ-ММ-ДД`.
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.get(..10)?.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Вышел ли трек за последние 7 дней (и не «из будущего» дальше чем на день).
fn is_new(track: &Track) -> bool {
    let Some(day) = track.released.as_deref().and_then(day_number) else { return false };
    let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else { return false };
    let today = (now.as_secs() / 86_400) as i64;
    (today - 7..=today + 1).contains(&day)
}

pub struct ListCtx<'a> {
    pub covers: &'a mut Covers,
    pub liked: &'a HashSet<String>,
    pub current: Option<&'a str>,
    pub playing: bool,
    pub actions: &'a mut Vec<Action>,
}

/// Текст в одну строку с многоточием, если не помещается.
pub fn fit(painter: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(max_width.max(1.0));
    painter.layout_job(job)
}

/// Имена исполнителей по одному: на каждое можно нажать, чтобы открыть его страницу.
/// Рисуется от `origin`, влезает в `max_w` (остальное заменяется многоточием).
pub fn artist_links<'a>(
    ui: &mut Ui,
    painter: &Painter,
    origin: egui::Pos2,
    artists: &'a [ym_api::ArtistRef],
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Option<&'a ym_api::ArtistRef> {
    let mut x = 0.0;
    let mut clicked = None;
    for (i, artist) in artists.iter().enumerate() {
        let sep = if i == 0 { "" } else { ", " };
        if !sep.is_empty() {
            let galley = painter.layout_no_wrap(sep.to_owned(), font.clone(), color);
            if x + galley.size().x > max_w {
                break;
            }
            painter.galley(origin + vec2(x, 0.0), galley.clone(), color);
            x += galley.size().x;
        }
        let galley = painter.layout_no_wrap(artist.name.clone(), font.clone(), color);
        let width = galley.size().x;
        let last = i + 1 == artists.len();
        if x + width > max_w {
            let room = (max_w - x).max(0.0);
            if room > 20.0 {
                let cut = fit(painter, &artist.name, font.clone(), color, room);
                painter.galley(origin + vec2(x, 0.0), cut, color);
            }
            break;
        }
        let rect = Rect::from_min_size(origin + vec2(x, 0.0), galley.size());
        let response = ui.interact(rect, ui.scope_id().with(("artist-link", origin.x as i32, origin.y as i32, i)), Sense::click());
        let shade = if response.hovered() { theme::text() } else { color };
        painter.galley(rect.min, galley, shade);
        if response.hovered() {
            painter.hline(rect.x_range(), rect.bottom() - 1.0, egui::Stroke::new(1.0, shade));
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            clicked = Some(artist);
        }
        x += width;
        let _ = last;
    }
    clicked
}

/// То же, но сам занимает место в строке.
pub fn artist_links_inline<'a>(
    ui: &mut Ui,
    artists: &'a [ym_api::ArtistRef],
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Option<&'a ym_api::ArtistRef> {
    let height = ui.painter().layout_no_wrap("Ag".to_owned(), font.clone(), color).size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(max_w, height), Sense::hover());
    let painter = ui.painter_at(rect);
    artist_links(ui, &painter, rect.min, artists, font, color, max_w)
}

pub fn open_artist_action(artist: &ym_api::ArtistRef) -> Action {
    Action::OpenArtist { id: artist.id.clone(), name: artist.name.clone(), cover: artist.cover.clone() }
}

pub fn track_list(ui: &mut Ui, lc: &mut ListCtx, key: &str, tracks: &Arc<Vec<Track>>, mode: ListMode) {
    ui.spacing_mut().item_spacing.y = 2.0;
    egui::ScrollArea::vertical()
        .id_salt(key)
        .auto_shrink([false, false])
        .show_rows(ui, ROW_H, tracks.len(), |ui, range| {
            for index in range {
                track_row(ui, lc, tracks, index, mode);
            }
        });
}

fn track_row(ui: &mut Ui, lc: &mut ListCtx, tracks: &Arc<Vec<Track>>, index: usize, mode: ListMode) {
    let track = &tracks[index];
    let width = ui.available_width();
    let (rect, row) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let is_current = match mode {
        ListMode::Queue { current } => current == index,
        ListMode::Normal => lc.current == Some(track.id.as_str()),
    };
    let playable = track.available;
    let hovered = row.contains_pointer();
    let painter = ui.painter_at(rect);
    if is_current {
        painter.rect_filled(rect, theme::r(10.0), theme::selected());
    } else if hovered {
        painter.rect_filled(rect, theme::r(10.0), theme::hover());
    }

    // Обложка с кнопкой «играть» поверх.
    let cover_rect = Rect::from_min_size(rect.left_center() + vec2(10.0, -22.0), vec2(44.0, 44.0));
    let texture = track.cover.as_deref().and_then(|url| lc.covers.get(url, 200));
    widgets::cover(ui, cover_rect, texture, 6.0);
    let cover_hit = ui.interact(cover_rect, row.id.with("cover"), Sense::click());
    if (hovered || is_current) && playable {
        painter.rect_filled(cover_rect, 6.0, Color32::from_black_alpha(150));
        if is_current && lc.playing {
            icons::pause(&painter, cover_rect.center(), 17.0, Color32::WHITE);
        } else {
            icons::play(&painter, cover_rect.center(), 16.0, Color32::WHITE);
        }
    }

    // Правый край: длительность и сердечко.
    let weak = if playable { theme::text_weak() } else { theme::text_faint() };
    let duration = painter.layout_no_wrap(theme::duration(track.duration_ms), FontId::proportional(13.5), weak);
    let duration_x = rect.right() - 16.0 - duration.size().x;
    painter.galley(pos2(duration_x, rect.center().y - duration.size().y / 2.0), duration, weak);
    let heart_rect = Rect::from_center_size(pos2(rect.right() - 16.0 - 46.0 - 18.0, rect.center().y), vec2(34.0, 34.0));
    let is_liked = lc.liked.contains(&track.id);
    let heart_hit = ui.interact(heart_rect, row.id.with("like"), Sense::click());
    if is_liked || hovered || is_current {
        let color = if is_liked {
            theme::heart()
        } else if heart_hit.hovered() {
            theme::text()
        } else {
            theme::text_weak()
        };
        icons::heart(&painter, heart_rect.center(), 19.0, color, is_liked);
    }

    // Название, исполнитель и альбом.
    let badge = if is_new(track) { NEW_BADGE.load(Ordering::Relaxed) } else { 0 };
    let text_left = cover_rect.right() + 14.0 + if badge == 3 { 16.0 } else { 0.0 };
    let right_block = 16.0 + 46.0 + 40.0;
    let show_album = width >= 860.0;
    let album_w = if show_album { (width - 90.0 - right_block) * 0.3 } else { 0.0 };
    let album_x = rect.right() - right_block - album_w;
    let text_right = if show_album { album_x - 16.0 } else { rect.right() - right_block - 8.0 };
    let max_w = (text_right - text_left).max(40.0);

    let title_color = if !playable {
        theme::text_faint()
    } else if is_current {
        theme::accent()
    } else {
        theme::text()
    };
    let font = FontId::proportional(15.0);
    let mut job = LayoutJob::default();
    job.append(&track.title, 0.0, TextFormat::simple(font.clone(), title_color));
    if let Some(version) = &track.version {
        job.append(&format!(" {version}"), 0.0, TextFormat::simple(font, weak));
    }
    job.wrap = TextWrapping::truncate_at_width(max_w);
    let title = painter.layout_job(job);
    let artist_font = FontId::proportional(13.0);
    let artist_h = painter.layout_no_wrap("Ag".to_owned(), artist_font.clone(), weak).size().y;
    let block_h = title.size().y + artist_h + 2.0;
    let top = rect.center().y - block_h / 2.0;
    let artist_y = top + title.size().y + 2.0;
    let title_size = title.size();
    painter.galley(pos2(text_left, top), title, title_color);
    let accent = theme::accent();
    match badge {
        1 => {
            let font = FontId::proportional(11.5);
            let label = painter.layout_no_wrap("NEW".to_owned(), font, theme::on_accent());
            let x = text_left + title_size.x + 8.0;
            if x + label.size().x + 14.0 < text_right {
                let pill = Rect::from_min_size(pos2(x, top + (title_size.y - 18.0) / 2.0), vec2(label.size().x + 14.0, 18.0));
                painter.rect_filled(pill, 6.0, accent);
                painter.galley(pill.center() - label.size() / 2.0, label, theme::on_accent());
            }
        }
        2 => {
            let strip = Rect::from_min_max(pos2(cover_rect.left(), cover_rect.bottom() - 15.0), cover_rect.right_bottom());
            painter.rect_filled(strip, CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 }, accent);
            painter.text(strip.center(), egui::Align2::CENTER_CENTER, "НОВОЕ", FontId::proportional(9.5), theme::on_accent());
        }
        3 => {
            let c = pos2(text_left - 9.0, top + title_size.y / 2.0);
            let (long, short) = (6.0, 1.9);
            let points: Vec<egui::Pos2> = (0..8)
                .map(|i| {
                    let r = if i % 2 == 0 { long } else { short };
                    let a = i as f32 * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
                    c + vec2(a.cos(), a.sin()) * r
                })
                .collect();
            painter.add(egui::Shape::convex_polygon(points, theme::heart(), Stroke::NONE));
        }
        _ => {}
    }
    if badge == 4 {
        let names = track.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
        let used = painter.layout_no_wrap(names, artist_font.clone(), weak).size().x;
        let x = text_left + used + 8.0;
        if x + 100.0 < text_right {
            painter.text(pos2(x, artist_y), egui::Align2::LEFT_TOP, "· Новинка недели", artist_font.clone(), accent);
        }
    }
    let artist_hit = artist_links(ui, &painter, pos2(text_left, artist_y), &track.artists, artist_font, weak, max_w);
    if let Some(artist) = artist_hit {
        lc.actions.push(open_artist_action(artist));
    }
    if show_album {
        if let Some(album) = &track.album {
            let galley = fit(&painter, &album.title, FontId::proportional(13.5), weak, album_w);
            painter.galley(pos2(album_x, rect.center().y - galley.size().y / 2.0), galley, weak);
        }
    }

    // Действия.
    let index_action = |actions: &mut Vec<Action>| match mode {
        ListMode::Normal => actions.push(Action::Play { tracks: tracks.to_vec(), start: index }),
        ListMode::Queue { .. } => actions.push(Action::Jump(index)),
    };
    if heart_hit.clicked() {
        lc.actions.push(Action::Like { track: track.clone(), liked: !is_liked });
    } else if playable && (row.double_clicked() || (mode != ListMode::Normal && row.clicked())) {
        index_action(lc.actions);
    } else if playable && cover_hit.clicked() {
        if is_current && matches!(mode, ListMode::Normal) {
            lc.actions.push(Action::Toggle);
        } else {
            index_action(lc.actions);
        }
    }
    row.context_menu(|ui| {
        if playable {
            if ui.button("Играть следом").clicked() {
                lc.actions.push(Action::AddNext(track.clone()));
                ui.close();
            }
            if ui.button("Добавить в конец очереди").clicked() {
                lc.actions.push(Action::AddLast(track.clone()));
                ui.close();
            }
        }
        if playable && ui.button("Включить волну по треку").clicked() {
            lc.actions.push(Action::WaveFromTrack(Box::new(track.clone())));
            ui.close();
        }
        if ui.button("Копировать название").clicked() {
            let artists = track.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
            let text = if artists.is_empty() { track.title.clone() } else { format!("{artists} — {}", track.title) };
            ui.ctx().copy_text(text);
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
        if let Some(album) = &track.album {
            if ui.button("Открыть альбом").clicked() {
                lc.actions.push(Action::OpenAlbum { id: album.id.clone(), title: album.title.clone(), cover: track.cover.clone() });
                ui.close();
            }
        }
        if let Some(artist) = track.artists.first() {
            if ui.button(format!("Исполнитель: {}", artist.name)).clicked() {
                lc.actions.push(Action::OpenArtist { id: artist.id.clone(), name: artist.name.clone(), cover: artist.cover.clone() });
                ui.close();
            }
        }
        if let ListMode::Queue { current } = mode {
            if index != current && ui.button("Убрать из очереди").clicked() {
                lc.actions.push(Action::RemoveFromQueue(index));
                ui.close();
            }
        }
    });
}

/// Строка альбома, исполнителя или плейлиста с обложкой слева.
pub fn entity_row(
    ui: &mut Ui,
    covers: &mut Covers,
    cover: Option<&str>,
    round: bool,
    title: &str,
    subtitle: &str,
) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 68.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        if response.hovered() {
            painter.rect_filled(rect, theme::r(10.0), theme::hover());
        }
        let cover_rect = Rect::from_min_size(rect.left_center() + vec2(10.0, -26.0), vec2(52.0, 52.0));
        let texture = cover.and_then(|url| covers.get(url, 200));
        let radius = if round { 26.0 } else { 7.0 };
        widgets::cover(ui, cover_rect, texture, radius);
        let left = cover_rect.right() + 14.0;
        let max_w = (rect.right() - left - 16.0).max(40.0);
        let title = fit(&painter, title, FontId::proportional(15.5), theme::text(), max_w);
        let subtitle = fit(&painter, subtitle, FontId::proportional(13.0), theme::text_weak(), max_w);
        let top = rect.center().y - (title.size().y + subtitle.size().y + 3.0) / 2.0;
        let sub_y = top + title.size().y + 3.0;
        painter.galley(pos2(left, top), title, theme::text());
        painter.galley(pos2(left, sub_y), subtitle, theme::text_weak());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
