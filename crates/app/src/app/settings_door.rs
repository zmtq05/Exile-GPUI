use std::{
    cell::{Cell, RefCell},
    pin::pin,
    rc::Rc,
    time::Duration,
};

use anyhow::{Context as _, Result};
use exile_core::{
    geometry::PhysicalRect,
    input::{Action, ActionKey, ActionPhase},
};
use exile_platform::{Hwnd, hook::HookEvent, window};
use futures::future::select;
use gpui::{App, AppContext as _, AsyncApp, Entity, Subscription, Task, WindowHandle};

use super::{
    MenuInput,
    slots::{ImportOrigin, SlotOverlay, apply_slot_event},
};
use crate::{
    overlay::{OverlayWindow, open_settings_window, place_overlay_and_measure, settings_rect},
    session::{NoticeLevel, UiNotice},
    ui::{
        SessionModel,
        character_settings::{CharacterEvent, CharacterSettings},
        settings_window::{SettingsEvent, SettingsSection, SettingsStore, SettingsWindow},
    },
};

pub(super) trait SettingsHost {
    type Window;
    fn open(&mut self, id: u64, section: SettingsSection) -> Result<Self::Window>;
    fn section_handle(&self, window: &Self::Window) -> Rc<Cell<SettingsSection>>;
    fn alive(&mut self, window: &Self::Window) -> bool;
    fn gone(&mut self, id: u64);
    fn show(&mut self, window: &Self::Window) -> Result<()>;
    fn request_close(&mut self, window: &Self::Window) -> Result<bool>;
    fn close(&mut self, window: Self::Window);
    fn activate_game(&mut self) -> Result<()>;
}

pub(super) struct SettingsDoor<W> {
    pub(super) open: Option<(u64, W)>,
    pub(super) last_id: u64,
    last_section: Option<Rc<Cell<SettingsSection>>>,
}

impl<W> Default for SettingsDoor<W> {
    fn default() -> Self {
        Self {
            open: None,
            last_id: 0,
            last_section: None,
        }
    }
}

impl<W> SettingsDoor<W> {
    pub(super) fn last_section(&self) -> SettingsSection {
        self.last_section
            .as_deref()
            .map_or(SettingsSection::General, Cell::get)
    }

    pub(super) fn is_open(&mut self, host: &mut impl SettingsHost<Window = W>) -> bool {
        if self
            .open
            .as_ref()
            .is_some_and(|(_, window)| !host.alive(window))
        {
            let (id, _) = self.open.take().expect("사라진 설정 창");
            host.gone(id);
        }
        self.open.is_some()
    }

    pub(super) fn open(
        &mut self,
        host: &mut impl SettingsHost<Window = W>,
        section: SettingsSection,
    ) -> Result<()> {
        if !self.is_open(host) {
            self.last_id += 1;
            let window = host.open(self.last_id, section)?;
            self.last_section = Some(host.section_handle(&window));
            self.open = Some((self.last_id, window));
        }
        let (_, window) = self.open.as_ref().expect("방금 연 설정 창");
        if let Err(error) = host.show(window) {
            log::warn!("설정 창을 활성화하지 못했습니다: {error:#}");
        }
        Ok(())
    }

    pub(super) fn close(&mut self, host: &mut impl SettingsHost<Window = W>, id: Option<u64>) {
        self.finish_close(host, id, false);
    }

    fn request_close(&self, host: &mut impl SettingsHost<Window = W>) -> Result<()> {
        let Some((_, window)) = self.open.as_ref() else {
            return Ok(());
        };
        if host.request_close(window)?
            && let Err(error) = host.show(window)
        {
            log::warn!("설정 창을 활성화하지 못했습니다: {error:#}");
        }
        Ok(())
    }

    fn finish_close(
        &mut self,
        host: &mut impl SettingsHost<Window = W>,
        id: Option<u64>,
        user: bool,
    ) {
        if self
            .open
            .as_ref()
            .is_some_and(|(open, _)| id.is_none_or(|id| id == *open))
        {
            let (_, window) = self.open.take().expect("열린 설정 창");
            // Windows is more likely to honor the handoff while the settings window still owns focus.
            if user && let Err(error) = host.activate_game() {
                log::warn!("설정을 닫으면서 게임을 활성화하지 못했습니다: {error:#}");
            }
            host.close(window);
        }
    }
}

pub(super) fn settings_input<H: SettingsHost>(
    door: &mut SettingsDoor<H::Window>,
    host: &mut H,
    event: &MenuInput,
) -> Option<Result<()>> {
    match event {
        MenuInput::Hook {
            event:
                HookEvent::Action {
                    action:
                        Action {
                            key: ActionKey::ToggleSettings,
                            phase,
                        },
                    ..
                },
            ..
        } => Some(match phase {
            ActionPhase::Press if door.is_open(host) => door.request_close(host),
            ActionPhase::Press => door.open(host, door.last_section()),
            _ => Ok(()),
        }),
        MenuInput::SettingsClose(id) => {
            door.finish_close(host, Some(*id), true);
            Some(Ok(()))
        }
        _ => None,
    }
}

pub(super) fn settings_events(
    settings: Entity<SettingsStore>,
    tx: async_channel::Sender<MenuInput>,
    id: u64,
    close_requested: Rc<Cell<bool>>,
) -> impl FnMut(Entity<SettingsWindow>, &SettingsEvent, &mut App) + 'static {
    move |_, event, cx| match event {
        SettingsEvent::Changed(live) => {
            settings.update(cx, |settings, cx| settings.apply_live(live.clone(), cx));
        }
        SettingsEvent::Calibrate { list_id, test } => {
            let _ = tx.try_send(MenuInput::SettingsCalibrate {
                id,
                list_id: list_id.clone(),
                test: *test,
            });
        }
        SettingsEvent::GameKeysRead { game, keys } => {
            let _ = tx.try_send(MenuInput::GameKeysRead {
                game: *game,
                keys: *keys,
            });
        }
        SettingsEvent::MapNote(action) => {
            let _ = tx.try_send(MenuInput::MapNote(action.clone()));
        }
        SettingsEvent::StashNinja(edit) => {
            let _ = tx.try_send(MenuInput::StashNinjaEdit(edit.clone()));
        }
        SettingsEvent::Close => {
            close_requested.set(true);
            let _ = tx.try_send(MenuInput::SettingsClose(id));
        }
    }
}

pub(super) fn settings_open_failed(error: anyhow::Error) -> UiNotice {
    log::error!("설정 창을 열지 못했습니다: {error:#}");
    UiNotice::new(
        "settings-window",
        format!("설정 창을 열지 못했습니다: {error:#}"),
        NoticeLevel::Error,
    )
}

pub(super) struct OpenSettings {
    window: OverlayWindow<SettingsWindow>,
    pub(super) id: u64,
    pub(super) character: Entity<CharacterSettings>,
    pub(super) _events: [Subscription; 2],
    section: Rc<Cell<SettingsSection>>,
    close_requested: Rc<Cell<bool>>,
    resize: Task<()>,
}

impl OpenSettings {
    pub(super) fn hwnd(&self) -> Hwnd {
        self.window.hwnd()
    }

    pub(super) fn handle(&self) -> gpui::WindowHandle<SettingsWindow> {
        self.window.handle()
    }
}

pub(super) struct SettingsWiring {
    pub(super) presets: Entity<crate::presets::PresetModel>,
    pub(super) qol: Entity<crate::ui::notepad::QolModel>,
    pub(super) model: Entity<SessionModel>,
    pub(super) slots: Rc<RefCell<SlotOverlay>>,
    pub(super) settings: Entity<SettingsStore>,
    pub(super) tx: async_channel::Sender<MenuInput>,
}

#[derive(Clone, Copy)]
pub(super) enum SettingsGame {
    Placement(Option<Hwnd>),
    Attached(Option<(Hwnd, u32)>),
}

impl From<Option<Hwnd>> for SettingsGame {
    fn from(hwnd: Option<Hwnd>) -> Self {
        Self::Placement(hwnd)
    }
}

pub(super) struct NativeSettings<'a, G = Option<Hwnd>> {
    pub(super) cx: &'a mut AsyncApp,
    pub(super) wiring: &'a SettingsWiring,
    pub(super) game: G,
}

impl<G: Copy + Into<SettingsGame>> SettingsHost for NativeSettings<'_, G> {
    type Window = OpenSettings;

    fn open(&mut self, id: u64, section: SettingsSection) -> Result<OpenSettings> {
        let hwnd = match self.game.into() {
            SettingsGame::Placement(hwnd) => hwnd,
            SettingsGame::Attached(game) => game.map(|(hwnd, _)| hwnd),
        };
        let (work, scale) = window::settings_work_area(hwnd)?;
        let wiring = self.wiring;
        let close_requested = Rc::new(Cell::new(false));
        let (open, character, events, section, font_size) = self.cx.update(|cx| -> Result<_> {
            let font_size = wiring.settings.read(cx).live().ui.font_size;
            let rect = settings_rect(work, SettingsWindow::content_size(font_size), None);
            let fonts = cx.text_system().all_font_names();
            let open = open_settings_window(cx, rect, scale, |window, cx| {
                SettingsWindow::new(
                    wiring.settings.clone(),
                    wiring.model.clone(),
                    fonts,
                    section,
                    window,
                    cx,
                )
                .with_presets(wiring.presets.clone(), cx)
                .with_qol(wiring.qol.clone(), cx)
            })?;
            let view = open.handle().update(cx, |_, _, cx| cx.entity())?;
            let events = cx.subscribe(
                &view,
                settings_events(
                    wiring.settings.clone(),
                    wiring.tx.clone(),
                    id,
                    close_requested.clone(),
                ),
            );
            let character = view.read(cx).character.clone();
            let section = view.read(cx).section_handle();
            let model = wiring.model.clone();
            let slots = wiring.slots.clone();
            let tx = wiring.tx.clone();
            let edits = cx.subscribe(&character, move |character, event: &CharacterEvent, cx| {
                let result = model.update(cx, |model, cx| {
                    apply_slot_event(
                        model,
                        cx,
                        &mut slots.borrow_mut(),
                        event,
                        ImportOrigin::Settings(id),
                        &tx,
                    )
                });
                character.update(cx, |view, cx| {
                    view.set_error(result.err().map(|n| n.text), cx)
                });
            });
            Ok((open, character, [events, edits], section, font_size))
        })?;
        let hwnd = open.hwnd();
        let handle = open.handle();
        if let Err(error) =
            place_initial_settings(hwnd, work, SettingsWindow::content_size(font_size))
        {
            open.close(self.cx);
            return Err(error);
        }
        let (changed_tx, changed) = async_channel::bounded(1);
        let resize = self.cx.update(|cx| {
            let observer = cx.observe(&wiring.settings, move |_, _| {
                let _ = changed_tx.try_send(());
            });
            cx.spawn(async move |cx| {
                let _observer = observer;
                let mut applied = (work, font_size);
                loop {
                    // GPUI does not expose work-area-only changes, such as changes to the taskbar.
                    select(
                        pin!(changed.recv()),
                        cx.background_executor().timer(Duration::from_millis(250)),
                    )
                    .await;
                    let Ok(font_size) = handle.read_with(cx, |view, _| view.live().ui.font_size)
                    else {
                        break;
                    };
                    let mut update = || -> Result<_> {
                        let (work, _) = window::settings_work_area(Some(hwnd))?;
                        let inputs = (work, font_size);
                        if inputs != applied {
                            follow_font_size(cx, handle, hwnd, work, font_size)?;
                        }
                        Ok(inputs)
                    };
                    match update() {
                        Ok(inputs) => applied = inputs,
                        Err(error) => {
                            log::warn!("설정 창의 크기를 조정하지 못했습니다: {error:#}");
                        }
                    }
                }
            })
        });
        Ok(OpenSettings {
            id,
            character,
            window: open,
            _events: events,
            section,
            close_requested,
            resize,
        })
    }

    fn section_handle(&self, open: &OpenSettings) -> Rc<Cell<SettingsSection>> {
        open.section.clone()
    }

    fn alive(&mut self, open: &OpenSettings) -> bool {
        open.window.handle().update(self.cx, |_, _, _| ()).is_ok()
    }

    fn show(&mut self, open: &OpenSettings) -> Result<()> {
        window::show_settings_window(open.window.hwnd())?;
        Ok(())
    }

    fn request_close(&mut self, open: &OpenSettings) -> Result<bool> {
        if !open.close_requested.get() {
            open.window
                .handle()
                .update(self.cx, |view, _, cx| view.request_close(cx))?;
        }
        Ok(!open.close_requested.get())
    }

    fn gone(&mut self, id: u64) {
        self.wiring.model.update(self.cx, |model, _| {
            self.wiring
                .slots
                .borrow_mut()
                .cancel_origin(&mut model.session, ImportOrigin::Settings(id))
        });
    }

    fn close(&mut self, open: OpenSettings) {
        drop(open.resize);
        self.gone(open.id);
        open.window.close(self.cx);
    }

    fn activate_game(&mut self) -> Result<()> {
        if let SettingsGame::Attached(Some((hwnd, pid))) = self.game.into() {
            window::activate_game_after_settings(hwnd, pid);
        } else {
            log::debug!("설정을 닫았지만 연결된 게임이 없어 전경을 전환하지 않습니다");
        }
        Ok(())
    }
}

fn with_frame((width, height): (u32, u32), (frame_w, frame_h): (u32, u32)) -> (u32, u32) {
    (
        width.saturating_add(frame_w),
        height.saturating_add(frame_h),
    )
}

fn place_initial_settings(hwnd: Hwnd, work: PhysicalRect, size: (u32, u32)) -> Result<()> {
    let native_rect = window::outer_rect(hwnd).context("설정 창 위치를 읽지 못했습니다")?;
    let frame = window::settings_frame(hwnd, native_rect)?;
    let first = settings_rect(work, with_frame(size, frame), None);
    let actual = place_overlay_and_measure(hwnd, first).context("설정 창을 배치하지 못했습니다")?;
    // Moving the hidden window can change its native frame at the destination DPI.
    let frame = window::settings_frame(hwnd, actual)?;
    let rect = settings_rect(work, with_frame(size, frame), None);
    if rect != actual {
        place_overlay_and_measure(hwnd, rect).context("설정 창을 배치하지 못했습니다")?;
    }
    Ok(())
}

fn follow_font_size(
    cx: &mut AsyncApp,
    handle: WindowHandle<SettingsWindow>,
    hwnd: Hwnd,
    work: PhysicalRect,
    font_size: u8,
) -> Result<()> {
    let size = SettingsWindow::content_size(font_size);
    let anchor = handle.update(cx, |view, _, _| view.take_size_anchor())?;
    let before = window::outer_rect(hwnd).context("설정 창 위치를 읽지 못했습니다")?;
    resize_settings(hwnd, work, size, before)?;
    let Some(anchor) = anchor else {
        return Ok(());
    };
    let moved = cx.update_window(handle.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        anchor.moved_origin(before, window.scale_factor())
    })?;
    resize_settings(hwnd, work, size, moved)
}

fn resize_settings(
    hwnd: Hwnd,
    work: PhysicalRect,
    size: (u32, u32),
    from: PhysicalRect,
) -> Result<()> {
    let current = window::outer_rect(hwnd).context("설정 창 위치를 읽지 못했습니다")?;
    let frame = window::settings_frame(hwnd, current)?;
    let rect = settings_rect(work, with_frame(size, frame), Some(from));
    if rect != current {
        place_overlay_and_measure(hwnd, rect).context("설정 창을 배치하지 못했습니다")?;
    }
    Ok(())
}
