use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::mattermost::{ApiClient, ApiError, FileAttachment};

pub const DOWNLOAD_BYTES_LIMIT: usize = 1024 * 1024 * 1024;

const MAX_FILE_NAME_BYTES: usize = 180;
const MAX_EXTENSION_BYTES: usize = 32;
const MAX_NAME_ATTEMPTS: usize = 1_000;

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("{0}")]
    Api(#[from] ApiError),
    #[error("failed to save the file: {0}")]
    Io(String),
    #[error("could not determine the downloads folder: {0}")]
    Location(String),
}

impl DownloadError {
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Api(error) if error.is_unauthorized())
    }
}

pub fn downloads_dir() -> Result<PathBuf, DownloadError> {
    downloads_dir_from(
        std::env::var_os("MMZERO_DOWNLOADS").as_deref(),
        std::env::var_os("XDG_DOWNLOAD_DIR").as_deref(),
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("USERPROFILE").as_deref(),
    )
    .ok_or_else(|| {
        DownloadError::Location(
            "MMZERO_DOWNLOADS, HOME and USERPROFILE are not set; specify the folder explicitly"
                .to_owned(),
        )
    })
}

fn downloads_dir_from(
    override_dir: Option<&OsStr>,
    xdg_download_dir: Option<&OsStr>,
    home: Option<&OsStr>,
    user_profile: Option<&OsStr>,
) -> Option<PathBuf> {
    let home = home.filter(|value| !value.is_empty()).map(PathBuf::from);
    for configured in [override_dir, xdg_download_dir].into_iter().flatten() {
        if let Some(path) = resolve_path(configured, home.as_deref()) {
            return Some(path);
        }
    }
    #[cfg(windows)]
    if let Some(profile) = user_profile.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(profile).join("Downloads"));
    }
    let _ = user_profile;
    home.map(|home| home.join("Downloads"))
}

fn resolve_path(value: &OsStr, home: Option<&Path>) -> Option<PathBuf> {
    if value.is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    if path == Path::new("~") {
        return home.map(Path::to_path_buf);
    }
    if let Ok(rest) = path.strip_prefix("~") {
        return home.map(|home| home.join(rest));
    }
    if path.is_absolute() {
        Some(path)
    } else {
        home.map(|home| home.join(path))
    }
}

pub async fn save_attachment(
    api: &ApiClient,
    file: &FileAttachment,
    dir: &Path,
) -> Result<PathBuf, DownloadError> {
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|error| DownloadError::Io(error.to_string()))?;
    let base = sanitize_file_name(&attachment_file_name(file));
    for index in 0..MAX_NAME_ATTEMPTS {
        let path = dir.join(candidate_file_name(&base, index));
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            options.mode(0o600);
        }

        let mut pending = PendingDownload::new(path.clone());
        let mut handle = match options.open(&path).await {
            Ok(handle) => handle,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(DownloadError::Io(error.to_string())),
        };
        pending.arm();
        api.download_file(&file.id, &mut handle, DOWNLOAD_BYTES_LIMIT)
            .await?;
        pending.commit();
        return Ok(path);
    }
    Err(DownloadError::Io(
        "too many files with the same name".to_owned(),
    ))
}

struct PendingDownload {
    path: PathBuf,
    remove_on_drop: bool,
}

impl PendingDownload {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            remove_on_drop: false,
        }
    }

    fn arm(&mut self) {
        self.remove_on_drop = true;
    }

    fn commit(&mut self) {
        self.remove_on_drop = false;
    }
}

impl Drop for PendingDownload {
    fn drop(&mut self) {
        if self.remove_on_drop {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn attachment_file_name(file: &FileAttachment) -> String {
    let name = file.name.trim();
    if !name.is_empty() {
        return name.to_owned();
    }
    let extension = file.extension.trim().trim_start_matches('.');
    if extension.is_empty() {
        "file".to_owned()
    } else {
        format!("file.{extension}")
    }
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

pub fn sanitize_file_name(name: &str) -> String {
    let mut cleaned = String::with_capacity(name.len());
    for ch in name.trim().chars() {
        if is_bidi_control(ch) {
            continue;
        }
        let ch = match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        };
        cleaned.push(ch);
    }
    let trimmed = cleaned.trim_end_matches([' ', '.']);
    let mut cleaned = if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "file".to_owned()
    } else {
        trimmed.to_owned()
    };
    if cleaned.len() > MAX_FILE_NAME_BYTES {
        let (stem, extension) = split_extension(&cleaned);
        let extension_len = extension.map_or(0, |extension| extension.len() + 1);
        let keep = MAX_FILE_NAME_BYTES.saturating_sub(extension_len).max(1);
        let stem = stem[..stem.floor_char_boundary(keep)].trim_end_matches([' ', '.']);
        let stem = if stem.is_empty() { "file" } else { stem };
        cleaned = match extension {
            Some(extension) => format!("{stem}.{extension}"),
            None => cleaned[..cleaned.floor_char_boundary(MAX_FILE_NAME_BYTES)].to_owned(),
        };
    }
    if is_reserved_windows_name(&cleaned) {
        cleaned.insert(0, '_');
    }
    cleaned
}

fn candidate_file_name(name: &str, index: usize) -> String {
    if index == 0 {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    let stem = if stem.is_empty() { "file" } else { stem };
    match extension {
        Some(extension) => format!("{stem} ({index}).{extension}"),
        None => format!("{stem} ({index})"),
    }
}

fn split_extension(name: &str) -> (&str, Option<&str>) {
    let path = Path::new(name);
    let Some(extension) = path.extension().and_then(OsStr::to_str) else {
        return (name, None);
    };
    if extension.is_empty()
        || extension.len() > MAX_EXTENSION_BYTES
        || extension.chars().any(char::is_whitespace)
    {
        return (name, None);
    }
    let Some(stem) = path.file_stem().and_then(OsStr::to_str) else {
        return (name, None);
    };
    if stem.is_empty() {
        return (name, None);
    }
    (stem, Some(extension))
}

fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let bytes = stem.as_bytes();
    bytes.len() == 4 && matches!(&bytes[..3], b"COM" | b"LPT") && bytes[3].is_ascii_digit()
}

#[cfg(test)]
mod tests {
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
}
