//! 감지 없는 검색 메뉴 분기와 최신 붙여넣기 세션을 관리한다.
use crate::{
    paste::{PasteOutcome, PasteRequest, WheelSession},
    session::UiNotice,
};
use exile_core::{
    input::{Action, ActionKey, ActionPhase},
    search_strings::{Cursor, DEFAULT_SEARCH_STRINGS_TOML, SearchStrings, UNIVERSAL_ID},
};
use std::{cell::Cell, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuRequest {
    Universal,
    All,
}
#[derive(Default)]
pub struct MenuState {
    pub open: Option<MenuRequest>,
}
pub enum MenuEffect {
    None,
    Open(MenuRequest),
    Close,
    PasteNow { list_id: String, entry_index: usize },
    Notice(UiNotice),
}

/// 전경 상실 전의 입력이 복귀 뒤 새 붙여넣기로 되살아나지 않게 구별한다.
#[derive(Default)]
pub struct ForegroundEpoch(Cell<u64>);

impl ForegroundEpoch {
    pub fn current(&self) -> u64 {
        self.0.get()
    }

    pub fn foreground(&self, on: bool) {
        if !on {
            self.0.set(self.current().wrapping_add(1));
        }
    }

    pub fn accepts(&self, generation: u64) -> bool {
        generation == self.current()
    }

    pub fn on_action(
        &self,
        generation: u64,
        state: &mut MenuState,
        action: Action,
        search: &SearchStrings,
    ) -> MenuEffect {
        if !self.accepts(generation) {
            return MenuEffect::None;
        }
        on_action(state, action, search)
    }
}

pub fn on_action(state: &mut MenuState, action: Action, search: &SearchStrings) -> MenuEffect {
    if action.phase != ActionPhase::Press {
        return MenuEffect::None;
    }
    let request = match action.key {
        ActionKey::Universal => MenuRequest::Universal,
        ActionKey::Omni => MenuRequest::All,
        _ => return MenuEffect::None,
    };
    if state.open.as_ref() == Some(&request) {
        state.open = None;
        return MenuEffect::Close;
    }
    state.open = None;
    match request {
        MenuRequest::Universal => {
            let Some(list) = search
                .universal()
                .filter(|l| l.entries.iter().any(|e| e.enabled()))
            else {
                return MenuEffect::Notice(UiNotice { key: "universal".into(), text: "범용 목록이 없습니다. search_strings.toml에 id = \"universal\" 목록을 만드세요".into() });
            };
            if list.entries.len() == 1 {
                return MenuEffect::PasteNow {
                    list_id: UNIVERSAL_ID.into(),
                    entry_index: 0,
                };
            }
        }
        MenuRequest::All => {
            if !search
                .lists
                .iter()
                .any(|l| l.entries.iter().any(|e| e.enabled()))
            {
                return MenuEffect::Notice(UiNotice {
                    key: "search_empty".into(),
                    text: "search_strings.toml에 검색 문자열이 없습니다".into(),
                });
            }
        }
    }
    state.open = Some(request.clone());
    MenuEffect::Open(request)
}

pub fn load_search_strings(path: &Path) -> (SearchStrings, Option<UiNotice>) {
    let parsed = (|| {
        if !path.exists() {
            std::fs::write(path, DEFAULT_SEARCH_STRINGS_TOML)
                .map_err(|e| format!("{}:1: {e}", path.display()))?;
            log::info!("search_strings: 기본 파일 생성");
        }
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("{}:1: {e}", path.display()))?;
        SearchStrings::parse(path, &text)
            .map_err(|d| format!("{}:{}: {}", d.file.display(), d.line, d.message))
    })();
    match parsed {
        Ok(search) => (search, None),
        Err(error) => {
            // 진단에는 사용자 원문을 싣지 않는다.
            log::warn!("search_strings: 읽기 또는 검사 실패, 원본 보존, 기본값과 알림 사용");
            (
                SearchStrings::parse(path, DEFAULT_SEARCH_STRINGS_TOML).expect("내장 검색 목록"),
                Some(UiNotice {
                    key: "search_strings".into(),
                    text: format!("{error}\n내장 기본값을 씁니다"),
                }),
            )
        }
    }
}

struct Pending {
    id: u64,
    list_id: String,
    entry_index: usize,
    cursor: Cursor,
}
#[derive(Default)]
pub struct PasteState {
    next_id: u64,
    pending: Option<Pending>,
    pub wheel: Option<WheelSession>,
}
impl PasteState {
    pub fn pending_id(&self) -> Option<u64> {
        self.pending.as_ref().map(|p| p.id)
    }
    pub fn clear(&mut self) {
        self.pending = None;
        self.wheel = None;
    }
    pub fn pick(
        &mut self,
        search: &SearchStrings,
        list_id: &str,
        entry_index: usize,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        let entry = &search
            .lists
            .iter()
            .find(|l| l.id == list_id)?
            .entries
            .get(entry_index)?;
        if !entry.enabled() {
            return None;
        }
        Some(self.request(
            search,
            list_id,
            entry_index,
            entry.first(),
            entry.render(entry.first()),
        ))
    }
    fn request(
        &mut self,
        search: &SearchStrings,
        list_id: &str,
        entry_index: usize,
        cursor: Cursor,
        text: Result<String, exile_core::search_strings::TooLong>,
    ) -> Result<PasteRequest, UiNotice> {
        let list = search
            .lists
            .iter()
            .find(|l| l.id == list_id)
            .expect("선택한 목록");
        let entry = &list.entries[entry_index];
        let text = text.map_err(|e| UiNotice {
            key: "paste".into(),
            text: format!(
                "{}/{}: 250자를 넘습니다({}자)",
                list.name, entry.name, e.chars
            ),
        })?;
        self.next_id += 1;
        self.pending = Some(Pending {
            id: self.next_id,
            list_id: list_id.into(),
            entry_index,
            cursor,
        });
        Ok(PasteRequest {
            id: self.next_id,
            text,
            label: format!("{}/{}", list.name, entry.name),
        })
    }
    pub fn step(
        &mut self,
        search: &SearchStrings,
        up: bool,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        let wheel = self.wheel.as_mut()?;
        let entry =
            &search.lists.iter().find(|l| l.id == wheel.list_id)?.entries[wheel.entry_index];
        let text = wheel.step(entry, up)?;
        let (id, index, cursor) = (wheel.list_id.clone(), wheel.entry_index, wheel.cursor);
        Some(self.request(search, &id, index, cursor, text))
    }
    pub fn outcome(&mut self, outcome: PasteOutcome, search: &SearchStrings) -> Option<UiNotice> {
        let id = match &outcome {
            PasteOutcome::Done { id, .. }
            | PasteOutcome::ModifiersHeld { id }
            | PasteOutcome::Cancelled { id }
            | PasteOutcome::Failed { id, .. } => *id,
        };
        if self.pending_id() != Some(id) {
            return None;
        }
        let pending = self.pending.take().expect("최신 요청");
        match outcome {
            PasteOutcome::Done { .. } => {
                let entry = &search
                    .lists
                    .iter()
                    .find(|l| l.id == pending.list_id)?
                    .entries[pending.entry_index];
                if !entry.scrollable() {
                    return None;
                }
                let text = format!("{} {}", entry.name, entry.position_label(pending.cursor));
                if self.wheel.is_none() {
                    self.wheel = Some(WheelSession {
                        list_id: pending.list_id,
                        entry_index: pending.entry_index,
                        cursor: pending.cursor,
                    });
                }
                Some(UiNotice {
                    key: "wheel".into(),
                    text,
                })
            }
            PasteOutcome::ModifiersHeld { .. } => Some(UiNotice {
                key: "paste".into(),
                text: "수정키가 눌려 있어 붙여넣지 않았습니다".into(),
            }),
            PasteOutcome::Failed { error, .. } => Some(UiNotice {
                key: "paste".into(),
                text: format!("붙여넣기 실패: {error}"),
            }),
            PasteOutcome::Cancelled { .. } => None,
        }
    }
}
