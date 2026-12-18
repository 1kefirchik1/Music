//! Загрузка обложек: небольшой кэш текстур, не больше нескольких загрузок одновременно.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use eframe::egui::{self, ColorImage, TextureHandle, TextureId, TextureOptions};

const MAX_TEXTURES: usize = 240;
const MAX_PARALLEL: usize = 4;

enum Slot {
    Loading,
    Ready { texture: TextureHandle, used: u64 },
    Failed(std::time::Instant),
}

type Done = (String, Option<TextureHandle>);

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
                Some(texture) => Slot::Ready { texture, used: self.clock },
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

    /// Текстура обложки или `None`, пока она грузится. `template` — адрес с `%%` вместо размера.
    pub fn get(&mut self, template: &str, px: u32) -> Option<TextureId> {
        let url = template.replace("%%", &format!("{px}x{px}"));
        match self.slots.get_mut(&url) {
            Some(Slot::Ready { texture, used }) => {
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
                Ok(image) => Some(ctx.load_texture(url.as_str(), image, TextureOptions::LINEAR)),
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
