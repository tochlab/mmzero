//! Attachment downloads: starting the background task and reporting its
//! result through the header status slot.

use std::path::PathBuf;

use crate::download::DownloadError;
use crate::mattermost::FileAttachment;
use crate::state::{Action, UiEvent};

use super::App;

impl App {
    pub(super) fn start_download(&mut self, file: FileAttachment) {
        // A second click on the same attachment while it is being saved would
        // only create a duplicate request and another copy on disk.
        if self.downloads_in_flight.contains_key(&file.id) {
            return;
        }
        let Some(api) = self.state.api.clone() else {
            return;
        };
        let dir = match crate::download::downloads_dir() {
            Ok(dir) => dir,
            Err(error) => {
                self.state.set_error_status(error.to_string());
                return;
            }
        };
        let file_id = file.id.clone();
        let event_file_id = file_id.clone();
        let file_name = file.display_name().to_owned();
        self.state.set_status(format!("Скачивание: {file_name}…"));
        let events = self.sender();
        let handle = self.runtime.spawn(async move {
            let result = crate::download::save_attachment(&api, &file, &dir).await;
            events.send(UiEvent::FileDownloaded {
                file_id: event_file_id,
                file_name,
                result,
            });
        });
        self.downloads_in_flight
            .insert(file_id, handle.abort_handle());
    }

    pub(super) fn complete_download(
        &mut self,
        file_id: String,
        file_name: String,
        result: Result<PathBuf, DownloadError>,
    ) {
        self.downloads_in_flight.remove(&file_id);
        match result {
            Ok(path) => self
                .state
                .set_status(format!("Файл сохранён: {}", path.display())),
            Err(error) if error.is_unauthorized() => {
                self.state.reset_session();
                self.state
                    .set_error_status("Сессия Mattermost истекла. Войдите снова.");
                self.handle_action(Action::ExpireSession);
            }
            Err(error) => self
                .state
                .set_error_status(format!("Не удалось скачать «{file_name}»: {error}")),
        }
    }
}
