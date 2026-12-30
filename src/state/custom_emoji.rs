use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::mattermost::{CUSTOM_EMOJI_CATALOG_LIMIT, CustomEmoji};

use super::load::LoadState;

const MAX_PENDING_LOOKUPS: usize = 32;
const MAX_FAILED_LOOKUPS: usize = 512;
const MAX_LOOKUP_NAME_CHARS: usize = 64;
const LOOKUP_RETRY_COOLDOWN: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct CustomEmojiState {
    pub load: LoadState,
    by_name: HashMap<String, CustomEmoji>,
    sorted: Vec<String>,
    catalog_truncated: bool,
    lookup_requests: RefCell<VecDeque<String>>,
    lookup_claimed: RefCell<HashSet<String>>,
    lookup_failed: RefCell<HashMap<String, Instant>>,
}

impl CustomEmojiState {
    pub fn begin_load(&mut self) -> Option<u64> {
        self.load.begin()
    }

    pub fn loaded(&mut self, generation: u64, emojis: Vec<CustomEmoji>) -> bool {
        if !self.load.accept(generation) {
            return false;
        }
        self.by_name.clear();
        for emoji in emojis {
            if emoji.name.is_empty() {
                continue;
            }
            self.by_name.insert(emoji.name.clone(), emoji);
        }
        self.sorted = self.by_name.keys().cloned().collect();
        self.sorted.sort_unstable();
        self.catalog_truncated = self.by_name.len() >= CUSTOM_EMOJI_CATALOG_LIMIT;
        self.lookup_requests.borrow_mut().clear();
        self.lookup_claimed.borrow_mut().clear();
        self.lookup_failed.borrow_mut().clear();
        true
    }

    pub fn failed(&mut self, generation: u64) -> bool {
        self.load.fail(generation)
    }

    pub fn add(&mut self, emoji: CustomEmoji) {
        if emoji.name.is_empty() {
            return;
        }
        let name = emoji.name.clone();
        self.lookup_claimed.borrow_mut().remove(&name);
        self.lookup_failed.borrow_mut().remove(&name);
        self.by_name.insert(name.clone(), emoji);
        if let Err(index) = self.sorted.binary_search(&name) {
            self.sorted.insert(index, name);
        }
    }

    pub fn get(&self, name: &str) -> Option<&CustomEmoji> {
        self.by_name.get(name)
    }

    pub fn get_or_request(&self, name: &str) -> Option<&CustomEmoji> {
        let name = name.trim_matches(':');
        if let Some(emoji) = self.by_name.get(name) {
            return Some(emoji);
        }
        self.request_lookup(name);
        None
    }

    pub(crate) fn take_lookup_requests(&mut self) -> Vec<String> {
        self.lookup_requests.borrow_mut().drain(..).collect()
    }

    #[cfg(test)]
    pub(crate) fn lookup_succeeded(&mut self, emoji: CustomEmoji) -> bool {
        let name = emoji.name.clone();
        self.lookup_succeeded_for(&name, emoji)
    }

    pub(crate) fn lookup_succeeded_for(&mut self, requested: &str, emoji: CustomEmoji) -> bool {
        self.lookup_claimed.borrow_mut().remove(requested);
        self.lookup_failed.borrow_mut().remove(requested);
        let valid = !emoji.name.is_empty();
        let name = emoji.name.clone();
        self.add(emoji);
        self.lookup_claimed.borrow_mut().remove(&name);
        valid
    }

    pub(crate) fn lookup_failed(&mut self, name: &str) {
        self.lookup_claimed.borrow_mut().remove(name);
        if self.by_name.contains_key(name) {
            return;
        }
        let mut failed = self.lookup_failed.borrow_mut();
        if failed.len() >= MAX_FAILED_LOOKUPS
            && let Some(stale) = failed
                .iter()
                .min_by_key(|(_, at)| **at)
                .map(|(name, _)| name.clone())
        {
            failed.remove(&stale);
        }
        failed.insert(name.to_owned(), Instant::now());
    }

    pub(crate) fn clear_pending_lookups(&mut self) {
        self.lookup_requests.borrow_mut().clear();
        self.lookup_claimed.borrow_mut().clear();
    }

    pub fn names(&self) -> &[String] {
        &self.sorted
    }

    pub fn len(&self) -> usize {
        self.sorted.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sorted.is_empty()
    }

    pub fn search(&self, query: &str) -> Vec<&str> {
        let query = query.trim().to_ascii_lowercase();
        if self.is_empty() {
            return Vec::new();
        }
        if query.is_empty() {
            return self.sorted.iter().map(String::as_str).collect();
        }
        self.sorted
            .iter()
            .filter(|name| name.contains(&query))
            .map(String::as_str)
            .collect()
    }

    fn request_lookup(&self, name: &str) {
        if !self.catalog_truncated && (self.load.loaded || self.load.loading) {
            return;
        }
        if !valid_lookup_name(name) || self.by_name.contains_key(name) {
            return;
        }
        {
            let mut failed = self.lookup_failed.borrow_mut();
            if failed
                .get(name)
                .is_some_and(|at| at.elapsed() < LOOKUP_RETRY_COOLDOWN)
            {
                return;
            }
            failed.remove(name);
        }
        let mut claimed = self.lookup_claimed.borrow_mut();
        if claimed.contains(name) {
            return;
        }
        let mut requests = self.lookup_requests.borrow_mut();
        if requests.len() >= MAX_PENDING_LOOKUPS {
            return;
        }
        claimed.insert(name.to_owned());
        requests.push_back(name.to_owned());
    }
}

fn valid_lookup_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_LOOKUP_NAME_CHARS
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

#[cfg(test)]
#[path = "../tests/state/custom_emoji.rs"]
mod tests;
