//! Загрузка обложек: небольшой кэш текстур, не больше нескольких загрузок одновременно.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureId, TextureOptions};

const MAX_TEXTURES: usize = 240;
const MAX_PARALLEL: usize = 4;

enum Slot {
    Loading,
    Ready { texture: TextureHandle, color: Color32, used: u64 },
    Failed(std::time::Instant),
}

type Done = (String, Option<(TextureHandle, Color32)>);

pub struct Covers {
    ctx: egui::Context,
    http: reqwest::Client,
    runtime: tokio::runtime::Handle,
    permits: Arc<tokio::sync::Semaphore>,
    slots: HashMap<String, Slot>,
    clock: u64,
    done_tx: Sender<Done>,
    done_rx: Receiver<Done>,
}

impl Covers {
    pub fn new(ctx: egui::Context, http: reqwest::Client, runtime: tokio::runtime::Handle) -> Self {
        let (done_tx, done_rx) = mpsc::channel();
        Self {
            ctx,
            http,
            runtime,
            permits: Arc::new(tokio::sync::Semaphore::new(MAX_PARALLEL)),
            slots: HashMap::new(),
            clock: 0,
            done_tx,
            done_rx,
        }
    }

    /// Забирает загруженное. Вызывается раз за проход.
    pub fn poll(&mut self) {
        while let Ok((url, texture)) = self.done_rx.try_recv() {
            let slot = match texture {
                Some((texture, color)) => Slot::Ready { texture, color, used: self.clock },
                None => Slot::Failed(std::time::Instant::now()),
            };
            self.slots.insert(url, slot);
        }
        self.clock += 1;
        if self.slots.len() > MAX_TEXTURES {
            self.evict();
        }
    }

    /// Выбрасывает давно не показанные обложки.
    fn evict(&mut self) {
        let mut ready: Vec<(u64, String)> = self
            .slots
            .iter()
            .filter_map(|(url, slot)| match slot {
                Slot::Ready { used, .. } => Some((*used, url.clone())),
                _ => None,
            })
            .collect();
        ready.sort_unstable();
        let excess = self.slots.len() - MAX_TEXTURES * 3 / 4;
        for (_, url) in ready.into_iter().take(excess) {
            self.slots.remove(&url);
        }
    }

    /// Яркий цвет обложки, если она уже загружена. Сама загрузку не запускает.
    pub fn color(&self, template: &str, px: u32) -> Option<Color32> {
        let url = template.replace("%%", &format!("{px}x{px}"));
        match self.slots.get(&url) {
            Some(Slot::Ready { color, .. }) => Some(*color),
            _ => None,
        }
    }

    /// Текстура обложки или `None`, пока она грузится. `template` — адрес с `%%` вместо размера.
    pub fn get(&mut self, template: &str, px: u32) -> Option<TextureId> {
        let url = template.replace("%%", &format!("{px}x{px}"));
        match self.slots.get_mut(&url) {
            Some(Slot::Ready { texture, used, .. }) => {
                *used = self.clock;
                return Some(texture.id());
            }
            // Не загрузилась — пробуем ещё раз через полминуты (сеть могла моргнуть).
            Some(Slot::Failed(at)) if at.elapsed() > std::time::Duration::from_secs(30) => {}
            Some(_) => return None,
            None => {}
        }
        self.slots.insert(url.clone(), Slot::Loading);
        let template = template.to_owned();
        let (ctx, http, permits, done) = (
            self.ctx.clone(),
            self.http.clone(),
            self.permits.clone(),
            self.done_tx.clone(),
        );
        self.runtime.spawn(async move {
            let _permit = permits.acquire().await;
            let texture = match fetch_any(&http, &template, px).await {
                Ok(image) => {
                    let color = dominant_color(&image);
                    Some((ctx.load_texture(url.as_str(), image, TextureOptions::LINEAR), color))
                }
                Err(e) => {
                    tracing::warn!("обложка не загрузилась ({}): {e}", url.split('?').next().unwrap_or_default());
                    None
                }
            };
            let _ = done.send((url, texture));
            ctx.request_repaint();
        });
        None
    }
}

/// Пробует нужный размер, затем запасные: у части треков нет «200x200», но есть «400x400».
async fn fetch_any(http: &reqwest::Client, template: &str, px: u32) -> Result<ColorImage, String> {
    let mut sizes = vec![px, 400, 200, 1000];
    sizes.dedup();
    let mut seen = Vec::new();
    let mut last = String::from("нет адреса");
    for size in sizes {
        if seen.contains(&size) {
            continue;
        }
        seen.push(size);
        let url = template.replace("%%", &format!("{size}x{size}"));
        match fetch(http, &url).await {
            Ok(image) => return Ok(image),
            Err(e) => last = format!("{size}x{size}: {e}"),
        }
        if !template.contains("%%") {
            break;
        }
    }
    Err(last)
}

async fn fetch(http: &reqwest::Client, url: &str) -> Result<ColorImage, String> {
    let response = http
        .get(url)
        .header(reqwest::header::ACCEPT, "image/*")
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("?")
        .to_owned();
    let bytes = response.bytes().await.map_err(|e| e.without_url().to_string())?;
    tokio::task::spawn_blocking(move || {
        let image = image::load_from_memory(&bytes)
            .map_err(|e| format!("не картинка ({kind}, {} байт): {e}", bytes.len()))?.to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        Ok(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Главный цвет картинки, подогнанный под акцент: насыщенный и достаточно яркий.
/// Берём среднее по насыщенным пикселям, чтобы серый фон не перебивал цвет.
pub fn dominant_color(image: &ColorImage) -> Color32 {
    let step = (image.pixels().len() / 4096).max(1);
    let (mut r, mut g, mut b, mut w) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let (mut ar, mut ag, mut ab) = (0.0f64, 0.0f64, 0.0f64);
    let mut n = 0.0f64;
    for px in image.pixels().iter().step_by(step) {
        let (pr, pg, pb) = (f64::from(px.r()), f64::from(px.g()), f64::from(px.b()));
        ar += pr;
        ag += pg;
        ab += pb;
        n += 1.0;
        let max = pr.max(pg).max(pb);
        let min = pr.min(pg).min(pb);
        let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
        let weight = sat * sat * (max / 255.0);
        r += pr * weight;
        g += pg * weight;
        b += pb * weight;
        w += weight;
    }
    let (r, g, b) = if w > 1.0 { (r / w, g / w, b / w) } else if n > 0.0 { (ar / n, ag / n, ab / n) } else { (200.0, 200.0, 200.0) };
    fit_accent(r as f32, g as f32, b as f32)
}

/// Подтягивает цвет к «акцентному»: насыщенность не ниже 0.45, яркость 0.7–0.95.
fn fit_accent(r: f32, g: f32, b: f32) -> Color32 {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta < 1e-4 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() < 1e-6 {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    let sat = if max > 0.0 { delta / max } else { 0.0 };
    // У серых обложек оттенка нет: оставляем почти нейтральный светлый цвет.
    let sat = if delta < 0.04 { 0.0 } else { sat.clamp(0.45, 1.0) };
    let val = max.clamp(0.7, 0.95);
    let c = val * sat;
    let x = c * (1.0 - ((hue % 2.0) - 1.0).abs());
    let m = val - c;
    let (r, g, b) = match hue as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color32::from_rgb(((r + m) * 255.0).round() as u8, ((g + m) * 255.0).round() as u8, ((b + m) * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(c: Color32) -> ColorImage {
        ColorImage::filled([8, 8], c)
    }

    #[test]
    fn dominant_color_keeps_hue_and_is_bright() {
        let c = dominant_color(&solid(Color32::from_rgb(40, 30, 160)));
        assert!(c.b() > c.r() && c.b() > c.g(), "{c:?}");
        assert!(c.b() >= 178, "{c:?}");
    }

    #[test]
    fn grey_cover_stays_neutral() {
        let c = dominant_color(&solid(Color32::from_rgb(90, 90, 90)));
        assert!(c.r() == c.g() && c.g() == c.b() && c.r() >= 178);
    }
}
