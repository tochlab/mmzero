use super::*;

fn os(value: &str) -> &OsStr {
    OsStr::new(value)
}

#[test]
fn sanitizes_path_separators_and_control_characters() {
    assert_eq!(sanitize_file_name("../../etc/passwd"), ".._.._etc_passwd");
    assert_eq!(sanitize_file_name("a\\b\nc.txt"), "a_b_c.txt");
    assert_eq!(sanitize_file_name("report:2026?.pdf"), "report_2026_.pdf");
    assert_eq!(sanitize_file_name("   "), "file");
    assert_eq!(sanitize_file_name(".."), "file");
}

#[test]
fn keeps_a_reasonable_extension_when_truncating() {
    let name = format!("{}.txt", "a".repeat(400));
    let sanitized = sanitize_file_name(&name);
    assert!(sanitized.len() <= MAX_FILE_NAME_BYTES);
    assert!(sanitized.ends_with(".txt"));
}

#[test]
fn truncating_an_extensionless_name_trims_trailing_dots_and_spaces() {
    let name = format!("{}.{}", "a".repeat(179), "b".repeat(40));
    let sanitized = sanitize_file_name(&name);
    assert!(sanitized.len() <= MAX_FILE_NAME_BYTES);
    assert!(!sanitized.ends_with(['.', ' ']));
    assert_eq!(sanitized, "a".repeat(179));
}

#[test]
fn strips_bidi_override_characters() {
    assert_eq!(
        sanitize_file_name("invoice\u{202E}gpj.exe"),
        "invoicegpj.exe"
    );
    assert_eq!(sanitize_file_name("\u{202E}\u{2066}"), "file");
}

#[test]
fn escapes_windows_device_names() {
    assert_eq!(sanitize_file_name("CON"), "_CON");
    assert_eq!(sanitize_file_name("com0"), "_com0");
    assert_eq!(sanitize_file_name("com1.txt"), "_com1.txt");
    assert_eq!(sanitize_file_name("lpt0.pdf"), "_lpt0.pdf");
    assert_eq!(sanitize_file_name("console.txt"), "console.txt");
}

#[test]
fn collision_suffixes_keep_the_extension() {
    assert_eq!(candidate_file_name("photo.jpg", 0), "photo.jpg");
    assert_eq!(candidate_file_name("photo.jpg", 2), "photo (2).jpg");
    assert_eq!(candidate_file_name("README", 1), "README (1)");
    assert_eq!(
        candidate_file_name("archive.tar.gz", 1),
        "archive.tar (1).gz"
    );
}

#[test]
fn uses_the_extension_when_a_file_has_no_name() {
    let file = FileAttachment {
        extension: "pdf".to_owned(),
        ..FileAttachment::default()
    };
    assert_eq!(attachment_file_name(&file), "file.pdf");
}

fn temp_file(label: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("mmzero-{label}-{}-{nonce}", std::process::id()))
}

#[test]
fn an_armed_download_guard_removes_the_partial_file() {
    let path = temp_file("partial");
    std::fs::write(&path, b"partial").unwrap();
    let mut guard = PendingDownload::new(path.clone());
    guard.arm();
    drop(guard);
    assert!(!path.exists());
}

#[test]
fn a_committed_download_keeps_the_file() {
    let path = temp_file("complete");
    std::fs::write(&path, b"complete").unwrap();
    let mut guard = PendingDownload::new(path.clone());
    guard.arm();
    guard.commit();
    drop(guard);
    assert!(path.exists());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn an_unarmed_guard_never_deletes_a_name_collision() {
    let path = temp_file("collision");
    std::fs::write(&path, b"existing").unwrap();
    drop(PendingDownload::new(path.clone()));
    assert!(path.exists());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn downloads_directory_honours_the_explicit_override() {
    let home = std::env::temp_dir().join("mmzero-test-home");
    let xdg = std::env::temp_dir().join("mmzero-test-xdg");
    assert_eq!(
        downloads_dir_from(
            Some(os("~/Files")),
            Some(xdg.as_os_str()),
            Some(home.as_os_str()),
            None,
        ),
        Some(home.join("Files"))
    );
    assert_eq!(
        downloads_dir_from(None, Some(xdg.as_os_str()), Some(home.as_os_str()), None),
        Some(xdg.clone())
    );
}

#[test]
fn downloads_directory_falls_back_to_home() {
    let home = std::env::temp_dir().join("mmzero-test-home");
    assert_eq!(
        downloads_dir_from(None, None, Some(home.as_os_str()), None),
        Some(home.join("Downloads"))
    );
    #[cfg(not(windows))]
    assert_eq!(
        downloads_dir_from(None, None, None, Some(os("C:\\Users\\alice"))),
        None
    );
}
