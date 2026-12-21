use crate::presets::PresetChip;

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
        let id = super::next_digit_id();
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
