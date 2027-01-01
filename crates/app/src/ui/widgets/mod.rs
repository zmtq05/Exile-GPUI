//! 창과 오버레이가 함께 쓰는 부품 목차. 새로 그리기 전에 여기 있는 것을 먼저 쓴다.
//!
//! - [`panel`]: 오버레이 껍데기(`overlay_panel`, `OverlayTitleBar`, `OverlayBody`, `OverlayFooter`),
//!   크기 측정(`measured_viewport`), 빈 상태, 구역 제목, 구분선
//! - [`scroll`]: 스크롤바가 붙은 스크롤 영역(`scroll_area`, `scroll_area_in_gutter`)
//! - [`modal`]: 배경 막과 가운데 카드(`modal_frame`, `modal_card`), ESC 표시(`with_esc_keycap`)
//! - [`popup`]: 다른 줄을 밀지 않고 뜨는 목록(`dropdown`, `popup`, `popup_panel`)
//! - [`controls`]: 버튼(`button`, `ButtonKind`), 탭, 칩, 목록 줄, 체크 칸, 키 모양
//! - [`settings`]: 설정 창의 28px 버튼, 토글, 스테퍼(`number_stepper`), 카드 줄, 슬라이더
//! - [`input`]: 글자 칸의 안내 글(`input_with_placeholder`)과 읽기 전용 모양(`read_only_field`)
//! - [`input_hint`]: 조작 안내 한 줄(`input_hint`). 키는 키캡, 마우스는 누르는 곳을 채운 그림
//! - [`typed_search`]: 포커스 없이 훅이 받은 글쇠로 채우는 검색칸
//! - [`notice`]: 경고·오류 띠(`warning_banner`, `settings_notice`, `settings_field_message`), 오버레이 메시지(`footer_line`), 레벨 표시(`level_label`)
//! - [`hold_confirm`]: 길게 눌러 확정하는 위험 버튼(`HoldConfirm`)
//! - [`clipboard`]: 복사하고 결과를 보이는 상태(`CopyFeedback`)
//! - [`rich_text`]: 한글 문장(`sentence`), 가이드 한 줄(`rich_line`), 줄바꿈 지우기(`single_line`)
//! - [`interaction`]: 누를 수 있는 것(`Pressable`)
//! - [`hover_hint`]: 툴팁(`HoverHint`, `Hinted`)
//! - [`checked_text`]: 끝맺음을 컴파일할 때 확인하는 문구(`empty_label!`, `overlay_line!`, `help_text!`)
//!
//! 색, 글자 크기, 여백, 기호는 [`super::theme`]에, 공용 문구는 `crate::copy`에 있다.

mod checked_text;
mod clipboard;
mod controls;
mod disabled;
mod hold_confirm;
mod hold_outline;
mod hover_hint;
mod icons;
mod input;
mod input_hint;
mod interaction;
mod key_hold;
mod modal;
mod notice;
mod panel;
mod popup;
mod rich_text;
mod scroll;
mod section_icon;
mod settings;
mod tab_stop;
mod typed_search;

pub use controls::*;
pub use hold_confirm::*;
pub use interaction::Pressable;
pub use panel::*;

pub(crate) use checked_text::*;
pub(crate) use clipboard::*;
pub(crate) use disabled::{Disable, dimmed};
pub(crate) use hover_hint::*;
pub(crate) use icons::*;
pub(crate) use input::*;
pub(crate) use input_hint::*;
pub(crate) use key_hold::KeyHolds;
pub(crate) use modal::*;
pub(crate) use notice::*;
pub(crate) use popup::*;
pub(crate) use rich_text::*;
pub(crate) use scroll::*;
pub(crate) use section_icon::section_icon;
pub(crate) use settings::*;
pub(crate) use tab_stop::*;
pub(crate) use typed_search::{SearchChange, SearchInput, typed_search};

#[cfg(test)]
mod keep_all_tests;
