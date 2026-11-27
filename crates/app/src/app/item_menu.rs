use anyhow::{Context as _, Result};
use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    input::ActionPhase,
    item_menu::ItemMenu,
};
use exile_platform::{
    Hwnd,
    hook::{HookEvent, HookHandle},
    mouse_pos::cursor_physical,
    window::{self, WindowMode},
};
use gpui::{AsyncApp, Subscription, WindowHandle};

use super::{
    MenuInput,
    windows::{Attached, cursor_menu_rect},
};
use crate::{
    overlay::{adopt_overlay, close_overlay, open_hidden_overlay},
    ui::{
        item_menu::{ItemMenuEvent, ItemMenuWindow},
        theme,
    },
};

/// 메뉴를 닫는 입력을 소비하지 않는다. 특히 같은 omni 누름이 복사와 감지를 새로 시작해야 한다.
pub(super) fn take_dismissed_item_menu<W>(
    open: &mut Option<W>,
    event: &MenuInput,
    view_generation: u64,
    visible_id: impl FnOnce(&W) -> Option<u64>,
) -> Option<W> {
    match event {
        MenuInput::Omni(input)
            if input.view_generation == view_generation
                && matches!(input.phase, ActionPhase::Press | ActionPhase::Pending) =>
        {
            open.take()
        }
        MenuInput::Hook {
            event: HookEvent::Foreground(false),
            ..
        } => open.take(),
        MenuInput::Hook {
            event: HookEvent::DismissItemMenu { id },
            ..
        } if open.as_ref().and_then(visible_id) == Some(*id) => open.take(),
        _ => None,
    }
}

pub(super) struct ItemLinks {
    pub(super) urls: Vec<String>,
    pub(super) clipboard_after: Option<String>,
}

impl ItemLinks {
    pub(super) fn open(
        self,
        mut open_url: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        // 하나가 실패해도 나머지 주소는 순서대로 시도하되 레벨은 남기지 않는다.
        let mut result = Ok(self.clipboard_after);
        for url in self.urls {
            if let Err(error) = open_url(&url) {
                result = Err(error);
            }
        }
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ItemMenuPlacement {
    Waiting,
    Shown,
    Unchanged,
    Close,
}

/// `place_hidden`은 숨긴 채 배치한 뒤 창의 실제 물리 사각형을 준다. 게임이 전경이 아니거나 읽지 못하면 `None`.
/// 실제 사각형이 요청과 같을 때만 훅에 게시하고 표시한다.
pub(super) fn sync_item_menu_placement(
    placed: &mut Option<PhysicalRect>,
    rect: PhysicalRect,
    prepared: impl FnOnce() -> Option<bool>,
    place_hidden: impl FnOnce() -> Option<PhysicalRect>,
    arm: impl FnOnce(),
    show: impl FnOnce(),
) -> ItemMenuPlacement {
    if let Some(placed) = *placed {
        return if placed == rect {
            ItemMenuPlacement::Unchanged
        } else {
            ItemMenuPlacement::Close
        };
    }
    match prepared() {
        None => ItemMenuPlacement::Waiting,
        Some(true) if place_hidden() == Some(rect) => {
            arm();
            show();
            *placed = Some(rect);
            ItemMenuPlacement::Shown
        }
        Some(_) => ItemMenuPlacement::Close,
    }
}

pub(super) struct OpenItemMenu {
    pub(super) handle: WindowHandle<ItemMenuWindow>,
    pub(super) hwnd: Hwnd,
    pub(super) _subscription: Subscription,
    pub(super) links: Vec<ItemLinks>,
    pub(super) cursor: Option<PhysicalPoint>,
    pub(super) placed: Option<PhysicalRect>,
    pub(super) generation: u64,
}

impl OpenItemMenu {
    pub(super) fn open(
        cx: &mut AsyncApp,
        menu: ItemMenu,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let hook = current
            .hook
            .as_deref()
            .context("아이템 메뉴용 훅이 없습니다")?;
        let cursor = cursor_physical();
        let (labels, links): (Vec<_>, Vec<_>) = menu
            .entries
            .into_iter()
            .map(|entry| {
                (
                    entry.label.into(),
                    ItemLinks {
                        urls: entry.urls,
                        clipboard_after: entry.clipboard_after,
                    },
                )
            })
            .unzip();
        let mut subscription = None;
        let (handle, hwnd) = cx.update(|cx| {
            let font_size = cx.global::<theme::Theme>().font_size;
            let width = ItemMenuWindow::width(font_size, current.rect.width);
            let height = ItemMenuWindow::height(labels.len(), font_size);
            let rect = cursor_menu_rect(current.rect, cursor, width, height);
            open_hidden_overlay(cx, rect, current.scale, |window, cx| {
                let window = window.window_handle().window_id();
                subscription = Some(cx.subscribe(
                    &cx.entity(),
                    move |_, _, &ItemMenuEvent::Picked(index), _| {
                        let _ = tx.try_send(MenuInput::ItemPicked {
                            window,
                            index,
                            generation,
                        });
                    },
                ));
                ItemMenuWindow::new(labels)
            })
        })?;
        if let Err(error) = adopt_overlay(hwnd, WindowMode::Interactive) {
            close_overlay(cx, &handle, Some(hwnd));
            return Err(error);
        }
        hook.prepare_item_menu(handle.window_id().as_u64());
        Ok(Self {
            handle,
            hwnd,
            _subscription: subscription.expect("메뉴 구독"),
            links,
            cursor,
            placed: None,
            generation,
        })
    }

    pub(super) fn place(&mut self, cx: &mut AsyncApp, current: &Attached) -> ItemMenuPlacement {
        let Some(hook) = current.hook.as_deref() else {
            return ItemMenuPlacement::Close;
        };
        let rect = cx.update(|cx| {
            let font_size = cx.global::<theme::Theme>().font_size;
            let width = ItemMenuWindow::width(font_size, current.rect.width);
            let height = ItemMenuWindow::height(self.links.len(), font_size);
            cursor_menu_rect(current.rect, self.cursor, width, height)
        });
        let id = self.handle.window_id().as_u64();
        sync_item_menu_placement(
            &mut self.placed,
            rect,
            || hook.item_menu_mouse_prepared(id),
            || {
                window::place(self.hwnd, rect);
                window::flush_deferred();
                // 배치 실패는 로그에만 남으므로 실제 사각형을 다시 읽는다.
                window::outer_rect(self.hwnd).filter(|_| current.in_foreground())
            },
            || hook.activate_item_menu(id, rect),
            || window::show(self.hwnd),
        )
    }

    pub(super) fn visible_id(&self) -> Option<u64> {
        self.placed.map(|_| self.handle.window_id().as_u64())
    }

    pub(super) fn close(self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if self.placed.is_some() {
            window::hide(self.hwnd);
        }
        if let Some(hook) = hook {
            hook.clear_item_menu();
        }
        close_overlay(cx, &self.handle, Some(self.hwnd));
    }
}
