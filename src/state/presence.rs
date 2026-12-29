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
#[path = "../tests/state/presence.rs"]
mod tests;
