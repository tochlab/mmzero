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
mod tests {
    use super::*;

    fn profile(id: &str) -> UserProfile {
        UserProfile {
            id: id.to_owned(),
            username: "alice".to_owned(),
            author_name: "Alice".to_owned(),
            first_name: "Alice".to_owned(),
            last_name: "Example".to_owned(),
            nickname: String::new(),
            position: String::new(),
            email: String::new(),
            locale: "en".to_owned(),
            roles: "system_user".to_owned(),
            auth_service: String::new(),
            create_at: 0,
            update_at: 0,
            delete_at: 0,
            timezone: String::new(),
            status: None,
            custom_status: None,
        }
    }

    #[test]
    fn a_profile_is_requested_once_and_then_served_from_the_cache() {
        let mut cache = ProfileCache::default();
        assert!(cache.begin_load("u1"));
        assert!(!cache.begin_load("u1"));
        assert!(matches!(cache.get("u1"), Some(ProfileEntry::Loading)));

        cache.complete("u1", profile("u1"));
        assert!(matches!(
            cache.get("u1"),
            Some(ProfileEntry::Loaded(profile)) if profile.id == "u1"
        ));
        assert!(!cache.begin_load("u1"));
    }

    #[test]
    fn failed_profiles_retry_after_the_cooldown() {
        let mut cache = ProfileCache::default();
        assert!(cache.begin_load("u1"));
        cache.fail("u1");
        assert!(matches!(cache.get("u1"), Some(ProfileEntry::Failed { .. })));
        assert!(!cache.begin_load("u1"));

        if let Some(ProfileEntry::Failed { at, .. }) = cache.entries.get_mut("u1") {
            *at = Instant::now() - PROFILE_RETRY_COOLDOWN - Duration::from_secs(1);
        }
        assert!(cache.begin_load("u1"));
    }

    #[test]
    fn concurrent_profile_requests_are_bounded() {
        let mut cache = ProfileCache::default();
        for index in 0..MAX_CONCURRENT_PROFILE_LOADS {
            assert!(cache.begin_load(&format!("u{index}")));
        }
        assert!(!cache.begin_load("overflow"));

        cache.complete("u0", profile("u0"));
        assert!(cache.begin_load("overflow"));
    }

    #[test]
    fn old_profiles_are_evicted() {
        let mut cache = ProfileCache::default();
        for index in 0..=MAX_CACHED_PROFILES {
            let id = format!("u{index}");
            assert!(cache.begin_load(&id));
            cache.complete(&id, profile(&id));
        }
        assert!(cache.get("u0").is_none());
        assert!(cache.get(&format!("u{MAX_CACHED_PROFILES}")).is_some());
        assert_eq!(cache.entries.len(), MAX_CACHED_PROFILES);
    }

    #[test]
    fn cache_pressure_does_not_evict_an_in_flight_profile() {
        let mut cache = ProfileCache::default();
        assert!(cache.begin_load("pending"));
        for index in 0..MAX_CACHED_PROFILES {
            let id = format!("u{index}");
            assert!(cache.begin_load(&id));
            cache.complete(&id, profile(&id));
        }

        assert!(cache.get("pending").is_some());
        assert!(cache.begin_load("new"));
        cache.complete("pending", profile("pending"));
        assert!(matches!(
            cache.get("pending"),
            Some(ProfileEntry::Loaded(profile)) if profile.id == "pending"
        ));
    }

    #[test]
    fn clearing_releases_every_slot() {
        let mut cache = ProfileCache::default();
        assert!(cache.begin_load("u1"));
        cache.clear();
        assert!(cache.get("u1").is_none());
        assert_eq!(cache.loading, 0);
    }

    #[test]
    fn abandoning_loading_requests_releases_slots_without_dropping_cached_profiles() {
        let mut cache = ProfileCache::default();
        assert!(cache.begin_load("loaded"));
        cache.complete("loaded", profile("loaded"));
        for index in 0..MAX_CONCURRENT_PROFILE_LOADS {
            assert!(cache.begin_load(&format!("pending{index}")));
        }

        cache.abandon_loading();

        assert_eq!(cache.loading, 0);
        assert!(cache.get("loaded").is_some());
        for index in 0..MAX_CONCURRENT_PROFILE_LOADS {
            assert!(cache.get(&format!("pending{index}")).is_none());
            assert!(cache.begin_load(&format!("pending{index}")));
        }
    }
}
