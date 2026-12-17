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
    Failed,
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
                None => Slot::Failed,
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
            Some(_) => return None,
            None => {}
        }
        self.slots.insert(url.clone(), Slot::Loading);
        let (ctx, http, permits, done) = (
            self.ctx.clone(),
            self.http.clone(),
            self.permits.clone(),
            self.done_tx.clone(),
        );
        self.runtime.spawn(async move {
            let _permit = permits.acquire().await;
            let texture = match fetch(&http, &url).await {
                Ok(image) => Some(ctx.load_texture(url.as_str(), image, TextureOptions::LINEAR)),
                Err(e) => {
                    tracing::debug!("обложка не загрузилась: {e}");
                    None
                }
            };
            let _ = done.send((url, texture));
            ctx.request_repaint();
        });
        None
    }
}

async fn fetch(http: &reqwest::Client, url: &str) -> Result<ColorImage, String> {
    let bytes = http
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.without_url().to_string())?
        .bytes()
        .await
        .map_err(|e| e.without_url().to_string())?;
    tokio::task::spawn_blocking(move || {
        let image = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        Ok(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
    })
    .await
    .map_err(|e| e.to_string())?
}
