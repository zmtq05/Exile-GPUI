use crate::ui::widgets::{HintInput, Pressable as _};
use exile_core::input::scene::{Surface, SurfaceId, SurfaceKind};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use exile_core::{
    colored_text::ColoredText,
    geometry::{PhysicalPoint, PhysicalRect, clamp_into},
    notepad::{
        AlarmClock, AlarmKind, MAX_ACTIVE_ALARMS, MAX_NOTE_LINE_CHARS, NotepadStore, Reading,
        SavedTimer, duration_label, format_clock, parse_hex, single_line, step_alarm_secs,
    },
    settings::OverlayKind,
    state::store::{Loaded, StoreError},
    typed_text::TypedNote,
};
use exile_platform::hook::{PrimaryButtons, PrimaryPress, TextKey};
use gpui::{prelude::*, *};

use super::drag_handle::{HandleEvent, HitAreas, drag_handle};
use super::theme::{self, Theme};
use super::widgets::{self, ButtonKind};
use crate::copy::{action, feature};
use crate::overlay::{OverlayWindow, TransientPlacement, open_subscribed};
use crate::save_queue::{SaveDone, SaveQueue};
use crate::window_mover::WindowMover;

#[derive(Default)]
pub struct QolModel {
    pub notes: NotepadStore,
    pub clock: AlarmClock,
    path: Option<PathBuf>,
    read_only: bool,
    queue: Rc<RefCell<Option<SaveQueue>>>,
    /// 앞선 저장 결과를 무시하려고 응답을 기다리는 동안만 번호를 둔다.
    last_save: Option<u64>,
    /// 맡긴 저장이 실패했다. 메모와 알람은 메모리에 남아 있고 다음 저장 때 함께 쓴다.
    save_failed: bool,
    pub(crate) load_warning: Option<String>,
    /// 게임 위 가운데 위쪽에 띄우는 빠른 한 줄 메모. 원본처럼 저장하지 않는다.
    pub quick_note: Option<String>,
    /// 게임 안에서 적는 퀵메모. 저장하지 않는다.
    quick_draft: Option<QuickDraft>,
    /// 탭 순번별로 지금 보이는 고정 메모 페이지(0부터). 원본처럼 실행 중에만 기억하고,
    /// 탭을 지우면 `forget_tab_page`로 순번을 옮긴다.
    note_pages: HashMap<usize, usize>,
    wheel_revision: u64,
}

struct QuickDraft {
    /// 훅이 글쇠를 보낼 ID. 멈춘 메모에는 없어서 글쇠가 들어갈 수 없다.
    typing: Option<u64>,
    text: TypedNote,
}

/// 퀵메모 창이 지금 보여 줄 것.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum QuickPanel {
    #[default]
    Hidden,
    Typing,
    Note(String),
}

/// 고정 메모 하나가 지금 보여 줄 페이지.
pub(crate) struct PinnedPage<'a> {
    pub(crate) title: &'a str,
    pub(crate) lines: &'a [ColoredText],
    pub(crate) page: usize,
    pub(crate) pages: usize,
    pub(crate) background: Option<&'a str>,
}

impl PinnedPage<'_> {
    /// 제목 한 줄과 본문 줄 수.
    pub(crate) fn rows(&self) -> usize {
        self.lines.len() + 1
    }

    pub(crate) fn title_label(&self) -> String {
        if self.pages > 1 {
            format!("{} ({}/{}):", self.title, self.page + 1, self.pages)
        } else {
            self.title.to_owned()
        }
    }
}

impl QolModel {
    /// 빈 글이면 퀵메모를 내린다. 바뀌었으면 true.
    pub fn set_quick_note(&mut self, text: &str) -> bool {
        let next = Some(single_line(text.trim())).filter(|line| !line.is_empty());
        // 멈춘 메모가 새로 띄운 메모를 가리지 않게 한다.
        let replaced = next.is_some()
            && self
                .quick_draft
                .take_if(|draft| draft.typing.is_none())
                .is_some();
        if self.quick_note == next {
            return replaced;
        }
        self.quick_note = next;
        true
    }

    /// 새로 적거나, 멈춘 메모를 이어 적거나, 적는 중이면 멈춘다. 늘 바뀌므로 true.
    pub fn toggle_quick_draft(&mut self) -> bool {
        if !self.stop_quick_draft() {
            let id = super::next_digit_id();
            match &mut self.quick_draft {
                Some(draft) => draft.typing = Some(id),
                None => {
                    self.quick_draft = Some(QuickDraft {
                        typing: Some(id),
                        text: TypedNote::default(),
                    });
                }
            }
        }
        true
    }

    /// 입력을 멈추고 적던 글은 남긴다. 빈 입력은 닫는다.
    pub fn stop_quick_draft(&mut self) -> bool {
        let Some(draft) = &mut self.quick_draft else {
            return false;
        };
        let typing = draft.typing.take().is_some();
        if draft.text.text().trim().is_empty() {
            self.quick_draft = None;
        }
        typing
    }

    pub(crate) fn dismiss_quick_note(&mut self) -> bool {
        let typing = self.quick_draft.take().is_some();
        self.quick_note.take().is_some() || typing
    }

    pub(crate) fn has_quick_draft(&self) -> bool {
        self.quick_draft.is_some()
    }

    pub fn quick_draft_id(&self) -> Option<u64> {
        self.quick_draft.as_ref()?.typing
    }

    /// 훅이 `id`번 입력에 보낸 글쇠. 끝난 입력에 늦게 온 글쇠는 버린다.
    pub fn type_quick_note(&mut self, id: u64, key: TextKey) -> bool {
        let Some(QuickDraft { text: draft, .. }) = self
            .quick_draft
            .as_mut()
            .filter(|draft| draft.typing == Some(id))
        else {
            return false;
        };
        match key {
            TextKey::Char(key) => draft.push(key, MAX_NOTE_LINE_CHARS),
            TextKey::Backspace => draft.pop(),
            TextKey::Language => draft.switch_language(),
            TextKey::Enter => {
                let text = draft.text();
                self.quick_draft = None;
                self.set_quick_note(&text);
            }
            TextKey::Escape => return self.dismiss_quick_note(),
        }
        true
    }

    pub fn quick_panel(&self) -> QuickPanel {
        match (&self.quick_draft, &self.quick_note) {
            (Some(_), _) => QuickPanel::Typing,
            (None, Some(note)) => QuickPanel::Note(note.clone()),
            (None, None) => QuickPanel::Hidden,
        }
    }

    #[cfg(test)]
    pub(crate) fn load(path: PathBuf, queue: Rc<RefCell<Option<SaveQueue>>>) -> Self {
        let loaded = NotepadStore::load(&path);
        Self::from_loaded(path, loaded, queue)
    }

    pub(crate) fn from_loaded(
        path: PathBuf,
        loaded: Loaded<NotepadStore>,
        queue: Rc<RefCell<Option<SaveQueue>>>,
    ) -> Self {
        let (now, unix) = (Instant::now(), unix_now());
        let mut clock = AlarmClock::default();
        clock.restore(&loaded.value.alarms, now, unix);
        let mut model = Self {
            notes: loaded.value,
            path: Some(path),
            read_only: !loaded.writable,
            queue,
            last_save: None,
            save_failed: false,
            load_warning: loaded
                .notices
                .into_iter()
                .next()
                .map(|notice| notice.message),
            clock,
            quick_note: None,
            quick_draft: None,
            note_pages: HashMap::new(),
            wheel_revision: 0,
        };
        if !model.read_only {
            let mut corrected = false;
            for alarm in &mut model.notes.alarms {
                let at = alarm.restored_at(unix);
                corrected |= at != alarm.at_unix_secs;
                alarm.at_unix_secs = at;
            }
            if corrected {
                model.enqueue_save();
            }
        }
        model
    }

    fn page_index(&self, tab: usize, pages: usize) -> usize {
        self.note_pages
            .get(&tab)
            .copied()
            .unwrap_or(0)
            .min(pages - 1)
    }

    pub(crate) fn pinned_pages(&self) -> Vec<PinnedPage<'_>> {
        self.notes
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.pinned)
            .map(|(index, tab)| {
                let pages = tab.pages();
                let page = self.page_index(index, pages.len());
                PinnedPage {
                    title: &tab.title,
                    lines: pages[page],
                    page,
                    pages: pages.len(),
                    background: tab.background.as_deref(),
                }
            })
            .collect()
    }

    pub(crate) fn note_wheel_id(&self, panel: SurfaceId) -> SurfaceId {
        SurfaceId {
            opening: panel.opening + self.wheel_revision,
            ..panel
        }
    }

    fn paged_tabs(notes: &NotepadStore) -> impl Iterator<Item = (usize, usize)> {
        notes
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.pinned)
            .map(|(index, tab)| (index, tab.pages().len()))
            .filter(|&(_, pages)| pages > 1)
    }

    /// 페이지가 여럿인 고정 메모 중 `paged`번째를 넘긴다. 휠 위는 앞 페이지다.
    pub fn turn_page(&mut self, paged: usize, up: bool) -> bool {
        let Some((index, pages)) = Self::paged_tabs(&self.notes).nth(paged) else {
            return false;
        };
        let page = self.page_index(index, pages);
        let next = if up {
            page.saturating_sub(1)
        } else {
            (page + 1).min(pages - 1)
        };
        self.note_pages.insert(index, next);
        next != page
    }

    /// `index`번 탭을 지운 뒤 남은 메모가 보던 페이지를 그대로 따라가게 한다.
    pub fn forget_tab_page(&mut self, index: usize) {
        self.note_pages = std::mem::take(&mut self.note_pages)
            .into_iter()
            .filter(|&(tab, _)| tab != index)
            .map(|(tab, page)| (if tab > index { tab - 1 } else { tab }, page))
            .collect();
    }

    pub(crate) fn update_alarms<T>(
        &mut self,
        now: Instant,
        edit: impl FnOnce(&mut AlarmClock) -> Option<T>,
    ) -> Option<T> {
        let mut clock = self.clock.clone();
        let result = edit(&mut clock)?;
        let alarms = clock.saved(now, unix_now());
        if self.notes.alarms != alarms
            && let Err(error) = self.commit_notes(|notes| notes.alarms = alarms)
        {
            log::warn!("알람 저장 실패: {error}");
            return None;
        }
        self.clock = clock;
        Some(result)
    }

    /// 바뀐 내용을 바로 반영하고 파일 쓰기는 저장 큐에 맡긴다. 읽기 전용 파일이면 반영하지 않는다.
    pub(crate) fn save(&mut self, notes: NotepadStore) -> Result<bool, StoreError> {
        if self.notes == notes {
            return Ok(false);
        }
        let targets_changed = Self::paged_tabs(&self.notes)
            .map(|(index, _)| index)
            .ne(Self::paged_tabs(&notes).map(|(index, _)| index));
        self.commit_notes(|current| *current = notes)?;
        if targets_changed {
            self.wheel_revision += 1;
        }
        Ok(true)
    }

    fn commit_notes(&mut self, edit: impl FnOnce(&mut NotepadStore)) -> Result<(), StoreError> {
        if self.read_only
            && let Some(path) = &self.path
        {
            return Err(StoreError::NotWritable(path.clone()));
        }
        edit(&mut self.notes);
        self.enqueue_save();
        Ok(())
    }

    /// 만료 때 기록한 마감 시각은 그대로 두고, 표시한 알람만 확인 처리한다.
    pub(crate) fn acknowledge_alarms(&mut self, shown: impl Fn(u64) -> bool) {
        if self.read_only || !self.clock.mark_shown(shown) {
            return;
        }
        // 만료 처리 때 update_alarms가 실행 목록과 같은 순서로 저장했다.
        for (saved, alarm) in self.notes.alarms.iter_mut().zip(self.clock.active()) {
            saved.notified = alarm.notice == exile_core::notepad::AlarmNotice::Shown;
        }
        self.enqueue_save();
    }

    fn enqueue_save(&mut self) {
        if let Some(path) = &self.path
            && let Some(queue) = self.queue.borrow().as_ref()
        {
            self.last_save = Some(queue.save_notepad(path.clone(), self.notes.clone()));
        }
    }

    pub(crate) fn save_failed(&self) -> bool {
        self.save_failed
    }

    pub(crate) fn has_unsaved(&self) -> bool {
        self.last_save.is_some() || self.save_failed
    }

    pub(crate) fn blocks_exit(&self, exit: super::settings_window::ExitKind) -> bool {
        use super::settings_window::Unsettled;
        (exit.blocks(Unsettled::Notes) && self.has_unsaved())
            || (exit.blocks(Unsettled::QuickNote) && self.quick_draft_id().is_some())
    }

    #[cfg(test)]
    pub(crate) fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    pub(crate) fn retry_failed_save(&mut self) {
        if self.save_failed {
            self.enqueue_save();
        }
    }

    /// 최신 저장의 응답이면 대기 중이던 재시작 단추도 갱신한다.
    pub(crate) fn finish_save(&mut self, done: &SaveDone) -> bool {
        if self.last_save != Some(done.generation) {
            return false;
        }
        self.last_save = None;
        self.save_failed = done.result.is_err();
        true
    }
}

pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub struct PinnedNotepadView {
    model: Entity<QolModel>,
    areas: Rc<HitAreas>,
}

impl EventEmitter<HandleEvent> for PinnedNotepadView {}

impl PinnedNotepadView {
    pub fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            areas: Rc::default(),
        }
    }

    pub fn hit_areas(&self) -> Rc<HitAreas> {
        Rc::clone(&self.areas)
    }
}

impl Render for PinnedNotepadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Notepad);
        let pages = self.model.read(cx).pinned_pages();
        let pinned = pages.len();
        let view = cx.weak_entity();
        let default_background = theme.background();
        let pad = theme.px(8., scale);
        // 탭마다 기본 배경이나 지정 배경 중 하나만 칠해 불투명도 설정이 겹치지 않게 한다.
        // 탭이 붙어 있으므로 바깥 여백은 첫 탭 위, 마지막 탭 아래에 둔다.
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .text_color(theme.colors.text)
            .text_size(theme.px(theme::FONT_SIZE, scale))
            .line_height(theme.px(20., scale))
            .children(pages.into_iter().enumerate().map(|(index, tab)| {
                let background = tab.background.and_then(parse_hex).map(|hex| Rgba {
                    a: default_background.a,
                    ..rgb(hex)
                });
                div()
                    .px(pad)
                    .when(index == 0, |tab| {
                        tab.pt(pad)
                            .rounded_t(theme.radius(theme::Radius::Card, scale))
                    })
                    .when(index + 1 == pinned, |tab| {
                        tab.pb(pad)
                            .rounded_b(theme.radius(theme::Radius::Card, scale))
                    })
                    .bg(background.unwrap_or(default_background))
                    .when(background.is_some(), |tab| {
                        tab.debug_selector(|| "pinned-note-background".to_owned())
                    })
                    .child(
                        div()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.px(6., scale))
                                    .child(
                                        widgets::section_title(tab.title_label(), theme, scale)
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme.px(theme::FONT_SIZE, scale))
                                            .text_color(theme.colors.text)
                                            .debug_selector(|| {
                                                format!("pinned-note:{}", tab.title)
                                            }),
                                    )
                                    // 창 하나에 메모가 이어 붙으므로 손잡이는 첫 메모에만 둔다.
                                    .when(index == 0, |title| {
                                        let view = view.clone();
                                        title.child(
                                            drag_handle(
                                                &self.areas,
                                                theme.colors.muted_text,
                                                theme,
                                                scale,
                                                move |event, cx| {
                                                    let _ = view.update(cx, |_, cx| cx.emit(event));
                                                },
                                            )
                                            .debug_selector(|| "pinned-drag-handle".to_owned()),
                                        )
                                    }),
                            )
                            .children(tab.lines.iter().map(|line| {
                                let text = if line.text().is_empty() {
                                    " "
                                } else {
                                    line.text()
                                };
                                div()
                                    .truncate()
                                    .debug_selector(|| format!("pinned-line:{}", line.text()))
                                    .when(!line.colors().is_empty(), |line| {
                                        line.debug_selector(|| "pinned-line-colored".to_owned())
                                    })
                                    .child(StyledText::new(text.to_owned()).with_highlights(
                                        line.colors().iter().map(|(range, hex)| {
                                            (
                                                range.clone(),
                                                HighlightStyle {
                                                    color: Some(rgb(*hex).into()),
                                                    ..Default::default()
                                                },
                                            )
                                        }),
                                    ))
                            })),
                    )
            }))
            // 창 크기와 휠 자리가 줄 높이로만 정해지므로 테두리는 자리를 차지하지 않게 위에 그린다.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme.radius(theme::Radius::Card, scale))
                    .border(theme::border_width(scale))
                    .border_color(theme.colors.line_strong)
                    .debug_selector(|| "pinned-frame".into()),
            )
    }
}

/// 원본 Exile-UI의 퀵메모처럼 흰 바탕에 빨간 글자로 한 줄을 보여 준다.
pub struct QuickNoteView {
    model: Entity<QolModel>,
}

impl QuickNoteView {
    pub fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self { model }
    }
}

impl Render for QuickNoteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Notepad);
        let model = self.model.read(cx);
        let draft = model.quick_draft.as_ref();
        let note = model.quick_note.clone().unwrap_or_default();
        let backing = theme.quick_note_backing();
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius(theme::Radius::Card, scale))
            .bg(Rgba {
                a: theme.background().a,
                ..theme::QUICK_NOTE_BACKGROUND
            })
            .text_color(theme.quick_note_ink(theme::QUICK_NOTE_TEXT))
            .text_size(theme.px(theme::TEXT_HEAD, scale))
            .px(theme.px(QUICK_NOTE_PADDING, scale))
            .when(backing.a > 0., |panel| {
                let inset = theme.px(QUICK_NOTE_PADDING * 0.5, scale);
                panel.relative().child(
                    div()
                        .absolute()
                        .top(inset)
                        .bottom(inset)
                        .left(inset)
                        .right(inset)
                        .rounded(theme.radius(theme::Radius::Control, scale))
                        .bg(backing),
                )
            })
            .map(|panel| match draft {
                Some(draft) => panel.child(quick_draft(draft, theme, scale)),
                None => panel
                    .debug_selector(|| format!("quick-note:{note}"))
                    // 창 폭은 어림이라 게임 창보다 긴 글은 끝을 말줄임표로 보인다.
                    .child(div().min_w_0().truncate().child(note)),
            })
    }
}

/// 적고 있는 퀵메모. 칸보다 긴 글은 커서가 있는 끝을 보인다.
fn quick_draft(draft: &QuickDraft, theme: &Theme, scale: f32) -> Div {
    let typing = draft.typing.is_some();
    let draft = &draft.text;
    let text = draft.text();
    let language = if draft.is_latin() { "A" } else { "한" };
    let status = if typing {
        language
    } else {
        crate::copy::status::INPUT_STOPPED
    };
    let caret = div()
        .flex_shrink_0()
        .when(!text.is_empty(), |caret| caret.ml(theme.px(3., scale)))
        .w(theme::px(1., scale))
        .h(theme.px(16., scale))
        .bg(theme.quick_note_ink(theme::QUICK_NOTE_TEXT))
        .debug_selector(|| "quick-draft-caret".into());
    div()
        .size_full()
        .flex()
        .items_center()
        .gap(theme.px(8., scale))
        .debug_selector(|| format!("quick-draft:{language}:{text}"))
        .child(
            div()
                .flex_shrink_0()
                .when(typing, |label| label.w(theme.px(18., scale)))
                .when(!typing, |label| {
                    label
                        .font_weight(FontWeight::SEMIBOLD)
                        .debug_selector(move || format!("quick-draft-stopped:{status}"))
                })
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.quick_note_ink(theme::QUICK_NOTE_HINT))
                .child(status),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_end()
                .when(!text.is_empty(), |field| {
                    field.child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .debug_selector(|| "quick-draft-text".into())
                            .child(text.clone()),
                    )
                })
                .when(typing, |field| field.child(caret))
                // 짧은 글을 왼쪽에 붙인다.
                .child(div().flex_1().when(text.is_empty(), |rest| {
                    rest.pl(theme.px(4., scale)).child(
                        widgets::input_hint(
                            None,
                            &[
                                (&[HintInput::Key("Enter")], "고정"),
                                (&[HintInput::Key("ESC")], "버리기"),
                                (&[HintInput::Key("한/영")], "전환"),
                            ],
                            theme,
                            scale,
                        )
                        .text_color(theme.quick_note_ink(theme::QUICK_NOTE_HINT))
                        .debug_selector(|| "quick-draft-hint".into()),
                    )
                })),
        )
}

/// 퀵메모 좌우 여백(14px 글꼴 기준).
pub(crate) const QUICK_NOTE_PADDING: f32 = 12.;
/// 적는 동안의 창 폭(14px 글꼴 기준). 글쇠마다 창 크기가 바뀌지 않게 고정한다.
pub(crate) const QUICK_DRAFT_WIDTH: u32 = 460;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmEvent {
    Close,
    Handle(HandleEvent),
}

#[derive(Clone, Copy)]
enum DraftCell {
    Hours,
    TenMins,
    Mins,
    TenSecs,
    Secs,
}

impl DraftCell {
    const fn unit(self) -> u64 {
        match self {
            Self::Hours => 3600,
            Self::TenMins => 600,
            Self::Mins => 60,
            Self::TenSecs => 10,
            Self::Secs => 1,
        }
    }

    const fn suffix(self) -> &'static str {
        match self {
            Self::Hours => "시간",
            Self::TenMins | Self::TenSecs => "",
            Self::Mins => "분",
            Self::Secs => "초",
        }
    }

    const fn digit(self, draft: u64) -> u64 {
        match self {
            Self::Hours => draft / 3600,
            Self::TenMins => draft / 600 % 6,
            Self::Mins => draft / 60 % 10,
            Self::TenSecs => draft / 10 % 6,
            Self::Secs => draft % 10,
        }
    }
}

/// 직접 맞추기 줄의 자릿수 칸. 오버레이는 포커스를 받지 않으므로 입력 대신 한 자리씩 바꾼다.
const DRAFT_CELLS: [DraftCell; 5] = [
    DraftCell::Hours,
    DraftCell::TenMins,
    DraftCell::Mins,
    DraftCell::TenSecs,
    DraftCell::Secs,
];

/// 단추나 실행 중인 행에서 잘린 타이머 이름 전체.
struct TimerHint(SharedString);

impl Render for TimerHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Notepad);
        // 툴팁은 창의 뿌리 바깥에 그려져 글꼴을 물려받지 않는다.
        let text = super::keep_all::keep_all(&self.0);
        let mut run = window.text_style().to_run(text.len());
        run.font = theme.font();
        let text_width = window
            .text_system()
            .shape_line(
                text.clone(),
                theme.px(theme::FONT_SIZE, scale),
                &[run],
                None,
            )
            .width;
        let inset = theme.px(theme::PADDING, scale) + theme::border_width(scale);
        let width = window.viewport_size().width;
        widgets::panel(theme, scale)
            .font(theme.font())
            .when_else(
                text_width + inset * 2. > width,
                |panel| panel.w(width),
                |panel| panel.whitespace_nowrap(),
            )
            .debug_selector(|| "alarm-timer-hint".into())
            .child(text)
    }
}

fn pause_button_kind(read_only: bool) -> ButtonKind {
    ButtonKind::Normal.enabled(!read_only)
}

fn alarm_row_border(reading: Reading, colors: &theme::Palette) -> Rgba {
    match reading {
        Reading::Overtime(_) => colors.warning_border,
        Reading::Remaining(_) | Reading::Paused(_) | Reading::Elapsed(_) => colors.line,
    }
}
/// Pixels of a smooth scroll that count as one wheel line.
const WHEEL_LINE_PX: f32 = 40.;

type AlarmAction = Box<dyn Fn(&mut AlarmView, &mut Context<AlarmView>)>;

pub struct AlarmView {
    model: Entity<QolModel>,
    /// 프리셋과 타이머가 창보다 길 때만 움직인다.
    body_scroll: gpui::ScrollHandle,
    scroll: gpui::ScrollHandle,
    draft_secs: u64,
    /// Wheel lines gathered toward the next step.
    wheel_lines: f32,
    repeat: bool,
    areas: Rc<HitAreas>,
}

impl AlarmView {
    pub fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        Self::with_areas(model, Rc::default(), cx)
    }

    fn with_areas(model: Entity<QolModel>, areas: Rc<HitAreas>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            body_scroll: gpui::ScrollHandle::new(),
            scroll: gpui::ScrollHandle::new(),
            draft_secs: 0,
            wheel_lines: 0.,
            repeat: false,
            areas,
        }
    }

    fn step_draft(&mut self, unit: u64, up: bool, cx: &mut Context<Self>) {
        if let Some(secs) = step_alarm_secs(self.draft_secs, unit, up) {
            self.draft_secs = secs;
            cx.notify();
        }
    }

    /// One wheel notch arrives as several lines, so a step takes whatever was gathered.
    fn wheel_draft(&mut self, unit: u64, delta: ScrollDelta, cx: &mut Context<Self>) {
        self.wheel_lines += match delta {
            ScrollDelta::Lines(steps) | ScrollDelta::Pages(steps) => steps.y,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / WHEEL_LINE_PX,
        };
        if self.wheel_lines.abs() >= 1. {
            let up = self.wheel_lines > 0.;
            self.wheel_lines = 0.;
            self.step_draft(unit, up, cx);
        }
    }

    fn countdown(&self, total_secs: u64) -> AlarmKind {
        AlarmKind::Countdown {
            total_secs,
            repeat: self.repeat,
        }
    }

    fn start(&mut self, kind: AlarmKind, cx: &mut Context<Self>) -> bool {
        self.edit_clock(cx, |clock, now| clock.start(now, kind, None).is_some())
    }

    fn start_saved(&mut self, timer: &SavedTimer, cx: &mut Context<Self>) -> bool {
        if !self.model.read(cx).notes.timers.contains(timer) {
            return false;
        }
        let kind = self.countdown(timer.total_secs);
        if timer.name.is_empty() {
            return self.start(kind, cx);
        }
        self.edit_clock(cx, |clock, now| {
            clock.restart(now, kind, timer.name.clone()).is_some()
        })
    }

    /// Whether the change was made and saved.
    fn edit_clock(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut AlarmClock, Instant) -> bool,
    ) -> bool {
        self.model.update(cx, |data, cx| {
            let now = Instant::now();
            let edited = data
                .update_alarms(now, |clock| edit(clock, now).then_some(()))
                .is_some();
            if edited {
                cx.notify();
            }
            edited
        })
    }
}

impl EventEmitter<AlarmEvent> for AlarmView {}

impl Render for AlarmView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Notepad);
        let data = self.model.read(cx);
        let now = Instant::now();
        let full = data.clock.active().len() >= MAX_ACTIVE_ALARMS;
        let read_only = data.read_only;
        let locked = full || read_only;
        let start_button = |label: SharedString,
                            id: ElementId,
                            selector: String,
                            enabled: bool,
                            on_click: AlarmAction| {
            let kind = ButtonKind::Normal.enabled(enabled);
            widgets::button(label, kind, theme, scale)
                .debug_selector(move || selector)
                .pressable(
                    id,
                    enabled,
                    cx.listener(move |this, _, _, cx| {
                        on_click(this, cx);
                    }),
                )
        };
        let timers = data
            .notes
            .timers
            .iter()
            .map(|timer| {
                let saved = timer.clone();
                let name = &timer.name;
                let secs = timer.total_secs;
                let id = ElementId::NamedInteger(format!("alarm-timer-{name}").into(), secs);
                if name.is_empty() {
                    let selector = if secs.is_multiple_of(60) {
                        format!("alarm-start-{}", secs / 60)
                    } else {
                        format!("alarm-start-secs-{secs}")
                    };
                    return start_button(
                        duration_label(secs).into(),
                        id,
                        selector,
                        !locked,
                        Box::new(move |this, cx| {
                            this.start_saved(&saved, cx);
                        }),
                    );
                }
                // 이 타이머가 시작한 알람을 교체하므로 4개가 꽉 차도 다시 시작할 수 있다.
                let restarts = data.clock.runs_timer(name);
                let enabled = !read_only && (restarts || !full);
                let kind = ButtonKind::Normal.enabled(enabled);
                let selector = format!("alarm-timer-{name}");
                kind.look(widgets::Surface::Overlay.fills(theme))
                    .apply(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.px(4., scale))
                            .flex_shrink_0()
                            .h(theme.px(22., scale))
                            .px(theme.px(8., scale))
                            .max_w(theme.px(126., scale))
                            .rounded(theme.radius(theme::Radius::Control, scale))
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .line_height(theme.px(14., scale))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_shrink(1.)
                                    .truncate()
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .whitespace_nowrap()
                                    .child(duration_label(secs)),
                            ),
                    )
                    .pressable(
                        id,
                        enabled,
                        cx.listener(move |this, _, _, cx| {
                            this.start_saved(&saved, cx);
                        }),
                    )
                    .tooltip({
                        let hint: SharedString =
                            format!("{} {}", timer.name, duration_label(secs)).into();
                        move |_, cx| cx.new(|_| TimerHint(hint.clone())).into()
                    })
                    .debug_selector(move || selector)
            })
            .collect::<Vec<_>>();
        let draft = self.draft_secs;
        let cell_bg = widgets::Surface::Overlay.fills(theme).rest;
        let parent = theme.over_white();
        let draft_color = if draft == 0 {
            theme.colors.muted_text
        } else {
            theme.colors.text
        };
        let draft_color = theme.fg_on(parent.blend(cell_bg), draft_color);
        let draft_text = |text: String| {
            div()
                .text_size(theme.px(theme::TEXT_HEAD, scale))
                .font_weight(FontWeight::BOLD)
                .text_color(draft_color)
                .child(text)
        };
        let cells = DRAFT_CELLS.map(|cell| {
            let unit = cell.unit();
            let suffix = cell.suffix();
            let digit = cell.digit(draft);
            let arrow = |up: bool| {
                let enabled = step_alarm_secs(draft, unit, up).is_some();
                let name = if up { "up" } else { "down" };
                widgets::step_arrow(up, enabled, theme, scale)
                    .debug_selector(move || format!("alarm-draft-{name}-{unit}"))
                    .pressable(
                        (name, unit as usize),
                        enabled,
                        cx.listener(move |this, _, _, cx| {
                            this.step_draft(unit, up, cx);
                        }),
                    )
            };
            div()
                .flex()
                .items_center()
                .gap(theme.px(4., scale))
                .child(
                    div()
                        .id(("alarm-draft-cell", unit as usize))
                        .debug_selector(move || format!("alarm-draft-cell-{unit}"))
                        .w(theme.px(30., scale))
                        .flex()
                        .flex_col()
                        .items_center()
                        .rounded(theme.radius(theme::Radius::Control, scale))
                        .bg(cell_bg)
                        .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                            if event.modifiers.modified() {
                                return;
                            }
                            this.wheel_draft(unit, event.delta, cx);
                            cx.stop_propagation();
                        }))
                        .child(arrow(true))
                        .child(draft_text(digit.to_string()).line_height(theme.px(18., scale)))
                        .child(arrow(false)),
                )
                .when(!suffix.is_empty(), |cell| {
                    cell.child(div().text_color(theme.colors.muted_text).child(suffix))
                })
        });
        let draft_row = div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .items_center()
            .gap(theme.px(4., scale))
            .debug_selector(move || format!("alarm-draft:{}", format_clock(draft)))
            .children(cells)
            .child(div().flex_1())
            .child(start_button(
                action::CLEAR.into(),
                "alarm-draft-clear".into(),
                "alarm-draft-clear".into(),
                draft > 0,
                Box::new(|this, cx| {
                    this.draft_secs = 0;
                    cx.notify();
                }),
            ))
            .child(start_button(
                action::START.into(),
                "alarm-draft-start".into(),
                "alarm-draft-start".into(),
                draft > 0 && !locked,
                Box::new(|this, cx| {
                    if this.start(this.countdown(this.draft_secs), cx) {
                        this.draft_secs = 0;
                    }
                }),
            ));
        let repeat = self.repeat;
        let show_capacity_notice = full && !read_only;
        let options_row = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(theme.px(theme::BUTTON_HEIGHT, scale))
            .gap(theme.px(6., scale))
            .child(
                div()
                    .debug_selector(move || format!("alarm-repeat:{repeat}"))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .whitespace_nowrap()
                    .rounded(theme.radius(theme::Radius::Control, scale))
                    .text_color(theme.fg_on(
                        parent.blend(theme.colors.fill_strong),
                        theme.colors.muted_text,
                    ))
                    .child(widgets::checkbox(repeat, theme, scale))
                    .child("끝나면 반복")
                    .pressable_fill(
                        "alarm-repeat",
                        true,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.repeat = !this.repeat;
                            cx.notify();
                        }),
                    ),
            )
            .child(div().flex_1().min_w_0())
            .when_else(
                show_capacity_notice,
                |row| {
                    row.child(
                        widgets::warning_banner("하나를 끄거나 취소하세요", theme, scale)
                            .h(theme.px(theme::BUTTON_HEIGHT, scale))
                            .py_0()
                            .flex()
                            .items_center()
                            .min_w_0()
                            .flex_shrink(1.)
                            .truncate()
                            .debug_selector(|| "alarm-capacity-notice".to_owned()),
                    )
                },
                |row| {
                    row.child(start_button(
                        "스톱워치".into(),
                        "alarm-stopwatch".into(),
                        "alarm-stopwatch".into(),
                        !locked,
                        Box::new(|this, cx| {
                            this.start(AlarmKind::Stopwatch, cx);
                        }),
                    ))
                },
            );
        // 게임 창이 알람 창보다 좁으면 긴 시각과 두 상태가 이름을 밀어내지 않게 한다.
        let stack_alarm = window.viewport_size().width < theme.px(360., scale);
        let running = data.clock.active().iter().map(|alarm| {
            let id = alarm.id;
            let reading = alarm.reading(now);
            let (time, time_color) = match reading {
                Reading::Remaining(secs) | Reading::Elapsed(secs) => {
                    (format_clock(secs), theme.colors.text)
                }
                Reading::Paused(secs) => (format_clock(secs), theme.colors.muted_text),
                Reading::Overtime(secs) => (
                    format!("+{}", format_clock(secs)),
                    theme.colors.warning_text,
                ),
            };
            let paused = matches!(reading, Reading::Paused(_));
            let repeating = matches!(alarm.kind, AlarmKind::Countdown { repeat: true, .. });
            let label: SharedString = alarm.label.clone().into();
            let state = |label: &'static str, color| {
                let fill = theme.tint(color, 0.08);
                let ink = theme.fg_on(theme.over_white().blend(fill), color);
                widgets::ledger_tag(label, ink, theme, scale)
                    .debug_selector(move || format!("alarm-state-{id}:{label}"))
                    .rounded(theme.radius(theme::Radius::Key, scale))
                    .bg(fill)
                    .px(theme.px(4., scale))
            };
            let pausable = paused || matches!(reading, Reading::Remaining(_));
            let stop_label = if pausable {
                action::CANCEL
            } else {
                action::TURN_OFF
            };
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(theme.px(10., scale))
                .when(stack_alarm, |row| {
                    row.flex_wrap().gap_y(theme.px(4., scale))
                })
                .px(theme.px(10., scale))
                .py(theme.px(6., scale))
                .rounded(theme.radius(theme::Radius::Control, scale))
                .border(theme::border_width(scale))
                .border_color(alarm_row_border(reading, &theme.colors))
                .debug_selector(move || format!("alarm-row-{id}"))
                .child(
                    div()
                        .when_else(
                            stack_alarm,
                            |label| label.w_full().flex_none(),
                            |label| label.flex_1(),
                        )
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(theme.px(4., scale))
                        .child(
                            div()
                                .id(("alarm-name", id as usize))
                                .min_w_0()
                                .truncate()
                                .text_color(theme.colors.muted_text)
                                .debug_selector(|| format!("alarm-label-{id}:{label}"))
                                .child(label.clone())
                                .tooltip(move |_, cx| cx.new(|_| TimerHint(label.clone())).into()),
                        )
                        .when(repeating, |row| {
                            row.child(state(
                                crate::copy::status::REPEATING,
                                theme.colors.muted_text,
                            ))
                        })
                        .when(paused, |row| {
                            row.child(state(action::PAUSE, theme.colors.info_text))
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .when(stack_alarm, |time| time.mr_auto())
                        .text_size(theme.px(theme::TEXT_HEAD, scale))
                        .font_weight(FontWeight::BOLD)
                        .text_color(time_color)
                        .debug_selector({
                            let time = time.clone();
                            move || format!("alarm-time-{id}:{time}")
                        })
                        .child(time),
                )
                .when(pausable, |row| {
                    row.child(
                        widgets::button(
                            if paused {
                                action::RESUME
                            } else {
                                action::PAUSE
                            },
                            pause_button_kind(read_only),
                            theme,
                            scale,
                        )
                        .debug_selector(move || format!("alarm-pause-{id}"))
                        .pressable(
                            ("alarm-pause", id as usize),
                            !read_only,
                            cx.listener(move |this, _, _, cx| {
                                this.edit_clock(cx, |clock, now| clock.toggle_pause(id, now));
                            }),
                        ),
                    )
                })
                .child(
                    widgets::button(
                        stop_label,
                        ButtonKind::Normal.enabled(!read_only),
                        theme,
                        scale,
                    )
                    .debug_selector(move || format!("alarm-cancel-{id}"))
                    .pressable(
                        ("alarm-cancel", id as usize),
                        !read_only,
                        cx.listener(move |this, _, _, cx| {
                            this.edit_clock(cx, |clock, _| clock.cancel(id));
                        }),
                    ),
                )
        });
        let active = data.clock.active().len();
        let count = if read_only {
            format!(
                "진행 중 {active}/{MAX_ACTIVE_ALARMS} | 알람 파일을 저장할 수 없어 바꿀 수 없습니다"
            )
        } else {
            format!("진행 중 {active}/{MAX_ACTIVE_ALARMS}")
        };
        let has_timers = !timers.is_empty();
        let view = cx.weak_entity();
        let handle = drag_handle(
            &self.areas,
            theme.colors.muted_text,
            theme,
            scale,
            move |event, cx| {
                let _ = view.update(cx, |_, cx| cx.emit(AlarmEvent::Handle(event)));
            },
        )
        .debug_selector(|| "alarm-drag-handle".to_owned());
        let close = widgets::OverlayTitleBar::new(
            feature::ALARM,
            widgets::CloseAction::new(
                "alarm-close",
                cx.listener(|_, _, _, cx| cx.emit(AlarmEvent::Close)),
            ),
        )
        .trailing(handle);
        let body = div()
            .id("alarm-body")
            .flex_1()
            .flex()
            .flex_col()
            .gap(theme.px(6., scale))
            .px(theme.px(12., scale))
            .py(theme.px(10., scale))
            .when_else(
                has_timers,
                |body| {
                    body.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .flex_shrink_0()
                            .gap(theme.px(4., scale))
                            .debug_selector(|| "alarm-timers".to_owned())
                            .children(timers),
                    )
                },
                |body| {
                    body.child(
                        div()
                            .flex_shrink_0()
                            .text_color(theme.colors.muted_text)
                            .child("설정 > 알람에서 타이머를 추가하세요."),
                    )
                },
            )
            .child(draft_row)
            .child(options_row)
            .child(
                div()
                    .flex_1()
                    // 제목과 알람 한 줄은 늘 보인다.
                    .min_h(theme.px(if stack_alarm && active > 0 { 112. } else { 80. }, scale))
                    .mt(theme.px(2., scale))
                    .pt(theme.px(6., scale))
                    .border_t(theme::border_width(scale))
                    .border_color(theme.colors.line)
                    .flex()
                    .flex_col()
                    .gap(theme.px(6., scale))
                    .when_else(
                        active == 0,
                        |section| {
                            section.child(widgets::empty_state_with_hint(
                                "진행 중인 알람 없음",
                                if read_only {
                                    "알람 파일을 저장할 수 없어 새로 시작할 수 없습니다"
                                } else {
                                    "위 버튼을 누르면 바로 시작합니다"
                                },
                                theme,
                                scale,
                            ))
                        },
                        |section| {
                            let list = div()
                                .id("alarm-list")
                                .debug_selector(|| "alarm-list".to_owned())
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(theme.px(6., scale))
                                .pr(theme::px(widgets::TRACK_WIDTH, scale))
                                .children(running);
                            section
                                .child(
                                    widgets::section_title(count.clone(), theme, scale)
                                        .text_color(if read_only {
                                            theme.colors.warning_text
                                        } else {
                                            theme.colors.muted_text
                                        })
                                        .debug_selector(move || {
                                            format!("alarm-running-count:{count}")
                                        }),
                                )
                                .child(
                                    widgets::scroll_area(list, &self.scroll, "alarm", scale)
                                        .flex_1(),
                                )
                        },
                    ),
            );
        widgets::overlay_panel(
            close,
            widgets::OverlayBody::Scroll(widgets::OverlayScroll::new(
                body,
                &self.body_scroll,
                "alarm-body",
                widgets::OverlayScrollbar::Overlay,
            )),
            None,
            theme,
            scale,
        )
        .size_full()
    }
}

pub(crate) struct AlarmWindow {
    window: OverlayWindow<AlarmView>,
    _close_subscription: Subscription,
    placement: TransientPlacement,
    mover: WindowMover,
    preview: Option<PhysicalRect>,
}

/// `moved`가 있으면 그 왼쪽 위에, 없으면 게임 창 위쪽 가운데에 둔다.
fn alarm_rect(client: PhysicalRect, moved: Option<PhysicalRect>, font_size: u8) -> PhysicalRect {
    let width = (420 * u32::from(font_size)).div_ceil(14);
    let (x, y) = moved.map_or_else(
        || {
            (
                client
                    .x
                    .saturating_add_unsigned(client.width.saturating_sub(width) / 2),
                client.y.saturating_add(48),
            )
        },
        |rect| (rect.x, rect.y),
    );
    clamp_into(
        PhysicalRect {
            x,
            y,
            width,
            height: (360 * u32::from(font_size)).div_ceil(14),
        },
        client,
    )
}

impl AlarmWindow {
    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    pub(crate) async fn open(
        cx: &mut AsyncApp,
        model: Entity<QolModel>,
        client: PhysicalRect,
        scale: f32,
        on_event: impl Fn(WindowId, AlarmEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let areas = Rc::default();
        let mover = WindowMover::always_clickable(Rc::clone(&areas));
        let (window, subscription, _) = open_subscribed(
            cx,
            OverlayKind::Notepad,
            SurfaceKind::Alarm,
            scale,
            move |font| alarm_rect(client, None, font),
            move |cx| AlarmView::with_areas(model, areas, cx),
            move |id, event: &AlarmEvent| on_event(id, *event),
        )
        .await?;
        Ok(Self {
            window,
            _close_subscription: subscription,
            placement: TransientPlacement::Hidden,
            mover,
            preview: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn test_open(app: &mut gpui::TestAppContext) -> Self {
        let model = app.new(|_| QolModel::default());
        let view = AlarmView {
            model,
            body_scroll: gpui::ScrollHandle::new(),
            scroll: gpui::ScrollHandle::new(),
            draft_secs: 0,
            wheel_lines: 0.,
            repeat: false,
            areas: Rc::default(),
        };
        Self {
            window: OverlayWindow::test_window(
                app,
                crate::overlay::WindowTheme::Overlay(OverlayKind::Notepad),
                view,
            ),
            _close_subscription: Subscription::new(|| {}),
            placement: TransientPlacement::Hidden,
            mover: WindowMover::default(),
            preview: None,
        }
    }

    pub(crate) fn mover(&self) -> &WindowMover {
        &self.mover
    }

    pub(crate) fn start_drag(&mut self, press: PrimaryPress) {
        self.mover.start(press, self.placement.rect());
    }

    pub(crate) fn cancel_drag(&mut self) {
        self.mover.cancel();
        self.preview = None;
    }

    /// 놓은 순간에만 저장할 위치를 돌려준다. 게임 클라이언트 기준이다.
    pub(crate) fn poll_drag(
        &mut self,
        cx: &mut AsyncApp,
        client: Option<PhysicalRect>,
        cursor: Option<PhysicalPoint>,
        buttons: PrimaryButtons,
    ) -> Option<PhysicalRect> {
        let before = self.mover.handle_state();
        let bounds = self.placement.rect().zip(client);
        let step = self.mover.poll(bounds, cursor, buttons, |_| true);
        let (_, saved) = step.settle(self.mover.dragging(), &mut self.preview);
        if self.mover.handle_state() != before {
            self.refresh(cx);
        }
        saved
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub(crate) fn refresh(&self, cx: &mut AsyncApp) {
        let _ = self.window.handle().update(cx, |_, _, cx| cx.notify());
    }

    pub(crate) fn place(
        &mut self,
        client: PhysicalRect,
        saved: Option<PhysicalRect>,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = alarm_rect(client, self.preview.or(saved), font_size);
        self.placement
            .place_in_foreground(self.window.hwnd(), rect, foreground)
    }

    pub(crate) fn close(mut self, cx: &mut AsyncApp) {
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
    }
}

#[cfg(test)]
mod placement_tests {
    use exile_core::geometry::PhysicalRect;

    use super::alarm_rect;

    #[test]
    fn a_moved_alarm_keeps_its_corner_and_stays_in_the_game_window() {
        let client = PhysicalRect {
            x: -1000,
            y: 100,
            width: 1000,
            height: 600,
        };
        let at = |x, y| PhysicalRect {
            x,
            y,
            width: 420,
            height: 360,
        };
        assert_eq!(alarm_rect(client, None, 14), at(-710, 148));
        for (moved, expected) in [
            (at(-900, 200), at(-900, 200)),
            (at(-100, 650), at(-420, 340)),
            (at(-3000, -50), at(-1000, 100)),
        ] {
            assert_eq!(alarm_rect(client, Some(moved), 14), expected);
        }
    }
}

#[cfg(test)]
pub(crate) mod persistence_tests {
    use std::time::Instant;

    use exile_core::notepad::{AlarmKind, Reading};

    use super::QolModel;

    #[test]
    fn corrupt_notepad_warning_names_only_the_backup_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        std::fs::write(&path, b"{").unwrap();

        let warning = QolModel::load(path, Rc::default()).load_warning.unwrap();
        let backup = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name();
        let name = backup.to_str().unwrap();
        assert!(name.starts_with(&format!("{}.broken-", exile_core::notepad::FILE)));
        assert!(warning.contains(name));
        assert!(!warning.contains(dir.path().to_str().unwrap()));
    }

    use crate::save_queue::{SaveDone, SaveQueue};
    use std::{cell::RefCell, rc::Rc};

    type SharedQueue = Rc<RefCell<Option<SaveQueue>>>;

    pub(crate) fn save_queue() -> (SharedQueue, async_channel::Receiver<SaveDone>) {
        let (done, saves) = async_channel::unbounded();
        (Rc::new(RefCell::new(Some(SaveQueue::start(done)))), saves)
    }

    #[test]
    fn failed_background_save_keeps_the_notes_and_a_retry_writes_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = save_queue();
        let mut model = QolModel::load(path.clone(), queue);
        std::fs::create_dir(&path).unwrap();

        let mut notes = model.notes.clone();
        notes.rename_tab("보스");
        assert!(model.save(notes).unwrap());
        assert_eq!(model.notes.tabs[0].title, "보스");
        model.finish_save(&saves.recv_blocking().unwrap());
        assert!(model.save_failed());

        std::fs::remove_dir(&path).unwrap();
        model.retry_failed_save();
        model.finish_save(&saves.recv_blocking().unwrap());
        assert!(!model.save_failed());
        assert_eq!(
            QolModel::load(path, Rc::default()).notes.tabs[0].title,
            "보스"
        );
    }

    #[test]
    fn shutdown_retries_the_latest_notes_and_alarm_together() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = save_queue();
        let mut model = QolModel::load(path.clone(), Rc::clone(&queue));
        std::fs::create_dir(&path).unwrap();

        let mut notes = model.notes.clone();
        notes.tabs[0].title = "보스\n공략".into();
        model.save(notes).unwrap();
        assert!(saves.recv_blocking().unwrap().result.is_err());

        let now = Instant::now();
        model
            .update_alarms(now, |clock| clock.start(now, AlarmKind::Stopwatch, None))
            .unwrap();
        let failed = saves.recv_blocking().unwrap();
        assert!(failed.result.is_err());
        assert_eq!(model.notes.tabs[0].title, "보스\n공략");

        std::fs::remove_dir(&path).unwrap();
        queue.borrow_mut().take().unwrap().shutdown();
        let retried = saves.recv_blocking().unwrap();
        assert_eq!(retried.target, crate::save_queue::SaveTarget::Notes);
        assert_eq!(retried.generation, failed.generation);
        retried.result.unwrap();
        let saved: exile_core::notepad::NotepadStore =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.tabs[0].title, "보스공략");
        assert_eq!(saved.alarms, model.notes.alarms);
        assert_eq!(saved.alarms[0].kind, AlarmKind::Stopwatch);
    }

    #[test]
    fn an_older_save_result_does_not_hide_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, _saves) = save_queue();
        let mut model = QolModel::load(path.clone(), queue);
        for title in ["하나", "둘"] {
            let mut notes = model.notes.clone();
            notes.rename_tab(title);
            model.save(notes).unwrap();
        }
        let done = |generation, result| SaveDone {
            target: crate::save_queue::SaveTarget::Notes,
            path: path.clone(),
            generation,
            result,
        };
        model.finish_save(&done(2, Err("파일 저장 실패".into())));
        model.finish_save(&done(1, Ok(())));
        assert!(model.save_failed());
    }

    #[test]
    fn running_alarms_survive_a_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = save_queue();
        let mut model = QolModel::load(path.clone(), Rc::clone(&queue));
        let now = Instant::now();
        model
            .update_alarms(now, |clock| {
                clock.start(
                    now,
                    AlarmKind::Countdown {
                        total_secs: 300,
                        repeat: false,
                    },
                    None,
                )
            })
            .unwrap();
        saves.recv_blocking().unwrap().result.unwrap();

        let reloaded = QolModel::load(path.clone(), queue);
        let [alarm] = reloaded.clock.active() else {
            panic!("restored {} alarms", reloaded.clock.active().len());
        };
        assert_eq!(alarm.label, "5분 알람");
        assert!(matches!(
            alarm.reading(Instant::now()),
            Reading::Remaining(298..=300)
        ));

        let mut model = reloaded;
        let id = model.clock.active()[0].id;
        model
            .update_alarms(Instant::now(), |clock| clock.cancel(id).then_some(()))
            .unwrap();
        saves.recv_blocking().unwrap().result.unwrap();
        assert!(
            QolModel::load(path, Rc::default())
                .clock
                .active()
                .is_empty()
        );
    }

    #[test]
    fn a_read_only_file_keeps_the_last_committed_clock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let (queue, saves) = save_queue();
        let mut model = QolModel::load(path.clone(), queue);
        let now = Instant::now();
        model.read_only = true;
        assert!(
            model
                .update_alarms(now, |clock| clock.start(
                    now,
                    AlarmKind::Countdown {
                        total_secs: 300,
                        repeat: false
                    },
                    None
                ))
                .is_none()
        );
        assert!(model.clock.active().is_empty());

        model.read_only = false;
        let id = model
            .update_alarms(now, |clock| {
                clock.start(
                    now,
                    AlarmKind::Countdown {
                        total_secs: 300,
                        repeat: false,
                    },
                    None,
                )
            })
            .unwrap();
        model.read_only = true;
        assert!(
            model
                .update_alarms(now, |clock| clock.cancel(id).then_some(()))
                .is_none()
        );
        let deadline = model.clock.active()[0].at;
        let expire = |clock: &mut exile_core::notepad::AlarmClock| {
            let expired = clock.expired(deadline);
            clock.mark_shown(|_| true);
            (!expired.is_empty()).then_some(expired)
        };
        assert!(model.update_alarms(deadline, expire).is_none());
        assert_eq!(model.clock.active()[0].id, id);
        saves.recv_blocking().unwrap().result.unwrap();
        assert_eq!(
            QolModel::load(path.clone(), Rc::default()).notes.alarms,
            model.notes.alarms
        );

        model.read_only = false;
        assert_eq!(model.update_alarms(deadline, expire).unwrap()[0].id, id);
        assert!(model.update_alarms(deadline, expire).is_none());
        saves.recv_blocking().unwrap().result.unwrap();
        let reloaded = QolModel::load(path, Rc::default());
        let [alarm] = reloaded.clock.active() else {
            panic!("the ended alarm stays listed to count overtime");
        };
        assert!(alarm.notice == exile_core::notepad::AlarmNotice::Shown && !alarm.missed);
    }
}

#[cfg(test)]
mod view_tests {
    use std::time::Instant;

    use gpui::{AppContext as _, Modifiers, TestAppContext, px, size};

    use exile_core::notepad::{AlarmKind, MAX_ACTIVE_ALARMS, Reading};

    use super::{AlarmView, QolModel, alarm_row_border, pause_button_kind};
    use crate::ui::theme::{self, Theme};
    use crate::ui::widgets::ButtonKind;

    #[test]
    fn resume_button_is_normal_and_overtime_row_uses_warning_border() {
        let colors = theme::Palette::of(Default::default());
        assert_eq!(pause_button_kind(false), ButtonKind::Normal);
        assert_eq!(pause_button_kind(true), ButtonKind::Disabled);
        assert_eq!(
            alarm_row_border(Reading::Overtime(1), &colors),
            colors.warning_border
        );
        assert_eq!(
            alarm_row_border(Reading::Remaining(1), &colors),
            colors.line
        );
        assert_eq!(alarm_row_border(Reading::Paused(1), &colors), colors.line);
        assert_eq!(alarm_row_border(Reading::Elapsed(1), &colors), colors.line);
    }

    #[gpui::test]
    fn a_full_page_of_wheel_input_steps_the_alarm_digit_once(app: &mut TestAppContext) {
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let model = app.new(|_| QolModel::default());
        let (_, mut cx) = app.add_window_view(|_, cx| AlarmView::new(model, cx));
        let minutes = cx.debug_bounds("alarm-draft-cell-60").unwrap().center();
        for (pages, expected) in [
            (0.5, "alarm-draft:00:00"),
            (0.5, "alarm-draft:01:00"),
            (-1., "alarm-draft:00:00"),
        ] {
            cx.simulate_event(gpui::ScrollEvent {
                position: minutes,
                delta: gpui::ScrollDelta::Pages(gpui::point(0., pages)),
                ..Default::default()
            });
            cx.run_frame();
            assert!(cx.debug_bounds(expected).is_some(), "{expected}");
        }
    }

    #[test]
    fn read_only_alarm_window_says_alarms_cannot_start_or_change() {
        let mut app = TestAppContext::single();
        app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
        let model = app.new(|_| QolModel {
            read_only: true,
            ..QolModel::default()
        });
        let source = model.clone();
        let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
        cx.simulate_resize(size(px(420.), px(360.)));
        cx.run_frame();
        assert!(
            cx.debug_bounds("알람 파일을 저장할 수 없어 새로 시작할 수 없습니다")
                .is_some()
        );
        assert!(
            cx.debug_bounds("위 버튼을 누르면 바로 시작합니다")
                .is_none()
        );
        let preset = cx.debug_bounds("alarm-start-5").unwrap().center();
        cx.simulate_click(preset, Modifiers::default());
        assert!(model.read_with(&cx, |data, _| data.clock.active().is_empty()));

        model.update(&mut cx, |data, cx| {
            data.clock.start(
                Instant::now(),
                AlarmKind::Countdown {
                    total_secs: 300,
                    repeat: false,
                },
                None,
            );
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        assert!(
            cx.debug_bounds(
                "alarm-running-count:진행 중 1/4 | 알람 파일을 저장할 수 없어 바꿀 수 없습니다"
            )
            .is_some()
        );
        let cancel = cx.debug_bounds("alarm-cancel-1").unwrap().center();
        cx.simulate_click(cancel, Modifiers::default());
        assert_eq!(model.read_with(&cx, |data, _| data.clock.active().len()), 1);
    }

    #[test]
    fn named_timer_button_starts_and_restarts_its_countdown_even_when_full() {
        let mut app = TestAppContext::single();
        app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
        let mut notes = exile_core::notepad::NotepadStore::default();
        assert!(notes.save_timer("오니", 90));
        let model = app.new(|_| QolModel {
            notes,
            ..QolModel::default()
        });
        let source = model.clone();
        let (_, mut cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
        cx.simulate_resize(size(px(420.), px(360.)));
        cx.run_frame();
        let timer = cx.debug_bounds("alarm-timer-오니").unwrap().center();
        cx.simulate_click(timer, Modifiers::default());
        let first = model.read_with(&cx, |data, _| {
            let [alarm] = data.clock.active() else {
                panic!("one alarm runs");
            };
            assert_eq!(alarm.label, "오니");
            alarm.id
        });

        model.update(&mut cx, |data, cx| {
            for _ in 1..MAX_ACTIVE_ALARMS {
                data.clock.start(Instant::now(), AlarmKind::Stopwatch, None);
            }
            cx.notify();
        });
        cx.run_until_parked_with_frame();
        let timer = cx.debug_bounds("alarm-timer-오니").unwrap().center();
        cx.simulate_click(timer, Modifiers::default());
        model.read_with(&cx, |data, _| {
            let named = data
                .clock
                .active()
                .iter()
                .filter(|alarm| alarm.label == "오니")
                .collect::<Vec<_>>();
            assert_eq!(named.len(), 1);
            assert_ne!(named[0].id, first);
            assert_eq!(data.clock.active().len(), MAX_ACTIVE_ALARMS);
        });
    }
}
