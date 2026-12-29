use std::time::{Duration, Instant};

use crate::mattermost::ApiError;

use super::batch::BatchCache;

pub(crate) const REACTOR_NAME_TTL: Duration = Duration::from_secs(3600);
pub(crate) const REACTOR_NAME_RETRY_COOLDOWN: Duration = Duration::from_secs(10);
pub(crate) const MAX_REACTOR_NAME_ENTRIES: usize = 5_000;
pub(crate) const MAX_REACTOR_NAME_BATCH: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactorNameStatus<'a> {
    Loading,
    Resolved(&'a str),
    Unavailable,
}

pub struct ReactorNamesState {
    cache: BatchCache<Option<String>>,
}

impl Default for ReactorNamesState {
    fn default() -> Self {
        Self {
            cache: BatchCache::new(
                REACTOR_NAME_TTL,
                REACTOR_NAME_RETRY_COOLDOWN,
                MAX_REACTOR_NAME_BATCH,
                MAX_REACTOR_NAME_ENTRIES,
            ),
        }
    }
}

impl ReactorNamesState {
    pub fn status(&self, user_id: &str) -> ReactorNameStatus<'_> {
        match self.cache.get(user_id) {
            Some(Some(name)) => ReactorNameStatus::Resolved(name.as_str()),
            Some(None) => ReactorNameStatus::Unavailable,
            None => ReactorNameStatus::Loading,
        }
    }

    pub fn mark_visible(&mut self, user_id: &str) {
        self.cache.mark_visible(user_id);
    }

    pub fn discard_visible(&mut self) {
        self.cache.discard_visible();
    }

    pub(crate) fn take_request(&mut self, now: Instant) -> Option<(u64, Vec<String>)> {
        self.cache.take_request(now)
    }

    pub(crate) fn complete_request(
        &mut self,
        request_id: u64,
        result: &Result<Vec<(String, Option<String>)>, ApiError>,
        now: Instant,
    ) -> bool {
        self.cache
            .complete_request(request_id, result, now, |_| None)
    }

    pub(crate) fn clear_pending(&mut self) {
        self.cache.clear_pending();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.cache.len()
    }
}

#[cfg(test)]
#[path = "../tests/state/reactor_names.rs"]
mod tests;
