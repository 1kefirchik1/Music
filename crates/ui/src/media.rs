//! Картинки профиля: аватар и баннер, обычные и GIF. Декодирование — на отдельном потоке.
//! GIF не хранится в памяти целиком: кадры читаются потоком по ходу показа и уменьшаются
//! до нужного размера, поэтому анимация идёт на полной частоте и память не растёт.

use std::io::{BufReader, Read};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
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

/// Положение картинки в рамке: центр показываемой области (0–1 по каждой оси) и увеличение.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
    /// Номер кадра GIF, на котором картинка остановлена; `None` — GIF играет.
    pub frame: Option<u32>,
}

impl Default for Crop {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5, zoom: 1.0, frame: None }
    }
}

pub const MAX_ZOOM: f32 = 4.0;

static GIF_SPEED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// Скорость всех GIF: 1.0 — как в файле.
pub fn set_gif_speed(speed: f32) {
    GIF_SPEED.store(speed.clamp(0.1, 4.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn gif_speed() -> f32 {
    f32::from_bits(GIF_SPEED.load(std::sync::atomic::Ordering::Relaxed))
}

/// Какая часть картинки (в долях 0–1) видна в рамке с пропорциями `frame_aspect`.
pub fn crop_uv(image_aspect: f32, frame_aspect: f32, crop: Crop) -> egui::Rect {
    let zoom = crop.zoom.clamp(1.0, MAX_ZOOM);
    let (mut u, mut v) = if image_aspect > frame_aspect { (frame_aspect / image_aspect, 1.0) } else { (1.0, image_aspect / frame_aspect) };
    u /= zoom;
    v /= zoom;
    let left = (1.0 - u) * crop.x.clamp(0.0, 1.0);
    let top = (1.0 - v) * crop.y.clamp(0.0, 1.0);
    egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(left + u, top + v))
}

impl Kind {
    pub fn index(self) -> usize {
        match self {
            Kind::Avatar => 0,
            Kind::Banner => 1,
            Kind::Background => 2,
        }
    }

    /// Пропорции рамки, в которую ложится картинка.
    pub fn aspect(self) -> f32 {
        let ((w, h), _) = self.sizes();
        w as f32 / h as f32
    }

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
            Kind::Background => ((1920, 1080), (1280, 720)),
        }
    }
}

pub struct Frame {
    pub rgba: Vec<u8>,
    pub delay: Duration,
}

pub struct Decoded {
    pub size: [usize; 2],
    /// Первый кадр: им рисуется неподвижная картинка.
    pub first: Vec<u8>,
    /// Для GIF с несколькими кадрами: файл и размер кадра, чтобы читать анимацию потоком.
    pub animation: Option<(PathBuf, (u32, u32), Crop)>,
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
    // Новая картинка лежит рядом под временным именем: прежняя остаётся, пока не нажато «Готово».
    discard_pending(kind);
    let name = format!("{}-new.{ext}", kind.stem());
    std::fs::copy(src, dir.join(&name)).map_err(|e| format!("файл не скопировался: {e}"))?;
    Ok(name)
}

/// Удаляет выбранную, но не подтверждённую картинку.
pub fn discard_pending(kind: Kind) {
    let Some(dir) = profile_dir() else { return };
    for ext in EXTENSIONS {
        let _ = std::fs::remove_file(dir.join(format!("{}-new.{ext}", kind.stem())));
    }
}

/// Делает выбранную картинку основной вместо прежней. Возвращает её новое имя.
pub fn commit_pending(kind: Kind, pending: &str) -> Result<String, String> {
    let dir = profile_dir().ok_or("не найдена папка настроек")?;
    let ext = Path::new(pending).extension().and_then(|e| e.to_str()).ok_or("у файла нет расширения")?;
    let name = format!("{}.{ext}", kind.stem());
    remove_files(kind);
    std::fs::rename(dir.join(pending), dir.join(&name)).map_err(|e| format!("файл не переименовался: {e}"))?;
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
pub fn load(kind: Kind, name: &str, crop: Crop) -> Result<Decoded, String> {
    if name.contains(['/', '\\']) || name.contains("..") {
        return Err("недопустимое имя файла".into());
    }
    let path = profile_dir().ok_or("не найдена папка настроек")?.join(name);
    decode(kind, &path, crop)
}

/// Уменьшенная копия картинки для окна выбора положения.
pub struct Preview {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    /// Число кадров GIF (0, если считать не просили или это не GIF).
    pub frames: u32,
}

/// Кадр `frame` картинки (у обычных картинок — она сама). `count` — посчитать кадры GIF.
pub fn preview(name: &str, frame: u32, count: bool) -> Result<Preview, String> {
    if name.contains(['/', '\\']) || name.contains("..") {
        return Err("недопустимое имя файла".into());
    }
    let path = profile_dir().ok_or("не найдена папка настроек")?.join(name);
    let mut head = [0u8; 6];
    let read = std::fs::File::open(&path).and_then(|mut f| f.read(&mut head)).map_err(|e| format!("файл не открылся: {e}"))?;
    let (img, frames) = if read == 6 && &head[..4] == b"GIF8" {
        let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let decoder = GifDecoder::new(BufReader::new(file)).map_err(|e| format!("GIF не прочитался: {e}"))?;
        let (mut chosen, mut total) = (None, 0u32);
        for (i, f) in decoder.into_frames().enumerate() {
            let Ok(f) = f else { break };
            total = i as u32 + 1;
            if i as u32 <= frame {
                chosen = Some(DynamicImage::ImageRgba8(f.into_buffer()));
            } else if !count {
                break;
            }
        }
        (chosen.ok_or("в GIF нет кадров")?, if count { total } else { 0 })
    } else {
        (image::open(&path).map_err(|e| format!("не получилось прочитать картинку: {e}"))?, 0)
    };
    let img = img.resize(1024, 1024, FilterType::Triangle);
    Ok(Preview { size: [img.width() as usize, img.height() as usize], rgba: img.to_rgba8().into_raw(), frames })
}

pub fn decode(kind: Kind, path: &Path, crop: Crop) -> Result<Decoded, String> {
    let (still, anim) = kind.sizes();
    let mut head = [0u8; 6];
    let read = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|e| format!("файл не открылся: {e}"))?;
    if read == 6 && &head[..4] == b"GIF8" {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let decoder = GifDecoder::new(BufReader::new(file)).map_err(|e| format!("GIF не прочитался: {e}"))?;
        let mut frames = decoder.into_frames();
        if let Some(n) = crop.frame {
            // Остановленный GIF: берём выбранный кадр (или последний, если столько кадров нет).
            let mut chosen = None;
            for (i, f) in frames.enumerate() {
                chosen = Some(f.map_err(|e| format!("кадр GIF не прочитался: {e}"))?);
                if i as u32 >= n {
                    break;
                }
            }
            let img = DynamicImage::ImageRgba8(chosen.ok_or("в GIF нет кадров")?.into_buffer());
            return Ok(Decoded { size: [anim.0 as usize, anim.1 as usize], first: fit(&img, anim, crop), animation: None });
        }
        if let Some(first) = frames.next() {
            let first = first.map_err(|e| format!("кадр GIF не прочитался: {e}"))?;
            let first = DynamicImage::ImageRgba8(first.into_buffer());
            let multi = frames.next().is_some_and(|f| f.is_ok());
            return Ok(Decoded {
                size: [anim.0 as usize, anim.1 as usize],
                first: fit(&first, anim, crop),
                animation: multi.then(|| (path.to_path_buf(), anim, crop)),
            });
        }
        return Err("в GIF нет кадров".into());
    }
    let img = image::open(path).map_err(|e| format!("не получилось прочитать картинку: {e}"))?;
    Ok(Decoded { size: [still.0 as usize, still.1 as usize], first: fit(&img, still, crop), animation: None })
}

fn fit(img: &DynamicImage, (w, h): (u32, u32), crop: Crop) -> Vec<u8> {
    let uv = crop_uv(img.width() as f32 / img.height() as f32, w as f32 / h as f32, crop);
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let x = (uv.min.x * iw).round() as u32;
    let y = (uv.min.y * ih).round() as u32;
    let cw = ((uv.width() * iw).round() as u32).clamp(1, img.width() - x.min(img.width() - 1));
    let ch = ((uv.height() * ih).round() as u32).clamp(1, img.height() - y.min(img.height() - 1));
    img.crop_imm(x.min(img.width() - 1), y.min(img.height() - 1), cw, ch).resize_exact(w, h, FilterType::Triangle).to_rgba8().into_raw()
}

/// Бесконечно читает GIF по кругу и отдаёт кадры; поток сам завершается, когда получатель закрыт.
fn stream_gif(path: PathBuf, size: (u32, u32), crop: Crop) -> Receiver<Frame> {
    // Всего два кадра вперёд: этого хватает, а памяти почти не нужно.
    let (tx, rx) = sync_channel::<Frame>(2);
    let spawned = std::thread::Builder::new().name("gif-stream".into()).spawn(move || loop {
        let Ok(file) = std::fs::File::open(&path) else { return };
        let Ok(decoder) = GifDecoder::new(BufReader::new(file)) else { return };
        let mut any = false;
        for frame in decoder.into_frames() {
            let Ok(frame) = frame else { break };
            let (num, den) = frame.delay().numer_denom_ms();
            let mut ms = num / den.max(1);
            // Как в браузерах: слишком быстрые кадры растягиваются до 100 мс.
            if ms < 20 {
                ms = 100;
            }
            let img = DynamicImage::ImageRgba8(frame.into_buffer());
            let frame = Frame { rgba: fit(&img, size, crop), delay: Duration::from_millis(u64::from(ms)) };
            any = true;
            if tx.send(frame).is_err() {
                return;
            }
        }
        if !any {
            return;
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("поток GIF не запустился: {e}");
    }
    rx
}

/// Готовая картинка профиля: неподвижный кадр всегда, живой — когда открыт профиль.
pub struct Media {
    animation: Option<(PathBuf, (u32, u32), Crop)>,
    size: [usize; 2],
    still: TextureHandle,
    live: Option<TextureHandle>,
    stream: Option<Receiver<Frame>>,
    next_at: Instant,
}

impl Media {
    pub fn new(ctx: &egui::Context, kind: Kind, decoded: Decoded) -> Self {
        let image = ColorImage::from_rgba_unmultiplied(decoded.size, &decoded.first);
        let still = ctx.load_texture(format!("profile-{}-still", kind.stem()), image, TextureOptions::LINEAR);
        Self { animation: decoded.animation, size: decoded.size, still, live: None, stream: None, next_at: Instant::now() }
    }

    pub fn animated(&self) -> bool {
        self.animation.is_some()
    }

    pub fn aspect(&self) -> f32 {
        self.size[0] as f32 / self.size[1] as f32
    }

    /// Неподвижный кадр: для боковой панели.
    pub fn still_id(&self) -> egui::TextureId {
        self.still.id()
    }

    /// Текстура для страницы профиля. Для GIF берёт следующий кадр у потока, когда подошло его время,
    /// и просит перерисовать окно к следующему кадру.
    pub fn current(&mut self, ctx: &egui::Context, kind: Kind) -> egui::TextureId {
        let Some((path, size, crop)) = &self.animation else { return self.still.id() };
        let stream = self.stream.get_or_insert_with(|| stream_gif(path.clone(), *size, *crop));
        let now = Instant::now();
        if self.live.is_none() || now >= self.next_at {
            match stream.try_recv() {
                Ok(frame) => {
                    let image = ColorImage::from_rgba_unmultiplied(self.size, &frame.rgba);
                    match &mut self.live {
                        Some(live) => live.set(image, TextureOptions::LINEAR),
                        None => {
                            self.live = Some(ctx.load_texture(format!("profile-{}-live", kind.stem()), image, TextureOptions::LINEAR));
                        }
                    }
                    // Время отсчитывается от запланированного момента, а не от «сейчас», чтобы не копились сбои.
                    let base = if now.saturating_duration_since(self.next_at) > Duration::from_millis(250) { now } else { self.next_at.max(now - Duration::from_millis(20)) };
                    self.next_at = base + frame.delay.div_f32(gif_speed());
                }
                Err(TryRecvError::Empty) => {
                    // Поток ещё не успел: заглянем чуть позже.
                    ctx.request_repaint_after(Duration::from_millis(4));
                    return self.live.as_ref().map_or(self.still.id(), TextureHandle::id);
                }
                Err(TryRecvError::Disconnected) => {
                    self.stream = None;
                    return self.live.as_ref().map_or(self.still.id(), TextureHandle::id);
                }
            }
        }
        ctx.request_repaint_after(self.next_at.saturating_duration_since(Instant::now()));
        self.live.as_ref().map_or(self.still.id(), TextureHandle::id)
    }

    /// Останавливает поток и освобождает живую текстуру, когда анимация не нужна.
    pub fn park(&mut self) {
        self.live = None;
        self.stream = None;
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
    fn crop_zoom_and_focus_move_the_window() {
        let full = crop_uv(2.0, 2.0, Crop::default());
        assert!((full.width() - 1.0).abs() < 1e-6);
        let zoomed = crop_uv(2.0, 2.0, Crop { x: 1.0, y: 0.0, zoom: 2.0, frame: None });
        assert!((zoomed.max.x - 1.0).abs() < 1e-6 && zoomed.min.y.abs() < 1e-6 && (zoomed.width() - 0.5).abs() < 1e-6);
        let wide = crop_uv(4.0, 1.0, Crop { x: 0.0, y: 0.5, zoom: 1.0, frame: None });
        assert!(wide.min.x.abs() < 1e-6 && (wide.width() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn decodes_still_and_gif() {
        let dir = std::env::temp_dir().join(format!("nota-media-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        image::RgbaImage::from_pixel(50, 20, image::Rgba([200, 30, 30, 255])).save(&png).unwrap();
        let d = decode(Kind::Banner, &png, Crop::default()).unwrap();
        assert_eq!((d.size, d.animation.is_some()), ([960, 240], false));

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
        let d = decode(Kind::Avatar, &gif, Crop::default()).unwrap();
        assert_eq!((d.size, d.animation.is_some()), ([192, 192], true));
        // Поток отдаёт кадры по кругу, дольше, чем в файле.
        let (path, size, crop) = d.animation.unwrap();
        let rx = stream_gif(path, size, crop);
        for _ in 0..15 {
            let frame = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(frame.rgba.len(), 192 * 192 * 4);
        }
        // Остановленный GIF: один кадр без анимации, и кадр именно выбранный.
        let still = decode(Kind::Avatar, &gif, Crop { frame: Some(3), ..Crop::default() }).unwrap();
        assert!(still.animation.is_none());
        assert_eq!(still.first[0], 120);
        assert!(decode(Kind::Avatar, &dir.join("missing.gif"), Crop::default()).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
