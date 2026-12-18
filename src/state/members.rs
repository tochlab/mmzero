use super::*;

#[derive(Default)]
pub struct MembersState {
    pub open: bool,
    pub channel_id: Option<String>,
    pub members: Vec<MentionUser>,
    pub loading: bool,
    pub loaded: bool,
    pub failed: bool,
    pub generation: u64,
}

impl AppState {
    pub fn reset_members(&mut self) {
        self.members = MembersState {
            generation: self.members.generation.wrapping_add(1),
            ..MembersState::default()
        };
    }

    pub fn hide_members(&mut self) {
        self.members.open = false;
    }

    pub fn open_members(&mut self) {
        self.members.open = true;
    }

    pub fn begin_members_load(&mut self, channel_id: &str) -> Option<u64> {
        if self.selected_channel.as_deref() != Some(channel_id) {
            return None;
        }
        if self.members.channel_id.as_deref() != Some(channel_id) {
            self.members.members.clear();
            self.members.loaded = false;
        }
        self.members.channel_id = Some(channel_id.to_owned());
        self.members.loading = true;
        self.members.failed = false;
        self.members.generation = self.members.generation.wrapping_add(1);
        Some(self.members.generation)
    }

    pub(crate) fn apply_members(
        &mut self,
        generation: u64,
        channel_id: &str,
        result: Result<Vec<MentionUser>, ApiError>,
    ) -> Vec<Action> {
        if generation != self.members.generation
            || self.members.channel_id.as_deref() != Some(channel_id)
        {
            return Vec::new();
        }
        self.members.loading = false;
        match result {
            Ok(mut members) => {
                sort_and_dedup_members(&mut members);
                self.members.members = members;
                self.members.loaded = true;
                self.members.failed = false;
                Vec::new()
            }
            Err(error) => {
                self.members.failed = true;
                if error.is_unauthorized() {
                    self.expire_session()
                } else {
                    self.set_error_status(format!("Could not load channel members: {error}"));
                    Vec::new()
                }
            }
        }
    }

    pub(crate) fn apply_added_members(&mut self, channel_id: &str, mut added: Vec<MentionUser>) {
        if self.members.channel_id.as_deref() != Some(channel_id) || !self.members.loaded {
            return;
        }
        self.members.members.append(&mut added);
        sort_and_dedup_members(&mut self.members.members);
    }
}

fn sort_and_dedup_members(members: &mut Vec<MentionUser>) {
    members.sort_by_cached_key(|member| {
        (
            member.message_author_name().to_lowercase(),
            member.username.to_lowercase(),
        )
    });
    members.dedup_by(|first, second| first.id == second.id);
}
