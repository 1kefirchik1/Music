//! Настройки в обычном JSON-файле: громкость, режимы, размер окна.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub shuffle: bool,
    /// 0 — выключен, 1 — весь список, 2 — один трек.
    pub repeat: u8,
    /// Крестик окна прячет приложение в трей, а не закрывает.
    pub close_to_tray: bool,
    pub window: Option<[f32; 2]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.8,
            shuffle: false,
            repeat: 0,
            close_to_tray: true,
            window: None,
        }
    }
}

impl Settings {
    /// Папка программы: `%APPDATA%\Nota` в Windows.
    pub fn data_dir() -> Option<PathBuf> {
        let base = if cfg!(windows) {
            PathBuf::from(std::env::var_os("APPDATA")?)
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?
        };
        Some(base.join("Nota"))
    }

    fn path() -> Option<PathBuf> {
        Some(Self::data_dir()?.join("settings.json"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    /// Приводит значения из файла к допустимым: файл могли править руками.
    fn sanitized(mut self) -> Self {
        self.volume = if self.volume.is_finite() { self.volume.clamp(0.0, 1.0) } else { 0.8 };
        self.repeat = self.repeat.min(2);
        self.window = self
            .window
            .filter(|[w, h]| w.is_finite() && h.is_finite() && *w >= 400.0 && *h >= 300.0 && *w <= 10_000.0 && *h <= 10_000.0);
        self
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        let Ok(json) = serde_json::to_vec_pretty(self) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Пишем во временный файл, чтобы сбой на полпути не испортил настройки.
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            if let Err(e) = std::fs::rename(&tmp, &path) {
                tracing::warn!("не удалось сохранить настройки: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_bad_values_and_tolerates_missing_fields() {
        let parsed: Settings = serde_json::from_str(r#"{"volume": 7.0, "repeat": 9, "window": [1.0, 1.0]}"#).unwrap();
        let fixed = parsed.sanitized();
        assert_eq!((fixed.volume, fixed.repeat, fixed.window), (1.0, 2, None));
        assert!(fixed.close_to_tray);
        assert!(serde_json::from_str::<Settings>("{}").is_ok());
    }
}
