use std::time::{Duration, Instant};

use crate::mattermost::{ApiError, CustomStatus};

use super::batch::BatchCache;

pub const CUSTOM_STATUS_TTL: Duration = Duration::from_secs(60);
pub const CUSTOM_STATUS_RETRY_COOLDOWN: Duration = Duration::from_secs(10);
pub const MAX_CUSTOM_STATUS_ENTRIES: usize = 5_000;
pub const MAX_CUSTOM_STATUS_BATCH: usize = 100;

pub struct CustomStatusState {
    cache: BatchCache<Option<CustomStatus>>,
}

impl Default for CustomStatusState {
    fn default() -> Self {
        Self {
            cache: BatchCache::new(
                CUSTOM_STATUS_TTL,
                CUSTOM_STATUS_RETRY_COOLDOWN,
                MAX_CUSTOM_STATUS_BATCH,
                MAX_CUSTOM_STATUS_ENTRIES,
            ),
        }
    }
}

impl CustomStatusState {
    pub fn get(&self, user_id: &str) -> Option<&CustomStatus> {
        self.cache.get(user_id).and_then(Option::as_ref)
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
        result: &Result<Vec<(String, Option<CustomStatus>)>, ApiError>,
        now: Instant,
    ) -> bool {
        self.cache
            .complete_request(request_id, result, now, |_| None)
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
#[path = "../tests/state/custom_status.rs"]
mod tests;
