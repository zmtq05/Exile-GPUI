use serde::Deserialize;

use super::validate;

macro_rules! overlay_overrides {
    (
        $(#[$doc:meta])*
        $name:ident, $validate:literal,
        [$($kind:ident => $key:ident),+],
        [$($unsupported:ident),*]
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $(
                #[serde(deserialize_with = $validate)]
                $key: u8,
            )+
        }

        impl $name {
            /// 개별 값을 가질 수 있는 오버레이.
            pub const KINDS: &[OverlayKind] = &[$(OverlayKind::$kind,)+];

            pub fn get(&self, kind: OverlayKind) -> Option<u8> {
                let value = match kind {
                    $(OverlayKind::$kind => self.$key,)+
                    $(OverlayKind::$unsupported => 0,)*
                };
                (value != 0).then_some(value)
            }

            pub fn set(&mut self, kind: OverlayKind, value: Option<u8>) {
                let value = value.unwrap_or_default();
                match kind {
                    $(OverlayKind::$kind => self.$key = value,)+
                    $(OverlayKind::$unsupported => {})*
                }
            }
        }
    };
}

macro_rules! overlay_kinds {
    (
        $($kind:ident => $key:ident),+;
        own_font_size: $($own:ident => $own_key:ident),+ $(,)?
    ) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum OverlayKind {
            $($kind,)+
            $($own,)+
        }

        impl OverlayKind {
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$kind => stringify!($key),)+
                    $(Self::$own => stringify!($own_key),)+
                }
            }
        }

        overlay_overrides!(
            OverlayOpacities, "validate::overlay_override",
            [$($kind => $key,)+ $($own => $own_key),+],
            []
        );

        overlay_overrides!(
            /// 시세 창은 룬 닌자·창고 시세 설정의 글자 크기를 쓰므로 빠진다.
            OverlayFontSizes, "validate::font_size_override",
            [$($kind => $key),+],
            [$($own),+]
        );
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
    Notices => notices;
    own_font_size: PriceCheck => price_check,
}
