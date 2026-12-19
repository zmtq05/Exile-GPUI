use serde::Deserialize;

use super::validate;

macro_rules! overlay_kinds {
    ($($kind:ident => $key:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum OverlayKind {
            $($kind,)+
        }

        impl OverlayKind {
            pub const ALL: [Self; 15] = [$(Self::$kind,)+];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$kind => stringify!($key),)+
                }
            }
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct OverlayOpacities {
            $(
                #[serde(deserialize_with = "validate::overlay_override")]
                $key: u8,
            )+
        }

        impl OverlayOpacities {
            pub fn get(&self, kind: OverlayKind) -> Option<u8> {
                let value = match kind {
                    $(OverlayKind::$kind => self.$key,)+
                };
                (value != 0).then_some(value)
            }

            pub fn set(&mut self, kind: OverlayKind, value: Option<u8>) {
                let value = value.unwrap_or_default();
                match kind {
                    $(OverlayKind::$kind => self.$key = value,)+
                }
            }
        }
    };
}

overlay_kinds! {
    Guide => guide,
    PobNotes => pob_notes,
    Notepad => notepad,
    Search => search,
    ItemMenu => item_menu,
    CheatSheet => cheat_sheet,
    Anoints => anoints,
    MapInfo => map_info,
    MapTracker => map_tracker,
    Lab => lab,
    EssenceTable => essence_table,
    GemCut => gem_cut,
    Acquire => acquire,
    Notices => notices,
    PriceCheck => price_check,
}
