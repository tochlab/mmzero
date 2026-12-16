#[derive(Default)]
pub struct LoadState {
    pub loaded: bool,
    pub loading: bool,
    pub generation: u64,
}

impl LoadState {
    pub fn begin(&mut self) -> Option<u64> {
        if self.loading {
            return None;
        }
        self.loading = true;
        self.generation = self.generation.wrapping_add(1);
        Some(self.generation)
    }

    pub fn accept(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        self.loading = false;
        self.loaded = true;
        true
    }

    pub fn fail(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        self.loading = false;
        true
    }

    pub fn clear_pending(&mut self) {
        self.loading = false;
        self.generation = self.generation.wrapping_add(1);
    }
}
