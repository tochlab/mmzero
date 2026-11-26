use crate::mattermost::RecentEmoji;

use super::load::LoadState;

pub const MAX_STORED_RECENT_EMOJI: usize = 27;

#[derive(Default)]
pub struct RecentEmojiState {
    pub load: LoadState,
    pub dirty: bool,
    entries: Vec<RecentEmoji>,
}

impl RecentEmojiState {
    pub fn begin_load(&mut self) -> Option<u64> {
        self.load.begin()
    }

    pub fn loaded(&mut self, generation: u64, incoming: Vec<RecentEmoji>) -> bool {
        if !self.load.accept(generation) {
            return false;
        }
        let mut entries = sanitize(incoming);
        if self.dirty {
            for local in &self.entries {
                match entries.iter_mut().find(|entry| entry.name == local.name) {
                    Some(existing) => {
                        existing.usage_count = existing.usage_count.max(local.usage_count);
                    }
                    None => entries.push(local.clone()),
                }
            }
        }
        normalize(&mut entries);
        self.entries = entries;
        true
    }

    pub fn failed(&mut self, generation: u64) -> bool {
        self.load.fail(generation)
    }

    pub fn increment(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let previous = self
            .entries
            .iter()
            .position(|entry| entry.name == name)
            .map(|index| self.entries.remove(index).usage_count)
            .unwrap_or(0);
        self.entries.push(RecentEmoji {
            name: name.to_owned(),
            usage_count: previous.saturating_add(1),
        });
        normalize(&mut self.entries);
        self.dirty = true;
        true
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn popular(&self, limit: usize) -> Vec<&str> {
        self.entries
            .iter()
            .rev()
            .take(limit)
            .map(|entry| entry.name.as_str())
            .collect()
    }

    pub fn value(&self) -> String {
        serde_json::to_string(&self.entries).unwrap_or_else(|_| "[]".to_owned())
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

fn sanitize(incoming: Vec<RecentEmoji>) -> Vec<RecentEmoji> {
    let mut entries: Vec<RecentEmoji> = Vec::new();
    for entry in incoming {
        let name = entry.name.trim().to_owned();
        if name.is_empty() {
            continue;
        }
        let usage_count = entry.usage_count.max(0);
        match entries.iter_mut().find(|existing| existing.name == name) {
            Some(existing) => existing.usage_count = existing.usage_count.max(usage_count),
            None => entries.push(RecentEmoji { name, usage_count }),
        }
    }
    entries
}

fn normalize(entries: &mut Vec<RecentEmoji>) {
    entries.retain(|entry| !entry.name.trim().is_empty());
    entries.sort_by_key(|entry| entry.usage_count);
    if entries.len() > MAX_STORED_RECENT_EMOJI {
        let excess = entries.len() - MAX_STORED_RECENT_EMOJI;
        entries.drain(..excess);
    }
}
