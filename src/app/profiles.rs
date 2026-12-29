use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::mattermost::UserProfile;

const MAX_CACHED_PROFILES: usize = 256;

const MAX_CONCURRENT_PROFILE_LOADS: usize = 4;

const PROFILE_RETRY_COOLDOWN: Duration = Duration::from_secs(10);

pub(super) enum ProfileEntry {
    Loading,

    Loaded(Box<UserProfile>),
    Failed { at: Instant },
}

#[derive(Default)]
pub(super) struct ProfileCache {
    entries: HashMap<String, ProfileEntry>,
    order: VecDeque<String>,
    loading: usize,
}

impl ProfileCache {
    pub(super) fn get(&self, user_id: &str) -> Option<&ProfileEntry> {
        self.entries.get(user_id)
    }

    pub(super) fn begin_load(&mut self, user_id: &str) -> bool {
        if user_id.is_empty() {
            return false;
        }
        match self.entries.get(user_id) {
            Some(ProfileEntry::Loading | ProfileEntry::Loaded(_)) => return false,
            Some(ProfileEntry::Failed { at, .. }) if at.elapsed() < PROFILE_RETRY_COOLDOWN => {
                return false;
            }
            Some(ProfileEntry::Failed { .. }) => {
                self.entries.remove(user_id);
                self.order.retain(|cached| cached != user_id);
            }
            None => {}
        }
        if self.loading >= MAX_CONCURRENT_PROFILE_LOADS {
            return false;
        }
        if !self.make_room() {
            return false;
        }
        self.entries
            .insert(user_id.to_owned(), ProfileEntry::Loading);
        self.order.push_back(user_id.to_owned());
        self.loading += 1;
        true
    }

    pub(super) fn complete(&mut self, user_id: &str, profile: UserProfile) {
        let Some(entry) = self.entries.get_mut(user_id) else {
            return;
        };
        if matches!(entry, ProfileEntry::Loading) {
            self.loading = self.loading.saturating_sub(1);
        }
        *entry = ProfileEntry::Loaded(Box::new(profile));
    }

    pub(super) fn fail(&mut self, user_id: &str) {
        let Some(entry) = self.entries.get_mut(user_id) else {
            return;
        };
        if matches!(entry, ProfileEntry::Loading) {
            self.loading = self.loading.saturating_sub(1);
        }
        *entry = ProfileEntry::Failed { at: Instant::now() };
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.loading = 0;
    }

    pub(super) fn abandon_loading(&mut self) {
        self.entries
            .retain(|_, entry| !matches!(entry, ProfileEntry::Loading));
        self.order
            .retain(|user_id| self.entries.contains_key(user_id));
        self.loading = 0;
    }

    fn make_room(&mut self) -> bool {
        if self.entries.len() < MAX_CACHED_PROFILES {
            return true;
        }

        let Some(index) = self
            .order
            .iter()
            .position(|user_id| !matches!(self.entries.get(user_id), Some(ProfileEntry::Loading)))
        else {
            return false;
        };
        if let Some(oldest) = self.order.remove(index) {
            self.entries.remove(&oldest);
        }
        true
    }
}

#[cfg(test)]
#[path = "../tests/app/profiles.rs"]
mod tests;
