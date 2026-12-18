use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::display;
use crate::ui;

use super::App;
use super::chat::{self, MAX_ATTACHMENTS};

#[derive(Clone, Debug, PartialEq, Eq)]
struct PickerEntry {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
    modified_ms: Option<i64>,
}

#[derive(Clone, Copy)]
struct PickerColumns {
    name: f32,
    size: f32,
    modified: f32,
    spacing: f32,
}

impl PickerColumns {
    fn total_width(self) -> f32 {
        self.name + self.size + self.modified + self.spacing * 2.0
    }

    fn rects(self, row: egui::Rect) -> [egui::Rect; 3] {
        let name =
            egui::Rect::from_min_max(row.min, egui::pos2(row.left() + self.name, row.bottom()));
        let size_left = name.right() + self.spacing;
        let size = egui::Rect::from_min_max(
            egui::pos2(size_left, row.top()),
            egui::pos2(size_left + self.size, row.bottom()),
        );
        let modified_left = size.right() + self.spacing;
        let modified = egui::Rect::from_min_max(egui::pos2(modified_left, row.top()), row.max);
        [name, size, modified]
    }
}

pub(super) struct FilePicker {
    pub(super) generation: u64,
    pub(super) composer_key: String,
    existing_count: usize,
    current_dir: PathBuf,
    entries: Vec<PickerEntry>,
    selected: Vec<PathBuf>,
    path_input: String,
    error: Option<String>,
    show_hidden: bool,
}

impl FilePicker {
    pub(super) fn new(generation: u64, composer_key: String, existing_count: usize) -> Self {
        let start = initial_directory();
        let mut picker = Self {
            generation,
            composer_key,
            existing_count: existing_count.min(MAX_ATTACHMENTS),
            current_dir: start.clone(),
            entries: Vec::new(),
            selected: Vec::new(),
            path_input: display_path(&start),
            error: None,
            show_hidden: false,
        };
        if !picker.navigate_to(&start)
            && let Ok(current) = std::env::current_dir()
        {
            let _ = picker.navigate_to(&current);
        }
        picker
    }

    fn max_selectable(&self) -> usize {
        MAX_ATTACHMENTS.saturating_sub(self.existing_count)
    }

    fn navigate_from_input(&mut self) {
        let input = self.path_input.trim();
        if input.is_empty() {
            self.error = Some("Enter a folder path".to_owned());
            return;
        }
        let path = expand_home(input).unwrap_or_else(|| PathBuf::from(input));
        let _ = self.navigate_to(&path);
    }

    fn navigate_to(&mut self, path: &Path) -> bool {
        let target = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.current_dir.join(path)
        };
        match read_directory(&target, self.show_hidden) {
            Ok(entries) => {
                self.current_dir = target;
                self.path_input = display_path(&self.current_dir);
                self.entries = entries;
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    fn refresh(&mut self) {
        let current = self.current_dir.clone();
        let _ = self.navigate_to(&current);
    }

    fn go_up(&mut self) -> bool {
        let Some(parent) = self.current_dir.parent() else {
            return false;
        };
        let parent = parent.to_path_buf();
        self.navigate_to(&parent)
    }

    fn toggle_selection(&mut self, path: &Path) {
        if let Some(index) = self.selected.iter().position(|selected| selected == path) {
            self.selected.remove(index);
            self.error = None;
        } else if self.selected.len() >= self.max_selectable() {
            self.error = Some(format!(
                "At most {MAX_ATTACHMENTS} files can be attached to one message"
            ));
        } else {
            self.selected.push(path.to_path_buf());
            self.error = None;
        }
    }

    fn select_and_confirm(&mut self, path: &Path) -> Option<Vec<PathBuf>> {
        if !self.selected.iter().any(|selected| selected == path) {
            if self.selected.len() >= self.max_selectable() {
                self.error = Some(format!(
                    "At most {MAX_ATTACHMENTS} files can be attached to one message"
                ));
                return None;
            }
            self.selected.push(path.to_path_buf());
            self.error = None;
        }
        Some(self.selected.clone())
    }
}

fn expand_home(input: &str) -> Option<PathBuf> {
    let path = Path::new(input);
    if path == Path::new("~") {
        return home_directory();
    }
    if let Ok(rest) = path.strip_prefix("~") {
        return home_directory().map(|home| home.join(rest));
    }
    None
}

fn home_directory() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(profile));
        }
        if let (Some(drive), Some(path)) =
            (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH"))
        {
            let mut home = PathBuf::from(drive);
            home.push(path);
            return Some(home);
        }
    }
    #[cfg(not(windows))]
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(home));
    }
    None
}

fn read_directory(path: &Path, show_hidden: bool) -> Result<Vec<PickerEntry>, String> {
    let listing =
        fs::read_dir(path).map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    let mut entries = Vec::new();
    for entry in listing.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let entry_path = entry.path();
        let Ok(metadata) = fs::metadata(&entry_path) else {
            continue;
        };
        if !metadata.is_dir() && !metadata.is_file() {
            continue;
        }
        let modified_ms = metadata.modified().ok().and_then(system_time_ms);
        entries.push(PickerEntry {
            name,
            path: entry_path,
            is_dir: metadata.is_dir(),
            size: metadata.len(),
            modified_ms,
        });
    }
    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(entries)
}

fn system_time_ms(time: SystemTime) -> Option<i64> {
    let duration = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(duration.as_millis()).ok()
}

fn size_label(entry: &PickerEntry) -> String {
    if entry.is_dir {
        return String::new();
    }
    if entry.size == 0 {
        return "0 B".to_owned();
    }
    let bytes = i64::try_from(entry.size).unwrap_or(i64::MAX);
    display::format_file_size(bytes)
}

fn modified_label(entry: &PickerEntry) -> String {
    entry
        .modified_ms
        .map(display::format_full_local)
        .unwrap_or_default()
}

fn picker_columns(ui: &egui::Ui, total_width: f32) -> PickerColumns {
    let spacing = ui.spacing().item_spacing.x;
    let size = (total_width * 0.16).clamp(60.0, 100.0);
    let modified = (total_width * 0.30).clamp(140.0, 190.0);
    let name = (total_width - size - modified - spacing * 2.0).max(40.0);
    PickerColumns {
        name,
        size,
        modified,
        spacing,
    }
}

fn table_cell(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    text: String,
    color: egui::Color32,
    strong: bool,
) {
    if text.is_empty() {
        return;
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.set_clip_rect(rect.intersect(child.clip_rect()));
    let mut rich = egui::RichText::new(text).color(color);
    if strong {
        rich = rich.strong();
    }
    child.add(
        egui::Label::new(rich)
            .truncate()
            .selectable(false)
            .halign(egui::Align::LEFT),
    );
}

fn table_header(ui: &mut egui::Ui, columns: PickerColumns) {
    let height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(columns.total_width(), height),
        egui::Sense::hover(),
    );
    let color = ui.visuals().weak_text_color();
    let [name, size, modified] = columns.rects(rect);
    table_cell(ui, name, "Name".to_owned(), color, true);
    table_cell(ui, size, "Size".to_owned(), color, true);
    table_cell(ui, modified, "Modified".to_owned(), color, true);
}

fn table_row(
    ui: &mut egui::Ui,
    entry: &PickerEntry,
    selected: bool,
    row_height: f32,
    columns: PickerColumns,
) -> egui::Response {
    let background = ui.painter().add(egui::Shape::Noop);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(columns.total_width(), row_height),
        egui::Sense::hover(),
    );
    let [name_rect, size_rect, modified_rect] = columns.rects(rect);
    let normal_color = if selected {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let weak_color = if selected {
        normal_color
    } else {
        ui.visuals().weak_text_color()
    };
    let name_text = if entry.is_dir {
        format!("{}/", entry.name)
    } else {
        entry.name.clone()
    };
    table_cell(ui, name_rect, name_text, normal_color, entry.is_dir);
    table_cell(ui, size_rect, size_label(entry), weak_color, false);
    table_cell(ui, modified_rect, modified_label(entry), weak_color, false);
    let response = ui.interact(
        rect,
        ui.scope_id().with(("file-picker-row", &entry.path)),
        egui::Sense::click(),
    );
    let fill = if selected {
        ui.visuals().selection.bg_fill
    } else if response.hovered() {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter()
            .set(background, egui::Shape::rect_filled(rect, 4.0, fill));
    }
    response
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn initial_directory() -> PathBuf {
    home_directory().unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

impl App {
    pub(super) fn show_file_picker(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.attachment_picker.take() else {
            return;
        };
        let mut picked: Option<Vec<PathBuf>> = None;
        let mut cancelled = false;
        let width = (ctx.content_rect().width() - 48.0).clamp(300.0, 760.0);
        let list_height = (ctx.content_rect().height() - 260.0).clamp(120.0, 360.0);
        let modal = egui::Modal::new(egui::Id::unique("file-picker-modal")).show(ctx, |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            if ui::modal_header(ui, "Attach files") {
                cancelled = true;
            }
            ui.horizontal(|ui| {
                let can_go_up = picker.current_dir.parent().is_some();
                if ui.add_enabled(can_go_up, egui::Button::new("Up")).clicked() {
                    picker.go_up();
                }
                if let Some(home) = home_directory()
                    && ui
                        .button("Home")
                        .on_hover_text("Go to home folder")
                        .clicked()
                {
                    picker.navigate_to(&home);
                }
                let path_width = (ui.available_width() - 44.0).max(80.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut picker.path_input).desired_width(path_width),
                );
                let enter =
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if enter || ui.button("Go").clicked() {
                    picker.navigate_from_input();
                }
            });
            let mut show_hidden = picker.show_hidden;
            if ui.checkbox(&mut show_hidden, "Show hidden files").changed() {
                picker.show_hidden = show_hidden;
                picker.refresh();
            }
            if let Some(error) = picker.error.clone() {
                ui.add(
                    egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color))
                        .truncate(),
                );
            }
            ui.separator();
            let table_width = (ui.available_width() - 12.0).max(160.0);
            let columns = picker_columns(ui, table_width);
            table_header(ui, columns);
            ui.separator();
            if picker.entries.is_empty() {
                ui.weak("This folder is empty");
            } else {
                let row_height = ui
                    .spacing()
                    .interact_size
                    .y
                    .max(ui.text_style_height(&egui::TextStyle::Body) + 8.0);
                let mut go_to_dir: Option<PathBuf> = None;
                let mut toggle_file: Option<PathBuf> = None;
                let mut quick_attach: Option<PathBuf> = None;
                egui::ScrollArea::vertical()
                    .id_salt(("file-picker-list", display_path(&picker.current_dir)))
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show_rows(ui, row_height, picker.entries.len(), |ui, range| {
                        for index in range {
                            let entry = &picker.entries[index];
                            let selected = !entry.is_dir && picker.selected.contains(&entry.path);
                            let response = table_row(ui, entry, selected, row_height, columns);
                            if response.double_clicked() {
                                if entry.is_dir {
                                    go_to_dir = Some(entry.path.clone());
                                } else {
                                    quick_attach = Some(entry.path.clone());
                                }
                            } else if response.clicked() {
                                if entry.is_dir {
                                    go_to_dir = Some(entry.path.clone());
                                } else {
                                    toggle_file = Some(entry.path.clone());
                                }
                            }
                        }
                    });
                if let Some(path) = go_to_dir {
                    picker.navigate_to(&path);
                }
                if let Some(path) = quick_attach {
                    picked = picker.select_and_confirm(&path);
                } else if let Some(path) = toggle_file {
                    picker.toggle_selection(&path);
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let count = picker.selected.len();
                let limit = picker.max_selectable();
                let attach_label = if count == 0 {
                    "Attach".to_owned()
                } else {
                    format!("Attach ({count})")
                };
                if ui
                    .add_enabled(count > 0, egui::Button::new(attach_label))
                    .clicked()
                {
                    picked = Some(picker.selected.clone());
                }
                if ui.button("Cancel").clicked() {
                    cancelled = true;
                }
                ui.weak(format!("{count} of {limit} files selected"));
            });
        });
        if cancelled || modal.should_close() {
            self.finish_file_picker_cancelled(picker.generation, picker.composer_key);
        } else if let Some(paths) = picked {
            self.finish_file_picker_picked(picker.generation, picker.composer_key, paths);
        } else {
            self.attachment_picker = Some(picker);
        }
    }

    fn finish_file_picker_picked(
        &mut self,
        generation: u64,
        composer_key: String,
        paths: Vec<PathBuf>,
    ) {
        if generation != self.state.login_generation {
            return;
        }
        if self.current_composer_key().as_deref() == Some(composer_key.as_str()) {
            if !paths.is_empty() {
                let selected = self.attachments.entry(composer_key).or_default();
                let (added, skipped) = chat::merge_attachments(selected, &paths);
                if skipped > 0 {
                    self.state.set_status(format!(
                        "Attached {added} file(s); {skipped} skipped \
                         (only files are accepted, at most {MAX_ATTACHMENTS} per message)"
                    ));
                }
            }
        } else {
            self.state
                .set_status("Files were not attached because the conversation changed");
        }
    }

    fn finish_file_picker_cancelled(&mut self, generation: u64, composer_key: String) {
        if generation != self.state.login_generation
            || self.current_composer_key().as_deref() != Some(composer_key.as_str())
        {
            return;
        }
        if self
            .attachments
            .get(&composer_key)
            .is_none_or(Vec::is_empty)
        {
            self.state
                .set_status("File picker closed without selecting files");
        }
    }
}

#[cfg(test)]
mod tests {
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
}
