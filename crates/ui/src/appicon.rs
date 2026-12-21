//! Значок приложения: стандартный из logo.png или своя картинка пользователя.
//! Своя картинка обрезается до квадрата, получает скруглённые углы и лежит в папке программы.
//! Меняются значок окна, панели задач, трея и логотип в боковой панели; сам файл `nota.exe`
//! а ярлыки Windows получают новый значок через PowerShell.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use image::{imageops::FilterType, DynamicImage, RgbaImage};

const FILE: &str = "app-icon.png";
const SIDE: u32 = 256;
const MAX_BYTES: u64 = 20 * 1024 * 1024;

static CUSTOM: Mutex<Option<RgbaImage>> = Mutex::new(None);
static GENERATION: AtomicU32 = AtomicU32::new(0);

fn slot() -> std::sync::MutexGuard<'static, Option<RgbaImage>> {
    CUSTOM.lock().unwrap_or_else(|e| e.into_inner())
}

/// Номер версии значка: меняется, когда значок заменили (нужен для перерисовки картинок).
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Relaxed)
}

pub fn is_custom() -> bool {
    slot().is_some()
}

/// Стандартный значок нужной стороны.
fn default_rgba(size: u32) -> Vec<u8> {
    static LOGO: &[u8] = include_bytes!("../logo.png");
    match image::load_from_memory(LOGO) {
        Ok(img) => img.resize_exact(size, size, FilterType::Lanczos3).to_rgba8().into_raw(),
        Err(_) => vec![0u8; (size * size * 4) as usize],
    }
}

/// Текущий значок (свой, если выбран) нужной стороны в RGBA.
pub fn rgba(size: u32) -> Vec<u8> {
    match slot().as_ref() {
        Some(img) => image::imageops::resize(img, size, size, FilterType::Lanczos3).into_raw(),
        None => default_rgba(size),
    }
}

/// Читает сохранённый значок при запуске. Битый файл просто игнорируется.
pub fn load_saved() {
    let Some(dir) = crate::settings::Settings::data_dir() else { return };
    if let Ok(img) = image::open(dir.join(FILE)) {
        *slot() = Some(img.resize_exact(SIDE, SIDE, FilterType::Lanczos3).to_rgba8());
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Квадрат из центра картинки, скруглённые углы.
fn prepare(img: DynamicImage) -> RgbaImage {
    let (w, h) = (img.width(), img.height());
    let side = w.min(h).max(1);
    let cropped = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let mut out = cropped.resize_exact(SIDE, SIDE, FilterType::Lanczos3).to_rgba8();
    let radius = SIDE as f32 * 0.22;
    for (x, y, px) in out.enumerate_pixels_mut() {
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        // Расстояние до ближайшего угла скругления; вне углов покрытие полное.
        let dx = (radius - cx).max(cx - (SIDE as f32 - radius)).max(0.0);
        let dy = (radius - cy).max(cy - (SIDE as f32 - radius)).max(0.0);
        let coverage = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
        px.0[3] = (f32::from(px.0[3]) * coverage).round() as u8;
    }
    out
}

/// Выбранный файл становится значком приложения.
pub fn import(path: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("не удалось открыть файл: {e}"))?;
    if meta.len() > MAX_BYTES {
        return Err("файл больше 20 МБ".into());
    }
    let img = image::open(path).map_err(|_| "это не картинка или формат не поддерживается".to_owned())?;
    let icon = prepare(img);
    let dir = crate::settings::Settings::data_dir().ok_or("нет папки для настроек")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    icon.save(dir.join(FILE)).map_err(|e| format!("не удалось сохранить значок: {e}"))?;
    *slot() = Some(icon);
    GENERATION.fetch_add(1, Ordering::Relaxed);
    sync_shortcuts(&dir, true);
    Ok(())
}

/// Возвращает стандартный значок.
pub fn reset() {
    if let Some(dir) = crate::settings::Settings::data_dir() {
        let _ = std::fs::remove_file(dir.join(FILE));
    }
    *slot() = None;
    GENERATION.fetch_add(1, Ordering::Relaxed);
    if let Some(dir) = crate::settings::Settings::data_dir() {
        sync_shortcuts(&dir, false);
    }
}

#[cfg(any(windows, test))]
const ICO_SIDES: [u32; 6] = [16, 32, 48, 64, 128, 256];

/// Файл .ico из нескольких PNG разного размера (формат ICO позволяет класть PNG как есть).
#[cfg(any(windows, test))]
fn ico_bytes(custom: bool) -> Option<Vec<u8>> {
    let mut pngs = Vec::new();
    for side in ICO_SIDES {
        let raw = if custom { rgba(side) } else { default_rgba(side) };
        let img = RgbaImage::from_raw(side, side, raw)?;
        let mut png = Vec::new();
        DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        pngs.push((side, png));
    }
    let mut out = vec![0, 0, 1, 0];
    out.extend((pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (side, png) in &pngs {
        // В ICO размер 256 записывается как 0.
        let b = if *side >= 256 { 0 } else { *side as u8 };
        out.extend([b, b, 0, 0, 1, 0, 32, 0]);
        out.extend((png.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in pngs {
        out.extend(png);
    }
    Some(out)
}

/// Обновляет значок у ярлыков Нота на рабочем столе и в меню «Пуск».
/// Ярлык меняется только если он указывает на этот exe-файл.
#[cfg(windows)]
fn sync_shortcuts(dir: &Path, custom: bool) {
    use std::os::windows::process::CommandExt;
    let Some(bytes) = ico_bytes(custom) else { return };
    let ico = dir.join("app-icon.ico");
    if std::fs::write(&ico, bytes).is_err() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    const SCRIPT: &str = r#"
$sh = New-Object -ComObject WScript.Shell
$places = @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('CommonDesktopDirectory'),
  [Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('CommonPrograms'),
  (Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'))
foreach ($p in $places) {
  if (-not $p -or -not (Test-Path $p)) { continue }
  Get-ChildItem -Path $p -Filter *.lnk -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
    try {
      $l = $sh.CreateShortcut($_.FullName)
      if ($l.TargetPath -ieq $env:NOTA_EXE) {
        if ($env:NOTA_ICO) { $l.IconLocation = $env:NOTA_ICO } else { $l.IconLocation = $env:NOTA_EXE + ',0' }
        $l.Save()
      }
    } catch {}
  }
}
& "$env:SystemRoot\System32\ie4uinit.exe" -show
"#;
    let _ = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", SCRIPT])
        .env("NOTA_EXE", exe)
        .env("NOTA_ICO", if custom { ico.as_os_str() } else { std::ffi::OsStr::new("") })
        .creation_flags(0x0800_0000)
        .spawn();
}

#[cfg(not(windows))]
fn sync_shortcuts(_dir: &Path, _custom: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_makes_rounded_square() {
        let wide = DynamicImage::ImageRgba8(RgbaImage::from_pixel(400, 200, image::Rgba([10, 200, 30, 255])));
        let out = prepare(wide);
        assert_eq!((out.width(), out.height()), (SIDE, SIDE));
        assert_eq!(out.get_pixel(0, 0).0[3], 0, "угол прозрачный");
        assert_eq!(out.get_pixel(SIDE / 2, SIDE / 2).0, [10, 200, 30, 255]);
        assert_eq!(out.get_pixel(SIDE / 2, 0).0[3], 255, "середина края не срезана");
    }

    #[test]
    fn ico_has_all_sizes() {
        let bytes = ico_bytes(false).expect("ico");
        assert_eq!(&bytes[..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 6);
    }

    #[test]
    fn default_icon_has_requested_size() {
        assert_eq!(default_rgba(32).len(), 32 * 32 * 4);
    }
}
