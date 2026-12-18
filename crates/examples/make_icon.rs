// Собирает app/nota.ico из того же рисунка, что и значок окна.
// Запуск: cargo run -p ym-ui --example make_icon -- app/nota.ico
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};

fn main() {
    let out = std::env::args().nth(1).expect("укажите путь для .ico");
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let images: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&size| {
            let mut png = Vec::new();
            PngEncoder::new(&mut png)
                .write_image(&ym_ui::logo_rgba(size), size, size, ExtendedColorType::Rgba8)
                .expect("кодирование PNG");
            (size, png)
        })
        .collect();

    let mut ico = Vec::new();
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, png) in &images {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        ico.extend_from_slice(&[dim, dim, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in &images {
        ico.extend_from_slice(png);
    }
    std::fs::write(&out, ico).expect("запись .ico");
    println!("записано {out}");
}
