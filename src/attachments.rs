use std::path::{Path, PathBuf};

pub(crate) fn pasted_image_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        std::env::temp_dir().join(format!(
            "mmzero-{}-{:016x}",
            std::process::id(),
            getrandom::u64().expect("system random source is unavailable")
        ))
    })
    .clone()
}

fn ensure_pasted_image_dir(dir: &Path) -> std::io::Result<()> {
    if let Ok(metadata) = std::fs::symlink_metadata(dir) {
        if metadata.file_type().is_dir() {
            return Ok(());
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "pasted-image path exists and is not a directory",
        ));
    }
    #[cfg(unix)]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(not(unix))]
    let builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

pub(crate) const MAX_PASTED_IMAGE_PIXELS: usize = 16_000_000;

pub(crate) fn pasted_image_fits(size: [usize; 2]) -> bool {
    size[0].saturating_mul(size[1]) <= MAX_PASTED_IMAGE_PIXELS
}

pub(crate) fn delete_pasted_image(path: &Path) {
    let dir = pasted_image_dir();
    if path.parent() == Some(dir.as_path()) {
        let _ = std::fs::remove_file(path);
    }
}

fn encode_pasted_image(image: &egui::ColorImage) -> Result<Vec<u8>, String> {
    use image::ImageEncoder as _;

    let width = image.size[0] as u32;
    let height = image.size[1] as u32;
    if width == 0 || height == 0 {
        return Err("the pasted image is empty".to_owned());
    }
    let rgba: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied())
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| format!("failed to encode the pasted image: {error}"))?;
    Ok(png)
}

pub(crate) fn save_pasted_image(image: &egui::ColorImage) -> Result<PathBuf, String> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    if !pasted_image_fits(image.size) {
        return Err(format!(
            "the pasted image is too large (max {MAX_PASTED_IMAGE_PIXELS} pixels)"
        ));
    }
    let png = encode_pasted_image(image)?;
    let dir = pasted_image_dir();
    ensure_pasted_image_dir(&dir)
        .map_err(|error| format!("failed to create the attachment directory: {error}"))?;
    let path = dir.join(format!(
        "pasted-{}.png",
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(&path)
        .map_err(|error| format!("failed to create the pasted image: {error}"))?;
    if let Err(error) = file.write_all(&png) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(format!("failed to write the pasted image: {error}"));
    }
    Ok(path)
}

#[cfg(test)]
#[path = "tests/attachments.rs"]
mod tests;
