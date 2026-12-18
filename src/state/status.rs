use crate::mattermost::{CustomStatus, OwnStatus, PresenceStatus};

pub struct OwnStatusState {
    pub loaded: bool,
    pub loading: bool,
    pub updating: bool,
    pub presence: PresenceStatus,
    pub dnd_end_time: i64,
    pub custom_status: Option<CustomStatus>,
}

impl Default for OwnStatusState {
    fn default() -> Self {
        Self {
            loaded: false,
            loading: false,
            updating: false,
            presence: PresenceStatus::Unknown,
            dnd_end_time: 0,
            custom_status: None,
        }
    }
}

impl OwnStatusState {
    pub fn is_dnd(&self) -> bool {
        self.presence == PresenceStatus::Dnd
    }

    pub fn dnd_until(&self) -> Option<i64> {
        (self.is_dnd() && self.dnd_end_time > 0).then_some(self.dnd_end_time)
    }

    pub fn apply_loaded(&mut self, status: OwnStatus) {
        self.apply_presence(status.presence, status.dnd_end_time);
        self.custom_status = status.custom_status;
        self.loaded = true;
    }

    pub fn apply_presence(&mut self, presence: PresenceStatus, dnd_end_time: i64) {
        self.presence = presence;
        self.dnd_end_time = if presence == PresenceStatus::Dnd {
            dnd_end_time.max(0)
        } else {
            0
        };
    }

    pub fn apply_realtime_presence(&mut self, presence: PresenceStatus) {
        self.presence = presence;
        if presence != PresenceStatus::Dnd {
            self.dnd_end_time = 0;
        }
    }

    pub fn apply_custom_status(&mut self, custom_status: Option<CustomStatus>) {
        self.custom_status = custom_status;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(text: &str) -> CustomStatus {
        CustomStatus {
            emoji: "palm_tree".to_owned(),
            text: text.to_owned(),
            expires_at: String::new(),
        }
    }

    #[test]
    fn loading_own_status_applies_presence_dnd_deadline_and_custom_status() {
        let mut state = OwnStatusState::default();
        assert!(!state.is_dnd());
        state.apply_loaded(OwnStatus {
            presence: PresenceStatus::Dnd,
            dnd_end_time: 1_800_000_000,
            custom_status: Some(custom("Away from desk")),
        });
        assert!(state.loaded);
        assert!(state.is_dnd());
        assert_eq!(state.dnd_until(), Some(1_800_000_000));
        assert_eq!(state.custom_status.as_ref().unwrap().text, "Away from desk");
    }

    #[test]
    fn non_dnd_statuses_clear_the_dnd_deadline() {
        let mut state = OwnStatusState::default();
        state.apply_presence(PresenceStatus::Dnd, 1_800_000_000);
        state.apply_presence(PresenceStatus::Away, 1_800_000_000);
        assert_eq!(state.dnd_until(), None);
        assert_eq!(state.dnd_end_time, 0);
        state.apply_presence(PresenceStatus::Dnd, 0);
        assert_eq!(state.dnd_until(), None);
        assert!(state.is_dnd());
    }

    #[test]
    fn realtime_changes_update_presence_and_custom_status() {
        let mut state = OwnStatusState::default();
        state.apply_presence(PresenceStatus::Dnd, 1_800_000_000);
        state.apply_realtime_presence(PresenceStatus::Online);
        assert_eq!(state.presence, PresenceStatus::Online);
        assert_eq!(state.dnd_end_time, 0);
        state.apply_custom_status(Some(custom("Busy")));
        assert_eq!(state.custom_status.as_ref().unwrap().text, "Busy");
        state.apply_custom_status(None);
        assert!(state.custom_status.is_none());
    }
}
