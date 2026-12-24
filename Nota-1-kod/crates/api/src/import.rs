//! Перенос списков из других сервисов (Spotify, SoundCloud и т. п.) в Яндекс Музыку.
//!
//! Аудио не копируется: берутся только названия и исполнители из файла, который
//! человек выгрузил из своего аккаунта (официальная выгрузка данных Spotify, CSV
//! из Exportify) или просто вставил текстом. Каждый трек ищется в каталоге Яндекса,
//! найденное собирается в новый плейлист; слушать его можно как обычно — в рамках
//! своей подписки.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use crate::{MusicApi, PlaylistInfo, Result, Track, TrackRef};

/// Больше треков за один раз не берём: один трек — один запрос к серверу.
pub const MAX_TRACKS: usize = 1500;
const ACCEPT_SCORE: f32 = 0.74;

/// Что нужно найти.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub title: String,
    /// Пусто, если в списке была только строка целиком.
    pub artist: String,
}

impl Wanted {
    pub fn label(&self) -> String {
        if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} — {}", self.artist, self.title)
        }
    }

    fn query(&self) -> String {
        format!("{} {}", self.artist, self.title).trim().to_owned()
    }
}

/// Один список: плейлист или лайки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedList {
    pub name: String,
    pub tracks: Vec<Wanted>,
}

/// Разбирает содержимое файла. `file_name` нужен только для названия списка.
pub fn parse(file_name: &str, text: &str) -> Vec<WantedList> {
    let text = text.trim_start_matches('\u{feff}').trim();
    let stem = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
    let default_name = if stem.is_empty() { "Импорт".to_owned() } else { stem.to_owned() };

    let mut lists = if text.starts_with('{') || text.starts_with('[') {
        serde_json::from_str::<Value>(text).map(|v| from_json(&v, &default_name)).unwrap_or_default()
    } else {
        let rows = parse_csv(text);
        match from_csv(&rows, &default_name) {
            Some(list) => vec![list],
            None => vec![from_lines(text, &default_name)],
        }
    };
    for list in &mut lists {
        let mut seen = HashSet::new();
        list.tracks.retain(|t| !t.title.is_empty() && seen.insert((norm(&t.artist), norm(&t.title))));
    }
    lists.retain(|l| !l.tracks.is_empty());
    lists
}

fn text_of(v: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str))
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn wanted_from_object(v: &Value) -> Option<Wanted> {
    let title = text_of(v, &["trackName", "track", "title", "name"]);
    if title.is_empty() {
        return None;
    }
    let mut artist = text_of(v, &["artistName", "artist", "artist_name"]);
    if artist.is_empty() {
        artist = v
            .get("user")
            .map(|u| text_of(u, &["username", "name"]))
            .unwrap_or_default();
    }
    Some(Wanted { title, artist })
}

fn from_json(v: &Value, default_name: &str) -> Vec<WantedList> {
    let mut lists = Vec::new();
    // Выгрузка Spotify: Playlist1.json.
    if let Some(playlists) = v.get("playlists").and_then(Value::as_array) {
        for p in playlists {
            let name = text_of(p, &["name"]);
            let tracks = p
                .get("items")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|i| i.get("track").filter(|t| !t.is_null()).and_then(wanted_from_object))
                .collect();
            lists.push(WantedList { name: if name.is_empty() { "Без названия".into() } else { name }, tracks });
        }
    }
    // Выгрузка Spotify: YourLibrary.json — сохранённые треки.
    if let Some(items) = v.get("tracks").and_then(Value::as_array) {
        let tracks = items.iter().filter_map(wanted_from_object).collect();
        lists.push(WantedList { name: "Избранное".into(), tracks });
    }
    // Просто массив объектов.
    if let Some(items) = v.as_array() {
        let tracks = items.iter().filter_map(wanted_from_object).collect();
        lists.push(WantedList { name: default_name.to_owned(), tracks });
    }
    lists
}

/// Разбор CSV с кавычками. Разделитель — запятая или точка с запятой (по первой строке).
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let first = text.lines().next().unwrap_or_default();
    let delimiter = if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
    let mut rows = Vec::new();
    let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == delimiter && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

fn from_csv(rows: &[Vec<String>], name: &str) -> Option<WantedList> {
    let header: Vec<String> = rows.first()?.iter().map(|h| h.trim().to_lowercase()).collect();
    let find = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
    let title = find(&["track name", "track", "title", "name", "song", "track_name"])?;
    let artist = find(&["artist name(s)", "artist name", "artist", "artists", "artist_name"]);
    let tracks = rows[1..]
        .iter()
        .filter_map(|r| {
            let title = r.get(title)?.trim().to_owned();
            let artist = artist
                .and_then(|i| r.get(i))
                // В Exportify несколько исполнителей разделены «;» — берём всех.
                .map(|a| a.replace(';', ", ").trim().to_owned())
                .unwrap_or_default();
            Some(Wanted { title, artist })
        })
        .collect();
    Some(WantedList { name: name.to_owned(), tracks })
}

fn from_lines(text: &str, name: &str) -> WantedList {
    let tracks = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| {
            // «Исполнитель - Название»; если разделителя нет, ищем строку целиком.
            for sep in [" - ", " – ", " — "] {
                if let Some((artist, title)) = line.split_once(sep) {
                    return Wanted { title: title.trim().to_owned(), artist: artist.trim().to_owned() };
                }
            }
            Wanted { title: line.to_owned(), artist: String::new() }
        })
        .collect();
    WantedList { name: name.to_owned(), tracks }
}

/// Слова для сравнения: без регистра, знаков и «feat.».
fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(*w, "feat" | "ft" | "featuring"))
        .map(str::to_owned)
        .collect()
}

fn norm(s: &str) -> String {
    tokens(s).join(" ")
}

fn coverage(wanted: &[String], have: &HashSet<&str>) -> f32 {
    if wanted.is_empty() {
        return 1.0;
    }
    wanted.iter().filter(|w| have.contains(w.as_str())).count() as f32 / wanted.len() as f32
}

/// Насколько найденный трек похож на нужный: от 0 до 1.
pub fn score(wanted: &Wanted, found: &Track) -> f32 {
    let title_tokens: Vec<String> = tokens(&format!("{} {}", found.title, found.version.as_deref().unwrap_or("")));
    let artist_tokens: Vec<String> = found.artists.iter().flat_map(|a| tokens(&a.name)).collect();
    let title_set: HashSet<&str> = title_tokens.iter().map(String::as_str).collect();
    let artist_set: HashSet<&str> = artist_tokens.iter().map(String::as_str).collect();

    if wanted.artist.is_empty() {
        // Только строка: ищем её слова среди названия и исполнителей.
        let want = tokens(&wanted.title);
        let all: HashSet<&str> = title_set.union(&artist_set).copied().collect();
        let extra = title_set.iter().filter(|t| !want.iter().any(|w| w == **t)).count();
        return (coverage(&want, &all) - 0.05 * extra as f32).max(0.0);
    }
    let want_title = tokens(&wanted.title);
    let want_artist = tokens(&wanted.artist);
    let title_cov = coverage(&want_title, &title_set);
    let artist_cov = coverage(&want_artist, &artist_set);
    if title_cov < 0.8 || artist_cov < 0.5 {
        return 0.0;
    }
    // Лишние слова в названии («Live», «Remix») — признак другой версии.
    let extra = title_set
        .iter()
        .filter(|t| !want_title.iter().any(|w| w == **t) && !want_artist.iter().any(|w| w == **t))
        .count();
    (title_cov * 0.6 + artist_cov * 0.4 - 0.08 * extra as f32).max(0.0)
}

/// Лучший подходящий трек среди найденных.
pub fn best<'a>(wanted: &Wanted, found: &'a [Track]) -> Option<&'a Track> {
    found
        .iter()
        .filter(|t| t.available)
        .map(|t| (score(wanted, t), t))
        .filter(|(s, _)| *s >= ACCEPT_SCORE)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Ещё и поставить найденным трекам «Нравится».
    pub like: bool,
}

#[derive(Clone, Debug)]
pub enum Progress {
    Searching { done: usize, total: usize, found: usize },
    Writing,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub playlist: Option<PlaylistInfo>,
    pub found: usize,
    pub liked: usize,
    /// Не найдено в каталоге Яндекса.
    pub missing: Vec<String>,
    pub cancelled: bool,
}

/// Ищет треки по очереди (сервер просит не частить), собирает плейлист.
/// Если `cancel` взведён, то уже найденное всё равно сохраняется.
pub async fn run(
    api: &dyn MusicApi,
    list: &WantedList,
    options: &Options,
    cancel: &AtomicBool,
    progress: &mut (dyn FnMut(Progress) + Send),
) -> Result<Report> {
    let total = list.tracks.len().min(MAX_TRACKS);
    let mut refs: Vec<TrackRef> = Vec::new();
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    let mut cancelled = false;
    for (done, wanted) in list.tracks.iter().take(total).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        progress(Progress::Searching { done, total, found: refs.len() });
        let found = match api.search(&wanted.query()).await {
            Ok(results) => results.tracks,
            Err(e) => {
                tracing::warn!("поиск «{}» не удался: {e}", wanted.label());
                if matches!(e, crate::ApiError::Unauthorized) {
                    return Err(e);
                }
                Vec::new()
            }
        };
        match best(wanted, &found) {
            Some(track) => {
                if seen.insert(track.id.clone()) {
                    refs.push(track.as_ref());
                }
            }
            None => missing.push(wanted.label()),
        }
    }
    progress(Progress::Searching { done: total, total, found: refs.len() });

    let mut report = Report { playlist: None, found: refs.len(), liked: 0, missing, cancelled };
    if refs.is_empty() {
        return Ok(report);
    }
    progress(Progress::Writing);
    let playlist = api.create_playlist(&list.name).await?;
    api.playlist_add(playlist.owner, playlist.kind, &refs).await?;
    report.playlist = Some(PlaylistInfo { track_count: refs.len() as u32, ..playlist });
    if options.like {
        api.like_many(&refs).await?;
        report.liked = refs.len();
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlbumRef, ArtistRef};

    fn track(title: &str, artist: &str) -> Track {
        Track {
            id: title.into(),
            title: title.into(),
            version: None,
            artists: vec![ArtistRef { id: "1".into(), name: artist.into(), cover: None }],
            album: Some(AlbumRef { id: "2".into(), title: "A".into() }),
            duration_ms: 1000,
            cover: None,
            available: true,
            explicit: false,
            released: None,
        }
    }

    fn want(artist: &str, title: &str) -> Wanted {
        Wanted { title: title.into(), artist: artist.into() }
    }

    #[test]
    fn spotify_account_export() {
        let json = r#"{"playlists":[{"name":"Дорога","items":[
            {"track":{"trackName":"Paper Moons","artistName":"Lumen Hall","albumName":"x","trackUri":"u"}},
            {"track":null,"episode":{"name":"podcast"}},
            {"track":{"trackName":"Paper Moons","artistName":"Lumen Hall"}},
            {"track":{"trackName":"Late Night","artistName":"Glass Harbor"}}]}]}"#;
        let lists = parse("Playlist1.json", json);
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].name, "Дорога");
        assert_eq!(lists[0].tracks, [want("Lumen Hall", "Paper Moons"), want("Glass Harbor", "Late Night")]);

        let library = r#"{"tracks":[{"artist":"A","album":"B","track":"C","uri":"u"}]}"#;
        assert_eq!(parse("YourLibrary.json", library)[0].tracks, [want("A", "C")]);
    }

    #[test]
    fn exportify_csv_and_text() {
        let csv = "\u{feff}Track URI,Track Name,Album Name,Artist Name(s),Duration (ms)\n\
                   spotify:track:1,\"Hello, World\",Alb,\"A;B\",1000\n\
                   spotify:track:2,Plain,Alb,C,2000\n";
        let lists = parse("мои треки.csv", csv);
        assert_eq!(lists[0].name, "мои треки");
        assert_eq!(lists[0].tracks, [want("A, B", "Hello, World"), want("C", "Plain")]);

        let text = "Lumen Hall - Paper Moons\n\n  Просто строка\nA — B\n";
        let lists = parse("x.txt", text);
        assert_eq!(
            lists[0].tracks,
            [want("Lumen Hall", "Paper Moons"), want("", "Просто строка"), want("A", "B")]
        );
        assert!(parse("empty.txt", "  \n ").is_empty());
    }

    #[test]
    fn matching_prefers_the_right_version() {
        let found = vec![
            track("Paper Moons (Live)", "Lumen Hall"),
            track("Paper Moons", "Lumen Hall"),
            track("Paper Moons", "Someone Else"),
        ];
        let hit = best(&want("Lumen Hall", "Paper Moons"), &found).unwrap();
        assert_eq!((hit.title.as_str(), hit.artists[0].name.as_str()), ("Paper Moons", "Lumen Hall"));
        // Чужого исполнителя и совсем другое название не берём.
        assert!(best(&want("Nobody", "Paper Moons"), &found[2..]).is_none());
        assert!(best(&want("Lumen Hall", "Other Song"), &found).is_none());
        // feat. и регистр не мешают, строка без исполнителя тоже ищется.
        let feat = vec![track("Late Night", "Glass Harbor")];
        assert!(best(&want("glass harbor feat. X", "LATE NIGHT"), &feat).is_some());
        assert!(best(&want("", "Glass Harbor Late Night"), &feat).is_some());
    }
}
