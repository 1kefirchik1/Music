//! Значки, нарисованные кодом. Так они выглядят одинаково на любом компьютере
//! и не зависят от шрифтов.

use eframe::egui::{epaint::Mesh, pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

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
    poly(
        p,
        vec![at(c, s, -0.5, -0.85), at(c, s, -0.5, 0.85), at(c, s, 0.85, 0.0)],
        col,
    );
}

pub fn pause(p: &Painter, c: Pos2, s: f32, col: Color32) {
    for dx in [-0.34, 0.34] {
        let center = at(c, s, dx, 0.0);
        p.rect_filled(Rect::from_center_size(center, vec2(s * 0.26, s * 0.85)), 1.5, col);
    }
}

pub fn next(p: &Painter, c: Pos2, s: f32, col: Color32) {
    poly(
        p,
        vec![at(c, s, -0.8, -0.7), at(c, s, -0.8, 0.7), at(c, s, 0.4, 0.0)],
        col,
    );
    p.rect_filled(Rect::from_center_size(at(c, s, 0.68, 0.0), vec2(s * 0.14, s * 0.78)), 1.0, col);
}

pub fn prev(p: &Painter, c: Pos2, s: f32, col: Color32) {
    poly(
        p,
        vec![at(c, s, 0.8, -0.7), at(c, s, 0.8, 0.7), at(c, s, -0.4, 0.0)],
        col,
    );
    p.rect_filled(Rect::from_center_size(at(c, s, -0.68, 0.0), vec2(s * 0.14, s * 0.78)), 1.0, col);
}

pub fn shuffle(p: &Painter, c: Pos2, s: f32, col: Color32) {
    let w = (s * 0.1).max(1.4);
    line(p, c, s, &[(-0.9, 0.5), (-0.35, 0.5), (0.25, -0.5), (0.55, -0.5)], w, col);
    line(p, c, s, &[(-0.9, -0.5), (-0.35, -0.5), (0.25, 0.5), (0.55, 0.5)], w, col);
    arrow(p, c, s, (0.95, -0.5), 1.0, col);
    arrow(p, c, s, (0.95, 0.5), 1.0, col);
}

/// `one` — повтор одного трека: в середине рисуется единица.
pub fn repeat(p: &Painter, c: Pos2, s: f32, col: Color32, one: bool) {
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
    let w = (s * 0.1).max(1.4);
    p.circle_stroke(at(c, s, -0.15, -0.15), s * 0.3, Stroke::new(w, col));
    line(p, c, s, &[(0.3, 0.3), (0.85, 0.85)], w * 1.1, col);
}

pub fn queue(p: &Painter, c: Pos2, s: f32, col: Color32) {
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
    let w = (s * 0.1).max(1.4);
    line(p, c, s, &[(-0.9, -0.6), (0.9, -0.6)], w, col);
    line(p, c, s, &[(-0.9, -0.1), (0.9, -0.1)], w, col);
    line(p, c, s, &[(-0.9, 0.4), (0.2, 0.4)], w, col);
    p.circle_filled(at(c, s, 0.6, 0.5), s * 0.16, col);
    line(p, c, s, &[(0.75, 0.5), (0.75, -0.05)], w * 0.9, col);
}

pub fn back(p: &Painter, c: Pos2, s: f32, col: Color32) {
    line(p, c, s, &[(0.3, -0.7), (-0.4, 0.0), (0.3, 0.7)], (s * 0.11).max(1.5), col);
}

pub fn refresh(p: &Painter, c: Pos2, s: f32, col: Color32) {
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
    let head = at(c, s, -0.32, 0.55);
    p.circle_filled(head, s * 0.2, col);
    let w = (s * 0.1).max(1.5);
    line(p, c, s, &[(-0.14, 0.52), (-0.14, -0.7)], w, col);
    line(p, c, s, &[(-0.14, -0.7), (0.25, -0.5), (0.42, -0.05)], w, col);
}
