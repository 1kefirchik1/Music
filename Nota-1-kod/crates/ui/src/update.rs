//! Проверка обновлений: смотрим последний релиз на GitHub и, если он новее, показываем значок.
//! Само ничего не скачивается: по нажатию на значок спрашиваем, и только после «Установить» качаем
//! `Nota-Setup.exe` из релиза этого же репозитория, сверяем контрольную сумму и запускаем установщик.

use serde::Deserialize;

use crate::app::{Msg, NotaApp};

/// Репозиторий, где лежат релизы. GitHub Actions подставляет тот, где идёт сборка.
pub const REPO: &str = match option_env!("NOTA_REPO") {
    Some(repo) => repo,
    None => "1kefirchik1/Music",
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    /// Установщик из релиза: адрес и (если GitHub сообщил) SHA-256.
    pub installer: Option<Installer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installer {
    pub url: String,
    pub sha256: Option<String>,
    pub size: u64,
}

/// Окно обновления.
#[derive(Clone, Debug, Default)]
pub enum UpdateDialog {
    #[default]
    Hidden,
    Ask,
    Downloading,
    Failed(String),
}

/// Сколько байт скачано и сколько всего (0 — неизвестно).
#[derive(Default)]
pub struct Progress {
    pub got: std::sync::atomic::AtomicU64,
    pub total: std::sync::atomic::AtomicU64,
}

const INSTALLER_NAME: &str = "Nota-Setup.exe";
const MAX_INSTALLER: u64 = 200 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

/// Установщик берём только если он лежит в релизах нашего репозитория на github.com.
fn installer_of(release: &Release) -> Option<Installer> {
    let prefix = format!("https://github.com/{REPO}/releases/download/");
    let asset = release.assets.iter().find(|a| a.name == INSTALLER_NAME && a.browser_download_url.starts_with(&prefix))?;
    let sha256 = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).map(str::to_ascii_lowercase);
    Some(Installer { url: asset.browser_download_url.clone(), sha256, size: asset.size })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `v1.2.3` или `1.2` в тройку чисел; всё лишнее после чисел отбрасывается.
fn parse_version(text: &str) -> Option<[u64; 3]> {
    let core = text.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+', ' ']).next()?;
    let mut parts = [0u64; 3];
    for (slot, piece) in parts.iter_mut().zip(core.split('.')) {
        *slot = piece.parse().ok()?;
    }
    Some(parts)
}

pub(crate) fn is_newer(tag: &str, current: &str) -> bool {
    match (parse_version(tag), parse_version(current)) {
        (Some(new), Some(old)) => new > old,
        _ => false,
    }
}

impl NotaApp {
    /// Спрашиваем GitHub о последнем релизе. `manual`: показать ответ и тогда, когда нового нет.
    pub(crate) fn check_update(&mut self, manual: bool) {
        let (http, em) = (self.http.clone(), self.emitter());
        self.rt.spawn(async move {
            let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
            let result = async {
                let response = http
                    .get(url)
                    .header("User-Agent", "Nota")
                    .header("Accept", "application/vnd.github+json")
                    .timeout(std::time::Duration::from_secs(12))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if response.status().as_u16() == 404 {
                    return Err("на GitHub ещё нет ни одного релиза (или репозиторий закрыт)".to_owned());
                }
                if !response.status().is_success() {
                    return Err(format!("GitHub ответил {}", response.status().as_u16()));
                }
                let text = response.text().await.map_err(|e| e.to_string())?;
                let release: Release = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                if release.draft || release.prerelease || !is_newer(&release.tag_name, env!("CARGO_PKG_VERSION")) {
                    return Ok(None);
                }
                let installer = installer_of(&release);
                Ok(Some(UpdateInfo { version: release.tag_name.trim_start_matches(['v', 'V']).to_owned(), url: release.html_url, installer }))
            }
            .await;
            em.send(Msg::Update { manual, result });
        });
    }

    /// Качает установщик во временную папку. Прогресс виден через `self.update_progress`.
    pub(crate) fn download_update(&mut self, info: &UpdateInfo) {
        let Some(installer) = info.installer.clone() else {
            self.update_dialog = UpdateDialog::Failed("в релизе нет установщика".into());
            return;
        };
        self.update_dialog = UpdateDialog::Downloading;
        let progress = std::sync::Arc::new(Progress::default());
        self.update_progress = progress.clone();
        let (http, em, version) = (self.http.clone(), self.emitter(), info.version.clone());
        self.rt.spawn(async move {
            let result = fetch_installer(&http, &installer, &version, &progress).await;
            em.send(Msg::UpdateDownloaded(result));
        });
    }

    /// Скачано: запускаем установщик и закрываем Ноту, чтобы он смог заменить файлы.
    pub(crate) fn on_update_downloaded(&mut self, result: Result<std::path::PathBuf, String>) {
        match result {
            Ok(path) => match std::process::Command::new(&path).arg("/SILENT").spawn() {
                Ok(_) => {
                    self.update_dialog = UpdateDialog::Hidden;
                    self.quit_app();
                }
                Err(e) => self.update_dialog = UpdateDialog::Failed(format!("не удалось запустить установщик: {e}")),
            },
            Err(text) => {
                tracing::warn!("скачивание обновления: {text}");
                self.update_dialog = UpdateDialog::Failed(text);
            }
        }
    }

    /// Окно «Вышла версия…».
    pub(crate) fn draw_update_dialog(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui::{self, vec2, Align2, Frame, Margin, RichText, Stroke};
        use crate::{theme, widgets};
        if matches!(self.update_dialog, UpdateDialog::Hidden) {
            return;
        }
        let Some(info) = self.update.clone() else {
            self.update_dialog = UpdateDialog::Hidden;
            return;
        };
        let state = self.update_dialog.clone();
        let mut close = false;
        let mut install = false;
        egui::Window::new("update-dialog")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(
                Frame::new()
                    .fill(theme::card())
                    .stroke(Stroke::new(1.0, theme::overlay(30)))
                    .corner_radius(theme::r(14.0) as u8)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new(format!("Вышла версия {}", info.version)).size(18.0).color(theme::text()));
                ui.add_space(6.0);
                match &state {
                    UpdateDialog::Ask => {
                        let text = if info.installer.is_some() {
                            "Нота скачает установщик с GitHub, закроется и поставит новую версию поверх. Настройки сохранятся."
                        } else {
                            "К релизу не приложен установщик. Скачай его на странице релиза."
                        };
                        ui.label(RichText::new(text).color(theme::text_weak()));
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if info.installer.is_some() && widgets::pill(ui, "Установить", true).clicked() {
                                install = true;
                            }
                            if widgets::pill(ui, "Страница релиза", false).clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(&info.url));
                            }
                            if widgets::pill(ui, "Позже", false).clicked() {
                                close = true;
                            }
                        });
                    }
                    UpdateDialog::Downloading => {
                        use std::sync::atomic::Ordering::Relaxed;
                        let got = self.update_progress.got.load(Relaxed);
                        let total = self.update_progress.total.load(Relaxed);
                        let fraction = if total > 0 { got as f32 / total as f32 } else { 0.0 };
                        let mb = |n: u64| format!("{:.1}", n as f64 / 1_048_576.0);
                        ui.label(RichText::new(format!("Скачиваю… {} из {} МБ", mb(got), mb(total))).color(theme::text_weak()));
                        ui.add_space(10.0);
                        ui.add(egui::ProgressBar::new(fraction).fill(theme::accent()));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    UpdateDialog::Failed(text) => {
                        ui.label(RichText::new(format!("Не получилось: {text}")).color(theme::danger()));
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            if widgets::pill(ui, "Страница релиза", true).clicked() {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(&info.url));
                            }
                            if widgets::pill(ui, "Закрыть", false).clicked() {
                                close = true;
                            }
                        });
                    }
                    UpdateDialog::Hidden => {}
                }
            });
        if install {
            self.download_update(&info);
        }
        if close || (!matches!(state, UpdateDialog::Downloading) && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
            self.update_dialog = UpdateDialog::Hidden;
        }
    }

    pub(crate) fn on_update(&mut self, manual: bool, result: Result<Option<UpdateInfo>, String>) {
        match result {
            Ok(Some(info)) => {
                if manual {
                    self.toast(format!("Вышла версия {}", info.version), false);
                }
                self.update = Some(info);
            }
            Ok(None) => {
                self.update = None;
                if manual {
                    self.toast(format!("Версия {} — самая новая", env!("CARGO_PKG_VERSION")), false);
                }
            }
            Err(text) => {
                tracing::warn!("проверка обновлений: {text}");
                if manual {
                    self.toast(format!("Не удалось проверить обновления: {text}"), true);
                }
            }
        }
    }
}

async fn fetch_installer(
    http: &reqwest::Client,
    installer: &Installer,
    version: &str,
    progress: &Progress,
) -> Result<std::path::PathBuf, String> {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    use std::sync::atomic::Ordering::Relaxed;

    let mut response = http
        .get(&installer.url)
        .header("User-Agent", "Nota")
        .timeout(std::time::Duration::from_secs(600))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("GitHub ответил {}", response.status().as_u16()));
    }
    let total = response.content_length().unwrap_or(installer.size);
    if total > MAX_INSTALLER {
        return Err("файл слишком большой".into());
    }
    progress.total.store(total, Relaxed);
    let safe: String = version.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
    let path = std::env::temp_dir().join(format!("Nota-Setup-{safe}.exe"));
    let mut file = std::fs::File::create(&path).map_err(|e| format!("не удалось создать файл: {e}"))?;
    let mut hasher = Sha256::new();
    let mut got = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        got += chunk.len() as u64;
        if got > MAX_INSTALLER {
            return Err("файл слишком большой".into());
        }
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|e| format!("не удалось записать файл: {e}"))?;
        progress.got.store(got, Relaxed);
    }
    drop(file);
    let valid = got > 100_000 && std::fs::read(&path).map(|b| b.starts_with(b"MZ")).unwrap_or(false);
    if !valid {
        let _ = std::fs::remove_file(&path);
        return Err("скачанный файл не похож на установщик".into());
    }
    if let Some(expected) = &installer.sha256 {
        if hex(&hasher.finalize()) != *expected {
            let _ = std::fs::remove_file(&path);
            return Err("контрольная сумма не совпала, файл повреждён".into());
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(is_newer("v0.1.10", "0.1.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.0.9", "0.1.0"));
        assert!(!is_newer("nightly", "0.1.0"));
        assert!(is_newer("v0.2.0-beta", "0.1.0"));
    }

    fn release(assets: &str) -> Release {
        serde_json::from_str(&format!(r#"{{"tag_name":"v0.2.0","html_url":"https://x","assets":{assets}}}"#)).unwrap()
    }

    #[test]
    fn picks_installer_only_from_our_repo() {
        let good = format!(
            r#"[{{"name":"Nota-Setup.exe","browser_download_url":"https://github.com/{REPO}/releases/download/v0.2.0/Nota-Setup.exe","size":5,"digest":"sha256:ABCD"}}]"#
        );
        let found = installer_of(&release(&good)).unwrap();
        assert_eq!(found.sha256.as_deref(), Some("abcd"));
        let evil = r#"[{"name":"Nota-Setup.exe","browser_download_url":"https://evil.example/Nota-Setup.exe"}]"#;
        assert!(installer_of(&release(evil)).is_none());
        assert!(installer_of(&release("[]")).is_none());
    }
}
