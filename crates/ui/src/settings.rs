//! Настройки в обычном JSON-файле: громкость, режимы, размер окна.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use ym_player::EffectSettings;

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
    /// Идентификатор стиля: `nota`, `sunset`, `neon`, `paper`, `ocean`, `hybrid`, `sun`, `custom`.
    pub style: String,
    /// Цвета своей темы (стиль `custom`): фон и акцент.
    pub custom_bg: [u8; 3],
    pub custom_accent: [u8; 3],
    /// Свои цвета панелей и текста; `None` — подобрать самим.
    pub custom_panel: Option<[u8; 3]>,
    pub custom_text: Option<[u8; 3]>,
    /// Два цвета палитры и номер выбранного варианта скрещивания.
    pub mix_a: [u8; 3],
    pub mix_b: [u8; 3],
    pub mix_mode: u8,
    /// Подкрашивать акцент под обложку играющего трека.
    pub cover_accent: bool,
    /// Время года поверх окна: 0 — нет, 1 зима, 2 осень, 3 весна, 4 лето.
    pub season: u8,
    /// Метка «новый» у свежих треков: 0 — выключена, 1–4 — вид.
    pub new_badge: u8,
    /// Смайлик рядом с ником (пусто — без него).
    pub badge: String,
    /// Глобальные сочетания клавиш (Ctrl+Alt+пробел и стрелки).
    pub hotkeys: bool,
    /// Настройки «Моей волны»: настроение, новизна, язык.
    pub wave: [String; 3],
    /// Имена файлов аватарки и баннера в папке `profile`.
    pub avatar: Option<String>,
    pub banner: Option<String>,
    /// Картинка или GIF на фоне окна, прозрачность панелей (0.25–1), затемнение фона (0–0.85).
    pub background: Option<String>,
    pub panel_opacity: f32,
    pub bg_dim: f32,
    pub bg_anim: bool,
    /// Скорость GIF везде: 1.0 — как в файле.
    pub gif_speed: f32,
    /// Положение аватара, баннера и фона (в таком порядке).
    pub crops: [crate::media::Crop; 3],
    /// Эквалайзер и прочая обработка звука.
    pub sound: SoundSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    pub enabled: bool,
    pub preamp_db: f32,
    pub bands_db: [f32; 10],
    pub width: f32,
    pub haas_ms: f32,
    pub speed: f32,
}

impl Default for SoundSettings {
    fn default() -> Self {
        EffectSettings::default().into()
    }
}

impl From<EffectSettings> for SoundSettings {
    fn from(e: EffectSettings) -> Self {
        Self { enabled: e.enabled, preamp_db: e.preamp_db, bands_db: e.bands_db, width: e.width, haas_ms: e.haas_ms, speed: e.speed }
    }
}

impl From<&SoundSettings> for EffectSettings {
    fn from(s: &SoundSettings) -> Self {
        Self { enabled: s.enabled, preamp_db: s.preamp_db, bands_db: s.bands_db, width: s.width, haas_ms: s.haas_ms, speed: s.speed }.clamped()
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 0.8,
            shuffle: false,
            repeat: 0,
            close_to_tray: true,
            window: None,
            style: "sun".into(),
            custom_bg: [0x14, 0x16, 0x1C],
            custom_accent: [0xFF, 0x6F, 0xB5],
            custom_panel: None,
            custom_text: None,
            mix_a: [0xFF, 0x6F, 0xB5],
            mix_b: [0x4E, 0xE3, 0xB5],
            mix_mode: 0,
            cover_accent: false,
            season: 0,
            new_badge: 1,
            badge: String::new(),
            hotkeys: true,
            wave: ["all".into(), "default".into(), "any".into()],
            avatar: None,
            banner: None,
            background: None,
            panel_opacity: 0.78,
            bg_dim: 0.3,
            crops: [crate::media::Crop::default(); 3],
            gif_speed: 1.0,
            bg_anim: true,
            sound: SoundSettings::default(),
        }
    }
}

impl Settings {
    /// Цвета своей темы одним значением.
    pub fn custom_theme(&self) -> crate::theme::CustomTheme {
        crate::theme::CustomTheme { bg: self.custom_bg, accent: self.custom_accent, panel: self.custom_panel, text: self.custom_text }
    }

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
        let ok = |v: &str, all: &[&str]| all.contains(&v);
        if !ok(&self.wave[0], &["all", "fun", "active", "calm", "sad"]) {
            self.wave[0] = "all".into();
        }
        if !ok(&self.wave[1], &["default", "favorite", "popular", "discover"]) {
            self.wave[1] = "default".into();
        }
        if !ok(&self.wave[2], &["any", "russian", "not-russian"]) {
            self.wave[2] = "any".into();
        }
        // Файлы профиля — только имена внутри своей папки.
        self.panel_opacity = if self.panel_opacity.is_finite() { self.panel_opacity.clamp(0.25, 1.0) } else { 0.78 };
        self.bg_dim = if self.bg_dim.is_finite() { self.bg_dim.clamp(0.0, 0.85) } else { 0.3 };
        for name in [&mut self.avatar, &mut self.banner, &mut self.background] {
            if name.as_deref().is_some_and(|n| n.contains(['/', '\\']) || n.contains("..")) {
                *name = None;
            }
        }
        self.sound = SoundSettings::from(EffectSettings::from(&self.sound));
        self.badge = self.badge.trim().chars().take(4).collect();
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
    fn repairs_sound_settings() {
        let parsed: Settings = serde_json::from_str(r#"{"sound": {"preamp_db": 99.0, "speed": 0.0, "bands_db": [50,0,0,0,0,0,0,0,0,-50]}}"#).unwrap();
        let fixed = parsed.sanitized();
        assert_eq!((fixed.sound.preamp_db, fixed.sound.speed), (12.0, 0.5));
        assert_eq!((fixed.sound.bands_db[0], fixed.sound.bands_db[9]), (12.0, -12.0));
        assert!(fixed.sound.enabled);
    }

    #[test]
    fn repairs_bad_values_and_tolerates_missing_fields() {
        let parsed: Settings = serde_json::from_str(r#"{"volume": 7.0, "repeat": 9, "window": [1.0, 1.0]}"#).unwrap();
        let fixed = parsed.sanitized();
        assert_eq!((fixed.volume, fixed.repeat, fixed.window), (1.0, 2, None));
        assert!(fixed.close_to_tray);
        assert!(serde_json::from_str::<Settings>("{}").is_ok());
    }

    #[test]
    fn repairs_wave_and_profile_fields() {
        let parsed: Settings = serde_json::from_str(
            r#"{"wave": ["wild", "popular", "x"], "avatar": "..\\evil.png", "banner": "banner.gif", "style": "nota"}"#,
        )
        .unwrap();
        let fixed = parsed.sanitized();
        assert_eq!(fixed.wave, ["all", "popular", "any"]);
        assert_eq!((fixed.avatar, fixed.banner.as_deref()), (None, Some("banner.gif")));
    }
}
