use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::*;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mmzero-file-picker-{name}-{}-{id}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn entries_sort_folders_first_and_hide_dotfiles_by_default() {
    let dir = temp_dir("sort");
    fs::create_dir_all(dir.join("zeta")).unwrap();
    fs::create_dir_all(dir.join("Alpha")).unwrap();
    fs::write(dir.join("b.txt"), b"b").unwrap();
    fs::write(dir.join("A.txt"), b"a").unwrap();
    fs::write(dir.join(".hidden"), b"h").unwrap();
    let visible = read_directory(&dir, false).unwrap();
    let names = visible
        .iter()
        .map(|entry| (entry.name.as_str(), entry.is_dir))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        vec![
            ("Alpha", true),
            ("zeta", true),
            ("A.txt", false),
            ("b.txt", false),
        ]
    );
    let all = read_directory(&dir, true).unwrap();
    assert!(all.iter().any(|entry| entry.name == ".hidden"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rows_carry_human_readable_sizes_and_modification_times() {
    let dir = temp_dir("metadata");
    fs::create_dir_all(dir.join("folder")).unwrap();
    fs::write(dir.join("empty.txt"), b"").unwrap();
    fs::write(dir.join("data.bin"), vec![0u8; 1536]).unwrap();
    let entries = read_directory(&dir, false).unwrap();
    let folder = entries.iter().find(|entry| entry.name == "folder").unwrap();
    assert!(folder.is_dir);
    assert_eq!(size_label(folder), "");
    assert!(folder.modified_ms.is_some());
    let empty = entries
        .iter()
        .find(|entry| entry.name == "empty.txt")
        .unwrap();
    assert_eq!(size_label(empty), "0 B");
    assert!(empty.modified_ms.is_some());
    let data = entries
        .iter()
        .find(|entry| entry.name == "data.bin")
        .unwrap();
    assert_eq!(size_label(data), "1.5 KiB");
    let modified = modified_label(data);
    assert!(modified.contains('.'));
    assert!(modified.contains(':'));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn system_time_conversion_handles_epoch_and_pre_epoch_values() {
    assert_eq!(system_time_ms(UNIX_EPOCH), Some(0));
    assert_eq!(
        system_time_ms(UNIX_EPOCH + Duration::from_millis(1234)),
        Some(1234)
    );
    assert_eq!(system_time_ms(UNIX_EPOCH - Duration::from_secs(1)), None);
}

#[test]
fn table_columns_start_at_the_left_edge() {
    let columns = PickerColumns {
        name: 200.0,
        size: 80.0,
        modified: 150.0,
        spacing: 8.0,
    };
    let row = egui::Rect::from_min_size(
        egui::pos2(10.0, 20.0),
        egui::vec2(columns.total_width(), 24.0),
    );
    let [name, size, modified] = columns.rects(row);
    assert_eq!(name.left(), row.left());
    assert_eq!(size.left(), name.right() + columns.spacing);
    assert_eq!(modified.left(), size.right() + columns.spacing);
    assert_eq!(modified.right(), row.right());
}

#[test]
fn invalid_navigation_keeps_the_current_directory() {
    let dir = temp_dir("invalid");
    fs::write(dir.join("file.txt"), b"x").unwrap();
    let mut picker = FilePicker::new(1, "channel:test".to_owned(), 0);
    assert!(picker.navigate_to(&dir));
    let entries = picker.entries.clone();
    assert!(!picker.navigate_to(&dir.join("missing")));
    assert_eq!(picker.current_dir, dir);
    assert_eq!(picker.entries, entries);
    assert!(picker.error.is_some());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn relative_navigation_and_up_update_the_path_input() {
    let dir = temp_dir("navigate");
    fs::create_dir_all(dir.join("nested")).unwrap();
    let mut picker = FilePicker::new(1, "channel:test".to_owned(), 0);
    assert!(picker.navigate_to(&dir));
    picker.path_input = "nested".to_owned();
    picker.navigate_from_input();
    assert_eq!(picker.current_dir, dir.join("nested"));
    assert!(picker.go_up());
    assert_eq!(picker.current_dir, dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn selection_toggles_and_respects_the_attachment_limit() {
    let dir = temp_dir("selection");
    let mut picker = FilePicker::new(1, "channel:test".to_owned(), 0);
    for index in 0..MAX_ATTACHMENTS {
        picker.toggle_selection(&dir.join(format!("file-{index}")));
    }
    assert_eq!(picker.selected.len(), MAX_ATTACHMENTS);
    picker.toggle_selection(&dir.join("extra"));
    assert_eq!(picker.selected.len(), MAX_ATTACHMENTS);
    assert!(picker.error.is_some());
    picker.toggle_selection(&dir.join("file-0"));
    assert_eq!(picker.selected.len(), MAX_ATTACHMENTS - 1);
    assert!(picker.error.is_none());

    let mut partial = FilePicker::new(1, "channel:test".to_owned(), MAX_ATTACHMENTS - 2);
    assert_eq!(partial.max_selectable(), 2);
    partial.toggle_selection(&dir.join("a"));
    partial.toggle_selection(&dir.join("b"));
    partial.toggle_selection(&dir.join("c"));
    assert_eq!(partial.selected.len(), 2);
    assert!(partial.error.is_some());
    let _ = fs::remove_dir_all(&dir);
}
