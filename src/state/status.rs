use crate::mattermost::{CustomStatus, OwnStatus, PresenceStatus};

pub struct OwnStatusState {
    pub loading: bool,
    pub updating: bool,
    pub presence: PresenceStatus,
    pub dnd_end_time: i64,
    pub custom_status: Option<CustomStatus>,
}

impl Default for OwnStatusState {
    fn default() -> Self {
        Self {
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
#[path = "../tests/state/status.rs"]
mod tests;
