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
    if path.starts_with(pasted_image_dir()) {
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
mod tests {
    use super::*;

    static PASTE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn paste_guard() -> std::sync::MutexGuard<'static, ()> {
        PASTE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn tiny_image() -> egui::ColorImage {
        egui::ColorImage::new([1, 1], vec![egui::Color32::from_rgb(255, 0, 0)])
    }

    #[test]
    fn pasted_image_round_trips_through_png_encoding() {
        let image = egui::ColorImage::new(
            [2, 2],
            vec![
                egui::Color32::from_rgba_unmultiplied(255, 0, 0, 255),
                egui::Color32::from_rgba_unmultiplied(0, 255, 0, 255),
                egui::Color32::from_rgba_unmultiplied(0, 0, 255, 255),
                egui::Color32::TRANSPARENT,
            ],
        );
        let png = encode_pasted_image(&image).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (2, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 1).0, [0, 0, 0, 0]);
    }

    #[test]
    fn pasted_images_have_a_pixel_limit() {
        assert!(pasted_image_fits([1, 1]));
        assert!(pasted_image_fits([4000, 4000]));
        assert!(!pasted_image_fits([4000, 4001]));
        assert!(!pasted_image_fits([usize::MAX, 2]));
    }

    #[test]
    fn saving_a_pasted_image_uses_a_private_unique_file() {
        let _guard = paste_guard();
        let first = save_pasted_image(&tiny_image()).unwrap();
        let second = save_pasted_image(&tiny_image()).unwrap();

        assert!(first.starts_with(pasted_image_dir()));
        assert_ne!(first, second);
        assert!(first.is_file() && second.is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let dir_mode = std::fs::metadata(pasted_image_dir()).unwrap().mode() & 0o777;
            let file_mode = std::fs::metadata(&first).unwrap().mode() & 0o777;
            assert_eq!(dir_mode, 0o700, "pasted-image directory must be private");
            assert_eq!(file_mode, 0o600, "pasted image must be private");
        }

        delete_pasted_image(&first);
        delete_pasted_image(&second);
        assert!(!first.exists() && !second.exists());
        let _ = std::fs::remove_dir_all(pasted_image_dir());
    }

    #[test]
    fn deleting_a_pasted_image_only_removes_temp_files() {
        let _guard = paste_guard();
        let pasted = save_pasted_image(&tiny_image()).unwrap();

        let user_file =
            std::env::temp_dir().join(format!("mmzero-test-user-{}.txt", std::process::id()));
        std::fs::write(&user_file, b"keep").unwrap();

        delete_pasted_image(&pasted);
        delete_pasted_image(&user_file);

        assert!(!pasted.exists(), "pasted temp file should be deleted");
        assert!(user_file.exists(), "user file must not be deleted");

        std::fs::remove_file(&user_file).unwrap();
        let _ = std::fs::remove_dir_all(pasted_image_dir());
    }
}
