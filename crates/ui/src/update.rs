//! Проверка обновлений: смотрим последний релиз на GitHub и, если он новее, показываем значок.
//! Ничего не скачивается и не запускается само: по нажатию открывается страница релиза в браузере.

use serde::Deserialize;

use crate::app::{Msg, NotaApp};

/// Репозиторий, где лежат релизы.
pub const REPO: &str = "1kefirchik1/Music";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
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
                Ok(Some(UpdateInfo { version: release.tag_name.trim_start_matches(['v', 'V']).to_owned(), url: release.html_url }))
            }
            .await;
            em.send(Msg::Update { manual, result });
        });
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
}
