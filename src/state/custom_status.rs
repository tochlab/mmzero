use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::mattermost::{ApiError, CustomStatus};

pub const CUSTOM_STATUS_TTL: Duration = Duration::from_secs(60);
pub const CUSTOM_STATUS_RETRY_COOLDOWN: Duration = Duration::from_secs(10);
pub const MAX_CUSTOM_STATUS_ENTRIES: usize = 5_000;
pub const MAX_CUSTOM_STATUS_BATCH: usize = 100;

struct CustomStatusEntry {
    status: Option<CustomStatus>,
    fetched_at: Instant,
}

struct CustomStatusRequest {
    id: u64,
    user_ids: Vec<String>,
}

#[derive(Default)]
pub struct CustomStatusState {
    entries: HashMap<String, CustomStatusEntry>,
    order: VecDeque<String>,
    visible: HashSet<String>,
    in_flight: Option<CustomStatusRequest>,
    next_request_id: u64,
    retry_after: Option<Instant>,
    stale_before: Option<Instant>,
}

impl CustomStatusState {
    pub fn get(&self, user_id: &str) -> Option<&CustomStatus> {
        self.entries
            .get(user_id)
            .and_then(|entry| entry.status.as_ref())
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
                    now.duration_since(entry.fetched_at) >= CUSTOM_STATUS_TTL
                        || stale_before.is_some_and(|mark| entry.fetched_at < mark)
                })
            })
            .collect::<Vec<_>>();
        if user_ids.is_empty() {
            return None;
        }
        user_ids.sort_unstable();
        user_ids.truncate(MAX_CUSTOM_STATUS_BATCH);
        self.next_request_id = self.next_request_id.wrapping_add(1);
        let id = self.next_request_id;
        self.in_flight = Some(CustomStatusRequest {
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
        result: &Result<Vec<(String, Option<CustomStatus>)>, ApiError>,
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
                        self.insert(user_id, status.clone(), now);
                    }
                }
                for user_id in requested {
                    if !updated.contains(&user_id) {
                        self.insert(&user_id, None, now);
                    }
                }
            }
            Err(_) => {
                self.retry_after = Some(now + CUSTOM_STATUS_RETRY_COOLDOWN);
            }
        }
        true
    }

    pub(crate) fn apply_status(
        &mut self,
        user_id: &str,
        status: Option<CustomStatus>,
        now: Instant,
    ) {
        if user_id.is_empty() {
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

    fn insert(&mut self, user_id: &str, status: Option<CustomStatus>, now: Instant) {
        if let Some(entry) = self.entries.get_mut(user_id) {
            entry.status = status;
            entry.fetched_at = now;
            return;
        }
        while self.entries.len() >= MAX_CUSTOM_STATUS_ENTRIES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(user_id.to_owned());
        self.entries.insert(
            user_id.to_owned(),
            CustomStatusEntry {
                status,
                fetched_at: now,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(text: &str) -> Option<CustomStatus> {
        Some(CustomStatus {
            emoji: "palm_tree".to_owned(),
            text: text.to_owned(),
            expires_at: String::new(),
        })
    }

    #[test]
    fn visible_users_are_fetched_once_and_refreshed_after_the_ttl() {
        let now = Instant::now();
        let mut state = CustomStatusState::default();
        state.mark_visible("b");
        state.mark_visible("a");
        let (request_id, ids) = state.take_request(now).unwrap();
        assert_eq!(ids, vec!["a".to_owned(), "b".to_owned()]);
        assert!(state.take_request(now).is_none());

        let result = Ok(vec![
            ("a".to_owned(), status("On holiday")),
            ("b".to_owned(), None),
        ]);
        assert!(state.complete_request(request_id, &result, now));
        assert_eq!(state.get("a").unwrap().text, "On holiday");
        assert!(state.get("b").is_none());

        state.mark_visible("a");
        assert!(state.take_request(now).is_none());
        state.mark_visible("a");
        let (request_id, ids) = state.take_request(now + CUSTOM_STATUS_TTL).unwrap();
        assert_eq!(ids, vec!["a".to_owned()]);
        assert!(state.complete_request(request_id, &Ok(Vec::new()), now + CUSTOM_STATUS_TTL));
        assert!(state.get("a").is_none());
    }

    #[test]
    fn failed_request_waits_for_the_retry_cooldown() {
        let now = Instant::now();
        let mut state = CustomStatusState::default();
        state.mark_visible("a");
        let (request_id, _) = state.take_request(now).unwrap();
        let result: Result<Vec<(String, Option<CustomStatus>)>, ApiError> =
            Err(ApiError::Internal("failed".to_owned()));
        assert!(state.complete_request(request_id, &result, now));
        state.mark_visible("a");
        assert!(
            state
                .take_request(now + CUSTOM_STATUS_RETRY_COOLDOWN / 2)
                .is_none()
        );
        state.mark_visible("a");
        assert!(
            state
                .take_request(now + CUSTOM_STATUS_RETRY_COOLDOWN)
                .is_some()
        );
    }

    #[test]
    fn realtime_updates_and_reconnect_invalidation_keep_the_last_known_status() {
        let now = Instant::now();
        let mut state = CustomStatusState::default();
        state.apply_status("a", status("First"), now);
        assert_eq!(state.get("a").unwrap().text, "First");
        state.apply_status("a", status("Second"), now);
        assert_eq!(state.get("a").unwrap().text, "Second");
        state.apply_status("a", None, now);
        assert!(state.get("a").is_none());

        state.apply_status("b", status("Holiday"), now);
        state.invalidate(now + Duration::from_millis(1));
        state.mark_visible("b");
        assert!(state.take_request(now + Duration::from_millis(2)).is_some());
        assert_eq!(state.get("b").unwrap().text, "Holiday");
    }

    #[test]
    fn entries_are_bounded() {
        let now = Instant::now();
        let mut state = CustomStatusState::default();
        for index in 0..MAX_CUSTOM_STATUS_ENTRIES + 10 {
            state.apply_status(&format!("u{index}"), status("Busy"), now);
        }
        assert_eq!(state.entries.len(), MAX_CUSTOM_STATUS_ENTRIES);
        assert!(state.get("u0").is_none());
        assert_eq!(
            state
                .get(&format!("u{}", MAX_CUSTOM_STATUS_ENTRIES + 9))
                .unwrap()
                .text,
            "Busy"
        );
    }
}
