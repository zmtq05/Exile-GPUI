// 원본: zed-industries/zed b54cc1d crates/gpui/examples/input.rs, Apache-2.0,
// Copyright 2022 - 2025 Zed Industries, Inc. 이 저장소에서 고쳐 썼다(THIRD_PARTY_NOTICES.md).

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::VecDeque,
    future::Future,
    ops::Range,
    rc::Rc,
};

use async_channel::Sender;
use exile_core::colored_text::ColoredText;
use exile_platform::clipboard::{self, ClipboardWriteOutcome};
use futures::{channel::oneshot, future::BoxFuture};
use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, ClipboardKind, ContentMask, Context, CursorStyle,
    DispatchPhase, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, Global, GlobalElementId, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ScrollHandle, SharedString, Size, Style, Subscription, TextRun, TextStyle, UTF16Selection,
    UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};

use super::text_rows::TextRows;
use super::theme;
use super::widgets;
use crate::{copy::notice, session::NoticeLevel};

const CLIPBOARD_QUEUE_CAPACITY: usize = 8;
const UNDO_LIMIT: usize = 100;
const MULTILINE_MIN_ROWS: f32 = 5.;
const MULTILINE_MAX_ROWS: f32 = 12.;
pub(super) const COPY_ERROR: &str = notice::COPY_FAILED;

pub struct TextInputClipboard {
    jobs: Sender<ClipboardJob>,
    worker: RefCell<Option<BoxFuture<'static, ()>>>,
    sequence: Box<dyn Fn() -> u32>,
}

type ClipboardRead = Result<(u32, Option<String>), clipboard::ClipboardError>;
type PasteRead = oneshot::Receiver<ClipboardRead>;

enum PasteStep {
    Read(PasteRead),
    Newline,
    Submit,
}

enum ClipboardJob {
    Read(oneshot::Sender<ClipboardRead>),
    Write(String, u32, oneshot::Sender<ClipboardWriteOutcome>),
}

impl Global for TextInputClipboard {}

impl TextInputClipboard {
    /// 읽기는 번호와 글(없으면 None)을, 쓰기는 성공한 경우 새 번호를 돌려준다.
    pub fn new<F>(
        read: impl Fn() -> ClipboardRead + Send + 'static,
        write: impl Fn(String) -> F + Send + 'static,
    ) -> Self
    where
        F: Future<Output = Option<u32>> + Send + 'static,
    {
        Self::with_sequence(
            read,
            move |text, _| {
                let result = write(text);
                async move {
                    result.await.map_or(ClipboardWriteOutcome::Skipped, |seq| {
                        ClipboardWriteOutcome::Written(Some(seq))
                    })
                }
            },
            || 0,
        )
    }

    fn with_sequence<F>(
        read: impl Fn() -> ClipboardRead + Send + 'static,
        write: impl Fn(String, u32) -> F + Send + 'static,
        sequence: impl Fn() -> u32 + 'static,
    ) -> Self
    where
        F: Future<Output = ClipboardWriteOutcome> + Send + 'static,
    {
        let (jobs, queue) = async_channel::bounded(CLIPBOARD_QUEUE_CAPACITY);
        let worker: BoxFuture<'static, ()> = Box::pin(async move {
            let mut writes = VecDeque::with_capacity(CLIPBOARD_QUEUE_CAPACITY);
            while let Ok(job) = queue.recv().await {
                match job {
                    ClipboardJob::Read(result) => {
                        let _ = result.send(read());
                    }
                    ClipboardJob::Write(text, expected, result) => {
                        let expected = Self::sequence_after_own_writes(expected, &writes);
                        let written = write(text, expected).await;
                        if let ClipboardWriteOutcome::Written(Some(sequence)) = written {
                            if writes.len() == CLIPBOARD_QUEUE_CAPACITY {
                                writes.pop_front();
                            }
                            writes.push_back((expected, sequence));
                        }
                        let _ = result.send(written);
                    }
                }
            }
        });
        Self {
            jobs,
            worker: RefCell::new(Some(worker)),
            sequence: Box::new(sequence),
        }
    }

    fn sequence_after_own_writes(mut expected: u32, writes: &VecDeque<(u32, u32)>) -> u32 {
        for &(from, to) in writes {
            if expected == from {
                expected = to;
            }
        }
        expected
    }

    #[cfg(windows)]
    pub(crate) fn platform() -> Self {
        Self::with_sequence(
            clipboard::try_read_text,
            |text, expected| async move {
                clipboard::write_text_if_sequence(&text, expected)
                    .unwrap_or(ClipboardWriteOutcome::Skipped)
            },
            clipboard::sequence,
        )
    }

    fn submit(&self, job: ClipboardJob, cx: &App) {
        if let Some(worker) = self.worker.borrow_mut().take() {
            cx.background_executor().spawn(worker).detach();
        }
        // 가득 찬 큐에서 요청이 버려지면 응답 채널도 닫힌다.
        let _ = self.jobs.try_send(job);
    }

    fn write(&self, text: String, cx: &App) -> oneshot::Receiver<ClipboardWriteOutcome> {
        let (result, written) = oneshot::channel();
        self.submit(ClipboardJob::Write(text, (self.sequence)(), result), cx);
        written
    }

    pub(crate) fn copy_text(text: String, cx: &mut App) -> impl Future<Output = bool> + use<> {
        let written = if let Some(io) = cx.try_global::<Self>() {
            Some(io.write(text, cx))
        } else {
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text));
            None
        };
        async move {
            match written {
                Some(result) => matches!(result.await, Ok(ClipboardWriteOutcome::Written(_))),
                None => true,
            }
        }
    }

    pub(super) fn read_text(
        cx: &mut App,
    ) -> impl Future<Output = Result<Option<String>, clipboard::ClipboardError>> + use<> {
        let read = if let Some(io) = cx.try_global::<Self>() {
            let expected = clipboard::sequence();
            let (result, text) = oneshot::channel();
            io.submit(ClipboardJob::Read(result), cx);
            Err((expected, text))
        } else {
            Ok(cx
                .read_clipboard(ClipboardKind::Standard)
                .and_then(|item| item.text()))
        };
        async move {
            match read {
                Ok(text) => Ok(text),
                Err((expected, text)) => {
                    let (sequence, text) =
                        text.await.unwrap_or(Err(clipboard::ClipboardError::Open))?;
                    if !clipboard::matches_sequence(sequence, expected) {
                        return Err(clipboard::ClipboardError::Read);
                    }
                    Ok(text)
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    Submit,
}

/// 마지막 편집에서 한도를 넘어 반영하지 못한 부분.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Overflow {
    pub lines: usize,
    pub chars: bool,
}

struct Snapshot {
    content: ColoredText,
    selected_range: Range<usize>,
    selection_reversed: bool,
}

/// 여러 줄 입력에서 마지막으로 복사한 글. 클립보드에는 글자만 넣으므로, 클립보드가 그대로일
/// 때 붙여넣으면 색을 되살린다. 번호는 [`TextInputClipboard`]로 복사했을 때만 있다.
struct CopiedText {
    sequence: Option<u32>,
    text: ColoredText,
}

impl Global for CopiedText {}

/// 여러 줄 입력에만 있는 상태.
/// 커서를 따라 움직일 스크롤 화면.
#[derive(Clone, Default)]
pub(super) struct CaretScroll {
    pub(super) scroll: ScrollHandle,
    /// 화면 아래쪽에서 띠가 가린 높이.
    pub(super) covered: Rc<Cell<Pixels>>,
}

impl CaretScroll {
    fn shows(&self, covered: Pixels, top: Pixels, height: Pixels) -> bool {
        let view = self.scroll.bounds();
        top >= view.top() && top + height <= view.bottom() - covered
    }
}

struct Wrap {
    /// 여러 줄 입력은 자기 본문을, 나머지는 칸이 놓인 화면을 움직인다.
    page: CaretScroll,
    /// 마지막으로 그릴 때 띠가 가린 높이.
    covered: Pixels,
    follow_caret: bool,
    goal_x: Option<Pixels>,
}

impl Wrap {
    fn new(page: CaretScroll) -> Self {
        Self {
            page,
            covered: Pixels::ZERO,
            follow_caret: false,
            goal_x: None,
        }
    }
}

struct Multiline {
    max_lines: usize,
    overflow: Option<Overflow>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// 이어서 친 글자의 끝. 여기서 계속 치면 한 번에 되돌린다.
    typing_end: Option<usize>,
    /// 커서를 옮기기 전까지 치는 글자의 색. 없으면 앞 글자의 색을 잇는다.
    typing_color: Option<Option<u32>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InputStyle {
    Field,
    Frameless,
    Stepper,
    Inline,
    Tab,
}

impl InputStyle {
    fn centered(self) -> bool {
        matches!(self, Self::Stepper | Self::Tab)
    }

    fn frame(self, theme: &theme::Theme, scale: f32, focused: bool) -> gpui::Div {
        let field = || widgets::settings_field(theme, scale);
        match self {
            Self::Field => field().when(focused, |field| {
                field
                    .border_color(theme.colors.focus_border)
                    .bg(theme.colors.settings_focus)
            }),
            Self::Frameless => field()
                .min_h(theme.px(26., scale))
                .rounded_none()
                .bg(gpui::transparent_black())
                .border_color(gpui::transparent_black()),
            Self::Stepper | Self::Inline | Self::Tab => div()
                .flex()
                .flex_col()
                .justify_center()
                .min_h(theme.px(if self == Self::Stepper { 24. } else { 26. }, scale))
                .when(self.centered(), |field| field.px(theme.px(3., scale)))
                .when(self != Self::Tab, |field| {
                    field.border_b(theme::border_width(scale)).border_color(
                        if focused || self == Self::Inline {
                            theme.colors.focus_border
                        } else {
                            gpui::transparent_black().into()
                        },
                    )
                }),
        }
    }
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: ColoredText,
    max_chars: Option<usize>,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    revision: u64,
    pending_paste: Option<VecDeque<PasteStep>>,
    paste_failed: bool,
    clipboard_focus: Option<(Subscription, Subscription)>,
    last_layout: Option<TextRows>,
    last_bounds: Option<Bounds<Pixels>>,
    in_disabled: bool,
    scroll_x: Pixels,
    is_selecting: bool,
    style: InputStyle,
    background: Option<u32>,
    wrap: Option<Wrap>,
    multiline: Option<Multiline>,
    note: fn(&str) -> Option<FieldNote>,
    /// 글과 상관없이 지금 더할 수 없는 까닭. 칸을 가진 화면이 그릴 때마다 적는다.
    blocked: Cell<Option<&'static str>>,
}

/// 입력 칸 안 오른쪽 끝에 적는 짧은 말. 단계가 있으면 그 색으로 칸을 두른다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FieldNote {
    pub(super) text: SharedString,
    pub(super) level: Option<NoticeLevel>,
}

impl FieldNote {
    pub(super) fn error(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            level: Some(NoticeLevel::Error),
        }
    }

    /// 글자 수 제한을 넘었을 때만 `201/200`처럼 적는다.
    pub(super) fn over_limit(text: &str, max: usize) -> Option<Self> {
        let count = text.chars().count();
        (count > max).then(|| Self::error(format!("{count}/{max}")))
    }
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn new(text: impl Into<String>, cx: &mut Context<Self>) -> Self {
        let mut content = text.into();
        content.retain(|ch| !ch.is_control());
        let end = content.len();
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            content: content.into(),
            max_chars: None,
            selected_range: end..end,
            selection_reversed: false,
            marked_range: None,
            revision: 0,
            pending_paste: None,
            paste_failed: false,
            clipboard_focus: None,
            last_layout: None,
            last_bounds: None,
            in_disabled: false,
            scroll_x: Pixels::ZERO,
            is_selecting: false,
            style: InputStyle::Field,
            background: None,
            wrap: None,
            multiline: None,
            note: |_| None,
            blocked: Cell::new(None),
        }
    }

    /// 글을 읽어 칸 안 오른쪽 끝에 적을 말을 정한다. 한 줄 입력에만 쓴다.
    pub(super) fn with_note(mut self, note: fn(&str) -> Option<FieldNote>) -> Self {
        self.note = note;
        self
    }

    pub(super) fn tab_stop(&self) -> widgets::FocusedStop {
        if self.in_disabled {
            widgets::FocusedStop::Disabled
        } else {
            widgets::FocusedStop::At(self.caret_row_or_field())
        }
    }

    fn caret_row_or_field(&self) -> Bounds<Pixels> {
        let field = self.last_bounds.unwrap_or_default();
        let (Some(wrap), Some(rows)) = (&self.wrap, &self.last_layout) else {
            return field;
        };
        let mut top = field.top() + rows.position(self.cursor_offset()).y;
        if self.multiline.is_some() {
            let view = wrap.page.scroll.bounds();
            top = top.min(view.bottom() - rows.line_height()).max(view.top());
        }
        Bounds::new(
            point(field.left(), top),
            size(field.size.width, rows.line_height()),
        )
    }

    /// 지금 글에 붙는 말. 조합이 끝나지 않은 글은 틀렸다고 하지 않는다.
    pub(super) fn note(&self) -> Option<FieldNote> {
        if let Some(blocked) = self.blocked.get().filter(|_| !self.text().is_empty()) {
            return Some(FieldNote {
                text: blocked.into(),
                level: Some(NoticeLevel::Warning),
            });
        }
        (self.note)(self.text()).filter(|note| note.level.is_none() || !self.is_composing())
    }

    pub(super) fn set_blocked(&self, blocked: Option<&'static str>) {
        self.blocked.set(blocked);
    }

    /// Enter로 줄을 나누는 입력. `with_max_chars`는 한 줄의 글자 수를 제한한다.
    pub fn multiline(text: ColoredText, max_lines: usize, cx: &mut Context<Self>) -> Self {
        let mut input = Self::new("", cx);
        let end = text.text().len();
        input.content = text;
        input.selected_range = end..end;
        input.wrap = Some(Wrap::new(CaretScroll::default()));
        input.multiline = Some(Multiline {
            max_lines,
            overflow: None,
            undo: Vec::new(),
            redo: Vec::new(),
            typing_end: None,
            typing_color: None,
        });
        input
    }

    pub fn with_max_chars(mut self, max_chars: usize) -> Self {
        self.max_chars = Some(max_chars);
        self
    }

    /// 줄을 나누지 못하는 글도 칸 너비에 맞춰 접어 모두 보인다. 커서가 벗어나면 `page`를 움직인다.
    pub(super) fn wrapped(mut self, page: CaretScroll) -> Self {
        self.wrap = Some(Wrap::new(page));
        self
    }

    pub(super) fn with_stepper_style(mut self, enabled: bool) -> Self {
        self.style = if enabled {
            InputStyle::Stepper
        } else {
            InputStyle::Field
        };
        self
    }

    pub(super) fn set_background(&mut self, background: Option<u32>, cx: &mut Context<Self>) {
        self.background = background;
        cx.notify();
    }

    pub(super) fn frameless(mut self) -> Self {
        self.style = InputStyle::Frameless;
        self
    }

    pub(super) fn inline(mut self) -> Self {
        self.style = InputStyle::Inline;
        self
    }

    pub(super) fn tab_label(mut self) -> Self {
        self.style = InputStyle::Tab;
        self
    }

    pub(super) fn validated(
        &self,
        field: gpui::Div,
        invalid: bool,
        theme: &theme::Theme,
        scale: f32,
    ) -> gpui::Div {
        if self.style == InputStyle::Stepper {
            widgets::stepper_error(field, invalid, theme, scale)
        } else {
            widgets::invalid_frame(field, invalid, theme, scale)
        }
    }

    pub(super) fn read_only(
        &self,
        placeholder: Option<&'static str>,
        theme: &theme::Theme,
        scale: f32,
    ) -> gpui::Div {
        let text = self.text();
        let label = if text.is_empty() {
            placeholder.unwrap_or_default()
        } else {
            text
        };
        self.style
            .frame(theme, scale, false)
            .flex_1()
            .min_w_0()
            .text_color(theme.colors.muted_text)
            .when(self.style.centered(), |field| field.text_center())
            .child(
                div()
                    .truncate()
                    .debug_selector(|| format!("read-only:{label}"))
                    .child(label.to_owned()),
            )
    }

    pub fn text(&self) -> &str {
        self.content.text()
    }

    pub fn colored_text(&self) -> &ColoredText {
        &self.content
    }

    /// 고른 글자의 색을 바꾼다. 고른 글자가 없으면 이어서 치는 글자의 색을 정한다.
    /// `None`은 색을 지운다.
    pub(super) fn recolor(&mut self, color: Option<u32>, cx: &mut Context<Self>) {
        let Some(multiline) = &mut self.multiline else {
            return;
        };
        if self.selected_range.is_empty() {
            multiline.typing_color = Some(color);
            return;
        }
        let range = self.selected_range.clone();
        let mut content = self.content.clone();
        content.set_color(range.clone(), color);
        if content == self.content {
            return;
        }
        self.end_typing();
        self.record_undo(&range, "");
        self.content = content;
        self.notify_edit(cx);
    }

    /// 고른 글자의 색, 고른 글자가 없으면 이어서 칠 글자의 색. 고른 글자의 색이 섞였으면 없다.
    pub(super) fn current_color(&self) -> Option<Option<u32>> {
        if let Some(color) = self.multiline.as_ref()?.typing_color {
            return Some(color);
        }
        let range = &self.selected_range;
        if range.is_empty() {
            return Some(self.content.color_for_insert(range));
        }
        let selected = self.content.slice(range.clone());
        let mut colors = selected
            .runs()
            .filter(|(text, _)| !text.trim_matches('\n').is_empty())
            .map(|(_, color)| color);
        let first = colors.next().flatten();
        colors.all(|color| color == first).then_some(first)
    }

    pub fn overflow(&self) -> Option<Overflow> {
        self.multiline.as_ref()?.overflow
    }

    pub fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    pub(super) fn is_pasting(&self) -> bool {
        self.pending_paste.is_some()
    }

    pub(super) fn paste_failed(&self) -> bool {
        self.paste_failed
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        self.paste_failed = false;
        self.content = match &mut self.multiline {
            Some(multiline) => {
                multiline.overflow = None;
                multiline.undo.clear();
                multiline.redo.clear();
                multiline.typing_end = None;
                multiline.typing_color = None;
                multi_line(&text)
            }
            None => single_line(&text).into_owned(),
        }
        .into();
        self.last_layout = None;
        let end = self.text().len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.notify_edit(cx);
        // 칸을 채우는 것은 커서를 옮긴 것이 아니므로 화면을 움직이지 않는다.
        if self.multiline.is_none()
            && let Some(wrap) = &mut self.wrap
        {
            wrap.follow_caret = false;
        }
    }

    pub(super) fn reveal_caret(&mut self, cx: &mut Context<Self>) {
        if let Some(wrap) = &mut self.wrap {
            wrap.follow_caret = true;
            cx.notify();
        }
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        self.end_typing_color();
        self.selected_range = 0..self.text().len();
        self.selection_reversed = false;
        self.notify_selection(cx);
    }

    pub fn selection(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    fn invalidate_clipboard_edits(&mut self) {
        self.revision += 1;
        self.pending_paste = None;
    }

    fn selection_changed(&mut self) {
        self.invalidate_clipboard_edits();
        if let Some(wrap) = &mut self.wrap {
            wrap.follow_caret = true;
            wrap.goal_x = None;
        }
    }

    fn notify_edit(&mut self, cx: &mut Context<Self>) {
        self.selection_changed();
        cx.notify();
    }

    fn notify_selection(&mut self, cx: &mut Context<Self>) {
        self.selection_changed();
        let id = cx.entity_id();
        cx.defer(move |cx| {
            cx.with_window(id, |window, _| window.refresh());
        });
    }

    fn watch_clipboard_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clipboard_focus.is_some() {
            return;
        }
        let blur = cx.on_blur(&self.focus_handle, window, |input, _, _| {
            input.invalidate_clipboard_edits();
        });
        // Native deactivation can leave the field's GPUI focus handle selected.
        let activation = cx.observe_window_activation(window, |input, window, _| {
            if !window.is_window_active() {
                input.invalidate_clipboard_edits();
            }
        });
        self.clipboard_focus = Some((blur, activation));
    }

    fn clipboard_edit_is_current(&self, revision: u64, window: &Window) -> bool {
        self.revision == revision && self.focus_handle.is_focused(window) && !self.is_composing()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.end_typing_color();
        let offset = self.text().floor_char_boundary(offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.notify_selection(cx);
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.end_typing_color();
        let offset = self.text().floor_char_boundary(offset);
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.notify_selection(cx);
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.text()[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text()[offset..]
            .chars()
            .next()
            .map_or(self.text().len(), |ch| offset + ch.len_utf8())
    }

    fn word_boundary_before(&self, offset: usize) -> usize {
        word_boundary_before(self.text(), offset)
    }

    fn word_boundary_after(&self, offset: usize) -> usize {
        word_boundary_after(self.text(), offset)
    }

    fn line_start(&self, offset: usize) -> usize {
        self.text()[..offset]
            .rfind('\n')
            .map_or(0, |index| index + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        self.text()[offset..]
            .find('\n')
            .map_or(self.text().len(), |index| offset + index)
    }

    /// 화면에 보이는 줄을 따라 위아래로 옮긴다. 짧은 줄을 지나도 처음 가로 위치를 지킨다.
    fn move_vertically(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
        let (Some(rows), Some(wrap)) = (&self.last_layout, &self.wrap) else {
            return;
        };
        let caret = rows.position(self.cursor_offset());
        let goal_x = wrap.goal_x.unwrap_or(caret.x);
        let line_height = rows.line_height();
        let y = if down {
            caret.y + line_height
        } else {
            caret.y - line_height
        };
        let offset = if y < Pixels::ZERO {
            0
        } else if y >= rows.height() {
            self.text().len()
        } else {
            rows.closest_index(point(goal_x, y + line_height / 2.))
        };
        if select {
            self.select_to(offset, cx);
        } else {
            self.move_to(offset, cx);
        }
        if let Some(wrap) = &mut self.wrap {
            wrap.goal_x = Some(goal_x);
        }
    }

    /// 여러 줄 입력에만 있는 키를 처리하고, 처리했으면 true.
    fn on_multiline_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.multiline.is_none() {
            return false;
        }
        let modifiers = event.keystroke.modifiers;
        let shift = modifiers.shift;
        match (event.keystroke.key.as_str(), modifiers.control) {
            ("enter", false) => {
                if let Some(pending) = &mut self.pending_paste {
                    pending.push_back(PasteStep::Newline);
                } else {
                    self.edit(self.selected_range.clone(), "\n", cx);
                }
            }
            (key @ ("up" | "down"), false) => self.move_vertically(key == "down", shift, cx),
            (key @ ("home" | "end"), true) => {
                let to = if key == "home" { 0 } else { self.text().len() };
                if shift {
                    self.select_to(to, cx);
                } else {
                    self.move_to(to, cx);
                }
            }
            ("z", true) => self.step_history(shift, cx),
            ("y", true) if !shift => self.step_history(true, cx),
            _ => return false,
        }
        true
    }

    fn step_history(&mut self, redo: bool, cx: &mut Context<Self>) {
        let Some(multiline) = &mut self.multiline else {
            return;
        };
        let (from, to) = if redo {
            (&mut multiline.redo, &mut multiline.undo)
        } else {
            (&mut multiline.undo, &mut multiline.redo)
        };
        // 취소한 조합은 글이 그대로인 기록을 남긴다.
        let Some(snapshot) =
            std::iter::from_fn(|| from.pop()).find(|step| step.content != self.content)
        else {
            return;
        };
        to.push(Snapshot {
            content: std::mem::replace(&mut self.content, snapshot.content),
            selected_range: self.selected_range.clone(),
            selection_reversed: self.selection_reversed,
        });
        multiline.typing_end = None;
        multiline.typing_color = None;
        multiline.overflow = None;
        self.paste_failed = false;
        self.selected_range = snapshot.selected_range;
        self.selection_reversed = snapshot.selection_reversed;
        self.last_layout = None;
        self.notify_edit(cx);
    }

    /// 편집 직전에 부른다. 조합 중인 글자는 조합을 시작할 때 한 번만 남긴다.
    fn record_undo(&mut self, range: &Range<usize>, text: &str) {
        if self.is_composing() || (range.is_empty() && text.is_empty()) {
            return;
        }
        let Some(multiline) = &mut self.multiline else {
            return;
        };
        let continues = multiline.typing_end == Some(range.start)
            && range.is_empty()
            && !text.contains(char::is_whitespace);
        if !continues {
            if multiline.undo.len() == UNDO_LIMIT {
                multiline.undo.remove(0);
            }
            multiline.undo.push(Snapshot {
                content: self.content.clone(),
                selected_range: self.selected_range.clone(),
                selection_reversed: self.selection_reversed,
            });
        }
        multiline.redo.clear();
    }

    fn replace_content(&mut self, range: &Range<usize>, text: &ColoredText) {
        if !range.is_empty() || !text.text().is_empty() {
            self.paste_failed = false;
        }
        self.record_undo(range, text.text());
        // 마우스를 누르는 도중 같은 글자가 확정되면 다시 그리기 전에 클릭 위치를 계산한다.
        if &self.text()[range.clone()] != text.text() {
            self.last_layout = None;
        }
        self.content.replace(range.clone(), text);
    }

    /// `range`를 `text`로 바꾼다. 색은 [`Self::typed`]를 따른다.
    fn edit(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let typed = self.typed(&range, text);
        if typed.text().is_empty() && !text.is_empty() {
            cx.notify();
            return;
        }
        self.insert(range, typed, cx);
    }

    /// `range`를 `text`로 바꾼다. 한도를 넘는 부분은 버리고, 넣을 수 없으면 그대로 둔다.
    fn insert(&mut self, range: Range<usize>, text: ColoredText, cx: &mut Context<Self>) {
        let Some(new_text) = self.fitting(&range, &text) else {
            cx.notify();
            return;
        };
        if new_text.text().is_empty() && !text.text().is_empty() {
            cx.notify();
            return;
        }
        self.replace_content(&range, &new_text);
        let new_text = new_text.text();
        let end = range.start + new_text.len();
        if let Some(multiline) = &mut self.multiline {
            multiline.typing_end =
                (new_text.chars().count() == 1 && new_text != "\n").then_some(end);
        }
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.notify_edit(cx);
    }

    fn delete_toward(&mut self, offset: usize, cx: &mut Context<Self>) {
        let range = if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();
            cursor.min(offset)..cursor.max(offset)
        } else {
            self.selected_range.clone()
        };
        self.edit(range, "", cx);
    }

    fn copy_selection(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.selected_range.clone();
        if selection.is_empty() {
            return;
        }
        if cut && let Some(limit) = self.max_chars {
            let (before, after) = self.retained_chars(&selection);
            if before + after > limit
                && let Some(multiline) = &mut self.multiline
            {
                multiline.overflow = Some(Overflow {
                    lines: 0,
                    chars: true,
                });
                cx.notify();
                return;
            }
        }
        let copied = self
            .multiline
            .is_some()
            .then(|| self.content.slice(selection.clone()));
        // Windows 프로그램끼리 주고받는 줄바꿈은 CRLF다.
        let text = self.text()[selection.clone()].replace('\n', "\r\n");
        let Some(io) = cx.try_global::<TextInputClipboard>() else {
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text));
            if let Some(text) = copied {
                let sequence = None;
                cx.set_global(CopiedText { sequence, text });
            }
            if cut {
                self.edit(selection, "", cx);
            }
            return;
        };
        let written = io.write(text, cx);
        if cut {
            self.watch_clipboard_focus(window, cx);
        }
        let revision = self.revision;
        cx.spawn_in(window, async move |input, cx| {
            if let Ok(ClipboardWriteOutcome::Written(sequence)) = written.await {
                let _ = cx.update(|window, cx| {
                    if let (Some(sequence), Some(text)) = (sequence, copied) {
                        cx.set_global(CopiedText {
                            sequence: Some(sequence),
                            text,
                        });
                    }
                    if !cut {
                        return;
                    }
                    let _ = input.update(cx, |input, cx| {
                        if input.clipboard_edit_is_current(revision, window) {
                            input.edit(selection, "", cx);
                        }
                    });
                });
            }
        })
        .detach();
    }

    /// 붙여넣은 글은 앞뒤로 친 글자와 따로 되돌린다.
    fn insert_pasted(&mut self, sequence: Option<u32>, text: &str, cx: &mut Context<Self>) {
        self.end_typing();
        let range = self.selected_range.clone();
        let copied = cx
            .try_global::<CopiedText>()
            .filter(|_| self.multiline.is_some())
            .filter(|copied| copied.sequence == sequence && copied.text.text() == multi_line(text))
            .map(|copied| copied.text.clone());
        match copied {
            Some(copied) => self.insert(range, copied, cx),
            None => self.edit(range, text, cx),
        }
        self.end_typing();
    }

    /// 이 입력이 받는 글자만 남기고 이어받을 색을 입힌 글.
    fn typed(&self, range: &Range<usize>, text: &str) -> ColoredText {
        let Some(multiline) = &self.multiline else {
            return single_line(text).into_owned().into();
        };
        let color = multiline
            .typing_color
            .unwrap_or_else(|| self.content.color_for_insert(range));
        let mut typed = ColoredText::default();
        typed.push_str(&multi_line(text), color);
        typed
    }

    fn end_typing_color(&mut self) {
        if let Some(multiline) = &mut self.multiline {
            multiline.typing_color = None;
        }
    }

    fn end_typing(&mut self) {
        if let Some(multiline) = &mut self.multiline {
            multiline.typing_end = None;
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(io) = cx.try_global::<TextInputClipboard>() else {
            if let Some(text) = cx
                .read_clipboard(ClipboardKind::Standard)
                .and_then(|item| item.text())
            {
                self.insert_pasted(None, &text, cx);
            }
            return;
        };
        let (result, text) = oneshot::channel();
        io.submit(ClipboardJob::Read(result), cx);
        if let Some(pending) = &mut self.pending_paste {
            pending.push_back(PasteStep::Read(text));
            return;
        }
        self.watch_clipboard_focus(window, cx);
        self.await_paste(text, VecDeque::new(), window, cx);
    }

    fn await_paste(
        &mut self,
        read: PasteRead,
        steps: VecDeque<PasteStep>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_paste = Some(steps);
        let revision = self.revision;
        cx.spawn_in(window, async move |input, cx| {
            let result = match read.await {
                Ok(Ok((sequence, text))) => Ok(text.map(|text| (sequence, text))),
                _ => Err(()),
            };
            let _ = cx.update(|window, cx| {
                input.update(cx, |input, cx| {
                    if input.clipboard_edit_is_current(revision, window)
                        && let Some(steps) = input.pending_paste.take()
                    {
                        let inserted = input.finish_paste(result, cx);
                        input.continue_paste(steps, inserted, window, cx);
                    }
                })
            });
        })
        .detach();
    }

    fn finish_paste(
        &mut self,
        result: Result<Option<(u32, String)>, ()>,
        cx: &mut Context<Self>,
    ) -> bool {
        let revision = self.revision;
        // 빈 클립보드나 그림, 칸에 들어가지 않는 글은 실패가 아니다. 기다리던 줄바꿈과 제출만 버린다.
        self.paste_failed = result.is_err();
        if let Ok(Some((sequence, text))) = result
            && !text.is_empty()
        {
            self.insert_pasted(Some(sequence), &text, cx);
        }
        let inserted = self.revision != revision;
        if !inserted {
            cx.notify();
        }
        inserted
    }

    fn continue_paste(
        &mut self,
        mut steps: VecDeque<PasteStep>,
        inserted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some(step) = steps.pop_front() {
            match step {
                PasteStep::Read(next) => {
                    self.await_paste(next, steps, window, cx);
                    return;
                }
                PasteStep::Newline if inserted => self.edit(self.selected_range.clone(), "\n", cx),
                PasteStep::Submit if inserted => {
                    cx.emit(TextInputEvent::Submit);
                    if steps.is_empty() {
                        return;
                    }
                    cx.defer_in(window, move |input, window, cx| {
                        if input.focus_handle.is_focused(window) && !input.is_composing() {
                            input.continue_paste(steps, inserted, window, cx);
                        }
                    });
                    return;
                }
                PasteStep::Newline | PasteStep::Submit => {}
            }
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if self.is_composing() || modifiers.alt || modifiers.platform || modifiers.function {
            return;
        }
        if self.on_multiline_key(event, cx) {
            cx.stop_propagation();
            return;
        }
        let shift = modifiers.shift;
        match (keystroke.key.as_str(), modifiers.control) {
            ("backspace", false) if !shift => {
                let to = self.previous_boundary(self.cursor_offset());
                self.delete_toward(to, cx);
            }
            ("delete", false) if !shift => {
                let to = self.next_boundary(self.cursor_offset());
                self.delete_toward(to, cx);
            }
            ("left", true) if shift => {
                let to = self.word_boundary_before(self.cursor_offset());
                self.select_to(to, cx);
            }
            ("left", true) => {
                let to = self.word_boundary_before(self.cursor_offset());
                self.move_to(to, cx);
            }
            ("right", true) if shift => {
                let to = self.word_boundary_after(self.cursor_offset());
                self.select_to(to, cx);
            }
            ("right", true) => {
                let to = self.word_boundary_after(self.cursor_offset());
                self.move_to(to, cx);
            }
            ("left", false) => {
                let to = self.previous_boundary(self.cursor_offset());
                if shift {
                    self.select_to(to, cx);
                } else if self.selected_range.is_empty() {
                    self.move_to(to, cx);
                } else {
                    self.move_to(self.selected_range.start, cx);
                }
            }
            ("right", false) => {
                let to = self.next_boundary(self.cursor_offset());
                if shift {
                    self.select_to(to, cx);
                } else if self.selected_range.is_empty() {
                    self.move_to(to, cx);
                } else {
                    self.move_to(self.selected_range.end, cx);
                }
            }
            (key @ ("up" | "down"), false) if self.wrap.is_some() => {
                self.move_vertically(key == "down", shift, cx);
            }
            (key @ ("home" | "end"), false) => {
                let to = if key == "home" {
                    self.line_start(self.cursor_offset())
                } else {
                    self.line_end(self.cursor_offset())
                };
                if shift {
                    self.select_to(to, cx);
                } else {
                    self.move_to(to, cx);
                }
            }
            ("a", true) if !shift => self.select_all(cx),
            (key @ ("c" | "x"), true) if !shift => self.copy_selection(key == "x", window, cx),
            ("v", true) if !shift => self.paste(window, cx),
            // 붙여넣기가 실패하거나 제출로 칸이 비어도 Enter 자동 반복으로 다시 제출하지 않는다.
            ("enter", false) if !shift => {
                if !event.is_held {
                    if let Some(pending) = &mut self.pending_paste {
                        pending.push_back(PasteStep::Submit);
                    } else {
                        cx.emit(TextInputEvent::Submit);
                    }
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = true;
        let offset = self.index_for_mouse(event.position);
        if event.modifiers.shift {
            self.select_to(offset, cx);
        } else {
            self.move_to(offset, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.cancel_mouse_selection();
    }

    pub(super) fn cancel_mouse_selection(&mut self) {
        self.is_selecting = false;
    }

    fn index_for_mouse(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(rows)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        let local = position - bounds.origin;
        rows.closest_index(point(local.x + self.scroll_x, local.y))
            .min(self.text().len())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        utf8_offset(self.text(), offset)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.text()[..self.text().floor_char_boundary(offset)]
            .chars()
            .map(char::len_utf16)
            .sum()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.offset_from_utf16(range.start);
        start..self.offset_from_utf16(range.end).max(start)
    }

    // 조합 취소 때 온 빈 문자열은 조합 범위가 없으면 선택한 글에 적용하지 않는다.
    fn replacement_range(&self, utf16: Option<Range<usize>>, text: &str) -> Option<Range<usize>> {
        utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .or_else(|| (!text.is_empty()).then(|| self.selected_range.clone()))
    }

    fn retained_chars(&self, range: &Range<usize>) -> (usize, usize) {
        let before = self.text()[self.line_start(range.start)..range.start]
            .chars()
            .count();
        let after = self.text()[range.end..self.line_end(range.end)]
            .chars()
            .count();
        (before, after)
    }

    /// `range`를 바꿀 글자. 칸이 차면 기존 글자 대신 새 글자의 뒤를 버린다.
    /// 앞뒤 줄을 이은 줄이 한도를 넘으면 편집할 수 없으므로 `None`이다.
    fn fitting(&mut self, range: &Range<usize>, text: &ColoredText) -> Option<ColoredText> {
        let max_chars = self.max_chars.unwrap_or(usize::MAX);
        let (before, after) = self.retained_chars(range);
        let Some(multiline) = &mut self.multiline else {
            return Some(text.single_line(max_chars.saturating_sub(before + after)));
        };
        let lines = text.lines();
        let text = text.text();
        let content = self.content.text();
        let kept_breaks = content[..range.start].matches('\n').count()
            + content[range.end..].matches('\n').count();
        let wanted = text.matches('\n').count();
        let breaks = wanted.min(multiline.max_lines.saturating_sub(kept_breaks + 1));
        let mut overflow = Overflow {
            // 복사한 글 끝의 빈 줄은 잃은 것으로 세지 않는다.
            lines: if text == "\n" {
                wanted - breaks
            } else {
                text.trim_end_matches('\n')
                    .matches('\n')
                    .count()
                    .saturating_sub(breaks)
            },
            chars: breaks == 0 && before + after > max_chars,
        };
        let joined_too_long = overflow.chars;
        let mut fitted = ColoredText::default();
        for (index, line) in lines.take(breaks + 1).enumerate() {
            if index > 0 {
                fitted.push_str("\n", None);
            }
            let taken =
                if index == 0 { before } else { 0 } + if index == breaks { after } else { 0 };
            let room = max_chars.saturating_sub(taken);
            overflow.chars |= line.text().chars().count() > room;
            fitted.push(&line.single_line(room));
        }
        multiline.overflow = (overflow != Overflow::default()).then_some(overflow);
        (!joined_too_long).then_some(fitted)
    }
}

/// 줄바꿈을 `\n` 하나로 맞추고 탭은 빈칸으로 바꾼다. 다른 제어 문자는 버린다.
fn multi_line(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter_map(|ch| match ch {
            '\n' | '\r' => Some('\n'),
            '\t' => Some(' '),
            ch if ch.is_control() => None,
            ch => Some(ch),
        })
        .collect()
}

fn utf8_offset(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        if units >= utf16 {
            return index;
        }
        units += ch.len_utf16();
    }
    text.len()
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn word_boundary_after(text: &str, offset: usize) -> usize {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let mut chars = text[offset..].char_indices().peekable();
    while chars.peek().is_some_and(|&(_, ch)| !is_word_char(ch)) {
        chars.next();
    }
    while chars.peek().is_some_and(|&(_, ch)| is_word_char(ch)) {
        chars.next();
    }
    chars
        .peek()
        .map_or(text.len(), |&(index, _)| offset + index)
}

fn word_boundary_before(text: &str, offset: usize) -> usize {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    let mut start = 0;
    let mut chars = text[..offset].char_indices().rev().peekable();
    while chars.peek().is_some_and(|&(_, ch)| !is_word_char(ch)) {
        chars.next();
    }
    while let Some(&(index, ch)) = chars.peek() {
        if !is_word_char(ch) {
            break;
        }
        start = index;
        chars.next();
    }
    start
}

pub(super) fn single_line(text: &str) -> Cow<'_, str> {
    if text.chars().any(char::is_control) {
        Cow::Owned(text.chars().filter(|ch| !ch.is_control()).collect())
    } else {
        Cow::Borrowed(text)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.take().is_some() {
            self.notify_edit(cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Windows의 GPUI는 제어 문자를 여기 오기 전에 버린다(`parse_char_message`). 같게 다뤄
        // 엇나간 Enter·Tab 글자가 조합을 끝내지 않게 한다.
        if !new_text.is_empty() && new_text.chars().all(char::is_control) {
            return;
        }
        if let Some(range) = self.replacement_range(range_utf16, new_text) {
            self.edit(range, new_text, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.replacement_range(range_utf16, new_text) else {
            return;
        };
        let typed = self.typed(&range, new_text);
        let Some(fitted) = self.fitting(&range, &typed) else {
            cx.notify();
            return;
        };
        if fitted.text().is_empty() && !new_text.is_empty() {
            cx.notify();
            return;
        }
        self.replace_content(&range, &fitted);
        let new_text = fitted.text();
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        if self.is_composing() {
            self.cancel_mouse_selection();
        }
        self.selected_range = match new_selected_range_utf16 {
            Some(selected) => {
                let start = range.start + utf8_offset(new_text, selected.start);
                start..(range.start + utf8_offset(new_text, selected.end)).max(start)
            }
            None => {
                let end = range.start + new_text.len();
                end..end
            }
        };
        self.selection_reversed = false;
        self.notify_edit(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let rows = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let (left, right) = (bounds.left(), bounds.right());
        let start = rows.position(range.start);
        let end = rows.position(range.end);
        let x = |x: Pixels| (left + x - self.scroll_x).clamp(left, right);
        let end_x = if end.y == start.y { x(end.x) } else { right };
        let top = bounds.top() + start.y;
        Some(Bounds::from_corners(
            point(x(start.x), top),
            point(end_x, top + rows.line_height()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let local = self.last_bounds?.localize(&position)?;
        let index = self
            .last_layout
            .as_ref()?
            .index_at(point(local.x + self.scroll_x, local.y))?;
        Some(self.offset_to_utf16(index))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.offset_to_utf16(self.text().len()))
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<theme::Theme>();
        let focused = self.focus_handle.is_focused(window);
        self.style
            .frame(theme, scale, focused)
            .id("text-input")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .when_some(self.background, |field, rgb| field.bg(gpui::rgb(rgb)))
            .map(|field| {
                let text = TextElement { input: cx.entity() };
                let Some(wrap) = self.wrap.as_ref().filter(|_| self.multiline.is_some()) else {
                    let field =
                        field.when(self.wrap.is_some(), |field| field.py(theme.px(4., scale)));
                    let Some(note) = self.note() else {
                        return field.child(text);
                    };
                    return field.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme.px(6., scale))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(gpui::relative(0.4))
                                    .overflow_hidden()
                                    .child(text),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .text_color(
                                        note.level.map_or(theme.colors.muted_text, |level| {
                                            widgets::notice_look(level, theme).text
                                        }),
                                    )
                                    .debug_selector(|| format!("input-note:{}", note.text))
                                    .child(note.text.clone()),
                            ),
                    );
                };
                let line_height = window.line_height();
                field
                    .justify_start()
                    .py(theme.px(theme::SETTINGS_FIELD_PADDING, scale))
                    .child(
                        widgets::scroll_area(
                            div()
                                .id("text-input-body")
                                .max_h(line_height * MULTILINE_MAX_ROWS)
                                .pr(theme::px(widgets::TRACK_WIDTH, scale))
                                .child(text),
                            &wrap.page.scroll,
                            "text-input",
                            scale,
                        )
                        .min_h(line_height * MULTILINE_MIN_ROWS),
                    )
            })
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    rows: Option<TextRows>,
    bounds: Bounds<Pixels>,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
    scroll_x: Pixels,
    in_disabled: bool,
}

impl TextInput {
    fn shape(
        &self,
        style: &TextStyle,
        line_height: Pixels,
        wrap_width: Option<Pixels>,
        window: &Window,
    ) -> TextRows {
        let runs = Self::text_runs(
            self.text().len(),
            self.content.colors(),
            self.marked_range.clone().unwrap_or_default(),
            style,
        );
        TextRows::shape(
            self.text().to_owned().into(),
            style.font_size.to_pixels(window.rem_size()),
            &runs,
            wrap_width,
            line_height,
            window,
        )
    }

    fn text_runs(
        len: usize,
        colors: &[(Range<usize>, u32)],
        marked: Range<usize>,
        style: &TextStyle,
    ) -> Vec<TextRun> {
        let mut cuts = vec![0, marked.start, marked.end, len];
        cuts.extend(
            colors
                .iter()
                .flat_map(|(range, _)| [range.start, range.end]),
        );
        cuts.sort_unstable();
        cuts.dedup();
        // ColoredText의 색은 시작점 순서다. 자르는 위치가 앞으로만 가니 끝난 색은 건너뛴다.
        let ordered = colors.is_sorted_by_key(|(range, _)| range.start);
        let mut remaining = colors;
        cuts.windows(2)
            .map(|cut| {
                let at = cut[0];
                let color = if ordered {
                    while remaining.first().is_some_and(|(range, _)| range.end <= at) {
                        remaining = &remaining[1..];
                    }
                    remaining.first().filter(|(range, _)| range.start <= at)
                } else {
                    colors.iter().find(|(range, _)| range.contains(&at))
                }
                .map_or(style.color, |&(_, color)| gpui::rgb(color).into());
                TextRun {
                    len: cut[1] - at,
                    font: style.font(),
                    color,
                    background_color: None,
                    underline: marked.contains(&at).then_some(UnderlineStyle {
                        color: Some(color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    strikethrough: None,
                }
            })
            .collect()
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        if self.input.read(cx).wrap.is_some() {
            let input = self.input.downgrade();
            // 재는 때에는 부모가 정한 글꼴과 줄 높이가 없어 미리 읽어 둔다.
            let text_style = window.text_style();
            let line_height = window.line_height();
            let layout =
                window.request_measured_layout(style, move |known, available, window, cx| {
                    let width = known.width.or(match available.width {
                        AvailableSpace::Definite(width) => Some(width),
                        AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                    });
                    let Some(input) = input.upgrade() else {
                        return Size::default();
                    };
                    let rows = input
                        .read(cx)
                        .shape(&text_style, line_height, width, window);
                    // 글이 상자를 넓히지 않고 상자 폭에 맞춰 접히게 한다.
                    size(width.unwrap_or_default(), rows.height())
                });
            return (layout, ());
        }
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let focused = input.focus_handle.is_focused(window);
        let wrap_width = input.wrap.as_ref().map(|_| bounds.size.width);
        let line_height = window.line_height();
        let rows = input.shape(&window.text_style(), line_height, wrap_width, window);
        let caret = rows.position(input.cursor_offset());
        let mut bounds = bounds;
        let scroll_x = if let Some(wrap) = &input.wrap {
            let in_page = input.multiline.is_none();
            let caret_top = bounds.top() + caret.y;
            let band_grew = wrap.page.covered.get() > wrap.covered
                && wrap.page.shows(wrap.covered, caret_top, line_height);
            if (wrap.follow_caret || band_grew) && (focused || !in_page) {
                let shift = reveal(&wrap.page, caret_top, line_height);
                if !in_page {
                    // 이번 프레임의 자식 위치는 이미 정해졌으므로 글도 같은 만큼 옮겨 그린다.
                    bounds.origin.y += shift;
                } else if shift != Pixels::ZERO {
                    window.on_next_frame(|window, _| window.refresh());
                }
            }
            Pixels::ZERO
        } else if input.style.centered() && rows.width() < bounds.size.width {
            -(bounds.size.width - rows.width()) / 2.
        } else if !focused || rows.width() <= bounds.size.width {
            Pixels::ZERO
        } else {
            let visible_width = (bounds.size.width - px(1.)).max(Pixels::ZERO);
            input
                .scroll_x
                .min(rows.width() - visible_width)
                .min(caret.x)
                .max(caret.x - visible_width)
                .max(Pixels::ZERO)
        };
        let origin = point(bounds.left() - scroll_x, bounds.top());
        let theme = cx.global::<theme::Theme>();
        let (selection, cursor) = if !focused {
            (Vec::new(), None)
        } else if input.selected_range.is_empty() {
            let mut caret = caret;
            if input.wrap.is_some() {
                // 줄 끝에 매달린 빈칸 뒤의 커서도 칸 안에 보인다.
                caret.x = caret.x.min(bounds.size.width - px(1.));
            }
            let cursor = Bounds::new(origin + caret, size(px(1.), line_height));
            (Vec::new(), Some(fill(cursor, theme.colors.text)))
        } else {
            let color = gpui::Rgba {
                a: 0.35,
                ..theme.colors.accent
            };
            let selection = rows
                .selection(&input.selected_range)
                .map(|row| fill(row + origin, color))
                .collect();
            (selection, None)
        };
        self.input.update(cx, |input, _| {
            if let Some(wrap) = &mut input.wrap {
                wrap.covered = wrap.page.covered.get();
                wrap.follow_caret = false;
            }
        });
        PrepaintState {
            rows: Some(rows),
            bounds,
            cursor,
            selection,
            scroll_x,
            in_disabled: widgets::TabStops::in_disabled(cx),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let bounds = prepaint.bounds;
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let input = self.input.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || !input.read(cx).is_selecting {
                return;
            }
            input.update(cx, |input, cx| {
                if event.pressed_button != Some(MouseButton::Left)
                    || input.is_composing()
                    || !input.focus_handle.is_focused(window)
                {
                    input.cancel_mouse_selection();
                } else {
                    input.select_to(input.index_for_mouse(event.position), cx);
                }
            });
        });
        let Some(rows) = prepaint.rows.take() else {
            return;
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for selection in prepaint.selection.drain(..) {
                window.paint_quad(selection);
            }
            let origin = point(bounds.left() - prepaint.scroll_x, bounds.top());
            if let Err(error) = rows.paint(origin, window, cx) {
                log::warn!("입력 칸 글자를 그리지 못했습니다: {error}");
            }
        });
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let in_disabled = prepaint.in_disabled;
        self.input.update(cx, |input, _| {
            input.in_disabled = in_disabled;
            input.last_layout = Some(rows);
            input.last_bounds = Some(bounds);
            input.scroll_x = prepaint.scroll_x;
            if focus_handle.is_focused(window) && input.marked_range.is_some() {
                window.invalidate_character_coordinates();
            }
        });
    }
}

/// 화면 좌표 `top`에서 시작하는 줄이 보이도록 스크롤하고, 옮긴 거리를 돌려준다.
fn reveal(page: &CaretScroll, top: Pixels, height: Pixels) -> Pixels {
    let scroll = &page.scroll;
    let view = scroll.bounds();
    let shift = if top < view.top() {
        view.top() - top
    } else {
        (view.bottom() - page.covered.get() - top - height).min(Pixels::ZERO)
    };
    let offset = scroll.offset();
    scroll.set_offset(point(offset.x, offset.y + shift));
    shift
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::leak_check::LeakCheck;
    use gpui::{TestAppContext, VisualTestContext};

    #[test]
    fn published_cut_without_sequence_removes_selection() {
        let (_leaks, input, mut cx) = open_input("abc");
        cx.update(|_, cx| {
            cx.set_global(TextInputClipboard::with_sequence(
                || panic!("unexpected read"),
                |text, expected| {
                    assert_eq!((text.as_str(), expected), ("abc", 10));
                    std::future::ready(ClipboardWriteOutcome::Written(None))
                },
                || 10,
            ));
        });
        cx.simulate_keystrokes("ctrl-a ctrl-x");
        cx.run_until_parked();
        input.read_with(&cx, |input, _| assert_eq!(input.text(), ""));
    }

    #[test]
    fn skipped_clipboard_write_keeps_the_cut_selection() {
        let (_leaks, input, mut cx) = open_input("abc");
        let (write, attempted) = std::sync::mpsc::channel();
        cx.update(|_, cx| {
            cx.set_global(TextInputClipboard::with_sequence(
                || panic!("unexpected read"),
                move |text, expected| {
                    write.send((text, expected)).unwrap();
                    std::future::ready(ClipboardWriteOutcome::Skipped)
                },
                || 10,
            ));
        });
        cx.simulate_keystrokes("ctrl-a ctrl-x");
        cx.run_until_parked();
        assert_eq!(attempted.try_recv().unwrap(), ("abc".into(), 10));
        input.read_with(&cx, |input, _| {
            assert_eq!(input.text(), "abc");
            assert_eq!(input.selection(), 0..3);
        });
    }

    #[test]
    fn queued_copy_preserves_a_newer_external_clipboard() {
        use std::sync::{Arc, Mutex};

        let app = TestAppContext::single();
        let board = Arc::new(Mutex::new((10, String::from("old"))));
        let sequence = Arc::clone(&board);
        let writer = Arc::clone(&board);
        let io = TextInputClipboard::with_sequence(
            || panic!("unexpected read"),
            move |text, expected| {
                let mut board = writer.lock().unwrap();
                std::future::ready(if expected == board.0 {
                    board.0 += 1;
                    board.1 = text;
                    ClipboardWriteOutcome::Written(Some(board.0))
                } else {
                    ClipboardWriteOutcome::Skipped
                })
            },
            move || sequence.lock().unwrap().0,
        );
        let mut result = app.update(|cx| io.write("queued".into(), cx));
        *board.lock().unwrap() = (11, "external".into());
        app.run_until_parked();
        assert_eq!(board.lock().unwrap().1, "external");
        assert_eq!(
            result.try_recv().unwrap(),
            Some(ClipboardWriteOutcome::Skipped)
        );

        let (mut first, mut second) =
            app.update(|cx| (io.write("first".into(), cx), io.write("second".into(), cx)));
        app.run_until_parked();
        assert_eq!(
            first.try_recv().unwrap(),
            Some(ClipboardWriteOutcome::Written(Some(12)))
        );
        assert_eq!(
            second.try_recv().unwrap(),
            Some(ClipboardWriteOutcome::Written(Some(13)))
        );
        assert_eq!(board.lock().unwrap().1, "second");
    }

    #[test]
    fn text_runs_split_at_ime_boundaries_and_use_the_color_under_the_mark() {
        let style = TextStyle::default();
        let text = "가🙂나\n글";
        let colors = [(0..10, 0xFF0000), (11..14, 0x0000FF)];
        let runs = TextInput::text_runs(text.len(), &colors, 3..11, &style);
        let red = gpui::rgb(0xFF0000).into();
        let blue = gpui::rgb(0x0000FF).into();
        let run = |len, color, marked: bool| TextRun {
            len,
            color,
            font: style.font(),
            underline: marked.then_some(UnderlineStyle {
                color: Some(color),
                thickness: px(1.),
                wavy: false,
            }),
            ..Default::default()
        };
        assert_eq!(
            runs,
            [
                run(3, red, false),
                run(7, red, true),
                run(1, style.color, true),
                run(3, blue, false),
            ]
        );
        assert!(TextInput::text_runs(0, &[], 0..0, &style).is_empty());
    }

    #[test]
    fn text_runs_use_the_first_matching_color_even_when_ranges_overlap() {
        let style = TextStyle::default();
        let red = 0xFF0000;
        let blue = 0x0000FF;
        for colors in [
            [(1..4, red), (2..5, blue)],
            [(1..4, red), (1..5, blue)],
            [(2..4, red), (1..5, blue)],
            [(1..5, red), (2..4, blue)],
            [(1..2, red), (4..5, blue)],
        ] {
            let runs = TextInput::text_runs(6, &colors, 0..0, &style);
            let actual: Vec<_> = runs
                .iter()
                .flat_map(|run| std::iter::repeat_n(run.color, run.len))
                .collect();
            let expected: Vec<_> = (0..6)
                .map(|at| {
                    colors
                        .iter()
                        .find(|(range, _)| range.contains(&at))
                        .map_or(style.color, |&(_, rgb)| gpui::rgb(rgb).into())
                })
                .collect();
            assert_eq!(actual, expected, "{colors:?}");
        }
    }

    fn assert_boundaries(text: &str) {
        let mut offset = 0;
        while offset < text.len() {
            assert!(text.is_char_boundary(offset), "{text:?} at {offset}");
            let next = word_boundary_after(text, offset);
            assert!(next > offset, "{text:?} stuck at {offset}");
            assert!(text.is_char_boundary(next), "{text:?} at {next}");
            offset = next;
        }
        assert_eq!(word_boundary_after(text, text.len()), text.len());
        let mut offset = text.len();
        while offset > 0 {
            assert!(text.is_char_boundary(offset), "{text:?} at {offset}");
            let prev = word_boundary_before(text, offset);
            assert!(prev < offset, "{text:?} stuck at {offset}");
            assert!(text.is_char_boundary(prev), "{text:?} at {prev}");
            offset = prev;
        }
        assert_eq!(word_boundary_before(text, 0), 0);
    }

    #[test]
    fn word_boundaries_cover_ascii_words_and_spaces() {
        let text = "foo bar baz";
        assert_eq!(word_boundary_after(text, 0), 3);
        assert_eq!(word_boundary_after(text, 2), 3);
        assert_eq!(word_boundary_after(text, 3), 7);
        assert_eq!(word_boundary_after(text, 4), 7);
        assert_eq!(word_boundary_after(text, 7), 11);
        assert_eq!(word_boundary_before(text, 11), 8);
        assert_eq!(word_boundary_before(text, 9), 8);
        assert_eq!(word_boundary_before(text, 8), 4);
        assert_eq!(word_boundary_before(text, 4), 0);
        assert_eq!(word_boundary_before(text, 3), 0);
        let spaced = "a   b";
        assert_eq!(word_boundary_after(spaced, 1), 5);
        assert_eq!(word_boundary_before(spaced, 5), 4);
        assert_eq!(word_boundary_before(spaced, 4), 0);
        assert_boundaries(text);
        assert_boundaries(spaced);
    }

    #[test]
    fn word_boundaries_treat_underscore_and_digits_as_word_chars() {
        let text = "foo_bar1 baz2";
        assert_eq!(word_boundary_after(text, 0), 8);
        assert_eq!(word_boundary_after(text, 8), 13);
        assert_eq!(word_boundary_before(text, 13), 9);
        assert_eq!(word_boundary_before(text, 9), 0);
        assert_boundaries(text);
    }

    #[test]
    fn word_boundaries_skip_punctuation_paths_and_symbols() {
        let macro_path = "/hideout";
        assert_eq!(word_boundary_after(macro_path, 0), 8);
        assert_eq!(word_boundary_before(macro_path, 8), 1);
        assert_eq!(word_boundary_before(macro_path, 1), 0);

        let pipe = "a|b";
        assert_eq!(word_boundary_after(pipe, 0), 1);
        assert_eq!(word_boundary_after(pipe, 1), 3);
        assert_eq!(word_boundary_before(pipe, 3), 2);
        assert_eq!(word_boundary_before(pipe, 2), 0);

        let path = "foo/bar-baz";
        assert_eq!(word_boundary_after(path, 0), 3);
        assert_eq!(word_boundary_after(path, 3), 7);
        assert_eq!(word_boundary_after(path, 7), 11);
        assert_eq!(word_boundary_before(path, 11), 8);
        assert_eq!(word_boundary_before(path, 8), 4);
        assert_eq!(word_boundary_before(path, 4), 0);

        let regex = "^foo.*bar$";
        assert_eq!(word_boundary_after(regex, 0), 4);
        assert_eq!(word_boundary_after(regex, 4), 9);
        assert_eq!(word_boundary_before(regex, 10), 6);
        assert_eq!(word_boundary_before(regex, 6), 1);

        assert_boundaries(macro_path);
        assert_boundaries(pipe);
        assert_boundaries(path);
        assert_boundaries(regex);
    }

    #[test]
    fn word_boundaries_cover_hangul_and_mixed_text() {
        let hangul = "한글 단어";
        assert_eq!(hangul.len(), 13);
        assert_eq!(word_boundary_after(hangul, 0), 6);
        assert_eq!(word_boundary_after(hangul, 6), 13);
        assert_eq!(word_boundary_before(hangul, 13), 7);
        assert_eq!(word_boundary_before(hangul, 7), 0);

        let mixed = "abc 한글12 x";
        assert_eq!(mixed.len(), 14);
        assert_eq!(word_boundary_after(mixed, 0), 3);
        assert_eq!(word_boundary_after(mixed, 3), 12);
        assert_eq!(word_boundary_after(mixed, 12), 14);
        assert_eq!(word_boundary_before(mixed, 14), 13);
        assert_eq!(word_boundary_before(mixed, 13), 4);
        assert_eq!(word_boundary_before(mixed, 4), 0);

        let joined = "abc한글";
        assert_eq!(word_boundary_after(joined, 0), joined.len());
        assert_eq!(word_boundary_before(joined, joined.len()), 0);

        assert_boundaries(hangul);
        assert_boundaries(mixed);
        assert_boundaries(joined);
    }

    #[test]
    fn word_boundaries_stay_on_char_boundaries_around_multibyte_symbols() {
        let text = "a😀가 b";
        assert_eq!(word_boundary_after(text, 0), 1);
        assert_eq!(word_boundary_after(text, 1), 8);
        assert_eq!(word_boundary_before(text, 8), 5);
        assert_eq!(word_boundary_before(text, 5), 0);
        assert_boundaries(text);
        assert_boundaries("😀가😀나");
        assert_boundaries("");
        assert_boundaries("   ");
        assert_eq!(word_boundary_after("", 0), 0);
        assert_eq!(word_boundary_before("   ", 3), 0);
        assert_eq!(word_boundary_after("   ", 0), 3);
    }

    fn open_input(text: &str) -> (LeakCheck, Entity<TextInput>, VisualTestContext) {
        let mut app = TestAppContext::single();
        let leaks = LeakCheck::new(&app);
        app.update(|cx| {
            cx.set_global(theme::Theme::new(
                "Malgun Gothic".into(),
                &Default::default(),
            ));
        });
        let (input, mut cx) = app.add_window_view(|_, cx| TextInput::new(text, cx));
        cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
        cx.run_until_parked();
        (leaks, input, cx)
    }

    #[test]
    fn composed_text_takes_the_picked_color_and_undo_brings_colors_back() {
        const RED: u32 = 0xFF0000;
        const BLUE: u32 = 0x0000FF;
        let (_leaks, input, mut cx) = open_input("");
        cx.update(|window, cx| {
            input.update(cx, |input, cx| {
                *input = TextInput::multiline(ColoredText::default(), 4, cx);
                input.recolor(Some(RED), cx);
                for text in ["ㅎ", "하", "", "ㅎ", "한"] {
                    input.replace_and_mark_text_in_range(None, text, None, window, cx);
                }
                input.replace_text_in_range(None, "한", window, cx);
                assert_eq!(input.text(), "한");
                assert_eq!(input.content.colors(), [(0..3, RED)]);

                input.selected_range = 0..3;
                input.recolor(Some(BLUE), cx);
                assert_eq!(input.content.colors(), [(0..3, BLUE)]);
                assert_eq!(input.selection(), 0..3);
                input.step_history(false, cx);
                assert_eq!(input.content.colors(), [(0..3, RED)]);
                input.step_history(true, cx);
                assert_eq!(input.content.colors(), [(0..3, BLUE)]);

                // 고른 글자를 바꿔 쓰면 그 색을 잇는다.
                input.selected_range = 0..3;
                input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
                input.replace_text_in_range(None, "가", window, cx);
                assert_eq!(input.content.colors(), [(0..3, BLUE)]);
            });
        });
    }

    fn selection(input: &Entity<TextInput>, cx: &VisualTestContext) -> Range<usize> {
        input.read_with(cx, |input, _| input.selection())
    }

    #[test]
    fn selection_moves_do_not_notify_edit_observers() {
        let (_leaks, input, mut cx) = open_input("abc");
        let edits = std::rc::Rc::new(RefCell::new(Vec::new()));
        let observed = edits.clone();
        let _subscription = cx.update(|_, cx| {
            cx.observe(&input, move |input, cx| {
                observed.borrow_mut().push(input.read(cx).text().to_owned());
            })
        });
        cx.simulate_keystrokes("left shift-left ctrl-a");
        assert_eq!(selection(&input, &cx), 0..3);
        assert!(edits.borrow().is_empty(), "{edits:?}");
        cx.simulate_input("d");
        assert_eq!(*edits.borrow(), ["d"]);
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "정적 리터럴 테스트 단축키 전송 전용"
    )]
    fn queued_enter_submits_before_the_next_paste() {
        let (_leaks, input, mut cx) = open_input("");
        let submitted = std::rc::Rc::new(RefCell::new(Vec::new()));
        let received = submitted.clone();
        let _subscription = cx.update(|_, cx| {
            let reads = std::cell::Cell::new(0);
            cx.set_global(TextInputClipboard::new(
                move || {
                    let sequence = reads.get() + 1;
                    reads.set(sequence);
                    Ok((sequence, Some(sequence.to_string())))
                },
                |_| async { None },
            ));
            cx.subscribe(&input, move |input, _: &TextInputEvent, cx| {
                if !input.read(cx).is_pasting() {
                    received.borrow_mut().push(input.read(cx).text().to_owned());
                    input.update(cx, |input, cx| input.set_text("", cx));
                }
            })
        });
        cx.update(|window, cx| {
            for key in ["ctrl-v", "enter", "ctrl-v", "enter"] {
                window.dispatch_keystroke(gpui::Keystroke::parse(key).unwrap(), cx);
            }
        });
        cx.run_until_parked();
        assert_eq!(*submitted.borrow(), ["1", "2"]);
    }

    #[test]
    fn ctrl_arrow_keys_move_by_words_and_clear_the_selection() {
        let (_leaks, input, mut cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("home ctrl-a ctrl-left");
        assert_eq!(selection(&input, &cx), 8..8);
        cx.simulate_keystrokes("ctrl-left ctrl-left");
        assert_eq!(selection(&input, &cx), 0..0);
        cx.simulate_keystrokes("ctrl-right");
        assert_eq!(selection(&input, &cx), 3..3);
        cx.simulate_keystrokes("ctrl-right ctrl-right");
        assert_eq!(selection(&input, &cx), 11..11);
    }

    #[test]
    fn ctrl_shift_right_extends_a_forward_selection_by_words() {
        let (_leaks, input, mut cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("home ctrl-shift-right");
        assert_eq!(selection(&input, &cx), 0..3);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, &cx), 0..7);
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, &cx), 0..4);
        assert_eq!(
            &input.read_with(&cx, |input, _| input.text().to_owned())[0..4],
            "foo "
        );
    }

    #[test]
    fn ctrl_shift_left_extends_and_shrinks_a_reversed_selection() {
        let (_leaks, input, mut cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, &cx), 8..11);
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, &cx), 4..11);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, &cx), 7..11);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, &cx), 11..11);
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, &cx), 8..11);
    }

    #[test]
    fn ctrl_shift_left_crosses_the_anchor_of_a_forward_selection() {
        let (_leaks, input, mut cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("home right right right right ctrl-shift-left");
        assert_eq!(selection(&input, &cx), 0..4);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, &cx), 3..4);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, &cx), 4..7);
    }

    #[test]
    fn word_navigation_is_ignored_while_composing() {
        let (_leaks, input, mut cx) = open_input("한글 단어");
        input.update_in(&mut cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(None, "체", None, window, cx);
        });
        assert!(input.read_with(&cx, |input, _| input.is_composing()));
        let before = selection(&input, &cx);
        cx.simulate_keystrokes("ctrl-left ctrl-shift-left ctrl-right ctrl-shift-right");
        assert_eq!(selection(&input, &cx), before);
        assert!(input.read_with(&cx, |input, _| input.is_composing()));

        input.update_in(&mut cx, |input, window, cx| {
            input.replace_text_in_range(None, "체", window, cx);
        });
        cx.simulate_keystrokes("ctrl-left");
        assert_eq!(selection(&input, &cx), 7..7);
    }
}
