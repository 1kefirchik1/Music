//! Картинки профиля: аватар и баннер, обычные и GIF. Декодирование — на отдельном потоке,
//! кадры сразу уменьшаются до нужного размера, чтобы память не раздувалась.

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::codecs::gif::GifDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage};

use crate::settings::Settings;

/// Больше этого файл не берём: GIF на сотни мегабайт только съест память.
pub const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Avatar,
    Banner,
    Background,
}

impl Kind {
    pub fn stem(self) -> &'static str {
        match self {
            Kind::Avatar => "avatar",
            Kind::Banner => "banner",
            Kind::Background => "background",
        }
    }

    /// Размер обычной картинки и размер кадра GIF (меньше, чтобы кадров поместилось больше).
    fn sizes(self) -> ((u32, u32), (u32, u32)) {
        match self {
            Kind::Avatar => ((256, 256), (192, 192)),
            Kind::Banner => ((960, 240), (640, 160)),
            Kind::Background => ((1600, 900), (800, 450)),
        }
    }

    /// Сколько памяти можно отдать кадрам.
    fn budget(self) -> usize {
        match self {
            Kind::Avatar => 8 << 20,
            Kind::Banner => 24 << 20,
            Kind::Background => 40 << 20,
        }
    }
}

pub struct Frame {
    pub rgba: Vec<u8>,
    pub delay: Duration,
}

pub struct Decoded {
    pub size: [usize; 2],
    pub frames: Vec<Frame>,
}

pub fn profile_dir() -> Option<PathBuf> {
    Some(Settings::data_dir()?.join("profile"))
}

/// Копирует выбранный файл в папку профиля и возвращает его новое имя (`avatar.gif`).
pub fn import(kind: Kind, src: &Path) -> Result<String, String> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| EXTENSIONS.contains(&e.as_str()))
        .ok_or("нужен файл PNG, JPG, GIF, WebP или BMP")?;
    let size = std::fs::metadata(src).map_err(|e| format!("файл не открылся: {e}"))?.len();
    if size > MAX_FILE_BYTES {
        return Err(format!("файл слишком большой ({} МБ), максимум {} МБ", size >> 20, MAX_FILE_BYTES >> 20));
    }
    let dir = profile_dir().ok_or("не найдена папка настроек")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("папка профиля не создалась: {e}"))?;
    remove_files(kind);
    let name = format!("{}.{ext}", kind.stem());
    std::fs::copy(src, dir.join(&name)).map_err(|e| format!("файл не скопировался: {e}"))?;
    Ok(name)
}

/// Удаляет сохранённую картинку профиля.
pub fn remove_files(kind: Kind) {
    let Some(dir) = profile_dir() else { return };
    for ext in EXTENSIONS {
        let _ = std::fs::remove_file(dir.join(format!("{}.{ext}", kind.stem())));
    }
}

/// Читает картинку из папки профиля по имени из настроек.
pub fn load(kind: Kind, name: &str) -> Result<Decoded, String> {
    if name.contains(['/', '\\']) || name.contains("..") {
        return Err("недопустимое имя файла".into());
    }
    let path = profile_dir().ok_or("не найдена папка настроек")?.join(name);
    decode(kind, &path)
}

pub fn decode(kind: Kind, path: &Path) -> Result<Decoded, String> {
    let (still, anim) = kind.sizes();
    let mut head = [0u8; 6];
    let read = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|e| format!("файл не открылся: {e}"))?;
    if read == 6 && &head[..4] == b"GIF8" {
        match decode_gif(path, anim, kind.budget()) {
            Ok(decoded) if decoded.frames.len() > 1 => return Ok(decoded),
            // GIF из одного кадра — просто картинка.
            Ok(_) => {}
            Err(e) => return Err(e),
        }
    }
    let img = image::open(path).map_err(|e| format!("не получилось прочитать картинку: {e}"))?;
    Ok(single(&img, still))
}

fn fit(img: &DynamicImage, (w, h): (u32, u32)) -> Vec<u8> {
    img.resize_to_fill(w, h, FilterType::Triangle).to_rgba8().into_raw()
}

fn single(img: &DynamicImage, size: (u32, u32)) -> Decoded {
    Decoded {
        size: [size.0 as usize, size.1 as usize],
        frames: vec![Frame { rgba: fit(img, size), delay: Duration::from_secs(1) }],
    }
}

fn decode_gif(path: &Path, size: (u32, u32), budget: usize) -> Result<Decoded, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let decoder = GifDecoder::new(BufReader::new(file)).map_err(|e| format!("GIF не прочитался: {e}"))?;
    let frame_bytes = (size.0 * size.1 * 4) as usize;
    let max_frames = (budget / frame_bytes).max(2);
    let mut frames: Vec<Frame> = Vec::new();
    let mut total = Duration::ZERO;
    for (n, frame) in decoder.into_frames().enumerate() {
        // Бесконечно длинные и огромные GIF обрезаем: хватает первых 30 секунд и 2000 кадров.
        if n >= 2000 || total > Duration::from_secs(30) {
            break;
        }
        let frame = frame.map_err(|e| format!("кадр GIF не прочитался: {e}"))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let mut ms = num / den.max(1);
        // Как в браузерах: слишком быстрые кадры растягиваются до 100 мс.
        if ms < 20 {
            ms = 100;
        }
        let delay = Duration::from_millis(u64::from(ms));
        total += delay;
        let img = DynamicImage::ImageRgba8(frame.into_buffer());
        frames.push(Frame { rgba: fit(&img, size), delay });
        // Кадров стало слишком много: выбрасываем каждый второй, соседним прибавляем время.
        if frames.len() > max_frames {
            frames = thin(frames);
        }
    }
    if frames.is_empty() {
        return Err("в GIF нет кадров".into());
    }
    Ok(Decoded { size: [size.0 as usize, size.1 as usize], frames })
}

/// Оставляет каждый второй кадр, сохраняя общую длительность.
fn thin(frames: Vec<Frame>) -> Vec<Frame> {
    let mut out: Vec<Frame> = Vec::with_capacity(frames.len() / 2 + 1);
    for (i, mut frame) in frames.into_iter().enumerate() {
        if i % 2 == 0 {
            out.push(frame);
        } else if let Some(last) = out.last_mut() {
            last.delay += frame.delay;
            frame.rgba.clear();
        }
    }
    out
}

/// Готовая картинка профиля: неподвижный кадр всегда, живой — когда открыт профиль.
pub struct Media {
    frames: Vec<Frame>,
    animated: bool,
    size: [usize; 2],
    still: TextureHandle,
    live: Option<TextureHandle>,
    index: usize,
    next_at: Instant,
}

impl Media {
    pub fn new(ctx: &egui::Context, kind: Kind, decoded: Decoded) -> Self {
        let image = ColorImage::from_rgba_unmultiplied(decoded.size, &decoded.frames[0].rgba);
        let still = ctx.load_texture(format!("profile-{}-still", kind.stem()), image, TextureOptions::LINEAR);
        let animated = decoded.frames.len() > 1;
        // Неподвижной картинке кадры в памяти не нужны: она уже в текстуре.
        let frames = if animated { decoded.frames } else { Vec::new() };
        Self { frames, animated, size: decoded.size, still, live: None, index: 0, next_at: Instant::now() }
    }

    pub fn animated(&self) -> bool {
        self.animated
    }

    pub fn aspect(&self) -> f32 {
        self.size[0] as f32 / self.size[1] as f32
    }

    /// Неподвижный кадр: для боковой панели.
    pub fn still_id(&self) -> egui::TextureId {
        self.still.id()
    }

    /// Текстура для страницы профиля. Для GIF переключает кадры по времени и
    /// просит перерисовать окно к следующему кадру.
    pub fn current(&mut self, ctx: &egui::Context, kind: Kind) -> egui::TextureId {
        if !self.animated() {
            return self.still.id();
        }
        let now = Instant::now();
        if self.live.is_none() {
            let image = ColorImage::from_rgba_unmultiplied(self.size, &self.frames[self.index].rgba);
            self.live = Some(ctx.load_texture(format!("profile-{}-live", kind.stem()), image, TextureOptions::LINEAR));
            self.next_at = now + self.frames[self.index].delay;
        } else if now >= self.next_at {
            // Если окно долго не рисовалось, не догоняем пропущенные кадры.
            self.index = (self.index + 1) % self.frames.len();
            let image = ColorImage::from_rgba_unmultiplied(self.size, &self.frames[self.index].rgba);
            if let Some(live) = &mut self.live {
                live.set(image, TextureOptions::LINEAR);
            }
            self.next_at = now + self.frames[self.index].delay;
        }
        ctx.request_repaint_after(self.next_at.saturating_duration_since(now));
        self.live.as_ref().map_or(self.still.id(), TextureHandle::id)
    }

    /// Освобождает живую текстуру, когда страница профиля закрыта.
    pub fn park(&mut self) {
        self.live = None;
        self.index = 0;
    }
}

/// Область текстуры, которая закрывает прямоугольник без искажений (как `background-size: cover`).
pub fn cover_uv(image_aspect: f32, rect_aspect: f32) -> egui::Rect {
    let (u, v) = if image_aspect > rect_aspect {
        (rect_aspect / image_aspect, 1.0)
    } else {
        (1.0, image_aspect / rect_aspect)
    };
    egui::Rect::from_min_max(egui::pos2((1.0 - u) / 2.0, (1.0 - v) / 2.0), egui::pos2((1.0 + u) / 2.0, (1.0 + v) / 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_the_longer_side() {
        let wide = cover_uv(4.0, 2.0);
        assert!((wide.width() - 0.5).abs() < 1e-6 && (wide.height() - 1.0).abs() < 1e-6);
        let tall = cover_uv(1.0, 2.0);
        assert!((tall.width() - 1.0).abs() < 1e-6 && (tall.height() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn thinning_keeps_total_time() {
        let frames: Vec<Frame> =
            (0..5).map(|_| Frame { rgba: vec![0; 4], delay: Duration::from_millis(40) }).collect();
        let total: Duration = thin(frames).iter().map(|f| f.delay).sum();
        assert_eq!(total, Duration::from_millis(200));
    }

    #[test]
    fn decodes_still_and_gif() {
        let dir = std::env::temp_dir().join(format!("nota-media-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        image::RgbaImage::from_pixel(50, 20, image::Rgba([200, 30, 30, 255])).save(&png).unwrap();
        let d = decode(Kind::Banner, &png).unwrap();
        assert_eq!((d.size, d.frames.len()), ([960, 240], 1));

        let gif = dir.join("a.gif");
        {
            let mut enc = image::codecs::gif::GifEncoder::new(std::fs::File::create(&gif).unwrap());
            let frames = (0..6u8).map(|i| {
                image::Frame::from_parts(
                    image::RgbaImage::from_pixel(40, 40, image::Rgba([i * 40, 0, 0, 255])),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(50, 1),
                )
            });
            enc.encode_frames(frames).unwrap();
        }
        let d = decode(Kind::Avatar, &gif).unwrap();
        assert_eq!((d.size, d.frames.len()), ([192, 192], 6));
        assert!(decode(Kind::Avatar, &dir.join("missing.gif")).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
