use anyhow::{Context as _, Result};
use exile_core::input::scene::{Surface, SurfaceKind};
use exile_core::{
    gear::{GearEdit, GearView},
    geometry::{PhysicalPoint, PhysicalRect},
    input::{Action, ActionKey, ActionPhase},
    item_menu::ItemMenu,
    settings::OverlayKind,
};
use exile_platform::{
    hook::{HookEvent, HookHandle},
    mouse_pos::cursor_physical,
    window,
};
use gpui::{AsyncApp, SharedString, Subscription};

use super::{
    MenuInput, OverlayInput,
    windows::{Attached, cursor_menu_rect},
};
use crate::{
    overlay::{OverlayWindow, open_subscribed, place_overlay_and_measure},
    ui::{
        item_menu::{ItemMenuEvent, ItemMenuWindow, MenuLayout, mod_rows},
        theme,
    },
};

pub(super) fn take_dismissed_item_menu<W>(
    open: &mut Option<W>,
    event: HookEvent,
    visible_id: impl FnOnce(&W) -> Option<u64>,
) -> Option<W> {
    match event {
        HookEvent::Action {
            action:
                Action {
                    key: ActionKey::Omni | ActionKey::RuneNinjaDebug,
                    phase: ActionPhase::Press | ActionPhase::Pending,
                },
            ..
        }
        | HookEvent::Foreground(false) => open.take(),
        HookEvent::DismissItemMenu { id } if open.as_ref().and_then(visible_id) == Some(id) => {
            open.take()
        }
        HookEvent::Action { .. }
        | HookEvent::Digit { .. }
        | HookEvent::DismissItemMenu { .. }
        | HookEvent::EscapeLongPress
        | HookEvent::Calibration { .. }
        | HookEvent::ClickOutsideWidget { .. }
        | HookEvent::Close(_)
        | HookEvent::StashKey { .. }
        | HookEvent::Text { .. }
        | HookEvent::GemCutAlt { .. }
        | HookEvent::Foreground(_)
        | HookEvent::Mouse(_)
        | HookEvent::ModeEnded(_) => None,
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
    read_visible: impl FnOnce() -> Option<PhysicalRect>,
    prepared: impl FnOnce() -> Option<bool>,
    place_hidden: impl FnOnce() -> Option<PhysicalRect>,
    arm: impl FnOnce(),
    show: impl FnOnce() -> bool,
) -> ItemMenuPlacement {
    if let Some(placed) = *placed {
        return if placed == rect && read_visible() == Some(rect) {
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

pub(super) fn place_menu_window<V: gpui::Render + 'static>(
    window: &OverlayWindow<V>,
    current: &Attached,
    placed: &mut Option<PhysicalRect>,
    rect: PhysicalRect,
    prepared: impl FnOnce(u64) -> Option<bool>,
    activate: impl FnOnce(u64, PhysicalRect),
) -> ItemMenuPlacement {
    let id = window.handle().window_id().as_u64();
    let hwnd = window.hwnd();
    sync_item_menu_placement(
        placed,
        rect,
        || window::outer_rect(hwnd),
        || prepared(id),
        || {
            (place_overlay_and_measure(hwnd, rect) == Some(rect) && current.in_foreground())
                .then_some(rect)
        },
        || activate(id, rect),
        || match window::try_show(hwnd) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
                false
            }
        },
    )
}

pub(super) fn close_menu_window<V: gpui::Render + 'static>(
    cx: &mut AsyncApp,
    window: OverlayWindow<V>,
    placed: Option<PhysicalRect>,
    hook: Option<&HookHandle>,
    clear: impl FnOnce(&HookHandle, u64),
) {
    if placed.is_some() {
        window::hide(window.hwnd());
    }
    if let Some(hook) = hook {
        clear(hook, window.handle().window_id().as_u64());
    }
    window.close(cx);
}

pub(super) enum ItemMenuChoice {
    Link(ItemLinks),
    Chat(String),
    Gear(GearEdit),
}

pub(super) struct OpenItemMenu {
    pub(super) window: OverlayWindow<ItemMenuWindow>,
    pub(super) _subscription: Subscription,
    pub(super) choices: Vec<ItemMenuChoice>,
    layout: MenuLayout,
    pub(super) cursor: Option<PhysicalPoint>,
    pub(super) placed: Option<PhysicalRect>,
    pub(super) generation: u64,
}

impl OpenItemMenu {
    #[cfg(all(test, windows))]
    pub(super) fn test_open(app: &mut gpui::TestAppContext) -> Self {
        let mut menu = ItemMenuWindow::new(vec!["링크".into()]);
        let layout = app.update(|cx| menu.layout(cx, 640));
        Self {
            window: OverlayWindow::test_window(app, crate::overlay::WindowTheme::Global, menu),
            _subscription: Subscription::new(|| {}),
            choices: vec![],
            layout,
            cursor: None,
            placed: None,
            generation: 1,
        }
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    pub(super) async fn open_links(
        cx: &mut AsyncApp,
        menu: ItemMenu,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let (labels, mut choices): (Vec<SharedString>, Vec<_>) = menu
            .entries
            .into_iter()
            .map(|entry| {
                (
                    entry.label.into(),
                    ItemMenuChoice::Link(ItemLinks {
                        urls: entry.urls,
                        clipboard_after: entry.clipboard_after,
                    }),
                )
            })
            .unzip();
        let edits = menu.gear.as_ref().map_or(&[][..], GearView::edits);
        choices.extend(edits.iter().cloned().map(ItemMenuChoice::Gear));
        let notes = menu.notes.into_iter().map(SharedString::from).collect();
        let mods = mod_rows(&menu.mods);
        let window = ItemMenuWindow::new(labels)
            .with_stats(menu.stats)
            .with_mods(mods)
            .with_gear(menu.gear)
            .with_notes(notes);
        Self::open(cx, window, choices, current, generation, tx).await
    }

    pub(super) async fn open_commands(
        cx: &mut AsyncApp,
        window: ItemMenuWindow,
        commands: Vec<String>,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let choices = commands.into_iter().map(ItemMenuChoice::Chat).collect();
        Self::open(cx, window, choices, current, generation, tx).await
    }

    async fn open(
        cx: &mut AsyncApp,
        mut menu: ItemMenuWindow,
        choices: Vec<ItemMenuChoice>,
        current: &Attached,
        generation: u64,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let hook = current
            .hook
            .as_deref()
            .context("선택 메뉴용 훅이 없습니다")?;
        let cursor = cursor_physical();
        let layout = cx.update(|cx| menu.layout(cx, current.rect.width));
        let (opened, subscription, _) = open_subscribed(
            cx,
            OverlayKind::ItemMenu,
            SurfaceKind::ItemMenu,
            current.scale,
            |font| {
                let (width, height) = layout.physical_size(font, current.rect.width);
                cursor_menu_rect(current.rect, cursor, width, height)
            },
            move |_| menu,
            move |window, event: &ItemMenuEvent| {
                let input = match *event {
                    ItemMenuEvent::Picked(index) => {
                        MenuInput::Overlay(OverlayInput::ItemPicked(window, generation, index))
                    }
                    ItemMenuEvent::Close => MenuInput::Hook {
                        event: HookEvent::DismissItemMenu {
                            id: window.as_u64(),
                        },
                        generation,
                    },
                };
                let _ = tx.try_send(input);
            },
        )
        .await?;
        hook.prepare_item_menu(opened.handle().window_id().as_u64());
        Ok(Self {
            window: opened,
            _subscription: subscription,
            choices,
            layout,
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
            let font_size = cx
                .global::<theme::Theme>()
                .font_sizes()
                .of(OverlayKind::ItemMenu);
            let (width, height) = self.layout.physical_size(font_size, current.rect.width);
            cursor_menu_rect(current.rect, self.cursor, width, height)
        });
        place_menu_window(
            &self.window,
            current,
            &mut self.placed,
            rect,
            |id| hook.item_menu_mouse_prepared(id),
            |id, rect| hook.activate_item_menu(id, rect),
        )
    }

    pub(super) fn visible_id(&self) -> Option<u64> {
        self.placed
            .map(|_| self.window.handle().window_id().as_u64())
    }

    pub(super) fn close(self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        close_menu_window(
            cx,
            self.window,
            self.placed,
            hook,
            HookHandle::clear_item_menu,
        );
    }
}
