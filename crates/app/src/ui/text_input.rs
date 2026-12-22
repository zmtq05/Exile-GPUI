// 원본: zed-industries/zed b54cc1d crates/gpui/examples/input.rs, Apache-2.0,
// Copyright 2022 - 2025 Zed Industries, Inc. 이 저장소에서 고쳐 썼다(THIRD_PARTY_NOTICES.md).

use std::{borrow::Cow, cell::RefCell, future::Future, ops::Range};

use async_channel::Sender;
use exile_platform::clipboard;
use futures::{channel::oneshot, future::BoxFuture};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, DispatchPhase, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, Global, GlobalElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style,
    Subscription, TextRun, UTF16Selection, UnderlineStyle, Window, fill, point, prelude::*, px,
    relative, size,
};

use super::theme;
use super::widgets;
use crate::copy::notice;

const CLIPBOARD_QUEUE_CAPACITY: usize = 8;
pub(super) const COPY_ERROR: &str = notice::COPY_FAILED;

pub struct TextInputClipboard {
    jobs: Sender<ClipboardJob>,
    worker: RefCell<Option<BoxFuture<'static, ()>>>,
}

enum ClipboardJob {
    Read(oneshot::Sender<Option<String>>),
    Write(String, oneshot::Sender<bool>),
}

impl Global for TextInputClipboard {}

impl TextInputClipboard {
    pub fn new<F>(
        read: impl Fn() -> Option<String> + Send + 'static,
        write: impl Fn(String) -> F + Send + 'static,
    ) -> Self
    where
        F: Future<Output = bool> + Send + 'static,
    {
        let (jobs, queue) = async_channel::bounded(CLIPBOARD_QUEUE_CAPACITY);
        let worker: BoxFuture<'static, ()> = Box::pin(async move {
            while let Ok(job) = queue.recv().await {
                match job {
                    ClipboardJob::Read(result) => {
                        let _ = result.send(read());
                    }
                    ClipboardJob::Write(text, result) => {
                        let _ = result.send(write(text).await);
                    }
                }
            }
        });
        Self {
            jobs,
            worker: RefCell::new(Some(worker)),
        }
    }

    pub(crate) fn platform() -> Self {
        Self::new(
            || clipboard::try_read_text().ok().and_then(|(_, text)| text),
            |text| async move { clipboard::write_text(&text).is_ok() },
        )
    }

    fn submit(&self, job: ClipboardJob, cx: &App) {
        if let Some(worker) = self.worker.borrow_mut().take() {
            cx.background_executor().spawn(worker).detach();
        }
        if let Err(error) = self.jobs.try_send(job) {
            match error.into_inner() {
                ClipboardJob::Read(result) => {
                    let _ = result.send(None);
                }
                ClipboardJob::Write(_, result) => {
                    let _ = result.send(false);
                }
            }
        }
    }

    fn write(&self, text: String, cx: &App) -> oneshot::Receiver<bool> {
        let (result, written) = oneshot::channel();
        self.submit(ClipboardJob::Write(text, result), cx);
        written
    }

    pub(crate) fn copy_text(text: String, cx: &mut App) -> impl Future<Output = bool> + use<> {
        let written = if let Some(io) = cx.try_global::<Self>() {
            Some(io.write(text, cx))
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            None
        };
        async move {
            match written {
                Some(result) => result.await.unwrap_or(false),
                None => true,
            }
        }
    }

    pub(super) fn read_text(cx: &mut App) -> impl Future<Output = Option<String>> + use<> {
        let read = if let Some(io) = cx.try_global::<Self>() {
            let (result, text) = oneshot::channel();
            io.submit(ClipboardJob::Read(result), cx);
            Err(text)
        } else {
            Ok(cx.read_from_clipboard().and_then(|item| item.text()))
        };
        async move {
            match read {
                Ok(text) => text,
                Err(text) => text.await.ok().flatten(),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    Submit,
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: String,
    max_chars: Option<usize>,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    revision: u64,
    clipboard_focus: Option<(Subscription, Subscription)>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
    is_selecting: bool,
    stepper_style: bool,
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
            focus_handle: cx.focus_handle(),
            content,
            max_chars: None,
            selected_range: end..end,
            selection_reversed: false,
            marked_range: None,
            revision: 0,
            clipboard_focus: None,
            last_layout: None,
            last_bounds: None,
            scroll_x: Pixels::ZERO,
            is_selecting: false,
            stepper_style: false,
        }
    }

    pub(super) fn with_max_chars(mut self, max_chars: usize) -> Self {
        self.max_chars = Some(max_chars);
        self
    }

    pub(super) fn with_stepper_style(mut self, enabled: bool) -> Self {
        self.stepper_style = enabled;
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn is_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.content = text.into();
        self.content.retain(|ch| !ch.is_control());
        self.last_layout = None;
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.notify_edit(cx);
    }

    pub fn selection(&self) -> Range<usize> {
        self.selected_range.clone()
    }

    fn notify_edit(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        cx.notify();
    }

    fn watch_clipboard_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clipboard_focus.is_none() {
            let blur = cx.on_blur(&self.focus_handle, window, |input, _, _| {
                input.revision += 1;
            });
            // Native deactivation can leave the field's GPUI focus handle selected.
            let activation = cx.observe_window_activation(window, |input, window, _| {
                if !window.is_window_active() {
                    input.revision += 1;
                }
            });
            self.clipboard_focus = Some((blur, activation));
        }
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
        let offset = self.content.floor_char_boundary(offset);
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.notify_edit(cx);
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = self.content.floor_char_boundary(offset);
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.notify_edit(cx);
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content[offset..]
            .chars()
            .next()
            .map_or(self.content.len(), |ch| offset + ch.len_utf8())
    }

    fn word_boundary_before(&self, offset: usize) -> usize {
        word_boundary_before(&self.content, offset)
    }

    fn word_boundary_after(&self, offset: usize) -> usize {
        word_boundary_after(&self.content, offset)
    }

    fn delete_toward(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(offset, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn copy_selection(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.selected_range.clone();
        if selection.is_empty() {
            return;
        }
        let text = self.content[selection.clone()].to_owned();
        let Some(io) = cx.try_global::<TextInputClipboard>() else {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            if cut {
                self.replace_text_in_range(None, "", window, cx);
            }
            return;
        };
        let written = io.write(text, cx);
        if !cut {
            return;
        }

        self.watch_clipboard_focus(window, cx);
        let revision = self.revision;
        cx.spawn_in(window, async move |input, cx| {
            if let Ok(true) = written.await {
                let _ = cx.update(|window, cx| {
                    let _ = input.update(cx, |input, cx| {
                        if input.clipboard_edit_is_current(revision, window) {
                            let range = input.range_to_utf16(&selection);
                            input.replace_text_in_range(Some(range), "", window, cx);
                        }
                    });
                });
            }
        })
        .detach();
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(io) = cx.try_global::<TextInputClipboard>() else {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.replace_text_in_range(None, &text, window, cx);
            }
            return;
        };
        let (result, text) = oneshot::channel();
        io.submit(ClipboardJob::Read(result), cx);
        self.watch_clipboard_focus(window, cx);
        let revision = self.revision;
        cx.spawn_in(window, async move |input, cx| {
            if let Ok(Some(text)) = text.await
                && !text.is_empty()
            {
                let _ = cx.update(|window, cx| {
                    let _ = input.update(cx, |input, cx| {
                        if input.clipboard_edit_is_current(revision, window) {
                            input.replace_text_in_range(None, &text, window, cx);
                        }
                    });
                });
            }
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if self.is_composing() || modifiers.alt || modifiers.platform || modifiers.function {
            return;
        }
        let shift = modifiers.shift;
        match (keystroke.key.as_str(), modifiers.control) {
            ("backspace", false) if !shift => {
                let to = self.previous_boundary(self.cursor_offset());
                self.delete_toward(to, window, cx);
            }
            ("delete", false) if !shift => {
                let to = self.next_boundary(self.cursor_offset());
                self.delete_toward(to, window, cx);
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
            ("home", false) if shift => self.select_to(0, cx),
            ("home", false) => self.move_to(0, cx),
            ("end", false) if shift => self.select_to(self.content.len(), cx),
            ("end", false) => self.move_to(self.content.len(), cx),
            ("a", true) if !shift => {
                self.move_to(0, cx);
                self.select_to(self.content.len(), cx);
            }
            (key @ ("c" | "x"), true) if !shift => self.copy_selection(key == "x", window, cx),
            ("v", true) if !shift => self.paste(window, cx),
            // 제출하면서 비운 칸에 이어지는 자동 반복은 빈 글을 다시 제출하지 않는다.
            ("enter", false) if !shift => {
                if !(event.is_held && self.content.is_empty()) {
                    cx.emit(TextInputEvent::Submit);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        self.is_selecting = true;
        let offset = self.index_for_mouse_position(event.position);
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

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(position.x - bounds.left() + self.scroll_x)
            .min(self.content.len())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        utf8_offset(&self.content, offset)
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content[..self.content.floor_char_boundary(offset)]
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

    /// `range`를 바꿀 한 줄 글자. 칸이 차면 기존 글자 대신 새 글자의 뒤를 버린다.
    fn fitting<'a>(&self, range: &Range<usize>, text: &'a str) -> Cow<'a, str> {
        let text = single_line(text);
        let Some(max_chars) = self.max_chars else {
            return text;
        };
        let kept =
            self.content[..range.start].chars().count() + self.content[range.end..].chars().count();
        Cow::Owned(text.chars().take(max_chars.saturating_sub(kept)).collect())
    }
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

fn single_line(text: &str) -> Cow<'_, str> {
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
        Some(self.content[range].to_owned())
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
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let single = self.fitting(&range, new_text);
        // Windows의 GPUI는 제어 문자를 여기 오기 전에 버린다(`parse_char_message`). 같게 다뤄
        // 엇나간 Enter·Tab 글자가 조합을 끝내지 않게 한다.
        if single.is_empty() && !new_text.is_empty() {
            return;
        }
        let new_text = single;
        self.content.replace_range(range.clone(), &new_text);
        self.last_layout = None;
        let end = range.start + new_text.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.notify_edit(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let new_text = self.fitting(&range, new_text);
        self.content.replace_range(range.clone(), &new_text);
        self.last_layout = None;
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        if self.is_composing() {
            self.cancel_mouse_selection();
        }
        self.selected_range = match new_selected_range_utf16 {
            Some(selected) => {
                let start = range.start + utf8_offset(&new_text, selected.start);
                start..(range.start + utf8_offset(&new_text, selected.end)).max(start)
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
        let layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let (left, right) = (bounds.left(), bounds.right());
        let x = |index| (left + layout.x_for_index(index) - self.scroll_x).clamp(left, right);
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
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
            .index_for_x(local.x + self.scroll_x)?;
        Some(self.offset_to_utf16(index))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.offset_to_utf16(self.content.len()))
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<theme::Theme>();
        let focused = self.focus_handle.is_focused(window);
        widgets::settings_field(theme, scale)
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
            .when(self.stepper_style, |field| {
                field
                    .min_h(theme.px(26., scale))
                    .rounded_none()
                    .px(theme.px(3., scale))
                    .border_color(gpui::transparent_black())
            })
            .when(focused, |field| field.border_color(theme::SETTINGS_ACCENT))
            .child(TextElement { input: cx.entity() })
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_x: Pixels,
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
        let content = SharedString::from(input.content.clone());
        let selected_range = input.selected_range.clone();
        let style = window.text_style();
        let run = TextRun {
            len: content.len(),
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked_range.as_ref() {
            Some(marked) => [
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.end - marked.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: content.len() - marked.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(content, font_size, &runs, None);
        let focused = input.focus_handle.is_focused(window);
        let cursor_x = if focused {
            line.x_for_index(input.cursor_offset())
        } else {
            Pixels::ZERO
        };
        let line_width = line.width();
        let scroll_x = if input.stepper_style && line_width < bounds.size.width {
            -(bounds.size.width - line_width) / 2.
        } else if !focused || line_width <= bounds.size.width {
            Pixels::ZERO
        } else {
            let visible_width = (bounds.size.width - px(1.)).max(Pixels::ZERO);
            input
                .scroll_x
                .min(line_width - visible_width)
                .min(cursor_x)
                .max(cursor_x - visible_width)
                .max(Pixels::ZERO)
        };
        let left = bounds.left() - scroll_x;
        let (selection, cursor) = if !focused {
            (None, None)
        } else if selected_range.is_empty() {
            let x = left + cursor_x;
            (
                None,
                Some(fill(
                    Bounds::new(point(x, bounds.top()), size(px(1.), bounds.size.height)),
                    theme::TEXT,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(left + line.x_for_index(selected_range.start), bounds.top()),
                        point(left + line.x_for_index(selected_range.end), bounds.bottom()),
                    ),
                    gpui::Rgba {
                        a: 0.35,
                        ..theme::ACCENT
                    },
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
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
                    cx.notify();
                } else {
                    input.select_to(input.index_for_mouse_position(event.position), cx);
                }
            });
        });
        let Some(line) = prepaint.line.take() else {
            return;
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(selection) = prepaint.selection.take() {
                window.paint_quad(selection);
            }
            let origin = point(bounds.left() - prepaint.scroll_x, bounds.top());
            if let Err(error) = line.paint(
                origin,
                window.line_height(),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            ) {
                log::warn!("입력 칸 글자를 그리지 못했습니다: {error}");
            }
        });
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = prepaint.scroll_x;
            if focus_handle.is_focused(window) && input.marked_range.is_some() {
                window.invalidate_character_coordinates();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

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

    fn open_input(text: &str) -> (Entity<TextInput>, &'static mut VisualTestContext) {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(theme::Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
            });
        });
        let text = text.to_owned();
        let handle = app.add_window(|_, cx| TextInput::new(text, cx));
        let input = handle.root(&mut app).unwrap();
        let cx = VisualTestContext::from_window(*handle, &app).into_mut();
        cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
        cx.run_until_parked();
        (input, cx)
    }

    fn selection(input: &Entity<TextInput>, cx: &VisualTestContext) -> Range<usize> {
        input.read_with(cx, |input, _| input.selection())
    }

    #[test]
    fn ctrl_arrow_keys_move_by_words_and_clear_the_selection() {
        let (input, cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("home ctrl-a ctrl-left");
        assert_eq!(selection(&input, cx), 8..8);
        cx.simulate_keystrokes("ctrl-left ctrl-left");
        assert_eq!(selection(&input, cx), 0..0);
        cx.simulate_keystrokes("ctrl-right");
        assert_eq!(selection(&input, cx), 3..3);
        cx.simulate_keystrokes("ctrl-right ctrl-right");
        assert_eq!(selection(&input, cx), 11..11);
    }

    #[test]
    fn ctrl_shift_right_extends_a_forward_selection_by_words() {
        let (input, cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("home ctrl-shift-right");
        assert_eq!(selection(&input, cx), 0..3);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, cx), 0..7);
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, cx), 0..4);
        assert_eq!(
            &input.read_with(cx, |input, _| input.text().to_owned())[0..4],
            "foo "
        );
    }

    #[test]
    fn ctrl_shift_left_extends_and_shrinks_a_reversed_selection() {
        let (input, cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, cx), 8..11);
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, cx), 4..11);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, cx), 7..11);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, cx), 11..11);
        cx.simulate_keystrokes("ctrl-shift-left");
        assert_eq!(selection(&input, cx), 8..11);
    }

    #[test]
    fn ctrl_shift_left_crosses_the_anchor_of_a_forward_selection() {
        let (input, cx) = open_input("foo bar baz");
        cx.simulate_keystrokes("home right right right right ctrl-shift-left");
        assert_eq!(selection(&input, cx), 0..4);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, cx), 3..4);
        cx.simulate_keystrokes("ctrl-shift-right");
        assert_eq!(selection(&input, cx), 4..7);
    }

    #[test]
    fn word_navigation_is_ignored_while_composing() {
        let (input, cx) = open_input("한글 단어");
        input.update_in(cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(None, "체", None, window, cx);
        });
        assert!(input.read_with(cx, |input, _| input.is_composing()));
        let before = selection(&input, cx);
        cx.simulate_keystrokes("ctrl-left ctrl-shift-left ctrl-right ctrl-shift-right");
        assert_eq!(selection(&input, cx), before);
        assert!(input.read_with(cx, |input, _| input.is_composing()));

        input.update_in(cx, |input, window, cx| {
            input.replace_text_in_range(None, "체", window, cx);
        });
        cx.simulate_keystrokes("ctrl-left");
        assert_eq!(selection(&input, cx), 7..7);
    }
}
