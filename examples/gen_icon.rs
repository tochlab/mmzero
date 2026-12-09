use std::error::Error;
use std::fs;
use std::path::PathBuf;

use image::ImageEncoder as _;

#[path = "../src/icon_shape.rs"]
#[allow(dead_code)]
mod icon_shape;

const ICON_ENTRIES: [(&[u8; 4], usize); 7] = [
    (b"icp4", 16),
    (b"icp5", 32),
    (b"icp6", 64),
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
    (b"ic10", 1024),
];

fn main() -> Result<(), Box<dyn Error>> {
    let mut body = Vec::new();
    for (kind, size) in ICON_ENTRIES {
        let rgba = icon_shape::app_icon_rgba(size);
        let png = encode_png(&rgba, size)?;
        body.extend_from_slice(kind);
        body.extend_from_slice(&((png.len() + 8) as u32).to_be_bytes());
        body.extend_from_slice(&png);
    }

    let mut icns = Vec::with_capacity(body.len() + 8);
    icns.extend_from_slice(b"icns");
    icns.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    icns.extend_from_slice(&body);

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/icons/macos/AppIcon.icns");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, icns)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn encode_png(rgba: &[u8], size: usize) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        rgba,
        size as u32,
        size as u32,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(png)
}
