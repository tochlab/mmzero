//! Bounded cache for user profile cards.
//!
//! Clicking an author name opens the card and starts a request when the profile
//! is not already cached. Profiles are decoration: the cache keeps a small
//! number of recently opened cards in insertion order, limits concurrent
//! requests so a fast sweep across authors cannot flood the server, and
//! remembers a failed lookup briefly so a broken profile does not retry on
//! every frame.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::mattermost::UserProfile;

/// Upper bound on cached profiles. Older cards are evicted first.
const MAX_CACHED_PROFILES: usize = 256;
/// Concurrent profile requests. The shared HTTP semaphore is the hard limit;
/// this keeps a sweep across many authors from filling its queue with lookups.
const MAX_CONCURRENT_PROFILE_LOADS: usize = 4;
/// A failed profile lookup is retried only after this interval.
const PROFILE_RETRY_COOLDOWN: Duration = Duration::from_secs(10);

/// State of one cached profile card.
pub(super) enum ProfileEntry {
    Loading,
    /// Boxed so an idle cache entry is small; most entries are `Loading` or a
    /// short failure while the user moves across message authors.
    Loaded(Box<UserProfile>),
    Failed {
        at: Instant,
    },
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

    /// Reserves a request slot for `user_id`. Returns `false` when the profile
    /// is already cached or loading, a recent failure is still cooling down,
    /// or the concurrent request limit has been reached.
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

    fn make_room(&mut self) -> bool {
        if self.entries.len() < MAX_CACHED_PROFILES {
            return true;
        }
        // Never evict an in-flight entry: otherwise its late response could be
        // mistaken for a newer request for the same user ID.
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
}
