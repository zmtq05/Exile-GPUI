//! Pick the data-pack icons for a guide line without changing its text.

use super::{Icon, Piece, Step};
use crate::ids::TypedRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineIcon {
    Quest,
    Waypoint,
    Portal,
    Town,
    AreaMove,
    Kill,
    Trial,
    Buy,
    Crafting,
    Dir0,
    Dir1,
    Dir2,
    Dir3,
    Dir4,
    Dir5,
    Dir6,
    Dir7,
}

impl LineIcon {
    pub fn pack_path(self) -> &'static str {
        match self {
            Self::Quest => "icons/quest.png",
            Self::Waypoint => "icons/waypoint.png",
            Self::Portal => "icons/portal.png",
            Self::Town => "icons/town.png",
            Self::AreaMove => "icons/area_move.png",
            Self::Kill => "icons/kill.png",
            Self::Trial => "icons/trial.png",
            Self::Buy => "icons/buy.png",
            Self::Crafting => "icons/crafting.png",
            Self::Dir0 => "icons/dir_0.png",
            Self::Dir1 => "icons/dir_1.png",
            Self::Dir2 => "icons/dir_2.png",
            Self::Dir3 => "icons/dir_3.png",
            Self::Dir4 => "icons/dir_4.png",
            Self::Dir5 => "icons/dir_5.png",
            Self::Dir6 => "icons/dir_6.png",
            Self::Dir7 => "icons/dir_7.png",
        }
    }
}

impl From<Icon> for LineIcon {
    fn from(icon: Icon) -> Self {
        match icon {
            Icon::Waypoint => Self::Waypoint,
            Icon::Portal => Self::Portal,
            Icon::Town | Icon::Logout => Self::Town,
            Icon::Quest => Self::Quest,
            Icon::Trial => Self::Trial,
            Icon::Crafting => Self::Crafting,
            Icon::Dir0 => Self::Dir0,
            Icon::Dir1 => Self::Dir1,
            Icon::Dir2 => Self::Dir2,
            Icon::Dir3 => Self::Dir3,
            Icon::Dir4 => Self::Dir4,
            Icon::Dir5 => Self::Dir5,
            Icon::Dir6 => Self::Dir6,
            Icon::Dir7 => Self::Dir7,
        }
    }
}

/// Prefer the authored icons; otherwise consider only the first placeholder.
pub fn line_icons(step: &Step, pieces: &[Piece]) -> Vec<LineIcon> {
    if !step.icons.is_empty() {
        return step.icons.iter().copied().map(LineIcon::from).collect();
    }
    let first = pieces.iter().find_map(|piece| match piece {
        Piece::Slot { name, .. } => Some(name),
        Piece::Text(_) => None,
    });
    let reference = first
        .and_then(|name| step.refs.get(name))
        .and_then(|reference| TypedRef::parse(reference).ok());
    match reference {
        Some(TypedRef::Monster(_)) => vec![LineIcon::Kill],
        Some(TypedRef::Quest(_)) => vec![LineIcon::Quest],
        Some(TypedRef::Area(_))
            if matches!(pieces, [Piece::Text(prefix), Piece::Slot { .. }, ..] if prefix == "➞ ") =>
        {
            vec![LineIcon::AreaMove]
        }
        _ => Vec::new(),
    }
}
