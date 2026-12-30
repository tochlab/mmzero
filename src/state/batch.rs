use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::mattermost::ApiError;

struct BatchEntry<V> {
    value: V,
    fetched_at: Instant,
}

struct BatchRequest {
    id: u64,
    user_ids: Vec<String>,
    started_at: Instant,
}

pub(super) struct BatchCache<V> {
    entries: HashMap<String, BatchEntry<V>>,
    order: VecDeque<String>,
    visible: HashSet<String>,
    in_flight: Option<BatchRequest>,
    next_request_id: u64,
    retry_after: Option<Instant>,
    stale_before: Option<Instant>,
    ttl: Duration,
    retry_cooldown: Duration,
    max_batch: usize,
    max_entries: usize,
}

impl<V> BatchCache<V> {
    pub(super) fn new(
        ttl: Duration,
        retry_cooldown: Duration,
        max_batch: usize,
        max_entries: usize,
    ) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            visible: HashSet::new(),
            in_flight: None,
            next_request_id: 0,
            retry_after: None,
            stale_before: None,
            ttl,
            retry_cooldown,
            max_batch,
            max_entries,
        }
    }

    pub(super) fn get(&self, user_id: &str) -> Option<&V> {
        self.entries.get(user_id).map(|entry| &entry.value)
    }

    pub(super) fn mark_visible(&mut self, user_id: &str) {
        if !user_id.is_empty() {
            self.visible.insert(user_id.to_owned());
        }
    }

    pub(super) fn discard_visible(&mut self) {
        self.visible.clear();
    }

    pub(super) fn take_request(&mut self, now: Instant) -> Option<(u64, Vec<String>)> {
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
        let visible = std::mem::take(&mut self.visible);
        let mut user_ids = visible
            .into_iter()
            .filter(|user_id| {
                self.entries.get(user_id).is_none_or(|entry| {
                    now.duration_since(entry.fetched_at) >= self.ttl
                        || stale_before.is_some_and(|mark| entry.fetched_at <= mark)
                })
            })
            .collect::<Vec<_>>();
        if user_ids.is_empty() {
            return None;
        }
        user_ids.sort_unstable();
        if user_ids.len() > self.max_batch {
            for user_id in user_ids.drain(self.max_batch..) {
                self.visible.insert(user_id);
            }
        }
        self.next_request_id = self.next_request_id.wrapping_add(1);
        let id = self.next_request_id;
        self.in_flight = Some(BatchRequest {
            id,
            user_ids: user_ids.clone(),
            started_at: now,
        });
        Some((id, user_ids))
    }

    pub(super) fn complete_request(
        &mut self,
        request_id: u64,
        result: &Result<Vec<(String, V)>, ApiError>,
        now: Instant,
        missing: impl Fn(Option<&V>) -> V,
    ) -> bool
    where
        V: Clone,
    {
        if self.in_flight.as_ref().map(|request| request.id) != Some(request_id) {
            return false;
        }
        let Some(request) = self.in_flight.take() else {
            return false;
        };
        match result {
            Ok(values) => {
                self.retry_after = None;
                let invalidated = self
                    .stale_before
                    .is_some_and(|mark| request.started_at <= mark);
                let fetched_at = if invalidated { request.started_at } else { now };
                let requested = request.user_ids.into_iter().collect::<HashSet<_>>();
                let mut updated = HashSet::new();
                for (user_id, value) in values {
                    if requested.contains(user_id) {
                        updated.insert(user_id.clone());
                        self.store_response(user_id, value.clone(), fetched_at, request.started_at);
                    }
                }
                for user_id in requested {
                    if !updated.contains(&user_id) {
                        let value = self
                            .entries
                            .get(&user_id)
                            .map(|entry| missing(Some(&entry.value)))
                            .unwrap_or_else(|| missing(None));
                        self.store_response(&user_id, value, fetched_at, request.started_at);
                    }
                }
            }
            Err(_) => {
                self.retry_after = Some(now + self.retry_cooldown);
            }
        }
        true
    }

    fn store_response(
        &mut self,
        user_id: &str,
        value: V,
        fetched_at: Instant,
        started_at: Instant,
    ) {
        if let Some(entry) = self.entries.get_mut(user_id) {
            if entry.fetched_at > started_at {
                return;
            }
            entry.value = value;
            entry.fetched_at = fetched_at;
            return;
        }
        self.insert_at(user_id, value, fetched_at);
    }

    pub(super) fn insert(&mut self, user_id: &str, value: V, now: Instant) {
        self.insert_at(user_id, value, now);
    }

    fn insert_at(&mut self, user_id: &str, value: V, at: Instant) {
        if let Some(entry) = self.entries.get_mut(user_id) {
            entry.value = value;
            entry.fetched_at = at;
            return;
        }
        while self.entries.len() >= self.max_entries {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.order.push_back(user_id.to_owned());
        self.entries.insert(
            user_id.to_owned(),
            BatchEntry {
                value,
                fetched_at: at,
            },
        );
    }

    pub(super) fn invalidate(&mut self, now: Instant) {
        self.stale_before = Some(now);
        self.retry_after = None;
    }

    pub(super) fn clear_pending(&mut self) {
        self.in_flight = None;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        self.retry_after = None;
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}
