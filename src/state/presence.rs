use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::mattermost::{ApiError, PresenceStatus};

pub const PRESENCE_TTL: Duration = Duration::from_secs(60);
pub const PRESENCE_RETRY_COOLDOWN: Duration = Duration::from_secs(10);
pub const MAX_PRESENCE_ENTRIES: usize = 5_000;
pub const MAX_PRESENCE_BATCH: usize = 200;

struct PresenceEntry {
    status: PresenceStatus,
    fetched_at: Instant,
}

struct PresenceRequest {
    id: u64,
    user_ids: Vec<String>,
}

#[derive(Default)]
pub struct PresenceState {
    entries: HashMap<String, PresenceEntry>,
    order: VecDeque<String>,
    visible: HashSet<String>,
    in_flight: Option<PresenceRequest>,
    next_request_id: u64,
    retry_after: Option<Instant>,
    stale_before: Option<Instant>,
}

impl PresenceState {
    pub fn status(&self, user_id: &str) -> Option<PresenceStatus> {
        self.entries.get(user_id).map(|entry| entry.status)
    }

    pub fn mark_visible(&mut self, user_id: &str) {
        if !user_id.is_empty() {
            self.visible.insert(user_id.to_owned());
        }
    }

    pub(crate) fn take_request(&mut self, now: Instant) -> Option<(u64, Vec<String>)> {
        let visible = std::mem::take(&mut self.visible);
        if self.in_flight.is_some() {
            return None;
        }
        if self
            .retry_after
            .is_some_and(|retry_after| now < retry_after)
        {
            return None;
        }
        let stale_before = self.stale_before;
        let mut user_ids = visible
            .into_iter()
            .filter(|user_id| {
                self.entries.get(user_id).is_none_or(|entry| {
                    now.duration_since(entry.fetched_at) >= PRESENCE_TTL
                        || stale_before.is_some_and(|mark| entry.fetched_at < mark)
                })
            })
            .collect::<Vec<_>>();
        if user_ids.is_empty() {
            return None;
        }
        user_ids.sort_unstable();
        user_ids.truncate(MAX_PRESENCE_BATCH);
        self.next_request_id = self.next_request_id.wrapping_add(1);
        let id = self.next_request_id;
        self.in_flight = Some(PresenceRequest {
            id,
            user_ids: user_ids.clone(),
        });
        Some((id, user_ids))
    }

    pub(crate) fn discard_visible(&mut self) {
        self.visible.clear();
    }

    pub(crate) fn complete_request(
        &mut self,
        request_id: u64,
        result: &Result<Vec<(String, PresenceStatus)>, ApiError>,
        now: Instant,
    ) -> bool {
        if self.in_flight.as_ref().map(|request| request.id) != Some(request_id) {
            return false;
        }
        let Some(request) = self.in_flight.take() else {
            return false;
        };
        match result {
            Ok(statuses) => {
                self.retry_after = None;
                let requested = request.user_ids.into_iter().collect::<HashSet<_>>();
                let mut updated = HashSet::new();
                for (user_id, status) in statuses {
                    if requested.contains(user_id) {
                        updated.insert(user_id.clone());
                        self.insert(user_id, *status, now);
                    }
                }
                for user_id in requested {
                    if !updated.contains(&user_id) {
                        let status = self
                            .entries
                            .get(&user_id)
                            .map(|entry| entry.status)
                            .unwrap_or(PresenceStatus::Offline);
                        self.insert(&user_id, status, now);
                    }
                }
            }
            Err(_) => {
                self.retry_after = Some(now + PRESENCE_RETRY_COOLDOWN);
            }
        }
        true
    }

    pub(crate) fn apply_status(&mut self, user_id: &str, status: PresenceStatus, now: Instant) {
        if user_id.is_empty() || status == PresenceStatus::Unknown {
            return;
        }
        self.insert(user_id, status, now);
    }

    pub(crate) fn invalidate(&mut self, now: Instant) {
        self.stale_before = Some(now);
        self.retry_after = None;
    }

    pub(crate) fn clear_pending(&mut self) {
        self.in_flight = None;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        self.retry_after = None;
    }

    fn insert(&mut self, user_id: &str, status: PresenceStatus, now: Instant) {
        if let Some(entry) = self.entries.get_mut(user_id) {
            entry.status = status;
            entry.fetched_at = now;
            return;
        }
        while self.entries.len() >= MAX_PRESENCE_ENTRIES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(user_id.to_owned());
        self.entries.insert(
            user_id.to_owned(),
            PresenceEntry {
                status,
                fetched_at: now,
            },
        );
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
        assert_eq!(presence.entries.len(), MAX_PRESENCE_ENTRIES);
        assert_eq!(presence.status("u0"), None);
        assert_eq!(
            presence.status(&format!("u{}", MAX_PRESENCE_ENTRIES + 9)),
            Some(PresenceStatus::Online)
        );
    }
}
