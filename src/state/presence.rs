use std::time::{Duration, Instant};

use crate::mattermost::{ApiError, PresenceStatus};

use super::batch::BatchCache;

pub const PRESENCE_TTL: Duration = Duration::from_secs(60);
pub const PRESENCE_RETRY_COOLDOWN: Duration = Duration::from_secs(10);
pub const MAX_PRESENCE_ENTRIES: usize = 5_000;
pub const MAX_PRESENCE_BATCH: usize = 200;

pub struct PresenceState {
    cache: BatchCache<PresenceStatus>,
}

impl Default for PresenceState {
    fn default() -> Self {
        Self {
            cache: BatchCache::new(
                PRESENCE_TTL,
                PRESENCE_RETRY_COOLDOWN,
                MAX_PRESENCE_BATCH,
                MAX_PRESENCE_ENTRIES,
            ),
        }
    }
}

impl PresenceState {
    pub fn status(&self, user_id: &str) -> Option<PresenceStatus> {
        self.cache.get(user_id).copied()
    }

    pub fn mark_visible(&mut self, user_id: &str) {
        self.cache.mark_visible(user_id);
    }

    pub(crate) fn take_request(&mut self, now: Instant) -> Option<(u64, Vec<String>)> {
        self.cache.take_request(now)
    }

    pub(crate) fn discard_visible(&mut self) {
        self.cache.discard_visible();
    }

    pub(crate) fn complete_request(
        &mut self,
        request_id: u64,
        result: &Result<Vec<(String, PresenceStatus)>, ApiError>,
        now: Instant,
    ) -> bool {
        self.cache
            .complete_request(request_id, result, now, |existing| {
                existing.copied().unwrap_or(PresenceStatus::Offline)
            })
    }

    pub(crate) fn apply_status(&mut self, user_id: &str, status: PresenceStatus, now: Instant) {
        if user_id.is_empty() || status == PresenceStatus::Unknown {
            return;
        }
        self.cache.insert(user_id, status, now);
    }

    pub(crate) fn invalidate(&mut self, now: Instant) {
        self.cache.invalidate(now);
    }

    pub(crate) fn clear_pending(&mut self) {
        self.cache.clear_pending();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.cache.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_users_are_fetched_once_and_refreshed_after_the_ttl() {
        let now = Instant::now();
        let mut presence = PresenceState::default();
        presence.mark_visible("b");
        presence.mark_visible("a");
        presence.mark_visible("a");
        let (request_id, ids) = presence.take_request(now).unwrap();
        assert_eq!(ids, vec!["a".to_owned(), "b".to_owned()]);
        assert!(presence.take_request(now).is_none());
        let result = Ok(vec![
            ("a".to_owned(), PresenceStatus::Online),
            ("b".to_owned(), PresenceStatus::Dnd),
        ]);
        assert!(presence.complete_request(request_id, &result, now));
        assert_eq!(presence.status("a"), Some(PresenceStatus::Online));
        assert_eq!(presence.status("b"), Some(PresenceStatus::Dnd));

        presence.mark_visible("a");
        assert!(presence.take_request(now).is_none());
        presence.mark_visible("a");
        let (request_id, ids) = presence.take_request(now + PRESENCE_TTL).unwrap();
        assert_eq!(ids, vec!["a".to_owned()]);
        assert!(presence.complete_request(request_id, &Ok(Vec::new()), now + PRESENCE_TTL));
        assert_eq!(presence.status("a"), Some(PresenceStatus::Online));
    }

    #[test]
    fn failed_request_waits_for_the_retry_cooldown() {
        let now = Instant::now();
        let mut presence = PresenceState::default();
        presence.mark_visible("a");
        let (request_id, _) = presence.take_request(now).unwrap();
        assert!(presence.complete_request(
            request_id,
            &Err(ApiError::Internal("failed".to_owned())),
            now
        ));
        assert_eq!(presence.status("a"), None);
        presence.mark_visible("a");
        assert!(
            presence
                .take_request(now + PRESENCE_RETRY_COOLDOWN / 2)
                .is_none()
        );
        presence.mark_visible("a");
        assert!(
            presence
                .take_request(now + PRESENCE_RETRY_COOLDOWN)
                .is_some()
        );
    }

    #[test]
    fn stale_or_outdated_responses_are_ignored() {
        let now = Instant::now();
        let mut presence = PresenceState::default();
        presence.mark_visible("a");
        let (request_id, _) = presence.take_request(now).unwrap();
        presence.clear_pending();
        let result = Ok(vec![("a".to_owned(), PresenceStatus::Online)]);
        assert!(!presence.complete_request(request_id, &result, now));
        assert_eq!(presence.status("a"), None);
    }

    #[test]
    fn reconnect_marks_cached_statuses_for_refresh_but_keeps_them_visible() {
        let now = Instant::now();
        let mut presence = PresenceState::default();
        presence.apply_status("a", PresenceStatus::Away, now);
        assert_eq!(presence.status("a"), Some(PresenceStatus::Away));
        presence.invalidate(now + Duration::from_millis(1));
        presence.mark_visible("a");
        assert!(
            presence
                .take_request(now + Duration::from_millis(2))
                .is_some()
        );
        assert_eq!(presence.status("a"), Some(PresenceStatus::Away));
    }

    #[test]
    fn entries_are_bounded() {
        let now = Instant::now();
        let mut presence = PresenceState::default();
        for index in 0..MAX_PRESENCE_ENTRIES + 10 {
            presence.apply_status(&format!("u{index}"), PresenceStatus::Online, now);
        }
        assert_eq!(presence.len(), MAX_PRESENCE_ENTRIES);
        assert_eq!(presence.status("u0"), None);
        assert_eq!(
            presence.status(&format!("u{}", MAX_PRESENCE_ENTRIES + 9)),
            Some(PresenceStatus::Online)
        );
    }

    #[test]
    fn visible_users_are_kept_while_a_request_is_in_flight() {
        let now = Instant::now();
        let mut presence = PresenceState::default();
        presence.mark_visible("a");
        let (request_id, _) = presence.take_request(now).unwrap();
        presence.mark_visible("b");
        assert!(presence.take_request(now).is_none());
        assert!(presence.complete_request(
            request_id,
            &Ok(vec![("a".to_owned(), PresenceStatus::Online)]),
            now
        ));
        let (_, ids) = presence.take_request(now).unwrap();
        assert_eq!(ids, vec!["b".to_owned()]);
    }
}
