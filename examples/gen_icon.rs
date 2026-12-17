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

const WINDOWS_ICON_SIZES: [usize; 7] = [16, 24, 32, 48, 64, 128, 256];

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
    write_icon("assets/icons/macos/AppIcon.icns", &icns)?;

    let ico = encode_ico()?;
    write_icon("assets/icons/windows/mmzero.ico", &ico)?;
    Ok(())
}

fn write_icon(relative: &str, data: &[u8]) -> Result<(), Box<dyn Error>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, data)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn encode_ico() -> Result<Vec<u8>, Box<dyn Error>> {
    let mut images = Vec::new();
    for size in WINDOWS_ICON_SIZES {
        let rgba = icon_shape::app_icon_rgba(size);
        let data = if size >= 256 {
            encode_png(&rgba, size)?
        } else {
            encode_dib(&rgba, size)
        };
        images.push((size, data));
    }

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (size, data) in &images {
        let dimension = if *size >= 256 { 0 } else { *size as u8 };
        ico.push(dimension);
        ico.push(dimension);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in images {
        ico.extend_from_slice(&data);
    }
    Ok(ico)
}

fn encode_dib(rgba: &[u8], size: usize) -> Vec<u8> {
    let mask_stride = size.div_ceil(32) * 4;
    let pixel_bytes = size * size * 4;
    let mask_bytes = mask_stride * size;
    let mut out = Vec::with_capacity(40 + pixel_bytes + mask_bytes);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..size).rev() {
        for x in 0..size {
            let index = (y * size + x) * 4;
            let pixel = &rgba[index..index + 4];
            out.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    let mut mask = vec![0u8; mask_bytes];
    for y in 0..size {
        let source_y = size - 1 - y;
        for x in 0..size {
            if rgba[(source_y * size + x) * 4 + 3] == 0 {
                mask[y * mask_stride + x / 8] |= 1 << (7 - (x % 8));
            }
        }
    }
    out.extend_from_slice(&mask);
    out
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
