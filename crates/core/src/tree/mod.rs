pub mod data;
pub mod layout;
pub mod points;
pub mod sets;
pub mod stage;
pub mod version;

pub const ASCENDANCY_COUNT: usize = 4;
pub const ASCENDANCY_NUMBERS: std::ops::RangeInclusive<u8> = 1..=ASCENDANCY_COUNT as u8;

pub fn ascendancy_index(number: u8) -> Option<usize> {
    ASCENDANCY_NUMBERS
        .contains(&number)
        .then(|| usize::from(number - 1))
}
