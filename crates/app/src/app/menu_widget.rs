use anyhow::{Context as _, Result};
use exile_core::input::scene::{Surface, SurfaceKind};
use exile_core::{
    geometry::{PhysicalRect, clamp_into},
    input::Mode,
    settings::OverlayKind,
};
use exile_platform::{
    hook::HookHandle,
    mouse_pos::{cursor_physical, primary_button_down},
    window::{self, WindowMode},
};
use gpui::{AsyncApp, Subscription, WindowId};

use super::{
    MenuInput, OverlayInput,
    item_menu::{ItemMenuPlacement, sync_item_menu_placement},
    windows::Attached,
};
use crate::{
    overlay::{
        OverlayWindow, WindowTheme, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
    },
    ui::{
        menu_widget::{MenuWidget, WidgetActive, WidgetEvent, WidgetModules},
        theme::Theme,
    },
};

pub(super) struct OpenMenuWidget {
    window: OverlayWindow<MenuWidget>,
    _subscription: Subscription,
    rect: PhysicalRect,
    placed: Option<PhysicalRect>,
    pub(super) generation: u64,
}

impl OpenMenuWidget {
    #[cfg(all(test, windows))]
    pub(super) fn test_open(app: &mut gpui::TestAppContext, rect: PhysicalRect) -> Self {
        Self {
            window: OverlayWindow::test_window(app, WindowTheme::Global, MenuWidget::default()),
            _subscription: Subscription::new(|| {}),
            rect,
            placed: None,
            generation: 1,
        }
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        self.window.surface()
    }

    pub(super) fn open(
        cx: &mut AsyncApp,
        current: &Attached,
        generation: u64,
        modules: WidgetModules,
        active: WidgetActive,
        tx: async_channel::Sender<MenuInput>,
    ) -> Result<Self> {
        let hook = current
            .hook
            .as_deref()
            .context("빠른 메뉴용 훅이 없습니다")?;
        let monitor = window::monitor_rect(current.game.hwnd)?;
        let cursor = cursor_physical().unwrap_or_else(|| current.rect.center());
        let mut subscription = None;
        let (window, rect) = cx.update(|cx| {
            let (width, height) = MenuWidget::physical_size(
                cx.global::<Theme>().font_sizes().of(OverlayKind::ItemMenu),
            );
            let rect = clamp_into(
                PhysicalRect {
                    x: cursor.x.saturating_sub((width / 2) as i32),
                    y: cursor.y.saturating_sub((height / 2) as i32),
                    width,
                    height,
                },
                monitor,
            );
            let window = open_hidden_overlay(
                cx,
                WindowTheme::Overlay(OverlayKind::ItemMenu),
                rect,
                current.scale,
                |window, cx| {
                    let window = window.window_handle().window_id();
                    subscription = Some(cx.subscribe(
                        &cx.entity(),
                        move |_, _, &WidgetEvent(command), _| {
                            let _ = tx.try_send(MenuInput::Overlay(OverlayInput::Widget(
                                window, command,
                            )));
                        },
                    ));
                    MenuWidget::new(modules, active)
                },
            )?;
            Ok::<_, anyhow::Error>((window, rect))
        })?;
        if let Err(error) = adopt_overlay(
            window.hwnd(),
            WindowMode::Interactive,
            Some(SurfaceKind::MenuWidget),
        ) {
            window.close(cx);
            return Err(error);
        }
        hook.prepare_escape_menu(window.handle().window_id().as_u64());
        Ok(Self {
            window,
            _subscription: subscription.expect("빠른 메뉴 구독"),
            rect,
            placed: None,
            generation,
        })
    }

    pub(super) fn place(&mut self, cx: &mut AsyncApp, current: &Attached) -> ItemMenuPlacement {
        let Some(hook) = current
            .hook
            .as_deref()
            .filter(|h| h.mode() == Mode::Default)
        else {
            return ItemMenuPlacement::Close;
        };
        let hwnd = self.window.hwnd();
        let rect = self.rect;
        if self.placed.is_some() {
            let left = cursor_physical().is_some_and(|cursor| !rect.contains(cursor));
            let keep_submenu = left
                && primary_button_down()
                && self
                    .window
                    .handle()
                    .read_with(cx, |view, _| view.selecting_submenu())
                    .unwrap_or(false);
            if window::outer_rect(hwnd) != Some(rect) || (left && !keep_submenu) {
                return ItemMenuPlacement::Close;
            }
        }
        let id = self.window.handle().window_id().as_u64();
        sync_item_menu_placement(
            &mut self.placed,
            rect,
            || hook.escape_menu_mouse_prepared(id),
            || {
                (place_overlay_and_measure(hwnd, rect) == Some(rect) && current.in_foreground())
                    .then_some(rect)
            },
            || hook.activate_escape_menu(id, rect),
            || match window::try_show(hwnd) {
                Ok(()) => true,
                Err(error) => {
                    log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
                    false
                }
            },
        )
    }

    pub(super) fn visible_window(&self) -> Option<WindowId> {
        self.placed.map(|_| self.window.handle().window_id())
    }

    pub(super) fn close(self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        if let Some(hook) = hook {
            hook.clear_escape_menu();
        }
        self.window.close(cx);
    }
}
