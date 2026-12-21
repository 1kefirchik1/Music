//! Оформление: семь готовых стилей и «Своя» тема, цвета, шрифты, отступы. Палитра выбирается на лету.

use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, Ordering};
use std::sync::Mutex;

use eframe::egui::{self, vec2, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

/// Стиль оформления. `id` — имя папки со значками: `icons\<id>\play.png`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Nota,
    Sunset,
    Neon,
    Paper,
    Ocean,
    Hybrid,
    Sun,
    /// Новогодний: ночная синева, красный и золото, снег.
    Winter,
    /// Палитра собирается из двух цветов, выбранных пользователем.
    Custom,
}

impl Style {
    pub const ALL: [Style; 9] = [
        Style::Nota,
        Style::Sunset,
        Style::Neon,
        Style::Paper,
        Style::Ocean,
        Style::Hybrid,
        Style::Sun,
        Style::Winter,
        Style::Custom,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Style::Nota => "nota",
            Style::Sunset => "sunset",
            Style::Neon => "neon",
            Style::Paper => "paper",
            Style::Ocean => "ocean",
            Style::Hybrid => "hybrid",
            Style::Sun => "sun",
            Style::Winter => "winter",
            Style::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Style::Nota => "Фиолет",
            Style::Sunset => "Закат",
            Style::Neon => "Неон",
            Style::Paper => "Бумага",
            Style::Ocean => "Океан",
            Style::Hybrid => "Гибрид",
            Style::Sun => "Солнце",
            Style::Winter => "Зима",
            Style::Custom => "Своя",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Style::Nota => "тёмный, фиолетовый",
            Style::Sunset => "тёплый, оранжевый",
            Style::Neon => "чёрный, голубой неон",
            Style::Paper => "светлый, чернильный",
            Style::Ocean => "глубокий синий, мята",
            Style::Hybrid => "плавающие панели, лайм",
            Style::Sun => "графит, жёлтый",
            Style::Winter => "новогодний, снег",
            Style::Custom => "свои два цвета",
        }
    }

    pub fn from_id(id: &str) -> Style {
        Self::ALL.into_iter().find(|s| s.id() == id).unwrap_or(Style::Nota)
    }

    /// Палитра стиля без поправок под обложку.
    pub fn palette(self) -> &'static Palette {
        if self == Style::Custom {
            let ptr = CUSTOM_PAL.load(Ordering::Acquire);
            // Пока своя тема ни разу не собиралась, показываем запасную палитру.
            if !ptr.is_null() {
                // SAFETY: указатель получен из `Box::leak` и никогда не освобождается.
                return unsafe { &*ptr };
            }
        }
        &PALETTES[self as usize]
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub light: bool,
    /// Плавающие скруглённые панели с зазорами (стиль «Гибрид»).
    pub floating: bool,
    /// Множитель скруглений.
    pub round: f32,
    /// Фон за плавающими панелями.
    pub canvas: Color32,
    pub bg: Color32,
    pub sidebar: Color32,
    pub bar: Color32,
    pub card: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_dark: Color32,
    pub on_accent: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub text_faint: Color32,
    pub heart: Color32,
    pub danger: Color32,
    pub warn: Color32,
}

const fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

static PALETTES: [Palette; 9] = [
    // Нота
    Palette {
        light: false, floating: false, round: 1.0, canvas: c(0x121217),
        bg: c(0x121217), sidebar: c(0x0C0C10), bar: c(0x17171D), card: c(0x1E1E27), hover: c(0x23232D),
        selected: c(0x2B2847), accent: c(0x8B7BFF), accent_hover: c(0xA092FF), accent_dark: c(0x6A59E6),
        on_accent: c(0xFFFFFF), text: c(0xEEEEF4), text_weak: c(0xB4B4C2), text_faint: c(0x8F8F9D),
        heart: c(0xFF5C8A), danger: c(0xFF6E6E), warn: c(0xFFB44D),
    },
    // Закат
    Palette {
        light: false, floating: false, round: 1.15, canvas: c(0x1A1114),
        bg: c(0x1A1114), sidebar: c(0x130B0E), bar: c(0x20141A), card: c(0x2A1B22), hover: c(0x33222B),
        selected: c(0x4A2A30), accent: c(0xFF7A45), accent_hover: c(0xFF9468), accent_dark: c(0xE65F2C),
        on_accent: c(0xFFFFFF), text: c(0xFBEFE9), text_weak: c(0xCBB2AC), text_faint: c(0xA18B86),
        heart: c(0xFF4F7B), danger: c(0xFF6E6E), warn: c(0xFFC261),
    },
    // Неон
    Palette {
        light: false, floating: false, round: 0.35, canvas: c(0x07070B),
        bg: c(0x07070B), sidebar: c(0x000000), bar: c(0x0B0B12), card: c(0x12121C), hover: c(0x191928),
        selected: c(0x0F2F39), accent: c(0x00E5FF), accent_hover: c(0x5CF0FF), accent_dark: c(0x00B8CC),
        on_accent: c(0x00131A), text: c(0xF2FBFF), text_weak: c(0xABBCC8), text_faint: c(0x84909B),
        heart: c(0xFF2E93), danger: c(0xFF5470), warn: c(0xFFD166),
    },
    // Бумага
    Palette {
        light: true, floating: false, round: 1.0, canvas: c(0xF6F3EC),
        bg: c(0xF6F3EC), sidebar: c(0xEDE8DD), bar: c(0xFBF9F4), card: c(0xFFFFFF), hover: c(0xEFEAE0),
        selected: c(0xE0E4F6), accent: c(0x3347C8), accent_hover: c(0x4A5DDB), accent_dark: c(0x27389E),
        on_accent: c(0xFFFFFF), text: c(0x1B1B22), text_weak: c(0x4B4B57), text_faint: c(0x74747E),
        heart: c(0xD6336C), danger: c(0xC92A2A), warn: c(0xC77700),
    },
    // Океан
    Palette {
        light: false, floating: false, round: 1.25, canvas: c(0x0B1A26),
        bg: c(0x0B1A26), sidebar: c(0x07131C), bar: c(0x102333), card: c(0x14293A), hover: c(0x1A3347),
        selected: c(0x1D4256), accent: c(0x2DD4BF), accent_hover: c(0x5EEAD4), accent_dark: c(0x14B8A6),
        on_accent: c(0x04211F), text: c(0xE6F4F7), text_weak: c(0xA7C3CD), text_faint: c(0x809AA3),
        heart: c(0xFF7A90), danger: c(0xFF7A7A), warn: c(0xFFC261),
    },
    // Гибрид
    Palette {
        light: false, floating: true, round: 1.3, canvas: c(0x050505),
        bg: c(0x141414), sidebar: c(0x101010), bar: c(0x141414), card: c(0x232323), hover: c(0x2C2C2C),
        selected: c(0x262B12), accent: c(0xC6F432), accent_hover: c(0xD6FF4D), accent_dark: c(0xA5D11C),
        on_accent: c(0x10140A), text: c(0xFFFFFF), text_weak: c(0xC0C0C0), text_faint: c(0x979797),
        heart: c(0xFF4D6D), danger: c(0xFF6E6E), warn: c(0xFFB44D),
    },
    // Солнце
    Palette {
        light: false, floating: false, round: 1.2, canvas: c(0x000000),
        bg: c(0x000000), sidebar: c(0x000000), bar: c(0x0C0C0C), card: c(0x1A1A1A), hover: c(0x242424),
        selected: c(0x2B2B2B), accent: c(0xFFE500), accent_hover: c(0xFFEE55), accent_dark: c(0xE6CE00),
        on_accent: c(0x141100), text: c(0xF5F5F5), text_weak: c(0xBABABA), text_faint: c(0x959595),
        heart: c(0xFF5470), danger: c(0xFF6E6E), warn: c(0xFFB44D),
    },
    // Зима: ночная синева, красный акцент и золотые сердечки
    Palette {
        light: false, floating: false, round: 1.2, canvas: c(0x0B1A26),
        bg: c(0x0B1A26), sidebar: c(0x07121B), bar: c(0x0F2230), card: c(0x142B3C), hover: c(0x1B3649),
        selected: c(0x3A2230), accent: c(0xFF5C6C), accent_hover: c(0xFF7F8B), accent_dark: c(0xD9404F),
        on_accent: c(0xFFFFFF), text: c(0xF1F7FB), text_weak: c(0xB4C7D4), text_faint: c(0x8CA2B2),
        heart: c(0xFFD166), danger: c(0xFF7A7A), warn: c(0xFFC261),
    },
    // Своя (запасная, пока не собрана)
    Palette {
        light: false, floating: false, round: 1.2, canvas: c(0x000000),
        bg: c(0x000000), sidebar: c(0x000000), bar: c(0x0C0C0C), card: c(0x1A1A1A), hover: c(0x242424),
        selected: c(0x2B2B2B), accent: c(0xFFE500), accent_hover: c(0xFFEE55), accent_dark: c(0xE6CE00),
        on_accent: c(0x141100), text: c(0xF5F5F5), text_weak: c(0xBABABA), text_faint: c(0x959595),
        heart: c(0xFF5470), danger: c(0xFF6E6E), warn: c(0xFFB44D),
    },
];

static CURRENT: AtomicU8 = AtomicU8::new(0);
/// Две краски своей темы: фон и акцент.
static CUSTOM_IN: Mutex<CustomTheme> = Mutex::new(CustomTheme::DEFAULT);
/// Собранная своя палитра и итоговая палитра (с поправкой под обложку). Утекают намеренно:
/// это по ~150 байт на каждое изменение цвета, а ссылки живут до конца работы.
static CUSTOM_PAL: AtomicPtr<Palette> = AtomicPtr::new(std::ptr::null_mut());
static EFFECTIVE: AtomicPtr<Palette> = AtomicPtr::new(std::ptr::null_mut());
/// Цвет обложки играющего трека, если включено «цвет под обложку».
static COVER: Mutex<Option<Color32>> = Mutex::new(None);
/// Прозрачность панелей поверх своего фона (255 — без фона, всё непрозрачное).
static GLASS: AtomicU8 = AtomicU8::new(255);
static WALLPAPER: AtomicBool = AtomicBool::new(false);

/// Включает или выключает свой фон. `opacity` — непрозрачность панелей от 0.25 до 1.
/// Возвращает `true`, если что-то поменялось и стиль нужно применить заново.
pub fn set_wallpaper(on: bool, opacity: f32) -> bool {
    let glass = if on { (opacity.clamp(0.25, 1.0) * 255.0).round() as u8 } else { 255 };
    let wallpaper_changed = WALLPAPER.swap(on, Ordering::Relaxed) != on;
    let glass_changed = GLASS.swap(glass, Ordering::Relaxed) != glass;
    wallpaper_changed || glass_changed
}

/// Включён ли свой фон.
pub fn wallpaper_on() -> bool {
    WALLPAPER.load(Ordering::Relaxed)
}

fn glass(c: Color32, extra: u8) -> Color32 {
    if !WALLPAPER.load(Ordering::Relaxed) {
        return c;
    }
    let a = GLASS.load(Ordering::Relaxed).saturating_add(extra);
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Фон содержимого, боковой панели и плеера: полупрозрачные, если есть свой фон.
pub fn bg() -> Color32 {
    glass(p().bg, 0)
}
pub fn sidebar() -> Color32 {
    glass(p().sidebar, 0)
}
pub fn bar() -> Color32 {
    glass(p().bar, 0)
}
pub fn card() -> Color32 {
    glass(p().card, 40)
}
/// Фон за плавающими плитками: со своим фоном он прозрачный, видна картинка.
pub fn canvas() -> Color32 {
    if WALLPAPER.load(Ordering::Relaxed) {
        Color32::TRANSPARENT
    } else {
        p().canvas
    }
}
/// Заливка рамок панелей: холст у плавающего стиля, у остальных рисует сама плитка.
pub fn canvas_or_clear() -> Color32 {
    if p().floating {
        canvas()
    } else {
        Color32::TRANSPARENT
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (f32::from(x) * (1.0 - t) + f32::from(y) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Приглушённый цвет кнопок: акцент, смешанный с фоном, чтобы не слепил.
fn button_mix(t: f32) -> Color32 {
    let p = p();
    let k = if p.light { 0.12 } else { 0.38 };
    mix(p.accent, p.bg, (k + t).clamp(0.0, 0.9))
}
pub fn button() -> Color32 {
    button_mix(0.0)
}
pub fn button_hover() -> Color32 {
    button_mix(-0.1)
}
pub fn button_down() -> Color32 {
    button_mix(0.14)
}
/// Цвет надписи и значка на кнопке: тёмный на светлой кнопке, светлый на тёмной.
pub fn on_button() -> Color32 {
    let c = button();
    let luma = 0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b());
    if luma > 150.0 {
        Color32::from_rgb(0x10, 0x10, 0x14)
    } else {
        Color32::WHITE
    }
}

/// Всегда непрозрачный цвет страницы: для колец и всплывающих окон.
pub fn solid_bg() -> Color32 {
    p().bg
}

/// Цвета своей темы, по три байта. Панели и текст можно не задавать: тогда они подбираются сами.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomTheme {
    pub bg: [u8; 3],
    pub accent: [u8; 3],
    pub panel: Option<[u8; 3]>,
    pub text: Option<[u8; 3]>,
}

impl CustomTheme {
    pub const DEFAULT: CustomTheme = CustomTheme { bg: [0x14, 0x16, 0x1C], accent: [0xFF, 0x6F, 0xB5], panel: None, text: None };
}

/// Готовые сочетания: название, фон, акцент.
pub const COMBOS: [(&str, [u8; 3], [u8; 3]); 8] = [
    ("Вишня", [0x14, 0x16, 0x1C], [0xFF, 0x6F, 0xB5]),
    ("Мята", [0x0F, 0x1A, 0x1A], [0x4E, 0xE3, 0xB5]),
    ("Закат", [0x1E, 0x14, 0x18], [0xFF, 0x9A, 0x4D]),
    ("Лаванда", [0x18, 0x15, 0x26], [0xB7, 0x9B, 0xFF]),
    ("Лёд", [0x0C, 0x16, 0x22], [0x5A, 0xC8, 0xFF]),
    ("Лимон", [0x16, 0x16, 0x10], [0xE6, 0xF2, 0x4B]),
    ("Сахар", [0xF6, 0xEF, 0xF2], [0xD6, 0x33, 0x84]),
    ("Бумага", [0xF2, 0xF0, 0xE8], [0x2F, 0x4B, 0xD8]),
];

/// Названия вариантов, которые получаются при «скрещивании» двух цветов.
pub const CROSS_NAMES: [&str; 4] = ["Тёмная", "Контраст", "Наоборот", "Светлая"];

/// Цвет из оттенка, насыщенности и яркости прямо в sRGB (как в обычных палитрах).
fn tone(h: f32, s: f32, v: f32) -> [u8; 3] {
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let h = h.rem_euclid(1.0) * 6.0;
    let (i, f) = (h.floor(), h - h.floor());
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as u32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8]
}

/// Оттенок, насыщенность и яркость sRGB-цвета.
fn hsv(c: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|x| f32::from(x) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

/// Сдвигает акцент от фона по яркости, пока разница не станет заметной.
fn contrast(accent: [u8; 3], bg: [u8; 3]) -> [u8; 3] {
    let l = |c: [u8; 3]| luma(Color32::from_rgb(c[0], c[1], c[2]));
    let toward = if l(bg) < 128.0 { 255.0 } else { 0.0 };
    let mut out = accent;
    for _ in 0..12 {
        if (l(out) - l(bg)).abs() >= 90.0 {
            break;
        }
        out = out.map(|x| (f32::from(x) + (toward - f32::from(x)) * 0.12).round() as u8);
    }
    out
}

/// Среднее двух оттенков по короткой дуге круга.
fn mix_hue(a: f32, b: f32) -> f32 {
    let mut d = b - a;
    if d > 0.5 {
        d -= 1.0;
    } else if d < -0.5 {
        d += 1.0;
    }
    (a + d / 2.0).rem_euclid(1.0)
}

/// Из двух выбранных цветов собирает четыре готовые темы: фон и акцент.
/// Акцент всегда яркий и насыщенный, фон — глубокий тон с оттенком выбранных цветов.
pub fn cross(a: [u8; 3], b: [u8; 3]) -> [([u8; 3], [u8; 3]); 4] {
    let ((ha, sa, va), (hb, sb, vb)) = (hsv(a), hsv(b));
    let mid = mix_hue(ha, hb);
    let sat = |s: f32| (s * 0.65).clamp(0.22, 0.6);
    let lift = |h: f32, s: f32, v: f32| tone(h, s.max(0.5), v.max(0.92));
    let sm = (sat(sa) + sat(sb)) / 2.0;
    // Более яркий и насыщенный из двух цветов уходит в акцент общей темы.
    let (vh, vs, _) = if sa * va >= sb * vb { (ha, sa, va) } else { (hb, sb, vb) };
    let dark = tone(mid, sm, 0.13);
    let light = tone(mid, sm * 0.25, 0.96);
    let (bg_a, bg_b) = (tone(ha, sat(sa), 0.12), tone(hb, sat(sb), 0.12));
    [
        (dark, contrast(lift(vh, vs, 1.0), dark)),
        (bg_a, contrast(lift(hb, sb, vb), bg_a)),
        (bg_b, contrast(lift(ha, sa, va), bg_b)),
        (light, contrast(tone(vh, vs.max(0.65), 0.55), light)),
    ]
}

/// Светлый ли цвет (для подписи на нём).
pub fn is_light_rgb(c: [u8; 3]) -> bool {
    luma(Color32::from_rgb(c[0], c[1], c[2])) > 140.0
}

fn luma(c: Color32) -> f32 {
    0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
}

/// Собирает полную палитру из фона и акцента: поверхности — это фон, чуть сдвинутый к цвету текста.
fn derive(theme: CustomTheme) -> Palette {
    let bg = Color32::from_rgb(theme.bg[0], theme.bg[1], theme.bg[2]);
    let mut accent = Color32::from_rgb(theme.accent[0], theme.accent[1], theme.accent[2]);
    let light = luma(bg) > 140.0;
    let (text, black, white) = if light {
        (Color32::from_rgb(0x1B, 0x1B, 0x22), Color32::from_rgb(0x1B, 0x1B, 0x22), Color32::WHITE)
    } else {
        (Color32::from_rgb(0xF2, 0xF2, 0xF6), Color32::BLACK, Color32::WHITE)
    };
    // Акцент должен отличаться от фона по яркости, иначе его не видно.
    if (luma(accent) - luma(bg)).abs() < 60.0 {
        accent = mix(accent, text, 0.45);
    }
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let text = theme.text.map_or(text, rgb);
    let panel = theme.panel.map(rgb);
    Palette {
        light,
        floating: false,
        round: 1.2,
        canvas: bg,
        bg,
        sidebar: panel.unwrap_or(if light { mix(bg, black, 0.05) } else { mix(bg, black, 0.35) }),
        bar: panel.map_or(mix(bg, text, 0.04), |p| mix(p, text, 0.03)),
        card: match panel {
            Some(p) => mix(p, text, 0.06),
            None if light => Color32::WHITE,
            None => mix(bg, text, 0.07),
        },
        hover: mix(bg, text, 0.11),
        selected: mix(bg, accent, 0.28),
        accent,
        accent_hover: if light { mix(accent, black, 0.12) } else { mix(accent, white, 0.2) },
        accent_dark: mix(accent, black, 0.2),
        on_accent: if luma(accent) > 150.0 { Color32::from_rgb(0x10, 0x10, 0x14) } else { Color32::WHITE },
        text,
        text_weak: mix(text, bg, 0.26),
        text_faint: mix(text, bg, 0.42),
        heart: if light { Color32::from_rgb(0xD6, 0x33, 0x6C) } else { Color32::from_rgb(0xFF, 0x5C, 0x8A) },
        danger: if light { Color32::from_rgb(0xC9, 0x2A, 0x2A) } else { Color32::from_rgb(0xFF, 0x6E, 0x6E) },
        warn: if light { Color32::from_rgb(0xC7, 0x77, 0x00) } else { Color32::from_rgb(0xFF, 0xB4, 0x4D) },
    }
}

fn leak(palette: Palette) -> *mut Palette {
    Box::leak(Box::new(palette))
}

/// Пересобирает итоговую палитру: стиль + своя тема + цвет обложки.
fn rebuild() {
    let custom = *CUSTOM_IN.lock().unwrap_or_else(|e| e.into_inner());
    let current = style();
    if current == Style::Custom {
        CUSTOM_PAL.store(leak(derive(custom)), Ordering::Release);
    }
    let base = current.palette();
    let cover = *COVER.lock().unwrap_or_else(|e| e.into_inner());
    let effective = match cover {
        Some(accent) => {
            let mut pal = *base;
            pal.accent = accent;
            pal.accent_hover = mix(accent, if pal.light { Color32::BLACK } else { Color32::WHITE }, 0.18);
            pal.accent_dark = mix(accent, Color32::BLACK, 0.2);
            pal.on_accent = if luma(accent) > 150.0 { Color32::from_rgb(0x10, 0x10, 0x14) } else { Color32::WHITE };
            pal.selected = mix(pal.bg, accent, 0.26);
            leak(pal)
        }
        None => base as *const Palette as *mut Palette,
    };
    EFFECTIVE.store(effective, Ordering::Release);
}

/// Задаёт цвета своей темы. `true`, если они поменялись (и стиль нужно применить заново).
pub fn set_custom(theme: CustomTheme) -> bool {
    {
        let mut guard = CUSTOM_IN.lock().unwrap_or_else(|e| e.into_inner());
        if *guard == theme && !CUSTOM_PAL.load(Ordering::Acquire).is_null() {
            return false;
        }
        *guard = theme;
    }
    CUSTOM_PAL.store(leak(derive(theme)), Ordering::Release);
    rebuild();
    true
}

/// Подкрашивает акцент под обложку (`None` — вернуть обычный). `true`, если цвет поменялся.
pub fn set_cover_accent(color: Option<Color32>) -> bool {
    {
        let mut guard = COVER.lock().unwrap_or_else(|e| e.into_inner());
        if *guard == color {
            return false;
        }
        *guard = color;
    }
    rebuild();
    true
}

pub fn style() -> Style {
    Style::ALL[usize::from(CURRENT.load(Ordering::Relaxed)).min(Style::ALL.len() - 1)]
}

pub fn p() -> &'static Palette {
    let ptr = EFFECTIVE.load(Ordering::Acquire);
    if ptr.is_null() {
        return style().palette();
    }
    // SAFETY: указатель всегда из `Box::leak` или из статической таблицы, оба живут вечно.
    unsafe { &*ptr }
}

macro_rules! colors {
    ($($name:ident),*) => { $(pub fn $name() -> Color32 { p().$name })* };
}
colors!(hover, selected, accent, accent_dark, on_accent, text, text_weak, text_faint, heart, danger, warn);

/// Лёгкая подсветка поверх фона: белая на тёмных стилях, чёрная на светлых.
pub fn overlay(alpha: u8) -> Color32 {
    if p().light {
        Color32::from_black_alpha(alpha / 2 + 4)
    } else {
        Color32::from_white_alpha(alpha)
    }
}

/// Скругление с поправкой на стиль.
pub fn r(v: f32) -> f32 {
    (v * p().round).round()
}

/// Включает стиль: палитра, шрифты, отступы.
pub fn set_style(ctx: &egui::Context, style: Style) {
    CURRENT.store(style as u8, Ordering::Relaxed);
    rebuild();
    apply(ctx);
}

pub fn apply(ctx: &egui::Context) {
    let p = p();
    ctx.set_theme(if p.light { egui::ThemePreference::Light } else { egui::ThemePreference::Dark });
    ctx.all_styles_mut(|style| {
        style.visuals = visuals();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(14.0, 7.0);
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.scroll.floating = true;
        style.interaction.selectable_labels = false;
        let font = |size: f32| FontId::new(size, FontFamily::Proportional);
        style.text_styles.insert(TextStyle::Heading, font(28.0));
        style.text_styles.insert(TextStyle::Body, font(15.0));
        style.text_styles.insert(TextStyle::Button, font(15.0));
        style.text_styles.insert(TextStyle::Small, font(12.5));
        style
            .text_styles
            .insert(TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace));
    });
    ctx.request_repaint();
}

fn visuals() -> egui::Visuals {
    let p = p();
    let mut v = if p.light { egui::Visuals::light() } else { egui::Visuals::dark() };
    // Чёткий текст: без дробных сдвигов букв и чуть плотнее заливка на тёмном фоне.
    v.text_options.subpixel_binning = false;
    v.text_options.color_transfer_function =
        if p.light { egui::epaint::FontColorTransferFunction::Off } else { egui::epaint::FontColorTransferFunction::Gamma(0.62) };
    v.panel_fill = bg();
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, overlay(18));
    v.window_corner_radius = CornerRadius::same(r(12.0) as u8);
    v.menu_corner_radius = CornerRadius::same(r(10.0) as u8);
    v.extreme_bg_color = if p.light { Color32::WHITE } else { p.sidebar };
    v.faint_bg_color = p.card;
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 90);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.error_fg_color = p.danger;

    let radius = CornerRadius::same(r(8.0) as u8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.bg;
    w.noninteractive.weak_bg_fill = p.bg;
    w.noninteractive.bg_stroke = Stroke::new(1.0, overlay(14));
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text_weak);
    w.noninteractive.corner_radius = radius;
    w.inactive.bg_fill = p.card;
    w.inactive.weak_bg_fill = p.card;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.inactive.corner_radius = radius;
    w.hovered.bg_fill = p.hover;
    w.hovered.weak_bg_fill = p.hover;
    w.hovered.bg_stroke = Stroke::new(1.0, overlay(28));
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.corner_radius = radius;
    w.active.bg_fill = p.selected;
    w.active.weak_bg_fill = p.selected;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);
    w.active.corner_radius = radius;
    w.open.bg_fill = p.hover;
    w.open.weak_bg_fill = p.hover;
    w.open.corner_radius = radius;
    v
}

/// «3:07» или «1:02:09».
pub fn duration(ms: u64) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// «1 трек», «2 трека», «5 треков».
pub fn tracks_word(n: usize) -> String {
    let word = match (n % 100, n % 10) {
        (11..=14, _) => "треков",
        (_, 1) => "трек",
        (_, 2..=4) => "трека",
        _ => "треков",
    };
    format!("{n} {word}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_keeps_contrast() {
        for (a, b) in [([255, 0, 0], [0, 0, 255]), ([255, 255, 255], [0, 0, 0]), ([10, 200, 90], [10, 200, 90]), ([128, 128, 128], [255, 200, 0])] {
            for (bg, accent) in cross(a, b) {
                let l = |c: [u8; 3]| luma(Color32::from_rgb(c[0], c[1], c[2]));
                assert!((l(bg) - l(accent)).abs() > 60.0, "{a:?} {b:?} -> {bg:?} {accent:?}");
            }
        }
    }

    #[test]
    fn style_ids_roundtrip_and_unknown_falls_back() {
        for style in Style::ALL {
            assert_eq!(Style::from_id(style.id()), style);
        }
        assert_eq!(Style::from_id("???"), Style::Nota);
        assert!(Style::Hybrid.palette().floating && Style::Paper.palette().light);
    }

    #[test]
    fn custom_theme_is_derived_from_two_colors() {
        let dark = derive(CustomTheme { bg: [0x10, 0x20, 0x30], accent: [0xFF, 0x00, 0x80], panel: None, text: None });
        assert!(!dark.light);
        assert_eq!(dark.bg, Color32::from_rgb(0x10, 0x20, 0x30));
        let light = derive(CustomTheme { bg: [0xF0, 0xF0, 0xE8], accent: [0x20, 0x30, 0xC0], panel: None, text: None });
        assert!(light.light && luma(light.text) < 80.0);
        // Акцент, слишком похожий на фон, сдвигается, чтобы быть видимым.
        let same = derive(CustomTheme { bg: [0x20, 0x20, 0x20], accent: [0x22, 0x22, 0x22], panel: None, text: None });
        assert!((luma(same.accent) - luma(same.bg)).abs() >= 60.0);
        // Свои панели и текст перекрывают подобранные.
        let own = derive(CustomTheme { panel: Some([1, 2, 3]), text: Some([200, 100, 50]), ..CustomTheme::DEFAULT });
        assert_eq!(own.sidebar, Color32::from_rgb(1, 2, 3));
        assert_eq!(own.text, Color32::from_rgb(200, 100, 50));
    }

    #[test]
    fn formats() {
        assert_eq!(duration(187_000), "3:07");
        assert_eq!(duration(3_729_000), "1:02:09");
        assert_eq!(duration(0), "0:00");
        let words: Vec<String> = [1, 2, 5, 11, 12, 21, 22, 100, 111].map(tracks_word).into();
        assert_eq!(
            words,
            ["1 трек", "2 трека", "5 треков", "11 треков", "12 треков", "21 трек", "22 трека", "100 треков", "111 треков"]
        );
    }
}
