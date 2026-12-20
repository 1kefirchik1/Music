//! Значки, нарисованные кодом. Так они выглядят одинаково на любом компьютере
//! и не зависят от шрифтов.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use eframe::egui::{self, epaint::Mesh, pos2, vec2, Color32, ColorImage, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureId, TextureOptions};

/// Имена файлов значков: `icons\<стиль>\<имя>.png`.
pub const NAMES: [&str; 22] = [
    "play", "pause", "prev", "next", "shuffle", "repeat", "repeat-one", "heart", "heart-filled", "search",
    "playlists", "queue", "volume-high", "volume-low", "volume-mute", "back", "refresh", "wave", "profile",
    "settings", "more", "note",
];

/// Свои значки из PNG; пока их нет, везде рисуются встроенные.
static CUSTOM: RwLock<Option<HashMap<&'static str, TextureId>>> = RwLock::new(None);
/// Имена значков, которые пользователь положил сам (а не встроенные).
static OWN: RwLock<Vec<&'static str>> = RwLock::new(Vec::new());

fn is_own(name: &str) -> bool {
    OWN.read().is_ok_and(|own| own.contains(&name))
}

/// Рисует значок из PNG, если он есть. PNG — белый силуэт, цвет задаётся программой.
fn custom(p: &Painter, c: Pos2, s: f32, col: Color32, name: &str) -> bool {
    let Ok(guard) = CUSTOM.read() else { return false };
    let Some(id) = guard.as_ref().and_then(|m| m.get(name)) else { return false };
    let rect = Rect::from_center_size(c, vec2(s, s) * 1.15);
    p.image(*id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), col);
    true
}

/// Папки, где ищутся значки: рядом с программой и в `%APPDATA%\Nota`.
fn icon_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        roots.push(dir.join("icons"));
    }
    if let Some(dir) = crate::settings::Settings::data_dir() {
        roots.push(dir.join("icons"));
    }
    roots
}

/// Какой встроенный набор подходит стилю.
pub fn set_for(style_id: &str) -> (&'static str, &'static str) {
    match style_id {
        "sunset" | "hybrid" => ("ph-fill", "Phosphor, заливка"),
        "neon" => ("ph-bold", "Phosphor, жирный"),
        "ocean" => ("ph-regular", "Phosphor, обычный"),
        _ => ("lucide", "Lucide, тонкий контур"),
    }
}

/// Загружает значки стиля. Сначала свои файлы `icons\<стиль>\<имя>.png`, затем
/// `icons\all\<имя>.png`, затем встроенный набор. Возвращает владельцев текстур и
/// число найденных своих файлов.
pub fn load_set(ctx: &egui::Context, style_id: &str) -> (Vec<TextureHandle>, usize) {
    let mut handles = Vec::new();
    let mut map = HashMap::new();
    let mut own = 0;
    let mut own_names = Vec::new();
    let roots = icon_roots();
    let (set, _) = set_for(style_id);
    for name in NAMES {
        let file = format!("{name}.png");
        let found = roots
            .iter()
            .flat_map(|r| [r.join(style_id).join(&file), r.join("all").join(&file)])
            .find(|path| path.is_file());
        let mut image = None;
        if let Some(path) = found {
            image = read_icon(&path);
            if image.is_some() {
                own += 1;
                own_names.push(name);
            } else {
                tracing::warn!("значок {} не прочитался", path.display());
            }
        }
        if image.is_none() {
            image = crate::icon_assets::bytes(set, name).and_then(decode_icon);
        }
        if let Some(image) = image {
            let handle = ctx.load_texture(
                format!("icon-{style_id}-{name}"),
                image,
                TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
            );
            map.insert(name, handle.id());
            handles.push(handle);
        }
    }
    if let Ok(mut guard) = OWN.write() {
        *guard = own_names;
    }
    if let Ok(mut guard) = CUSTOM.write() {
        *guard = if map.is_empty() { None } else { Some(map) };
    }
    (handles, own)
}

fn decode_icon(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

fn read_icon(path: &Path) -> Option<ColorImage> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 2_000_000 {
        return None;
    }
    let img = image::open(path).ok()?;
    // Больше 128 пикселей значку ни к чему.
    let img = if img.width().max(img.height()) > 128 {
        img.resize(128, 128, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let img = img.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

/// Точка в квадрате значка: x и y от -1 до 1, `s` — сторона квадрата.
fn at(c: Pos2, s: f32, x: f32, y: f32) -> Pos2 {
    pos2(c.x + x * s * 0.5, c.y + y * s * 0.5)
}

fn poly(p: &Painter, pts: Vec<Pos2>, col: Color32) {
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

fn line(p: &Painter, c: Pos2, s: f32, pts: &[(f32, f32)], w: f32, col: Color32) {
    let pts = pts.iter().map(|&(x, y)| at(c, s, x, y)).collect();
    p.add(Shape::line(pts, Stroke::new(w, col)));
}

fn arrow(p: &Painter, c: Pos2, s: f32, tip: (f32, f32), dir: f32, col: Color32) {
    let (x, y) = tip;
    let back = x - dir * 0.42;
    poly(
        p,
        vec![at(c, s, x, y), at(c, s, back, y - 0.34), at(c, s, back, y + 0.34)],
        col,
    );
}

pub fn play(p: &Painter, c: Pos2, s: f32, col: Color32) {
    // Встроенный контур на круглой кнопке выглядит слабо, поэтому там рисуется закрашенный значок;
    // а вот свой файл пользователя уважается.
    if is_own("play") && custom(p, c, s, col, "play") {
        return;
    }
    play_solid(p, c, s, col);
}

/// Закрашенный значок: для больших круглых кнопок, где контур выглядит слабо.
pub fn play_solid(p: &Painter, c: Pos2, s: f32, col: Color32) {
    poly(
        p,
        vec![at(c, s, -0.5, -0.85), at(c, s, -0.5, 0.85), at(c, s, 0.85, 0.0)],
        col,
    );
}

pub fn pause(p: &Painter, c: Pos2, s: f32, col: Color32) {
    // Встроенный контур на круглой кнопке выглядит слабо, поэтому там рисуется закрашенный значок;
    // а вот свой файл пользователя уважается.
    if is_own("pause") && custom(p, c, s, col, "pause") {
        return;
    }
    pause_solid(p, c, s, col);
}

/// Закрашенный значок: для больших круглых кнопок, где контур выглядит слабо.
pub fn pause_solid(p: &Painter, c: Pos2, s: f32, col: Color32) {
    for dx in [-0.34, 0.34] {
        let center = at(c, s, dx, 0.0);
        p.rect_filled(Rect::from_center_size(center, vec2(s * 0.26, s * 0.85)), 1.5, col);
    }
}

pub fn next(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "next") {
        return;
    }
    poly(
        p,
        vec![at(c, s, -0.8, -0.7), at(c, s, -0.8, 0.7), at(c, s, 0.4, 0.0)],
        col,
    );
    p.rect_filled(Rect::from_center_size(at(c, s, 0.68, 0.0), vec2(s * 0.14, s * 0.78)), 1.0, col);
}

pub fn prev(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "prev") {
        return;
    }
    poly(
        p,
        vec![at(c, s, 0.8, -0.7), at(c, s, 0.8, 0.7), at(c, s, -0.4, 0.0)],
        col,
    );
    p.rect_filled(Rect::from_center_size(at(c, s, -0.68, 0.0), vec2(s * 0.14, s * 0.78)), 1.0, col);
}

pub fn shuffle(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "shuffle") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    line(p, c, s, &[(-0.9, 0.5), (-0.35, 0.5), (0.25, -0.5), (0.55, -0.5)], w, col);
    line(p, c, s, &[(-0.9, -0.5), (-0.35, -0.5), (0.25, 0.5), (0.55, 0.5)], w, col);
    arrow(p, c, s, (0.95, -0.5), 1.0, col);
    arrow(p, c, s, (0.95, 0.5), 1.0, col);
}

/// `one` — повтор одного трека: в середине рисуется единица.
pub fn repeat(p: &Painter, c: Pos2, s: f32, col: Color32, one: bool) {
    if custom(p, c, s, col, if one { "repeat-one" } else { "repeat" }) {
        return;
    }
    let w = (s * 0.1).max(1.4);
    line(p, c, s, &[(-0.85, 0.2), (-0.85, -0.5), (0.5, -0.5)], w, col);
    line(p, c, s, &[(0.85, -0.2), (0.85, 0.5), (-0.5, 0.5)], w, col);
    arrow(p, c, s, (0.95, -0.5), 1.0, col);
    arrow(p, c, s, (-0.95, 0.5), -1.0, col);
    if one {
        line(p, c, s, &[(-0.12, -0.2), (0.06, -0.3), (0.06, 0.3)], w * 0.9, col);
    }
}

/// Контур сердца: две круглые доли и две прямые к острию, касательные к долям.
/// Классическая формула с одним уравнением даёт в вырезе и на острие разворот на 180°,
/// из-за которого обводка рисует длинные «иглы», поэтому здесь все углы конечные.
/// Координаты от -1 до 1, `y` растёт вниз.
fn heart_outline() -> Vec<(f32, f32)> {
    const R: f32 = 0.52; // радиус доли
    const CX: f32 = 0.42; // сдвиг центра доли от оси
    const CY: f32 = -0.25;
    const TIP: f32 = 1.0;
    const ARC_STEPS: usize = 24;

    let notch_dy = (R * R - CX * CX).sqrt();
    let from = (-notch_dy).atan2(-CX);
    // Касательная к правой доле из острия.
    let tip_dx = -CX;
    let tip_dy = TIP - CY;
    let reach = (tip_dx * tip_dx + tip_dy * tip_dy).sqrt();
    let to = tip_dy.atan2(tip_dx) - (R / reach).acos();

    let right: Vec<(f32, f32)> = (0..=ARC_STEPS)
        .map(|i| {
            let a = from + (to - from) * i as f32 / ARC_STEPS as f32;
            (CX + R * a.cos(), CY + R * a.sin())
        })
        .collect();
    let mut pts = right.clone();
    pts.push((0.0, TIP));
    // Левая сторона — зеркало правой; вырез уже есть в начале пути.
    pts.extend(right.iter().skip(1).rev().map(|&(x, y)| (-x, y)));

    // Вписываем в квадрат: по ширине ровно на весь значок, по высоте по центру.
    let top = CY - R;
    let shift = (top + TIP) / 2.0;
    let scale = CX + R;
    pts.into_iter().map(|(x, y)| (x / scale, (y - shift) / scale)).collect()
}

pub fn heart(p: &Painter, c: Pos2, s: f32, col: Color32, filled: bool) {
    if custom(p, c, s, col, if filled { "heart-filled" } else { "heart" }) {
        return;
    }
    let unit = s * 0.95;
    let pts: Vec<Pos2> = heart_outline().into_iter().map(|(x, y)| at(c, unit, x, y)).collect();
    if filled {
        // Веер из точки внутри обеих долей: фигура вокруг неё «звёздчатая».
        let mut mesh = Mesh::default();
        mesh.colored_vertex(at(c, unit, 0.0, -0.3), col);
        for &pt in &pts {
            mesh.colored_vertex(pt, col);
        }
        let n = pts.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        p.add(Shape::mesh(mesh));
        // Контур сглаживает края залитой фигуры.
        p.add(Shape::closed_line(pts, Stroke::new(1.0, col)));
    } else {
        p.add(Shape::closed_line(pts, Stroke::new((s * 0.085).max(1.3), col)));
    }
}

/// `level` от 0 (без звука) до 1.
pub fn volume(p: &Painter, c: Pos2, s: f32, col: Color32, level: f32) {
    if custom(p, c, s, col, if level <= 0.0 { "volume-mute" } else if level > 0.5 { "volume-high" } else { "volume-low" }) {
        return;
    }
    p.rect_filled(Rect::from_two_pos(at(c, s, -0.95, -0.28), at(c, s, -0.5, 0.28)), 1.0, col);
    poly(
        p,
        vec![at(c, s, -0.5, -0.28), at(c, s, 0.0, -0.75), at(c, s, 0.0, 0.75), at(c, s, -0.5, 0.28)],
        col,
    );
    let w = (s * 0.09).max(1.3);
    if level <= 0.0 {
        line(p, c, s, &[(0.25, -0.35), (0.85, 0.35)], w, col);
        line(p, c, s, &[(0.25, 0.35), (0.85, -0.35)], w, col);
        return;
    }
    let arc = |radius: f32| -> Vec<(f32, f32)> {
        (-5..=5)
            .map(|i| {
                let a = i as f32 * 0.11 * std::f32::consts::PI;
                (0.1 + radius * a.cos(), radius * a.sin())
            })
            .collect()
    };
    line(p, c, s, &arc(0.42), w, col);
    if level > 0.5 {
        line(p, c, s, &arc(0.8), w, col);
    }
}

pub fn search(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "search") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    p.circle_stroke(at(c, s, -0.15, -0.15), s * 0.3, Stroke::new(w, col));
    line(p, c, s, &[(0.3, 0.3), (0.85, 0.85)], w * 1.1, col);
}

/// Эквалайзер: три ползунка.
pub fn equalizer(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "equalizer") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    for (x, knob) in [(-0.6, 0.3), (0.0, -0.35), (0.6, 0.15)] {
        line(p, c, s, &[(x, -0.85), (x, 0.85)], w, col);
        p.circle_filled(at(c, s, x, knob), s * 0.17, col);
    }
}

pub fn queue(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "queue") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    line(p, c, s, &[(-0.9, -0.6), (0.4, -0.6)], w, col);
    line(p, c, s, &[(-0.9, -0.1), (0.4, -0.1)], w, col);
    line(p, c, s, &[(-0.9, 0.4), (-0.1, 0.4)], w, col);
    poly(
        p,
        vec![at(c, s, 0.2, 0.05), at(c, s, 0.2, 0.75), at(c, s, 0.9, 0.4)],
        col,
    );
}

pub fn playlists(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "playlists") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    line(p, c, s, &[(-0.9, -0.6), (0.9, -0.6)], w, col);
    line(p, c, s, &[(-0.9, -0.1), (0.9, -0.1)], w, col);
    line(p, c, s, &[(-0.9, 0.4), (0.2, 0.4)], w, col);
    p.circle_filled(at(c, s, 0.6, 0.5), s * 0.16, col);
    line(p, c, s, &[(0.75, 0.5), (0.75, -0.05)], w * 0.9, col);
}

pub fn back(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "back") {
        return;
    }
    line(p, c, s, &[(0.3, -0.7), (-0.4, 0.0), (0.3, 0.7)], (s * 0.11).max(1.5), col);
}

pub fn refresh(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "refresh") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    let pts: Vec<(f32, f32)> = (0..=22)
        .map(|i| {
            let a = -0.2 + i as f32 / 22.0 * 5.2;
            (0.7 * a.cos(), 0.7 * a.sin())
        })
        .collect();
    line(p, c, s, &pts, w, col);
    let end = pts[pts.len() - 1];
    poly(
        p,
        vec![
            at(c, s, end.0 + 0.45, end.1 - 0.12),
            at(c, s, end.0 - 0.1, end.1 - 0.35),
            at(c, s, end.0 - 0.05, end.1 + 0.4),
        ],
        col,
    );
}

/// Восьмая нота: для логотипа и пустых обложек.
pub fn note(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "note") {
        return;
    }
    let head = at(c, s, -0.32, 0.55);
    p.circle_filled(head, s * 0.2, col);
    let w = (s * 0.1).max(1.5);
    line(p, c, s, &[(-0.14, 0.52), (-0.14, -0.7)], w, col);
    line(p, c, s, &[(-0.14, -0.7), (0.25, -0.5), (0.42, -0.05)], w, col);
}

/// Волна: три дуги, расходящиеся от центра.
pub fn wave(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "wave") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    let curve = |amp: f32, phase: f32, y: f32| -> Vec<(f32, f32)> {
        (0..=24)
            .map(|i| {
                let x = -0.9 + 1.8 * i as f32 / 24.0;
                (x, y + amp * (x * 3.4 + phase).sin())
            })
            .collect()
    };
    line(p, c, s, &curve(0.22, 0.0, -0.5), w, col);
    line(p, c, s, &curve(0.3, 1.2, 0.0), w, col);
    line(p, c, s, &curve(0.22, 2.4, 0.5), w, col);
}

/// Профиль: голова и плечи.
pub fn profile(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "profile") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    p.circle_stroke(at(c, s, 0.0, -0.35), s * 0.22, Stroke::new(w, col));
    let arc: Vec<(f32, f32)> = (0..=16)
        .map(|i| {
            let a = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
            (0.75 * a.cos(), 0.95 + 0.75 * a.sin() * 1.0)
        })
        .collect();
    line(p, c, s, &arc, w, col);
}

/// Настройки: три ползунка.
pub fn settings(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "settings") {
        return;
    }
    let w = (s * 0.1).max(1.4);
    for (y, x) in [(-0.55, -0.35), (0.0, 0.4), (0.55, -0.1)] {
        line(p, c, s, &[(-0.9, y), (0.9, y)], w, col);
        p.circle_filled(at(c, s, x, y), s * 0.14, col);
    }
}

/// Три точки.
pub fn more(p: &Painter, c: Pos2, s: f32, col: Color32) {
    if custom(p, c, s, col, "more") {
        return;
    }
    for x in [-0.6, 0.0, 0.6] {
        p.circle_filled(at(c, s, x, 0.0), s * 0.11, col);
    }
}
