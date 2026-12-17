// Проверка: какие символы есть в шрифтах egui по умолчанию.
fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([900.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native("glyphs", options, Box::new(|_| Ok(Box::new(App))))
}
struct App;
impl eframe::App for App {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _: &mut eframe::Frame) {
        let sets = [
            "♥ ♡ ▶ ⏸ ⏮ ⏭ ⏯ ⏵ ⏴ ⏹",
            "🔀 🔁 🔂 🔊 🔉 🔇 🔈 🔍",
            "☰ ✕ ✖ ⚙ ↩ ← → ♫ ♪ ⋯ ⋮ ＋ ＋ + ×",
            "⟲ ⟳ ⇄ ⇆ ↻ ⤮ 🎵 🎶 ⏏ ■ ▲ ▼ ● ○",
            "Привет, Нота! Ёё 日本語の曲 한국어 노래 中文歌曲",
        ];
        for s in sets {
            ui.label(eframe::egui::RichText::new(s).size(30.0));
        }
    }
}
