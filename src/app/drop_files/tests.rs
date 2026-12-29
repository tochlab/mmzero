use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::app::chat::MAX_ATTACHMENTS;
use crate::ui::TestContextExt;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mmzero-drop-files-{name}-{}-{id}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Debug)]
struct TestDroppedFile {
    path: PathBuf,
}

impl egui::DroppedFile for TestDroppedFile {
    fn path(&self) -> &Path {
        &self.path
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}

fn dropped(path: PathBuf) -> egui::DroppedFileHandle {
    Arc::new(TestDroppedFile { path })
}

fn collect_texts(shape: &egui::epaint::Shape, texts: &mut Vec<String>) {
    match shape {
        egui::epaint::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
        egui::epaint::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_texts(shape, texts);
            }
        }
        _ => {}
    }
}

#[test]
fn drop_is_allowed_only_with_an_active_unblocked_composer() {
    assert!(drop_target_available(true, false, false, false, true));
    assert!(!drop_target_available(false, false, false, false, true));
    assert!(!drop_target_available(true, true, false, false, true));
    assert!(!drop_target_available(true, false, true, false, true));
    assert!(!drop_target_available(true, false, false, true, true));
    assert!(!drop_target_available(true, false, false, false, false));
}

#[test]
fn pasted_files_require_a_focused_unblocked_composer() {
    assert!(paste_target_available(
        true, false, false, false, true, true
    ));
    assert!(!paste_target_available(
        true, false, false, false, true, false
    ));
    assert!(!paste_target_available(
        false, false, false, false, true, true
    ));
    assert!(!paste_target_available(
        true, true, false, false, true, true
    ));
    assert!(!paste_target_available(
        true, false, true, false, true, true
    ));
    assert!(!paste_target_available(
        true, false, false, true, true, true
    ));
    assert!(!paste_target_available(
        true, false, false, false, false, true
    ));
}

#[test]
fn dropped_paths_are_taken_once() {
    let ctx = egui::Context::default();
    let first = PathBuf::from("/tmp/first.txt");
    let second = PathBuf::from("/tmp/second.txt");
    let input = egui::RawInput {
        dropped_files: vec![dropped(first.clone()), dropped(second.clone())],
        ..Default::default()
    };
    let mut taken = Vec::new();
    let _ = ctx.run_test_ui(input, |ui| {
        taken = take_dropped_paths(ui.ctx());
    });
    assert_eq!(taken, vec![first, second]);

    let mut taken_again = Vec::new();
    let _ = ctx.run_test_ui(egui::RawInput::default(), |ui| {
        taken_again = take_dropped_paths(ui.ctx());
    });
    assert!(taken_again.is_empty());
}

#[test]
fn attaching_paths_filters_directories_skips_duplicates_and_caps_the_limit() {
    let dir = temp_dir("attach");
    let files = (0..MAX_ATTACHMENTS + 1)
        .map(|index| {
            let path = dir.join(format!("file-{index}.txt"));
            std::fs::write(&path, b"x").unwrap();
            path
        })
        .collect::<Vec<_>>();
    let mut attachments = HashMap::new();
    let (added, skipped) = chat::attach_paths(&mut attachments, "channel:one", &files);
    assert_eq!(added, MAX_ATTACHMENTS);
    assert_eq!(skipped, 1);
    assert_eq!(attachments["channel:one"], files[..MAX_ATTACHMENTS]);

    let (added, skipped) = chat::attach_paths(&mut attachments, "channel:one", &files[..1]);
    assert_eq!(added, 0);
    assert_eq!(skipped, 0);

    let (added, skipped) =
        chat::attach_paths(&mut attachments, "channel:one", std::slice::from_ref(&dir));
    assert_eq!(added, 0);
    assert_eq!(skipped, 1);
    assert!(chat::skipped_attachment_status(added, skipped).is_some());

    let mut empty = HashMap::new();
    let (_, _) = chat::attach_paths(&mut empty, "channel:one", std::slice::from_ref(&dir));
    assert!(empty.is_empty());

    let status = chat::skipped_attachment_status(3, 1).unwrap();
    assert!(status.contains("Attached 3 file(s); 1 skipped"));
    assert!(status.contains("only files are accepted"));
    assert!(chat::skipped_attachment_status(3, 0).is_none());

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hovered_files_are_detected() {
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        hovered_files: vec![egui::HoveredFile {
            path: Some(PathBuf::from("/tmp/file.txt")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut hovered = false;
    let _ = ctx.run_test_ui(input, |ui| {
        hovered = files_hovered(ui.ctx());
    });
    assert!(hovered);

    let mut clear = true;
    let _ = ctx.run_test_ui(egui::RawInput::default(), |ui| {
        clear = files_hovered(ui.ctx());
    });
    assert!(!clear);
}

#[test]
fn drop_overlay_renders_its_message() {
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..Default::default()
    };
    let output = ctx.run_test_ui(input, |ui| {
        paint_drop_overlay(ui.ctx());
    });
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        collect_texts(&clipped.shape, &mut texts);
    }
    assert!(texts.iter().any(|text| text == DROP_OVERLAY_TEXT));
}
