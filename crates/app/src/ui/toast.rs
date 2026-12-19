use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, clamp_into},
    settings::OverlayKind,
};
use exile_platform::{
    game,
    mouse_pos::cursor_physical,
    window::{self, WindowMode},
};
use gpui::{AsyncApp, Context, ScrollHandle, SharedString, Window, div, prelude::*};

use super::{
    keep_all::keep_all,
    theme::{self, Theme},
    widgets::{self, ButtonKind, TRACK_WIDTH, is_left_click, single_line},
};
use crate::{
    overlay::{OverlayWindow, adopt_overlay, open_hidden_overlay},
    session::{CopyNoticeAction, NoticeAction, NoticeLevel, UiNotice},
};

const MAX_WIDTH: u32 = 480;

pub fn max_width(font_size: u8) -> u32 {
    (MAX_WIDTH * u32::from(font_size)).div_ceil(14)
}
const CURSOR_GAP: i32 = 8;
const STACK_GAP: i32 = 8;
const MAX_OPEN_FAILURES: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoticeId(u64);

struct Entry {
    id: NoticeId,
    notice: UiNotice,
    anchor: Option<PhysicalPoint>,
    expires: Option<Instant>,
    life: NoticeLife,
    open_failures: u8,
}

impl Entry {
    fn record_open_failure(&mut self, error: impl std::fmt::Display) -> bool {
        self.open_failures = self.open_failures.saturating_add(1);
        if self.open_failures == 1 {
            log::error!("알림 창을 열지 못했습니다: {error}");
        }
        self.notice.actions.is_empty() && self.open_failures >= MAX_OPEN_FAILURES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_drops_only_that_key_before_or_after_it_is_shown() {
        let mut queue = NoticeQueue::default();
        queue.push(
            UiNotice::new("pending", "pending", NoticeLevel::Error),
            None,
        );
        let shown = queue.push(UiNotice::new("shown", "shown", NoticeLevel::Error), None);
        queue.push(UiNotice::new("other", "other", NoticeLevel::Info), None);
        queue.first_shown(shown, Instant::now());
        queue.remove("pending");
        queue.remove("shown");
        assert_eq!(queue.keys(), ["other"]);
    }

    #[test]
    fn visible_notice_retries_the_same_rect_after_failed_placement() {
        let mut cx = gpui::TestAppContext::single();
        cx.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
            });
        });
        let mut notices = NoticeWindows::default();
        let id = notices
            .queue
            .push(UiNotice::new("retry", "retry", NoticeLevel::Info), None);
        let rect = PhysicalRect {
            x: 40,
            y: 30,
            width: 300,
            height: 56,
        };
        let measured = Rc::default();
        let viewport = (rect.width, rect.height);
        let view = NoticeView::new(
            id,
            notices.queue.get(id).unwrap(),
            None,
            viewport,
            Rc::clone(&measured),
        );
        // Test windows have no native HWND, so applying this visible notice's new rect fails.
        notices.windows.push(NoticeWindow {
            id,
            window: OverlayWindow::test_window(&mut cx, view),
            viewport,
            measured,
            visible: true,
            placement: Placement::Flushed(PhysicalRect { x: 20, ..rect }),
            first_placement: false,
        });
        notices.placements.push((id, rect));
        notices.place_windows();

        let mut overlay = notices.windows.pop().unwrap();
        let retried = overlay.queue_placement(rect);
        overlay.window.close(&mut cx);
        assert!(
            retried,
            "the same rectangle must be queued after the move failed"
        );
    }

    #[test]
    fn open_and_show_failures_share_notice_retry_limit() {
        let mut queue = NoticeQueue::default();
        let mut actionable = UiNotice::new("action", "action", NoticeLevel::Error);
        actionable
            .actions
            .push(NoticeAction::GuideCopy(CopyNoticeAction::KeepCopy {
                act: 3,
            }));
        queue.push(actionable, None);
        queue.push(UiNotice::new("passive", "passive", NoticeLevel::Info), None);

        for (index, entry) in queue.items.iter_mut().enumerate() {
            assert!(!entry.record_open_failure("create failed"));
            for attempt in 2..=MAX_OPEN_FAILURES {
                assert_eq!(
                    entry.record_open_failure("show failed"),
                    index == 1 && attempt == MAX_OPEN_FAILURES
                );
            }
        }
    }
}

pub struct PublishedNotice {
    notice: UiNotice,
    anchor: Option<PhysicalPoint>,
}

impl PublishedNotice {
    pub fn new(notice: UiNotice, anchor: Option<PhysicalPoint>) -> Self {
        Self { notice, anchor }
    }

    pub fn capture(notice: UiNotice) -> Self {
        let anchor = notice.actions.is_empty().then(cursor_physical).flatten();
        Self::new(notice, anchor)
    }

    pub(crate) fn notice(&self) -> &UiNotice {
        &self.notice
    }

    pub fn key(&self) -> &str {
        &self.notice.key
    }
}

#[derive(Default)]
pub struct NoticeQueue {
    items: Vec<Entry>,
    last_id: u64,
    awaiting_copy_result: Vec<u8>,
    file_notices: Vec<String>,
}

impl NoticeQueue {
    pub fn push(&mut self, notice: UiNotice, anchor: Option<PhysicalPoint>) -> NoticeId {
        self.items.retain(|item| item.notice.key != notice.key);
        self.last_id += 1;
        let id = NoticeId(self.last_id);
        self.items.push(Entry {
            id,
            notice,
            anchor,
            expires: None,
            life: Rc::default(),
            open_failures: 0,
        });
        id
    }

    pub fn get(&self, id: NoticeId) -> Option<&UiNotice> {
        self.items
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| &entry.notice)
    }

    pub fn life(&self, id: NoticeId) -> Option<NoticeLife> {
        self.items
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| Rc::clone(&entry.life))
    }

    pub fn first_shown(&mut self, id: NoticeId, now: Instant) {
        if let Some(entry) = self.items.iter_mut().find(|entry| entry.id == id)
            && entry.notice.actions.is_empty()
            && entry.expires.is_none()
        {
            let base = match entry.notice.level {
                NoticeLevel::Info => 2,
                NoticeLevel::Error => 4,
            };
            let seconds = base + if entry.notice.detail.is_some() { 4 } else { 0 };
            let duration = Duration::from_secs(seconds);
            entry.expires = Some(now + duration);
            entry.life.set(Some((now, duration)));
        }
    }

    pub fn expire(&mut self, now: Instant) {
        self.items
            .retain(|item| item.expires.is_none_or(|deadline| now < deadline));
    }

    /// 아직 보이기 전이든 보이는 중이든 이 키의 알림을 지운다. 상황이 풀린 경고가 늦게 뜨지 않게 한다.
    pub fn remove(&mut self, key: &str) {
        self.items.retain(|entry| entry.notice.key != key);
    }

    pub(crate) fn sync_gem_pob_help(&mut self, available: bool) {
        if !available {
            self.items.retain(|entry| !entry.notice.is_gem_pob_prompt());
        }
    }

    pub fn choose(&mut self, id: NoticeId, action: NoticeAction) -> Option<NoticeAction> {
        let index = self
            .items
            .iter()
            .position(|item| item.id == id && item.notice.actions.contains(&action))?;
        self.items.remove(index);
        if let Some(copy) = action.copy() {
            self.awaiting_copy_result.push(copy.act());
        }
        Some(action)
    }

    pub fn publish(&mut self, pending: PublishedNotice) -> NoticeId {
        let level = match pending.notice.level {
            NoticeLevel::Info => log::Level::Info,
            NoticeLevel::Error => log::Level::Warn,
        };
        log::log!(
            level,
            "알림 key={} level={:?}",
            pending.notice.key,
            pending.notice.level
        );
        self.push(pending.notice, pending.anchor)
    }

    pub fn reconcile_copies(
        &mut self,
        current: Vec<PublishedNotice>,
        completed: Option<CopyNoticeAction>,
    ) {
        if let Some(action) = completed {
            self.awaiting_copy_result.retain(|&act| act != action.act());
        }
        self.items.retain(|item| {
            !item
                .notice
                .actions
                .iter()
                .any(|action| action.copy().is_some())
                || current.iter().any(|now| now.notice.key == item.notice.key)
        });
        let plain: Vec<String> = current
            .iter()
            .filter(|now| now.notice.actions.is_empty())
            .map(|now| now.notice.key.clone())
            .collect();
        for now in current {
            let skip = match now.notice.actions.iter().find_map(|action| action.copy()) {
                Some(action) => {
                    self.awaiting_copy_result.contains(&action.act())
                        || self
                            .items
                            .iter()
                            .any(|item| item.notice.key == now.notice.key)
                }
                None => self.file_notices.contains(&now.notice.key),
            };
            if !skip {
                self.publish(now);
            }
        }
        self.file_notices = plain;
    }

    pub fn keys(&self) -> Vec<&str> {
        self.items
            .iter()
            .map(|entry| entry.notice.key.as_str())
            .collect()
    }

    pub fn find(&self, key: &str) -> Option<NoticeId> {
        self.items
            .iter()
            .find(|entry| entry.notice.key == key)
            .map(|entry| entry.id)
    }

    pub fn layout(
        &self,
        client: PhysicalRect,
        font_size: u8,
        mut measure: impl FnMut(NoticeId) -> Option<(u32, u32)>,
        placed: &mut Vec<(NoticeId, PhysicalRect)>,
    ) {
        placed.clear();
        if client.width == 0 || client.height == 0 {
            return;
        }
        let limit_width = max_width(font_size);
        let mut previous_top = None;
        for entry in self
            .items
            .iter()
            .filter(|entry| entry.notice.actions.is_empty())
        {
            let Some((width, height)) = measure(entry.id) else {
                continue;
            };
            let anchor = entry.anchor.unwrap_or_else(|| client.center());
            let height = height.min(client.height);
            let mut rect = clamp_into(
                PhysicalRect {
                    x: anchor.x,
                    y: anchor
                        .y
                        .saturating_sub(CURSOR_GAP)
                        .saturating_sub(height as i32),
                    width: width.min(limit_width),
                    height,
                },
                client,
            );
            if let Some(top) = previous_top {
                rect.y = rect.y.min(top - STACK_GAP - height as i32);
            }
            previous_top = Some(rect.y);
            placed.push((entry.id, rect));
        }
        let bottom = client.y + client.height as i32;
        let mut next_top = client.y;
        for (_, rect) in placed.iter_mut().rev() {
            rect.y = rect.y.max(next_top);
            next_top = rect.y + rect.height as i32 + STACK_GAP;
        }
        placed.retain(|(_, rect)| rect.y + rect.height as i32 <= bottom);

        let mut first_choice = true;
        let mut y = client.y + (f64::from(client.height) * 0.22).round() as i32;
        for entry in self
            .items
            .iter()
            .filter(|entry| !entry.notice.actions.is_empty())
        {
            let Some((width, height)) = measure(entry.id) else {
                continue;
            };
            let width = width.min(client.width);
            let height = height.min(client.height);
            if y + height as i32 > bottom {
                if !first_choice {
                    break;
                }
                y = bottom - height as i32;
            }
            first_choice = false;
            placed.push((
                entry.id,
                PhysicalRect {
                    x: client.x + (client.width - width) as i32,
                    y,
                    width,
                    height,
                },
            ));
            y += height as i32 + STACK_GAP;
        }
    }
}

#[derive(Clone, Copy)]
pub struct ChoiceClick {
    id: NoticeId,
    action: NoticeAction,
}

impl ChoiceClick {
    pub fn action(self) -> NoticeAction {
        self.action
    }
}

#[derive(Default)]
pub(crate) struct NoticeWindows {
    queue: NoticeQueue,
    windows: Vec<NoticeWindow>,
    placements: Vec<(NoticeId, PhysicalRect)>,
}

impl NoticeWindows {
    pub(crate) fn has_passive_notice_except(
        &self,
        can_show_now: bool,
        mut ignored: impl FnMut(&str) -> bool,
        mut must_preserve: impl FnMut(&str) -> bool,
    ) -> bool {
        self.queue.items.iter().any(|entry| {
            entry.notice.actions.is_empty()
                && !ignored(&entry.notice.key)
                && (can_show_now || entry.expires.is_some() || must_preserve(&entry.notice.key))
        })
    }

    pub(crate) fn is_shown_or_gone(&self, key: &str) -> bool {
        !self
            .queue
            .items
            .iter()
            .any(|entry| entry.notice.key == key && entry.expires.is_none())
    }

    #[cfg(test)]
    pub(crate) fn queue_mut(&mut self) -> &mut NoticeQueue {
        &mut self.queue
    }

    pub(crate) fn publish(&mut self, pending: PublishedNotice) {
        self.queue.publish(pending);
    }

    pub(crate) fn push(&mut self, notice: UiNotice) {
        self.publish(PublishedNotice::capture(notice));
    }

    pub(crate) fn remove(&mut self, key: &str) {
        self.queue.remove(key);
    }

    pub(crate) fn choose(&mut self, click: ChoiceClick) -> Option<NoticeAction> {
        if !self
            .windows
            .iter()
            .any(|window| window.id == click.id && window.visible)
        {
            return None;
        }
        self.queue.choose(click.id, click.action)
    }

    pub(crate) fn reconcile_copies(
        &mut self,
        current: Vec<PublishedNotice>,
        completed: Option<CopyNoticeAction>,
    ) {
        self.queue.reconcile_copies(current, completed);
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.queue
            .items
            .iter()
            .filter_map(|entry| entry.expires)
            .min()
    }

    pub(crate) fn hide(&mut self) {
        for overlay in &mut self.windows {
            overlay.hide();
        }
    }

    pub(crate) fn close(&mut self, cx: &mut AsyncApp) {
        for overlay in self.windows.drain(..) {
            overlay.close(cx);
        }
    }

    pub(crate) fn sync(
        &mut self,
        cx: &mut AsyncApp,
        client: Option<(PhysicalRect, f32, u32)>,
        gem_pob_help_available: bool,
        font_size: u8,
        raise: bool,
        on_choice: &Rc<dyn Fn(ChoiceClick)>,
    ) {
        self.queue.expire(Instant::now());
        self.queue.sync_gem_pob_help(gem_pob_help_available);
        let limit_width = max_width(font_size);
        let viewport = client.map(|(rect, _, _)| (rect.width.min(limit_width), rect.height));
        for overlay in self.windows.extract_if(.., |overlay| {
            self.queue.get(overlay.id).is_none()
                || viewport.is_some_and(|size| size != overlay.viewport)
        }) {
            overlay.close(cx);
        }
        let Some((client, scale, pid)) =
            client.filter(|(rect, _, _)| rect.width > 0 && rect.height > 0)
        else {
            self.hide();
            return;
        };
        let width = client.width.min(limit_width);
        if self.queue.items.is_empty() || game::foreground_pid() != Some(pid) {
            self.hide();
            return;
        }
        let mut dropped = Vec::new();
        for entry in &mut self.queue.items {
            if self.windows.iter().any(|overlay| overlay.id == entry.id) {
                continue;
            }
            match NoticeWindow::open(cx, entry, client, width, scale, on_choice) {
                Ok(overlay) => self.windows.push(overlay),
                Err(error) => {
                    if entry.record_open_failure(error) {
                        dropped.push(entry.id);
                    }
                }
            }
        }
        self.queue
            .items
            .retain(|entry| !dropped.contains(&entry.id));
        dropped.clear();
        self.queue.layout(
            client,
            font_size,
            |id| {
                self.windows
                    .iter()
                    .find(|overlay| overlay.id == id)?
                    .measured
                    .get()
            },
            &mut self.placements,
        );
        self.place_windows();
        if game::foreground_pid() != Some(pid) {
            self.hide();
            return;
        }
        for &(id, rect) in &self.placements {
            if let Some(overlay) = self.windows.iter_mut().find(|overlay| overlay.id == id)
                && (!overlay.visible || raise)
                && (overlay.visible || overlay.placement == Placement::Flushed(rect))
            {
                let hwnd = overlay.window.hwnd();
                if !overlay.visible && window::outer_rect(hwnd) != Some(rect) {
                    overlay.placement = Placement::Unplaced;
                    continue;
                }
                if let Err(error) = window::try_show(hwnd) {
                    if let Some(entry) = self.queue.items.iter_mut().find(|entry| entry.id == id)
                        && entry.expires.is_none()
                    {
                        if entry.record_open_failure(error) {
                            dropped.push(id);
                        }
                    } else {
                        log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
                    }
                    overlay.visible = false;
                    overlay.placement = Placement::Unplaced;
                    continue;
                }
                if !overlay.visible {
                    self.queue.first_shown(id, Instant::now());
                    let _ = overlay.window.handle().update(cx, |_, _, cx| cx.notify());
                    overlay.visible = true;
                }
            }
        }
        if !dropped.is_empty() {
            self.queue
                .items
                .retain(|entry| !dropped.contains(&entry.id));
            for overlay in self
                .windows
                .extract_if(.., |overlay| dropped.contains(&overlay.id))
            {
                overlay.close(cx);
            }
        }
    }

    fn place_windows(&mut self) {
        let mut place = false;
        for overlay in &mut self.windows {
            let rect = self
                .placements
                .iter()
                .find_map(|&(id, rect)| (id == overlay.id).then_some(rect));
            if let Some(rect) = rect {
                place |= overlay.queue_placement(rect);
            } else {
                overlay.hide();
            }
        }
        if place {
            window::flush_deferred();
            let mut retry = false;
            for overlay in &mut self.windows {
                let Placement::Queued(rect) = overlay.placement else {
                    continue;
                };
                let hwnd = overlay.window.hwnd();
                let first = std::mem::take(&mut overlay.first_placement);
                if (first || overlay.visible) && window::outer_rect(hwnd) != Some(rect) {
                    if !first {
                        overlay.placement = Placement::Unplaced;
                        continue;
                    }
                    window::place(hwnd, rect);
                    retry = true;
                }
                overlay.placement = Placement::Flushed(rect);
            }
            if retry {
                window::flush_deferred();
            }
        }
    }
}

pub type NoticeLife = Rc<Cell<Option<(Instant, Duration)>>>;
pub type MeasuredSize = Rc<Cell<Option<(u32, u32)>>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Placement {
    Unplaced,
    Queued(PhysicalRect),
    // Hidden windows still need the final position check before showing.
    Flushed(PhysicalRect),
}

struct NoticeWindow {
    id: NoticeId,
    window: OverlayWindow<NoticeView>,
    viewport: (u32, u32),
    measured: MeasuredSize,
    visible: bool,
    placement: Placement,
    first_placement: bool,
}

impl NoticeWindow {
    fn open(
        cx: &mut AsyncApp,
        entry: &Entry,
        client: PhysicalRect,
        width: u32,
        scale: f32,
        on_choice: &Rc<dyn Fn(ChoiceClick)>,
    ) -> anyhow::Result<Self> {
        let interactive = !entry.notice.actions.is_empty();
        let measured = Rc::new(Cell::new(None));
        let view = NoticeView::new(
            entry.id,
            &entry.notice,
            interactive.then(|| Rc::clone(on_choice)),
            (width, client.height),
            Rc::clone(&measured),
        )
        .with_life(Rc::clone(&entry.life));
        let opened = cx.update(|cx| {
            open_hidden_overlay(
                cx,
                PhysicalRect {
                    width,
                    height: 1,
                    ..client
                },
                scale,
                |_, _| view,
            )
        })?;
        let mode = if interactive {
            WindowMode::Interactive
        } else {
            WindowMode::Passive
        };
        if let Err(error) = adopt_overlay(opened.hwnd(), mode) {
            opened.close(cx);
            return Err(error);
        }
        Ok(Self {
            id: entry.id,
            window: opened,
            viewport: (width, client.height),
            measured,
            visible: false,
            placement: Placement::Unplaced,
            first_placement: true,
        })
    }

    fn queue_placement(&mut self, rect: PhysicalRect) -> bool {
        if self.placement == Placement::Flushed(rect) {
            return false;
        }
        window::place(self.window.hwnd(), rect);
        self.placement = Placement::Queued(rect);
        true
    }

    fn hide(&mut self) {
        if self.visible {
            window::hide(self.window.hwnd());
            self.visible = false;
            self.placement = Placement::Unplaced;
        }
    }

    fn close(self, cx: &mut AsyncApp) {
        self.window.close(cx);
    }
}

pub struct NoticeView {
    id: NoticeId,
    text: SharedString,
    detail: Option<String>,
    pob_level: bool,
    life: NoticeLife,
    level: NoticeLevel,
    actions: Vec<NoticeAction>,
    on_choice: Option<Rc<dyn Fn(ChoiceClick)>>,
    viewport: (u32, u32),
    measured: MeasuredSize,
    scroll: ScrollHandle,
}

impl NoticeView {
    pub fn new(
        id: NoticeId,
        notice: &UiNotice,
        on_choice: Option<Rc<dyn Fn(ChoiceClick)>>,
        viewport: (u32, u32),
        measured: MeasuredSize,
    ) -> Self {
        let text = if notice.actions.is_empty() {
            notice.text.replace('\n', " ")
        } else {
            notice.text.clone()
        };
        Self {
            id,
            text: text.into(),
            detail: notice.detail.clone(),
            pob_level: notice.key == "pob-level",
            life: Rc::default(),
            level: notice.level,
            actions: notice.actions.clone(),
            on_choice,
            viewport,
            measured,
            scroll: ScrollHandle::new(),
        }
    }
    pub fn with_life(mut self, life: NoticeLife) -> Self {
        self.life = life;
        self
    }
}

fn pob_detail_line(
    detail: &str,
    available: gpui::Pixels,
    theme: &Theme,
    scale: f32,
    window: &Window,
) -> SharedString {
    let detail = single_line(detail);
    let detail = detail.trim_end_matches([' ', '|']);
    let mut run = gpui::TextRun {
        len: 0,
        font: theme.font(),
        color: theme::DIM_TEXT.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let font_size = theme.px(theme::TEXT_MD, scale);
    let mut end = detail.len();
    loop {
        let prefix = &detail[..end];
        let candidate: SharedString = if end == detail.len() {
            prefix.into()
        } else {
            format!("{prefix}…").into()
        };
        run.len = candidate.len();
        if window
            .text_system()
            .shape_line(
                candidate.clone(),
                font_size,
                std::slice::from_ref(&run),
                None,
            )
            .width()
            <= available
        {
            return candidate;
        }
        let Some((cut, _)) = prefix.rsplit_once(" | ") else {
            return candidate;
        };
        end = cut.len();
    }
}

impl Render for NoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Notices);
        let width = theme::px(self.viewport.0 as f32, scale);
        let left = theme::px(theme::TOAST_BAR_W, scale) + theme.px(12., scale);
        let right = theme.px(14., scale);
        let icon_width = theme::px(theme::TOAST_ICON, scale);
        let icon_gap = theme.px(10., scale);
        let is_error = self.level == NoticeLevel::Error;
        let rail_color = theme::LINE_STRONG;
        let glyph_color = if is_error {
            theme::DANGER_TEXT
        } else {
            theme::BONE
        };
        let mut panel = widgets::panel_frame(theme, scale)
            .rounded(theme.px(theme::RADIUS, scale))
            .overflow_hidden()
            .max_w(width)
            .pl(left)
            .pr(right)
            .py(theme.px(10., scale))
            .flex_shrink_0()
            .border_color(theme::LINE);
        if let Some(on_choice) = &self.on_choice {
            let id = self.id;
            panel = panel
                .w(width)
                .max_h(theme::px(self.viewport.1 as f32, scale))
                .child(widgets::scroll_area(
                    div()
                        .id("notice-body")
                        .debug_selector(|| "notice-body".into())
                        .child(
                            div()
                                .debug_selector(|| "notice-text".into())
                                .pr(theme::px(TRACK_WIDTH, scale))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme::BONE)
                                .child(keep_all(&self.text)),
                        )
                        .when_some(self.detail.clone(), |body, detail| {
                            body.child(
                                div()
                                    .debug_selector(|| format!("notice-detail:{detail}"))
                                    .pr(theme::px(TRACK_WIDTH, scale))
                                    .text_size(theme.px(theme::TEXT_MD, scale))
                                    .text_color(theme::DIM_TEXT)
                                    .child(keep_all(&detail)),
                            )
                        }),
                    &self.scroll,
                    "notice",
                    scale,
                ))
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .flex_wrap()
                        .justify_end()
                        .gap(theme.px(theme::GAP, scale))
                        .children(self.actions.iter().enumerate().map(|(index, &action)| {
                            let on_choice = Rc::clone(on_choice);
                            widgets::button(action.label(), ButtonKind::Normal, theme, scale)
                                .id(("notice-action", index))
                                .debug_selector(move || format!("notice-button:{}", action.label()))
                                .on_click(move |click, _, _| {
                                    if !is_left_click(click) {
                                        return;
                                    }
                                    on_choice(ChoiceClick { id, action });
                                })
                        })),
                );
        } else {
            let ratio = self.life.get().map_or(1., |(shown_at, duration)| {
                let elapsed = Instant::now().saturating_duration_since(shown_at);
                if elapsed < duration {
                    window.request_animation_frame();
                    (1. - elapsed.as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.)
                } else {
                    0.
                }
            });
            panel = panel
                .min_w(theme.px(300., scale).min(width))
                .min_h(theme.px(56., scale))
                .justify_center()
                .child(
                    div()
                        .absolute()
                        .left(theme::px(theme::TOAST_BAR_W, scale))
                        .right_0()
                        .bottom_0()
                        .h(theme::px(theme::LIFE_BAR_H, scale))
                        .child(
                            div()
                                .debug_selector(|| "notice-life".into())
                                .h_full()
                                .w(gpui::relative(ratio))
                                .bg(rail_color),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(icon_gap)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .w(icon_width)
                                .h(theme.px(19., scale))
                                .text_size(theme.px(theme::FONT_SIZE, scale))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(glyph_color)
                                .child(if is_error {
                                    theme::glyph::ALERT
                                } else {
                                    theme::glyph::DONE
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .debug_selector(|| "notice-text".into())
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(theme::BONE)
                                        .text_size(theme.px(theme::FONT_SIZE, scale))
                                        .child(keep_all(&self.text)),
                                )
                                .when_some(self.detail.clone(), |column, detail| {
                                    column.child(
                                        div()
                                            .debug_selector(|| format!("notice-detail:{detail}"))
                                            .text_size(theme.px(theme::TEXT_MD, scale))
                                            .text_color(theme::DIM_TEXT)
                                            .when(self.pob_level, |line| line.truncate())
                                            .child(if self.pob_level {
                                                let available = width
                                                    - left
                                                    - right
                                                    - icon_width
                                                    - icon_gap
                                                    - theme::px(2. * theme::BORDER_WIDTH, scale);
                                                pob_detail_line(
                                                    &detail, available, theme, scale, window,
                                                )
                                            } else {
                                                keep_all(&detail)
                                            }),
                                    )
                                }),
                        ),
                );
        }
        let panel = panel.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(theme::px(theme::TOAST_BAR_W, scale))
                .bg(rail_color),
        );
        let measured = Rc::clone(&self.measured);
        widgets::measured_viewport(panel, move |panel, _, _| {
            let size = panel.size;
            measured.set(Some((
                (f32::from(size.width) * scale).ceil() as u32,
                (f32::from(size.height) * scale).ceil() as u32,
            )));
        })
        .w(width)
        .items_start()
    }
}
