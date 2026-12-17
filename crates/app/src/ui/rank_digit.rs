use std::sync::atomic::{AtomicU64, Ordering};

use crate::presets::PresetChip;

// The hook echoes a 60-bit generation sampled at key-down. Reserve 10xx... for
// rank targets, away from purchase IDs and the fixed layout/sheet generations.
const FIRST: u64 = 1 << 59;
const END: u64 = FIRST + (1 << 58);
static NEXT: AtomicU64 = AtomicU64::new(FIRST);

pub(crate) fn is_rank_digit(id: u64) -> bool {
    (FIRST..END).contains(&id)
}

/// A generation identifies exactly one hover, even across window reopenings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RankDigit<T> {
    pub id: u64,
    pub target: T,
    preset: String,
    revision: u64,
}

impl<T: Copy + Eq> RankDigit<T> {
    pub fn new(target: T, chips: &[PresetChip], revision: u64) -> Option<Self> {
        let preset = chips.iter().find(|chip| chip.active)?.id.clone();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        assert!(is_rank_digit(id));
        Some(Self {
            id,
            target,
            preset,
            revision,
        })
    }

    pub fn resolve(&self, id: u64, hover: Option<T>, preset: &str, revision: u64) -> Option<T> {
        (self.id == id
            && hover == Some(self.target)
            && self.preset == preset
            && self.revision == revision)
            .then_some(self.target)
    }
}
