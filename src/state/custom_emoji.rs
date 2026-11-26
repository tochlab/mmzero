use std::collections::HashMap;

use crate::mattermost::CustomEmoji;

use super::load::LoadState;

#[derive(Default)]
pub struct CustomEmojiState {
    pub load: LoadState,
    by_name: HashMap<String, CustomEmoji>,
    sorted: Vec<String>,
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
        self.by_name.insert(name.clone(), emoji);
        if let Err(index) = self.sorted.binary_search(&name) {
            self.sorted.insert(index, name);
        }
    }

    pub fn get(&self, name: &str) -> Option<&CustomEmoji> {
        self.by_name.get(name)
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
}
