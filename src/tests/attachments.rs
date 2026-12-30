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

    let traversal = pasted_image_dir()
        .join("..")
        .join(user_file.file_name().unwrap());
    delete_pasted_image(&traversal);
    assert!(
        user_file.exists(),
        "lexical traversal must not delete user files"
    );

    std::fs::remove_file(&user_file).unwrap();
    let _ = std::fs::remove_dir_all(pasted_image_dir());
}
