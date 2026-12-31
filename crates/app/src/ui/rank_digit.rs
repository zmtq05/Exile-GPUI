use crate::presets::PresetChip;

/// A generation identifies exactly one hover, even across window reopenings.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RankDigit<T> {
    id: u64,
    target: T,
    preset: String,
    revision: u64,
}

pub(crate) struct RankHover<T> {
    pub hovered: Option<T>,
    digit: Option<RankDigit<T>>,
}

impl<T: Copy + Eq> RankHover<T> {
    pub fn new() -> Self {
        Self {
            hovered: None,
            digit: None,
        }
    }

    pub fn hover(&mut self, target: T, hovered: bool) -> bool {
        if !hovered && self.hovered != Some(target) {
            return false;
        }
        self.hovered = hovered.then_some(target);
        true
    }

    pub fn release(&mut self) -> bool {
        self.digit.take().is_some()
    }

    pub fn sync(&mut self, window_hovered: bool, chips: &[PresetChip], revision: u64) -> bool {
        let target = self.hovered.filter(|_| window_hovered);
        if self.digit.as_ref().map(|digit| digit.target) == target {
            return false;
        }
        self.digit = target.and_then(|target| {
            let preset = chips.iter().find(|chip| chip.active)?.id.clone();
            Some(RankDigit {
                id: super::next_digit_id(),
                target,
                preset,
                revision,
            })
        });
        true
    }

    pub fn id(&self) -> Option<u64> {
        self.digit.as_ref().map(|digit| digit.id)
    }

    pub fn resolve(&self, id: u64, hover: Option<T>, preset: &str, revision: u64) -> Option<T> {
        let digit = self.digit.as_ref()?;
        (digit.id == id
            && hover == Some(digit.target)
            && digit.preset == preset
            && digit.revision == revision)
            .then_some(digit.target)
    }
}
