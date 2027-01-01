use crate::ui::widgets::Pressable as _;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect, clamp_into},
    input::scene::{Surface, SurfaceKind},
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
    widgets::{self, ButtonKind, TRACK_WIDTH, single_line},
};
use crate::{
    copy::hotkey::{HintPart, MENU_HOLD},
    overlay::{OverlayWindow, TransientPlacement, WindowTheme, open_hidden_overlay},
    session::{CopyNoticeAction, NoticeAction, NoticeLevel, UiNotice},
};

const MAX_WIDTH: u32 = 480;

pub fn max_width(font_size: u8) -> u32 {
    theme::ceil_px(MAX_WIDTH, font_size)
}
const CURSOR_GAP: i32 = 8;
const STACK_GAP: i32 = 8;
/// 위쪽 가운데 알림의 세로 위치(게임 화면 높이 비율). 화면 가운데의 캐릭터를 가리지 않는다.
const TOP_CENTER_Y: f64 = 0.17;
const MAX_OPEN_FAILURES: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoticeId(u64);

struct Entry {
    id: NoticeId,
    notice: UiNotice,
    anchor: Option<PhysicalPoint>,
    deadline: Option<Instant>,
    open_failures: u8,
}

impl Entry {
    fn record_open_failure(&mut self, error: impl std::fmt::Display) -> bool {
        self.open_failures = self.open_failures.saturating_add(1);
        if self.open_failures == 1 {
            log::error!("알림 창을 열지 못했습니다: {error}");
        }
        self.notice.is_transient() && self.open_failures >= MAX_OPEN_FAILURES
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

    #[gpui::test]
    fn notices_show_only_the_supplied_action_keycaps(app: &mut gpui::TestAppContext) {
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let connected = || {
            UiNotice::new("first-connect", "PoE2에 연결했습니다", NoticeLevel::Success)
                .at_top_center()
        };
        let esc = &["keycap:ESC:ESC"][..];
        for (notice, keys, shown) in [
            (
                connected()
                    .with_detail(crate::copy::notice::QUICK_MENU_BY_ESC)
                    .with_detail_key("ESC"),
                esc,
                true,
            ),
            (
                connected()
                    .with_detail("Ctrl+F1을 누르면 퀵메뉴가 열립니다")
                    .with_detail_key("Ctrl+F1"),
                &["keycap:Ctrl+F1:Ctrl", "keycap:Ctrl+F1:F1"][..],
                true,
            ),
            (
                UiNotice::rune_ctrl_release_failed(),
                &["keycap:왼쪽 Ctrl:왼쪽 Ctrl"][..],
                true,
            ),
            (
                UiNotice::new("other", "안내", NoticeLevel::Info)
                    .with_detail(crate::copy::notice::QUICK_MENU_BY_ESC),
                esc,
                false,
            ),
        ] {
            let id = NoticeQueue::default().push(notice.clone(), None);
            let (_, mut cx) = app.add_window_view(|_, _| {
                NoticeView::new(id, &notice, None, (432, 72), Rc::default())
            });
            cx.run_until_parked_with_frame();
            assert_eq!(
                cx.debug_bounds("key-hold:menu:ESC").is_some(),
                shown && keys == esc
            );
            let title = cx.debug_bounds("notice-text").unwrap();
            let mut left = title.left();
            for &selector in keys {
                let cap = cx.debug_bounds(selector);
                assert_eq!(cap.is_some(), shown, "{selector}");
                if let Some(cap) = cap {
                    assert!(cap.top() >= title.bottom() && cap.bottom() <= gpui::px(72.));
                    assert!(cap.left() >= left && cap.right() <= gpui::px(432.));
                    left = cap.right();
                }
            }
        }
    }

    #[test]
    fn banner_stays_for_its_own_time() {
        let mut queue = NoticeQueue::default();
        let plain = queue.push(UiNotice::new("plain", "plain", NoticeLevel::Warning), None);
        let banner = queue.push(
            UiNotice::new("banner", "banner", NoticeLevel::Warning).banner(7),
            None,
        );
        let now = Instant::now();
        queue.first_shown(plain, now);
        queue.first_shown(banner, now);
        queue.expire(now + Duration::from_secs(4));
        assert!(queue.get(plain).is_none());
        assert!(queue.get(banner).is_some());
        queue.expire(now + Duration::from_millis(6_999));
        assert!(queue.get(banner).is_some());
        queue.expire(now + Duration::from_secs(7));
        assert!(queue.get(banner).is_none());
    }

    fn test_notices(keys: &[&str]) -> (gpui::TestAppContext, NoticeWindows, PhysicalRect) {
        let mut cx = gpui::TestAppContext::single();
        cx.update(|cx| {
            cx.set_global(Theme::new(theme::FONT_FAMILY.into(), &Default::default()));
        });
        let mut notices = NoticeWindows::default();
        let rect = PhysicalRect {
            x: 40,
            y: 30,
            width: 300,
            height: 56,
        };
        for &key in keys {
            let id = notices
                .queue
                .push(UiNotice::new(key, key, NoticeLevel::Info), None);
            let measured = Rc::default();
            let viewport = (rect.width, rect.height);
            let view = NoticeView::new(
                id,
                notices.queue.get(id).unwrap(),
                None,
                viewport,
                Rc::clone(&measured),
            );
            // 시험 창에는 실제 HWND가 없어 배치 실측이 실패한다.
            notices.windows.push(NoticeWindow {
                id,
                window: OverlayWindow::test_window(
                    &mut cx,
                    WindowTheme::Overlay(OverlayKind::Notices),
                    view,
                ),
                viewport,
                measured,
                placement: TransientPlacement::Hidden,
            });
            notices.placements.push((id, rect));
        }
        (cx, notices, rect)
    }

    #[cfg(windows)]
    #[test]
    fn only_actionable_notices_publish_click_geometry() {
        for interactive in [false, true] {
            let native = crate::overlay::TestHwnd::hidden();
            let (app, mut notices, rect) = test_notices(&["notice"]);
            let mut overlay = notices.windows.pop().unwrap();
            let mut cx = app.to_async();
            overlay.window = NoticeWindow::adopt(
                overlay.window.with_test_hwnd(native.hwnd()),
                &mut cx,
                interactive,
            )
            .unwrap();
            notices.windows.push(overlay);
            notices.present(&mut cx, false, || true);
            let surface = notices.surfaces().next();
            assert_eq!(
                surface.is_some_and(|s| s.interactive && s.rect.contains(rect.center())),
                interactive
            );
            notices.close(&mut cx);
        }
    }

    #[test]
    fn failed_first_placement_uses_the_passive_notice_retry_limit() {
        let (app, mut notices, _) = test_notices(&["retry"]);
        let mut cx = app.to_async();
        for _ in 1..MAX_OPEN_FAILURES {
            notices.present(&mut cx, false, || true);
            assert_eq!(notices.queue.keys(), ["retry"]);
            assert!(notices.deadline().is_none());
        }
        assert_eq!(notices.delivery("retry"), NoticeDelivery::Waiting);
        notices.present(&mut cx, false, || true);
        assert!(notices.queue.keys().is_empty());
        assert_eq!(notices.delivery("retry"), NoticeDelivery::Gone);
        assert!(notices.windows.is_empty());
    }

    #[test]
    fn visible_notice_retries_the_same_rect_after_failed_placement() {
        let (app, mut notices, rect) = test_notices(&["retry"]);
        let mut cx = app.to_async();
        notices.windows[0].placement =
            TransientPlacement::Shown(Some(PhysicalRect { x: 20, ..rect }));
        notices.present(&mut cx, false, || true);
        let placement = &notices.windows[0].placement;
        assert!(placement.is_visible());
        assert_eq!(placement.rect(), None);
        assert!(placement.needs_placement(rect));
        assert_eq!(notices.queue.items[0].open_failures, 0);
        notices.close(&mut cx);
    }

    #[test]
    fn stable_notice_stack_checks_focus_once() {
        let (app, mut notices, rect) = test_notices(&["a", "b", "c"]);
        let mut cx = app.to_async();
        for window in &mut notices.windows {
            window.placement = TransientPlacement::Shown(Some(rect));
        }
        let calls = Cell::new(0);
        notices.present(&mut cx, false, || {
            calls.set(calls.get() + 1);
            true
        });
        assert_eq!(calls.get(), 1);
        notices.present(&mut cx, false, || false);
        assert!(
            notices
                .windows
                .iter()
                .all(|window| !window.placement.is_visible())
        );
        notices.close(&mut cx);
    }

    #[test]
    fn background_does_not_exhaust_a_notice_before_first_show() {
        let (app, mut notices, _) = test_notices(&["retry"]);
        let mut cx = app.to_async();
        for _ in 0..MAX_OPEN_FAILURES {
            notices.present(&mut cx, false, || false);
        }
        assert_eq!(notices.queue.items[0].open_failures, 0);
        assert!(notices.deadline().is_none());
        notices.close(&mut cx);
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
        let mut shortcut = UiNotice::new("shortcut", "shortcut", NoticeLevel::Info);
        shortcut.actions.push(NoticeAction::OpenRegexSettings);
        queue.push(shortcut, None);

        for (index, entry) in queue.items.iter_mut().enumerate() {
            assert!(!entry.record_open_failure("create failed"));
            for attempt in 2..=MAX_OPEN_FAILURES {
                assert_eq!(
                    entry.record_open_failure("show failed"),
                    index >= 1 && attempt == MAX_OPEN_FAILURES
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

fn overlaps(a: PhysicalRect, b: PhysicalRect) -> bool {
    a.x < b.x + b.width as i32
        && b.x < a.x + a.width as i32
        && a.y < b.y + b.height as i32
        && b.y < a.y + a.height as i32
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
            deadline: None,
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

    pub fn first_shown(&mut self, id: NoticeId, now: Instant) {
        if let Some(entry) = self.items.iter_mut().find(|entry| entry.id == id)
            && entry.notice.is_transient()
            && entry.deadline.is_none()
        {
            let base = match entry.notice.level {
                // 버튼까지 커서를 옮길 틈을 준다.
                _ if !entry.notice.actions.is_empty() => 6,
                NoticeLevel::Success | NoticeLevel::Info => 2,
                NoticeLevel::Warning | NoticeLevel::Error => 4,
            };
            let seconds = entry.notice.hold_secs.map_or_else(
                || base + if entry.notice.detail.is_some() { 4 } else { 0 },
                u64::from,
            );
            let duration = Duration::from_secs(seconds);
            entry.deadline = Some(now + duration);
        }
    }

    pub fn expire(&mut self, now: Instant) {
        self.items
            .retain(|item| item.deadline.is_none_or(|deadline| now < deadline));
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
            NoticeLevel::Success | NoticeLevel::Info => log::Level::Info,
            NoticeLevel::Warning | NoticeLevel::Error => log::Level::Warn,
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
            .filter(|entry| entry.notice.actions.is_empty() && !entry.notice.top_center)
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

        // 먼저 자리를 잡은 알림을 가리지 않게 그 아래로 내린다. 자리가 없으면 날 때까지 기다린다.
        for entry in self
            .items
            .iter()
            .filter(|entry| entry.notice.actions.is_empty() && entry.notice.top_center)
        {
            let Some((width, height)) = measure(entry.id) else {
                continue;
            };
            let width = width.min(limit_width).min(client.width);
            let height = height.min(client.height);
            let mut rect = clamp_into(
                PhysicalRect {
                    x: client.x + ((client.width - width) / 2) as i32,
                    y: client.y + (f64::from(client.height) * TOP_CENTER_Y).round() as i32,
                    width,
                    height,
                },
                client,
            );
            while let Some((_, other)) = placed.iter().find(|(_, other)| overlaps(rect, *other)) {
                rect.y = other.y + other.height as i32 + STACK_GAP;
            }
            if rect.y + height as i32 <= bottom {
                placed.push((entry.id, rect));
            }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeDelivery {
    /// 아직 화면에 뜨지 않았다.
    Waiting,
    /// 화면에 떴고 아직 남아 있다.
    Shown,
    /// 큐에 없다. 표시 시간이 끝났거나, 창을 띄우지 못해 버렸다.
    Gone,
}

#[derive(Default)]
pub(crate) struct NoticeWindows {
    queue: NoticeQueue,
    windows: Vec<NoticeWindow>,
    placements: Vec<(NoticeId, PhysicalRect)>,
}

impl NoticeWindows {
    pub(crate) fn surfaces(&self) -> impl Iterator<Item = Surface> + '_ {
        self.windows
            .iter()
            .filter_map(|overlay| overlay.window.surface())
    }

    pub(crate) fn has_passive_notice_except(
        &self,
        can_show_now: bool,
        mut ignored: impl FnMut(&str) -> bool,
        mut must_preserve: impl FnMut(&str) -> bool,
    ) -> bool {
        self.queue.items.iter().any(|entry| {
            entry.notice.actions.is_empty()
                && !ignored(&entry.notice.key)
                && (can_show_now || entry.deadline.is_some() || must_preserve(&entry.notice.key))
        })
    }

    pub(crate) fn is_shown_or_gone(&self, key: &str) -> bool {
        self.delivery(key) != NoticeDelivery::Waiting
    }

    pub(crate) fn delivery(&self, key: &str) -> NoticeDelivery {
        // 같은 키는 큐에 하나만 있다.
        match self.queue.items.iter().find(|e| e.notice.key == key) {
            None => NoticeDelivery::Gone,
            Some(entry) if entry.deadline.is_none() => NoticeDelivery::Waiting,
            Some(_) => NoticeDelivery::Shown,
        }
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
            .any(|window| window.id == click.id && window.placement.is_visible())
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
            .filter_map(|entry| entry.deadline)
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

    pub(crate) async fn sync(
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
        let mut index = 0;
        while let Some(entry) = self.queue.items.get_mut(index) {
            if !self.windows.iter().any(|overlay| overlay.id == entry.id) {
                match NoticeWindow::open(cx, entry, client, width, scale, on_choice).await {
                    Ok(overlay) => self.windows.push(overlay),
                    Err(error) => {
                        if entry.record_open_failure(error) {
                            self.queue.items.remove(index);
                            continue;
                        }
                    }
                }
            }
            index += 1;
        }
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
        self.present(cx, raise, || game::foreground_pid() == Some(pid));
    }

    fn present(&mut self, cx: &mut AsyncApp, raise: bool, foreground: impl Fn() -> bool) {
        if !foreground() {
            self.hide();
            return;
        }
        for overlay in &mut self.windows {
            if !self.placements.iter().any(|&(id, _)| id == overlay.id) {
                overlay.hide();
            }
        }
        for &(id, rect) in &self.placements {
            let Some(index) = self.windows.iter().position(|overlay| overlay.id == id) else {
                continue;
            };
            let overlay = &mut self.windows[index];
            if !raise && !overlay.placement.needs_placement(rect) {
                continue;
            }
            let hwnd = overlay.window.hwnd();
            let first = overlay.placement.place(hwnd, rect, &foreground);
            if !foreground() {
                self.hide();
                return;
            }
            if first {
                self.queue.first_shown(id, Instant::now());
                let _ = overlay.window.handle().update(cx, |_, _, cx| cx.notify());
                continue;
            }
            if overlay.placement.is_visible() {
                if raise && let Err(error) = window::try_show(hwnd) {
                    log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
                    overlay.placement = TransientPlacement::Hidden;
                }
                continue;
            }
            if let Some(entry) = self.queue.items.iter_mut().find(|entry| entry.id == id)
                && entry.deadline.is_none()
                && entry.record_open_failure("알림 창을 배치하거나 표시하지 못했습니다")
            {
                self.queue.items.retain(|entry| entry.id != id);
                self.windows.swap_remove(index).close(cx);
            }
        }
    }
}

pub type MeasuredSize = Rc<Cell<Option<(u32, u32)>>>;

struct NoticeWindow {
    id: NoticeId,
    window: OverlayWindow<NoticeView>,
    viewport: (u32, u32),
    measured: MeasuredSize,
    placement: TransientPlacement,
}

impl NoticeWindow {
    async fn open(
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
        );
        let opened = open_hidden_overlay(
            cx,
            WindowTheme::Overlay(OverlayKind::Notices),
            PhysicalRect {
                width,
                height: 1,
                ..client
            },
            scale,
            move |_, _| view,
        )
        .await?;
        let opened = Self::adopt(opened, cx, interactive)?;
        Ok(Self {
            id: entry.id,
            window: opened,
            viewport: (width, client.height),
            measured,
            placement: TransientPlacement::Hidden,
        })
    }

    fn adopt(
        opened: OverlayWindow<NoticeView>,
        cx: &mut AsyncApp,
        interactive: bool,
    ) -> anyhow::Result<OverlayWindow<NoticeView>> {
        let mode = if interactive {
            WindowMode::Interactive
        } else {
            WindowMode::Passive
        };
        opened.adopt(cx, mode, interactive.then_some(SurfaceKind::Notice))
    }

    fn hide(&mut self) {
        self.placement.hide(self.window.hwnd());
    }

    fn close(self, cx: &mut AsyncApp) {
        self.window.close(cx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoticeShape {
    Line,
    Banner,
    Card,
}

impl NoticeShape {
    fn of(notice: &UiNotice) -> Self {
        if !notice.actions.is_empty() {
            Self::Card
        } else if notice.large {
            Self::Banner
        } else {
            Self::Line
        }
    }
}

pub struct NoticeView {
    id: NoticeId,
    text: SharedString,
    detail: Option<String>,
    detail_key_len: usize,
    pob_level: bool,
    shape: NoticeShape,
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
        Self {
            id,
            text: notice.text.clone().into(),
            detail: notice.detail.clone(),
            detail_key_len: notice.detail_key_len,
            pob_level: notice.key == "pob-level",
            shape: NoticeShape::of(notice),
            level: notice.level,
            actions: notice.actions.clone(),
            on_choice,
            viewport,
            measured,
            scroll: ScrollHandle::new(),
        }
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
        color: theme.colors.muted_text.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let font_size = theme.px(theme::TEXT_SUB, scale);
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

fn opens_browser(action: NoticeAction) -> bool {
    match action {
        NoticeAction::OpenReleases => true,
        NoticeAction::GuideCopy(_)
        | NoticeAction::RestartToUpdate
        | NoticeAction::DismissUpdate
        | NoticeAction::OpenSlotSelect
        | NoticeAction::OpenAdvancedSettings
        | NoticeAction::OpenRegexSettings
        | NoticeAction::DismissMissingPob
        | NoticeAction::ResetBrokenGuide
        | NoticeAction::DismissGuideError => false,
    }
}

fn action_button_kind(action: NoticeAction) -> ButtonKind {
    match action {
        NoticeAction::DismissUpdate
        | NoticeAction::DismissMissingPob
        | NoticeAction::DismissGuideError => ButtonKind::Quiet,
        NoticeAction::GuideCopy(_)
        | NoticeAction::RestartToUpdate
        | NoticeAction::OpenReleases
        | NoticeAction::OpenSlotSelect
        | NoticeAction::OpenAdvancedSettings
        | NoticeAction::OpenRegexSettings
        | NoticeAction::ResetBrokenGuide => ButtonKind::Normal,
    }
}

impl Render for NoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::Notices);
        let width = theme::px(self.viewport.0 as f32, scale);
        let large = self.shape == NoticeShape::Banner;
        let (left, right) = match self.shape {
            NoticeShape::Line => (16., 16.),
            NoticeShape::Banner | NoticeShape::Card => (14., 12.),
        };
        let left = theme.px(left, scale);
        let right = theme.px(right, scale);
        let icon_width = theme.px(if large { 20. } else { 16. }, scale);
        let icon_gap = theme.px(8., scale);
        let title = keep_all(&self.text);
        let icon_slot = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(icon_width)
            // 첫 줄 높이에 맞춘다.
            .h(theme.px(if large { 25. } else { 19. }, scale))
            .child(widgets::notice_icon(self.level, icon_width, theme));
        let mut panel = widgets::panel_frame(theme, scale)
            .font(theme.font())
            .overflow_hidden()
            .max_w(width)
            .pl(left)
            .pr(right)
            .py(theme.px(10., scale))
            .flex_shrink_0();
        let border = theme::border_width(scale);
        let available = width - left - right - icon_width - icon_gap - border * 2.;
        let measure = |text: SharedString, size, weight| {
            let mut run = window.text_style().to_run(text.len());
            run.font = theme.font();
            run.font.weight = weight;
            window
                .text_system()
                .shape_line(text, theme.px(size, scale), &[run], None)
                .width()
        };
        let single_line = (!large && self.detail.is_none() && !title.contains('\n'))
            .then(|| measure(title.clone(), theme::FONT_SIZE, gpui::FontWeight::NORMAL));
        if self.shape == NoticeShape::Card {
            let id = self.id;
            let gap = theme.px(theme::GAP, scale);
            let title_gap = theme.px(14., scale);
            let inline = single_line.is_some_and(|text_width| {
                let mut needed = text_width + title_gap;
                for (index, action) in self.actions.iter().enumerate() {
                    if index > 0 {
                        needed += gap;
                    }
                    needed += measure(
                        action.label().into(),
                        theme::TEXT_SUB,
                        gpui::FontWeight::MEDIUM,
                    ) + theme.px(theme::BUTTON_PADDING_X, scale) * 2.;
                    if matches!(action_button_kind(*action), ButtonKind::Normal) {
                        needed += border * 2.;
                    }
                    if opens_browser(*action) {
                        needed += theme.px(widgets::EXTERNAL_LINK_WIDTH, scale);
                    }
                }
                needed <= available
            });
            let buttons = div()
                .flex()
                .flex_shrink_0()
                .flex_wrap()
                .justify_end()
                .gap(gap)
                .children(self.actions.iter().enumerate().map(|(index, &action)| {
                    let on_choice = self.on_choice.clone();
                    widgets::button(action.label(), action_button_kind(action), theme, scale)
                        .when(opens_browser(action), |button| {
                            widgets::external_link(button, theme, scale)
                        })
                        .debug_selector(move || format!("notice-button:{}", action.label()))
                        .pressable(
                            ("notice-action", index),
                            on_choice.is_some(),
                            move |_, _, _| {
                                if let Some(on_choice) = &on_choice {
                                    on_choice(ChoiceClick { id, action });
                                }
                            },
                        )
                }));
            if inline {
                panel = panel
                    .flex_row()
                    .items_center()
                    .gap(icon_gap)
                    .child(icon_slot)
                    .child(
                        div()
                            .debug_selector(|| "notice-body".into())
                            .mr(title_gap - icon_gap)
                            .child(
                                div()
                                    .debug_selector(|| "notice-text".into())
                                    .whitespace_nowrap()
                                    .child(title),
                            ),
                    )
                    .child(buttons);
            } else {
                panel = panel
                    .w(width)
                    .max_h(theme::px(self.viewport.1 as f32, scale))
                    .child(
                        div().flex().min_h_0().gap(icon_gap).child(icon_slot).child(
                            widgets::scroll_area(
                                div()
                                    .id("notice-body")
                                    .debug_selector(|| "notice-body".into())
                                    .child(
                                        div()
                                            .debug_selector(|| "notice-text".into())
                                            .pr(theme::px(TRACK_WIDTH, scale))
                                            .text_color(theme.colors.text)
                                            .child(title),
                                    )
                                    .when_some(self.detail.clone(), |body, detail| {
                                        body.child(
                                            div()
                                                .debug_selector(|| {
                                                    format!("notice-detail:{detail}")
                                                })
                                                .pr(theme::px(TRACK_WIDTH, scale))
                                                .text_size(theme.px(theme::TEXT_SUB, scale))
                                                .text_color(theme.colors.muted_text)
                                                .child(keep_all(&detail)),
                                        )
                                    }),
                                &self.scroll,
                                "notice",
                                scale,
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                    )
                    .child(buttons);
            }
        } else {
            let pill = single_line.is_some_and(|text_width| text_width <= available);
            panel = panel
                .when(pill, |panel| {
                    let height = theme.px(36., scale);
                    panel
                        .min_h(height)
                        .py(theme.px(6., scale))
                        .rounded(theme.radius(theme::Radius::Pill(height), scale))
                })
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(icon_gap)
                        .child(icon_slot)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .debug_selector(|| "notice-text".into())
                                        .when(large, |text| {
                                            text.font_weight(gpui::FontWeight::BOLD)
                                        })
                                        .text_color(theme.colors.text)
                                        .text_size(theme.px(
                                            if large {
                                                theme::TEXT_HEAD
                                            } else {
                                                theme::FONT_SIZE
                                            },
                                            scale,
                                        ))
                                        .child(title),
                                )
                                .when_some(self.detail.clone(), |column, detail| {
                                    if self.detail_key_len > 0
                                        && let Some((key, rest)) =
                                            detail.split_at_checked(self.detail_key_len)
                                    {
                                        let cap =
                                            if detail == crate::copy::notice::QUICK_MENU_BY_ESC {
                                                MENU_HOLD
                                            } else {
                                                HintPart::Keys(key)
                                            };
                                        return column.child(
                                            widgets::key_hint(
                                                "notice-detail-key",
                                                &[cap, HintPart::Text(rest)],
                                                theme,
                                                scale,
                                            )
                                            .debug_selector(|| format!("notice-detail:{detail}")),
                                        );
                                    }
                                    column.child(
                                        div()
                                            .debug_selector(|| format!("notice-detail:{detail}"))
                                            .text_size(theme.px(theme::TEXT_SUB, scale))
                                            .text_color(theme.colors.muted_text)
                                            .when(self.pob_level, |line| line.truncate())
                                            .child(if self.pob_level {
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
