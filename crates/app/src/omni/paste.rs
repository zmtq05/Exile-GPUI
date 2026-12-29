use std::{rc::Rc, sync::Arc};

use exile_core::{
    regex::vendor_regex,
    search_strings::{Cursor, Entry, EntryBody, SearchStrings, TooLong},
};

use crate::{
    paste::{PasteOutcome, PasteRequest, PasteSelection, WheelSession, wheel_epoch_ended},
    session::{NoticeLevel, Session, UiNotice},
};

use super::{PasteState, Pending, Purchase, PurchaseRow};

const LILLY_HIDEOUT: &str = "Metadata/NPC/Epilogue/LillyHideout";

impl Purchase {
    /// Rows start checked and are marked acquired once the popup shows. Act 1
    /// vendors are skipped because the first gems there are often not bought.
    /// The hideout Lilly list is the whole build and often spans several regex
    /// pages, so its rows stay unchecked until the player ticks what they bought.
    pub fn auto_acquire(&self) -> bool {
        !self.lilly && self.act > 1
    }

    fn current(&self, session: &Session) -> bool {
        self.slot_generation == session.view_generation()
            && self.area_generation == session.area_generation()
    }
}

/// Proof of a non-activating show that completed while the game was in front.
pub struct ShownPurchase(u64);

impl ShownPurchase {
    pub fn present(
        generation: u64,
        foreground: impl Fn() -> bool,
        mut set_visible: impl FnMut(bool) -> bool,
    ) -> Option<Self> {
        if !foreground() || !set_visible(true) {
            return None;
        }
        if foreground() {
            Some(Self(generation))
        } else {
            set_visible(false);
            None
        }
    }
}

/// 화면에는 보이지만 아직 훅이 모르는 획득함. 자동 획득은 계획을 다시 세우느라 늦으므로,
/// 그사이 누른 숫자가 게임으로 가지 않게 알린 뒤에만 획득을 처리할 수 있다.
#[must_use]
pub struct UnpublishedPurchase(ShownPurchase);

impl From<ShownPurchase> for UnpublishedPurchase {
    fn from(shown: ShownPurchase) -> Self {
        Self(shown)
    }
}

impl UnpublishedPurchase {
    pub fn publish(self, publish: impl FnOnce()) -> ShownPurchase {
        publish();
        self.0
    }
}

impl PasteState {
    pub fn purchase(&mut self, session: &Session) -> Result<PasteRequest, Option<UiNotice>> {
        self.clear();
        if !session.guide_enabled() || session.guide_paused() {
            return Err(None);
        }
        self.view_generation = session.view_generation();
        // In the hideout Lilly Roth sells every gem, so the whole build is one list.
        let lilly = session.in_hideout();
        let empty = || {
            UiNotice::new(
                "vendor-empty",
                if lilly {
                    "릴리에게 살 젬이 없습니다"
                } else {
                    "이 막에서 살 젬이 없습니다"
                },
                NoticeLevel::Info,
            )
        };
        let plan = session.active_plan().ok_or_else(empty)?;
        let pack = session.pack();
        let act = session.purchase_act();
        let targets = session.purchase_targets();
        let patterns = vendor_regex(&targets, pack)
            .map_err(|e| UiNotice::new("vendor-regex", e.to_string(), NoticeLevel::Error))?;
        let label = if lilly {
            let name = pack
                .names
                .npcs
                .get(&exile_core::ids::NpcId::from(LILLY_HIDEOUT))
                .map_or("릴리", |name| name.ko.as_str());
            format!("은신처 {name} 정규식")
        } else {
            format!("{act}막 상인 정규식")
        };
        let request = self.pick_generated(label, patterns).ok_or_else(empty)??;
        self.purchase_area = Some(session.area_generation());
        let mut rows: Vec<_> = targets
            .into_iter()
            .map(|gem| PurchaseRow {
                original_act: plan.gems[&gem]
                    .selected
                    .as_ref()
                    .or_else(|| plan.gems[&gem].candidates.first())
                    .map_or(act, |candidate| candidate.act),
                gem,
            })
            .collect();
        if !lilly {
            rows.sort_unstable_by(|a, b| {
                (a.original_act != act, &a.gem).cmp(&(b.original_act != act, &b.gem))
            });
        }
        self.pending.back_mut().expect("generated request").purchase = Some(Rc::new(Purchase {
            generation: request.id,
            slot_generation: session.view_generation(),
            area_generation: session.area_generation(),
            act,
            lilly,
            rows,
        }));
        Ok(request)
    }

    pub(crate) fn ready_purchase(
        &self,
        outcome: &PasteOutcome,
        session: &Session,
        foreground: bool,
    ) -> Option<&Rc<Purchase>> {
        let pending = self.pending.back()?;
        let purchase = pending.purchase.as_ref()?;
        (foreground
            && matches!(outcome, PasteOutcome::Done{id,..} if *id == pending.id)
            && purchase.current(session))
        .then_some(purchase)
    }

    pub fn complete(
        &mut self,
        outcome: PasteOutcome,
        session: &Session,
        foreground: bool,
    ) -> Option<UiNotice> {
        if outcome.is_copy() {
            return None;
        }
        let id = outcome.id()?;
        let pending = self.pending.iter().find(|pending| pending.id == id)?;
        if !foreground
            || self.view_generation != session.view_generation()
            || pending
                .purchase
                .as_ref()
                .is_some_and(|p| !p.current(session))
        {
            self.clear();
            return None;
        }
        let purchase = self.ready_purchase(&outcome, session, foreground).cloned();
        let wheel_notice = self.outcome_in_context(outcome, session.search_context());
        if let Some(purchase) = purchase {
            self.popup = Some(purchase);
        }
        wheel_notice
    }

    /// Native presentation, not successful paste or hidden window creation, confirms a purchase.
    pub fn popup_shown(
        &mut self,
        session: &mut Session,
        ShownPurchase(generation): ShownPurchase,
    ) -> Result<bool, UiNotice> {
        let Some(purchase) = self
            .popup
            .as_ref()
            .filter(|p| p.generation == generation && p.current(session))
        else {
            return Ok(false);
        };
        if self.shown_purchase == Some(generation) {
            return Ok(false);
        }
        let auto = purchase.auto_acquire();
        if auto {
            session.acquire_purchases(purchase.rows.iter().map(|row| &row.gem))?;
        }
        self.shown_purchase = Some(generation);
        Ok(auto)
    }

    pub fn toggle(
        &self,
        session: &mut Session,
        generation: u64,
        index: usize,
    ) -> Result<bool, UiNotice> {
        let Some(row) = self
            .popup
            .as_ref()
            .filter(|p| {
                self.shown_purchase == Some(generation)
                    && p.generation == generation
                    && p.current(session)
            })
            .and_then(|p| p.rows.get(index))
        else {
            return Ok(false);
        };
        session.toggle_purchase(&row.gem)?;
        Ok(true)
    }

    pub fn sync_popup(&mut self, session: &Session) -> bool {
        if self.popup.as_ref().is_some_and(|p| !p.current(session)) {
            self.popup = None;
        }
        if self
            .purchase_area
            .is_some_and(|area| area != session.area_generation())
        {
            let had_wheel = self.wheel.is_some();
            self.clear();
            return had_wheel;
        }
        false
    }

    pub(crate) fn is_purchase_sequence(&self) -> bool {
        self.purchase_area.is_some()
    }

    #[cfg(test)]
    pub(crate) fn last_snapshot(&self) -> WheelSession {
        self.pending.back().expect("보낸 붙여넣기").snapshot.clone()
    }

    pub fn pending_id(&self) -> Option<u64> {
        self.pending.back().map(|p| p.id)
    }

    pub(crate) fn set_mode_ticket(&mut self, request: &PasteRequest, ticket: u64) {
        let pending = self.pending.back_mut().expect("보낼 붙여넣기");
        assert_eq!(pending.id, request.id);
        pending.mode_ticket = Some(ticket);
    }

    pub(crate) fn wheel_ticket(&self, outcome: &PasteOutcome) -> Option<u64> {
        let PasteOutcome::Done { id, .. } = outcome else {
            return None;
        };
        self.pending
            .back()
            .filter(|pending| pending.id == *id)
            .and_then(|pending| pending.mode_ticket)
    }

    pub(crate) fn start_wheel(
        &mut self,
        ticket: Option<u64>,
        enter: impl FnOnce(u64) -> Option<u32>,
    ) -> bool {
        let Some(wheel) = self.wheel.as_mut().filter(|wheel| wheel.epoch.is_none()) else {
            return false;
        };
        let Some(epoch) = ticket.and_then(enter) else {
            self.wheel = None;
            return false;
        };
        wheel.epoch = Some(epoch);
        true
    }

    pub fn clear(&mut self) {
        self.pending.clear();
        self.wheel = None;
        self.unrenderable = None;
        self.purchase_area = None;
    }

    pub(super) fn end_wheel(&mut self, epoch: u32) {
        let ended = |active| wheel_epoch_ended(active, epoch);
        if self
            .wheel
            .as_ref()
            .is_some_and(|wheel| wheel.epoch.is_some_and(ended))
        {
            self.wheel = None;
            self.unrenderable = None;
        }
        self.pending
            .retain(|pending| !pending.snapshot.epoch.is_some_and(ended));
    }

    pub fn pick(
        &mut self,
        context: exile_core::search_strings::EntryContext<'_>,
        search: &SearchStrings,
        list_id: &str,
        entry_index: usize,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        let list = search
            .lists
            .iter()
            .find(|list| list.enabled && list.id == list_id)?;
        let entry = list.entries.get(entry_index)?;
        if !entry.visible(context) {
            return None;
        }
        let label = format!("{}/{}", list.name, entry.name);
        let cursor = entry.first();
        let text = match Self::validate_text(entry.render(cursor), &label) {
            Ok(text) => text,
            Err(notice) => return Some(Err(notice)),
        };
        Some(Ok(self.pick_snapshot(
            PasteSelection {
                label,
                search: (list_id != exile_core::search_strings::UNIVERSAL_ID)
                    .then(|| (Arc::new(list.clone()), entry_index)),
                entry: entry.clone(),
            },
            cursor,
            text,
        )))
    }
    pub fn pick_generated(
        &mut self,
        label: String,
        strings: Vec<String>,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        if strings.is_empty() {
            return None;
        }
        let entry = Entry {
            name: label.clone(),
            when: Vec::new(),
            body: EntryBody::Strings(strings),
        };
        if !entry.enabled() {
            return None;
        }
        let cursor = entry.first();
        let text = match Self::validate_text(entry.render(cursor), &label) {
            Ok(text) => text,
            Err(notice) => return Some(Err(notice)),
        };
        Some(Ok(self.pick_snapshot(
            PasteSelection {
                label,
                entry,
                search: None,
            },
            cursor,
            text,
        )))
    }

    fn validate_text(text: Result<String, TooLong>, label: &str) -> Result<String, UiNotice> {
        text.map_err(|error| {
            UiNotice::new(
                "paste",
                format!("{label}: 250자를 넘습니다({}자)", error.chars),
                NoticeLevel::Error,
            )
        })
    }

    fn pick_snapshot(
        &mut self,
        selection: PasteSelection,
        cursor: Cursor,
        text: String,
    ) -> PasteRequest {
        self.clear();
        self.request(
            WheelSession {
                selection: Arc::new(selection),
                cursor,
                epoch: None,
            },
            text,
        )
    }

    fn request(&mut self, snapshot: WheelSession, text: String) -> PasteRequest {
        self.popup = None;
        self.next_id = (self.next_id + 1) & (u64::MAX >> 4);
        let id = self.next_id;
        self.pending.push_back(Pending {
            id,
            view_generation: self.view_generation,
            mode_ticket: None,
            snapshot,
            purchase: None,
        });
        PasteRequest { id, text }
    }

    pub(crate) fn step_for_epoch(
        &mut self,
        up: bool,
        epoch: u32,
        context: exile_core::search_strings::EntryContext<'_>,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        if self.wheel.as_ref()?.epoch != Some(epoch) {
            return None;
        }
        self.step_in_context(up, context)
    }

    pub fn step(&mut self, up: bool) -> Option<Result<PasteRequest, UiNotice>> {
        self.step_in_context(up, Default::default())
    }

    fn step_in_context(
        &mut self,
        up: bool,
        context: exile_core::search_strings::EntryContext<'_>,
    ) -> Option<Result<PasteRequest, UiNotice>> {
        let wheel = self.wheel.as_ref()?;
        let mut snapshot = self
            .unrenderable
            .as_ref()
            .unwrap_or_else(|| {
                self.pending
                    .back()
                    .filter(|pending| pending.snapshot.epoch == wheel.epoch)
                    .map_or(wheel, |pending| &pending.snapshot)
            })
            .clone();
        let text = match Self::validate_text(
            snapshot.step_search(up, context)?,
            &snapshot.selection.label,
        ) {
            Ok(text) => text,
            Err(notice) => {
                self.unrenderable = Some(snapshot);
                return Some(Err(notice));
            }
        };
        self.unrenderable = None;
        Some(Ok(self.request(snapshot, text)))
    }
    pub(crate) fn completed_vendor_search(
        &self,
        outcome: &PasteOutcome,
        session: &Session,
    ) -> bool {
        let PasteOutcome::Done { id, .. } = outcome else {
            return false;
        };
        session.game() == exile_core::game::Game::Poe2
            && self.pending.iter().any(|pending| {
                pending.id == *id
                    && pending.view_generation == self.view_generation
                    && pending
                        .snapshot
                        .selection
                        .search
                        .as_ref()
                        .is_some_and(|(list, _)| list.id == "vendor")
                    && pending
                        .snapshot
                        .selection
                        .entry
                        .visible(session.search_context())
            })
    }

    pub fn outcome(&mut self, outcome: PasteOutcome) -> Option<UiNotice> {
        self.outcome_in_context(outcome, Default::default())
    }

    pub(crate) fn outcome_in_context(
        &mut self,
        outcome: PasteOutcome,
        context: exile_core::search_strings::EntryContext<'_>,
    ) -> Option<UiNotice> {
        if outcome.is_copy() {
            return None;
        }
        let id = outcome.id()?;
        let index = self.pending.iter().position(|pending| {
            pending.id == id && pending.view_generation == self.view_generation
        })?;
        let pending = self.pending.remove(index)?;
        if index == self.pending.len() && !matches!(outcome, PasteOutcome::Done { .. }) {
            self.unrenderable = None;
        }
        match outcome {
            PasteOutcome::Done { .. } => {
                let snapshot = pending.snapshot;
                if snapshot.epoch != self.wheel.as_ref().and_then(|wheel| wheel.epoch) {
                    return None;
                }
                let text = snapshot.position(context)?;
                drop(self.pending.drain(..index));
                self.wheel = Some(snapshot);
                Some(UiNotice::new("wheel", text, NoticeLevel::Success))
            }
            PasteOutcome::ModifiersHeld { .. } => Some(UiNotice::new(
                "paste",
                "수정키가 눌려 있어 붙여넣지 않았습니다",
                NoticeLevel::Error,
            )),
            PasteOutcome::Failed { error: reason, .. } => Some(UiNotice::new(
                "paste",
                format!("붙여넣기 실패: {reason}"),
                NoticeLevel::Error,
            )),
            PasteOutcome::Cancelled { .. }
            | PasteOutcome::Copied { .. }
            | PasteOutcome::CopyFailed { .. }
            | PasteOutcome::CopyCancelled { .. }
            | PasteOutcome::ChatFailed { .. }
            | PasteOutcome::WriteFailed { .. }
            | PasteOutcome::Written { .. }
            | PasteOutcome::WriteSkipped { .. }
            | PasteOutcome::PostSendWarning { .. }
            | PasteOutcome::InputBlocked { .. } => None,
        }
    }
}
