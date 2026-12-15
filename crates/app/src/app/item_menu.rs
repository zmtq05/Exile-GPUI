use anyhow::{Context as _, Result};
use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    input::ActionPhase,
    item_menu::ItemMenu,
};
use exile_platform::{
    hook::{HookEvent, HookHandle},
    mouse_pos::cursor_physical,
    window::{self, WindowMode},
};
use gpui::{AsyncApp, SharedString, Subscription};

use super::{
    MenuInput,
    windows::{Attached, cursor_menu_rect},
};
use crate::{
    overlay::{OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure},
    ui::{
        item_menu::{ItemMenuEvent, ItemMenuWindow},
        theme,
    },
};

pub(super) fn take_dismissed_item_menu<W>(
    open: &mut Option<W>,
    event: &MenuInput,
    visible_id: impl FnOnce(&W) -> Option<u64>,
) -> Option<W> {
    match event {
        MenuInput::Omni(input)
            if matches!(input.phase, ActionPhase::Press | ActionPhase::Pending) =>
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

pub(super) fn sync_item_menu_placement(
    placed: &mut Option<PhysicalRect>,
    rect: PhysicalRect,
    prepared: impl FnOnce() -> Option<bool>,
    place_hidden: impl FnOnce() -> Option<PhysicalRect>,
    arm: impl FnOnce(),
    show: impl FnOnce() -> bool,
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
            if !show() {
                return ItemMenuPlacement::Close;
            }
            *placed = Some(rect);
            ItemMenuPlacement::Shown
        }
        Some(_) => ItemMenuPlacement::Close,
    }
}

pub(super) enum ItemMenuChoice {
    Link(ItemLinks),
    Chat(String),
}

pub(super) struct OpenItemMenu {
    pub(super) window: OverlayWindow<ItemMenuWindow>,
    pub(super) _subscription: Subscription,
    pub(super) choices: Vec<ItemMenuChoice>,
    row_count: usize,
    pub(super) cursor: Option<PhysicalPoint>,
    pub(super) placed: Option<PhysicalRect>,
    pub(super) generation: u64,
}

impl OpenItemMenu {
    pub(super) fn open_links(
        cx: &mut AsyncApp,
        menu: ItemMenu,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let rows = menu.entries.into_iter().map(|entry| {
            (
                entry.label.into(),
                ItemMenuChoice::Link(ItemLinks {
                    urls: entry.urls,
                    clipboard_after: entry.clipboard_after,
                }),
            )
        });
        let notes = menu.notes.into_iter().map(SharedString::from).collect();
        Self::open(
            cx,
            ItemMenuWindow::LINK_TITLE,
            rows,
            notes,
            false,
            current,
            generation,
            tx,
        )
    }

    pub(super) fn open_commands(
        cx: &mut AsyncApp,
        title: &'static str,
        commands: Vec<String>,
        travel_icons: bool,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let rows = commands
            .into_iter()
            .map(|command| (command.as_str().into(), ItemMenuChoice::Chat(command)));
        Self::open(
            cx,
            title,
            rows,
            Vec::new(),
            travel_icons,
            current,
            generation,
            tx,
        )
    }

    fn open(
        cx: &mut AsyncApp,
        title: &'static str,
        rows: impl Iterator<Item = (SharedString, ItemMenuChoice)>,
        notes: Vec<SharedString>,
        travel_icons: bool,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let hook = current
            .hook
            .as_deref()
            .context("선택 메뉴용 훅이 없습니다")?;
        let cursor = cursor_physical();
        let (labels, choices): (Vec<_>, Vec<_>) = rows.unzip();
        let row_count = labels.len() + notes.len();
        let mut subscription = None;
        let opened = cx.update(|cx| {
            let font_size = cx.global::<theme::Theme>().font_size;
            let width = ItemMenuWindow::width(font_size, current.rect.width);
            let height = ItemMenuWindow::height(row_count, font_size);
            let rect = cursor_menu_rect(current.rect, cursor, width, height);
            open_hidden_overlay(cx, rect, current.scale, |window, cx| {
                let window = window.window_handle().window_id();
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, event, _| {
                    let input = match *event {
                        ItemMenuEvent::Picked(index) => MenuInput::ItemPicked {
                            window,
                            index,
                            generation,
                        },
                        ItemMenuEvent::Close => MenuInput::Hook {
                            event: HookEvent::DismissItemMenu {
                                id: window.as_u64(),
                            },
                            generation,
                        },
                    };
                    let _ = tx.try_send(input);
                }));
                let menu = ItemMenuWindow::new(labels)
                    .with_title(title)
                    .with_notes(notes);
                if travel_icons {
                    menu.with_travel_icons()
                } else {
                    menu
                }
            })
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Interactive) {
            opened.close(cx);
            return Err(error);
        }
        hook.prepare_item_menu(opened.handle().window_id().as_u64());
        Ok(Self {
            window: opened,
            _subscription: subscription.expect("메뉴 구독"),
            choices,
            row_count,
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
            let height = ItemMenuWindow::height(self.row_count, font_size);
            cursor_menu_rect(current.rect, self.cursor, width, height)
        });
        let id = self.window.handle().window_id().as_u64();
        let hwnd = self.window.hwnd();
        sync_item_menu_placement(
            &mut self.placed,
            rect,
            || hook.item_menu_mouse_prepared(id),
            || {
                (place_overlay_and_measure(hwnd, rect) == Some(rect) && current.in_foreground())
                    .then_some(rect)
            },
            || hook.activate_item_menu(id, rect),
            || match window::try_show(hwnd) {
                Ok(()) => true,
                Err(error) => {
                    log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
                    false
                }
            },
        )
    }

    pub(super) fn visible_id(&self) -> Option<u64> {
        self.placed
            .map(|_| self.window.handle().window_id().as_u64())
    }

    pub(super) fn close(self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        if let Some(hook) = hook {
            hook.clear_item_menu();
        }
        self.window.close(cx);
    }
}
