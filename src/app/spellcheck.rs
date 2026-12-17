use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::spellcheck::{CheckResult, SpellcheckController, SpellcheckStatus};

use super::App;

const DEBOUNCE: Duration = Duration::from_millis(180);
const KEY_PROBE_INTERVAL: Duration = Duration::from_millis(180);
const SETTINGS_PROBE_INTERVAL: Duration = Duration::from_millis(500);

pub(super) struct SpellcheckUi {
    controller: SpellcheckController,
    status: SpellcheckStatus,
    available_languages: Arc<Vec<String>>,
    enabled: bool,
    active_text: Option<String>,
    current_id: u64,
    next_id: u64,
    submitted_id: Option<u64>,
    debounce_due: Option<Instant>,
    result: Option<Arc<CheckResult>>,
    last_probe: Option<Instant>,
}

impl SpellcheckUi {
    pub(super) fn new(wake: impl Fn() + Send + Sync + 'static, language: Option<String>) -> Self {
        let controller = SpellcheckController::new(wake);
        if language.is_some() {
            controller.set_language_override(language);
        }
        Self {
            controller,
            status: SpellcheckStatus::Unknown,
            available_languages: Arc::new(Vec::new()),
            enabled: true,
            active_text: None,
            current_id: 0,
            next_id: 0,
            submitted_id: None,
            debounce_due: None,
            result: None,
            last_probe: None,
        }
    }

    pub(super) fn update(
        &mut self,
        ctx: &egui::Context,
        enabled: bool,
        text: Option<&str>,
        settings_open: bool,
    ) {
        let now = Instant::now();
        if !enabled {
            if self.enabled || self.active_text.is_some() || self.result.is_some() {
                self.enabled = false;
                self.clear_active();
            }
            if settings_open
                && self
                    .last_probe
                    .is_none_or(|at| now.duration_since(at) >= SETTINGS_PROBE_INTERVAL)
            {
                self.controller.probe();
                self.last_probe = Some(now);
            }
            self.refresh();
            if settings_open {
                ctx.request_repaint_after(SETTINGS_PROBE_INTERVAL);
            }
            return;
        }
        self.enabled = true;
        let text = text.filter(|value| !value.trim().is_empty());
        match text {
            Some(text) => {
                if self.active_text.as_deref() != Some(text) {
                    self.active_text = Some(text.to_owned());
                    self.next_id = self.next_id.wrapping_add(1);
                    self.current_id = self.next_id;
                    self.submitted_id = None;
                    self.debounce_due = Some(now + DEBOUNCE);
                    self.result = None;
                }
                if self.debounce_due.is_some_and(|due| now >= due)
                    && let Some(active) = self.active_text.as_deref()
                {
                    self.controller
                        .request_check(self.current_id, crate::spellcheck::text_for_check(active));
                    self.submitted_id = Some(self.current_id);
                    self.debounce_due = None;
                }
            }
            None => {
                if self.active_text.is_some() {
                    self.clear_active();
                }
            }
        }
        if self.status == SpellcheckStatus::Unknown {
            self.controller.probe();
            self.last_probe = Some(now);
        }
        let key_pressed = ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
        });
        if text.is_some()
            && key_pressed
            && self
                .last_probe
                .is_none_or(|at| now.duration_since(at) >= KEY_PROBE_INTERVAL)
        {
            self.controller.probe();
            self.last_probe = Some(now);
        }
        if settings_open
            && self
                .last_probe
                .is_none_or(|at| now.duration_since(at) >= SETTINGS_PROBE_INTERVAL)
        {
            self.controller.probe();
            self.last_probe = Some(now);
        }
        self.refresh();
        if let Some(due) = self.debounce_due {
            ctx.request_repaint_after(due.saturating_duration_since(now));
        }
        if settings_open {
            ctx.request_repaint_after(SETTINGS_PROBE_INTERVAL);
        }
    }

    pub(super) fn probe(&mut self) {
        self.controller.probe();
        self.last_probe = Some(Instant::now());
    }

    pub(super) fn set_language_override(&mut self, language: Option<String>) {
        self.controller.set_language_override(language);
        self.last_probe = Some(Instant::now());
    }

    pub(super) fn available_languages(&self) -> &[String] {
        &self.available_languages
    }

    pub(super) fn clear(&mut self) {
        self.clear_active();
        self.refresh();
    }

    pub(super) fn status(&self) -> &SpellcheckStatus {
        &self.status
    }

    pub(super) fn ranges(&self) -> &[Range<usize>] {
        self.result
            .as_deref()
            .map_or(&[], |result| result.ranges.as_slice())
    }

    fn clear_active(&mut self) {
        self.active_text = None;
        self.submitted_id = None;
        self.debounce_due = None;
        self.result = None;
        self.controller.clear_active();
    }

    fn refresh(&mut self) {
        let snapshot = self.controller.snapshot();
        self.status = snapshot.status;
        self.available_languages = snapshot.available_languages;
        if let Some(result) = snapshot.result
            && self.submitted_id == Some(result.id)
            && self.current_id == result.id
        {
            self.result = Some(result);
        }
    }
}

impl App {
    pub(super) fn update_spellcheck(&mut self, ctx: &egui::Context) {
        let enabled = self.settings.spell_check;
        let settings_open = self.overlays.settings_open;
        let text = if self.state.api.is_some() {
            if let Some(edit) = self.edit_post.as_ref() {
                Some(edit.draft())
            } else if self.state.thread.selected_thread.is_some() {
                Some(self.state.thread.thread_draft.as_str())
            } else {
                self.state
                    .selected_channel
                    .as_ref()
                    .map(|_| self.state.draft.as_str())
            }
        } else {
            None
        };
        self.spellcheck.update(ctx, enabled, text, settings_open);
    }

    pub(super) fn spellcheck_ranges(&self) -> Vec<Range<usize>> {
        if self.settings.spell_check {
            self.spellcheck.ranges().to_vec()
        } else {
            Vec::new()
        }
    }

    pub(super) fn spellcheck_status_warning(&self) -> Option<String> {
        self.spellcheck.status().warning()
    }

    pub(super) fn spellcheck_available_languages(&self) -> Vec<String> {
        self.spellcheck.available_languages().to_vec()
    }
}
