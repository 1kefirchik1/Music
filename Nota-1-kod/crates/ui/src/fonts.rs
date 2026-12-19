//! Шрифты. Встроенный шрифт egui тонкий и на экране выглядит размыто, поэтому в Windows
//! берём системный Segoe UI: он подогнан под экран, читается чётко и знает кириллицу.
//! Segoe UI Symbol добавляет знаки и значки для смайликов. Если файлов нет, остаются встроенные.

use eframe::egui::{self, FontData, FontFamily};

pub fn install(ctx: &egui::Context) {
    let dir = std::env::var_os("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts"));
    let Some(dir) = dir else { return };
    let mut fonts = egui::FontDefinitions::default();
    let mut changed = false;
    for (name, file, first) in [("segoe-ui", "segoeui.ttf", true), ("segoe-symbol", "seguisym.ttf", false)] {
        let Ok(bytes) = std::fs::read(dir.join(file)) else { continue };
        fonts.font_data.insert(name.to_owned(), std::sync::Arc::new(FontData::from_owned(bytes)));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let list = fonts.families.entry(family).or_default();
            if first {
                list.insert(0, name.to_owned());
            } else {
                list.push(name.to_owned());
            }
        }
        changed = true;
    }
    if changed {
        ctx.set_fonts(fonts);
    }
}
