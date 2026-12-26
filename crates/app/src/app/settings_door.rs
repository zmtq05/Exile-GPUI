use std::{
    cell::{Cell, RefCell},
    pin::pin,
    rc::Rc,
    time::Duration,
};

use anyhow::{Context as _, Result};
use exile_core::geometry::PhysicalRect;
use exile_platform::{Hwnd, window};
use futures::future::select;
use gpui::{App, AppContext as _, AsyncApp, Entity, Subscription, Task};

use super::{
    MenuInput,
    slots::{ImportOrigin, SlotOverlay, apply_slot_event},
};
use crate::{
    overlay::{
        OverlayHandle, OverlayWindow, open_settings_window, place_overlay_and_measure,
        settings_rect,
    },
    session::UiNotice,
    ui::{
        SessionModel,
        character_settings::{CharacterEvent, CharacterSettings},
        settings_window::{SettingsEvent, SettingsSection, SettingsStore, SettingsWindow},
    },
};

pub(super) trait SettingsHost {
    type Window;
    fn open(
        &mut self,
        id: u64,
        section: SettingsSection,
    ) -> Result<(Self::Window, Rc<Cell<SettingsSection>>)>;
    fn alive(&mut self, window: &Self::Window) -> bool;
    fn gone(&mut self, id: u64);
    /// 이미 열린 창을 그 섹션으로 옮긴다. 보고 있는 섹션이면 입력 중인 내용을 건드리지 않는다.
    fn select(&mut self, window: &Self::Window, section: SettingsSection) -> Result<()>;
    fn show(&mut self, window: &Self::Window) -> Result<()>;
    fn request_close(&mut self, window: &Self::Window) -> Result<bool>;
    fn close(&mut self, id: u64, window: Self::Window);
    fn activate_game(&mut self) -> Result<()>;
}

pub(super) struct SettingsDoor<W> {
    pub(super) open: Option<(u64, W)>,
    pub(super) last_id: u64,
    last_section: Rc<Cell<SettingsSection>>,
}

impl<W> SettingsDoor<W> {
    pub(super) fn new() -> Self {
        Self {
            open: None,
            last_id: 0,
            last_section: Rc::new(Cell::new(SettingsSection::General)),
        }
    }

    pub(super) fn last_section(&self) -> SettingsSection {
        self.last_section.get()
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
        if self.is_open(host) {
            let (_, window) = self.open.as_ref().expect("열린 설정 창");
            if let Err(error) = host.select(window, section) {
                log::warn!("설정 섹션으로 옮기지 못했습니다: {error:#}");
            }
        } else {
            self.last_id += 1;
            let (window, section) = host.open(self.last_id, section)?;
            self.last_section = section;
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

    pub(super) fn toggle(&mut self, host: &mut impl SettingsHost<Window = W>) -> Result<()> {
        if self.is_open(host) {
            self.request_close(host)
        } else {
            self.open(host, self.last_section())
        }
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

    pub(super) fn finish_close(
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
            let (id, window) = self.open.take().expect("열린 설정 창");
            // Windows is more likely to honor the handoff while the settings window still owns focus.
            if user && let Err(error) = host.activate_game() {
                log::warn!("설정을 닫으면서 게임을 활성화하지 못했습니다: {error:#}");
            }
            host.close(id, window);
        }
    }
}

pub(super) fn settings_events(
    tx: async_channel::Sender<MenuInput>,
    id: u64,
    close_requested: Rc<Cell<bool>>,
) -> impl FnMut(Entity<SettingsWindow>, &SettingsEvent, &mut App) + 'static {
    move |_, event, _| {
        if matches!(event, SettingsEvent::Close) {
            close_requested.set(true);
        }
        let _ = tx.try_send(MenuInput::Settings(id, event.clone()));
    }
}

pub(super) fn settings_open_failed(error: anyhow::Error) -> UiNotice {
    UiNotice::failure(
        "settings-window",
        crate::copy::notice::SETTINGS_OPEN_FAILED,
        error,
    )
}

pub(super) struct OpenSettings {
    window: OverlayWindow<SettingsWindow>,
    pub(super) character: Entity<CharacterSettings>,
    pub(super) _events: [Subscription; 2],
    close_requested: Rc<Cell<bool>>,
    resize: Task<()>,
}

impl OpenSettings {
    #[cfg(all(test, windows))]
    pub(super) fn test_open(
        app: &mut gpui::TestAppContext,
        settings: Entity<SettingsStore>,
        model: Entity<SessionModel>,
    ) -> Self {
        let window = app
            .update(|cx| {
                OverlayWindow::open_test_window(
                    cx,
                    crate::overlay::WindowTheme::Global,
                    |window, cx| {
                        SettingsWindow::new(
                            settings,
                            model,
                            vec![],
                            SettingsSection::General,
                            window,
                            cx,
                        )
                    },
                )
            })
            .unwrap();
        Self {
            character: window
                .handle()
                .read_with(app, |view, _| view.character.clone())
                .unwrap(),
            window,
            _events: std::array::from_fn(|_| Subscription::new(|| {})),
            close_requested: Rc::default(),
            resize: Task::ready(()),
        }
    }

    pub(super) fn hwnd(&self) -> Hwnd {
        self.window.hwnd()
    }

    pub(super) fn handle(&self) -> OverlayHandle<SettingsWindow> {
        self.window.handle()
    }
}

pub(super) struct NativeSettings<'a> {
    pub(super) cx: &'a mut AsyncApp,
    pub(super) game: Option<&'a exile_platform::game::Game>,
    pub(super) settings: &'a Entity<SettingsStore>,
    pub(super) model: &'a Entity<SessionModel>,
    pub(super) slots: &'a Rc<RefCell<SlotOverlay>>,
    pub(super) presets: &'a Entity<crate::presets::PresetModel>,
    pub(super) qol: &'a Entity<crate::ui::notepad::QolModel>,
    pub(super) tx: &'a async_channel::Sender<MenuInput>,
}

impl SettingsHost for NativeSettings<'_> {
    type Window = OpenSettings;

    fn open(
        &mut self,
        id: u64,
        section: SettingsSection,
    ) -> Result<(OpenSettings, Rc<Cell<SettingsSection>>)> {
        let (work, scale) = window::settings_work_area(self.game.map(|game| game.hwnd))?;
        let close_requested = Rc::new(Cell::new(false));
        let (open, character, events, section, font_size) = self.cx.update(|cx| -> Result<_> {
            let font_size = self.settings.read(cx).live().ui.font_size;
            let rect = settings_rect(work, SettingsWindow::content_size(font_size), None);
            let fonts = cx.text_system().all_font_names();
            let open = open_settings_window(cx, rect, scale, |window, cx| {
                SettingsWindow::new(
                    self.settings.clone(),
                    self.model.clone(),
                    fonts,
                    section,
                    window,
                    cx,
                )
                .with_presets(self.presets.clone(), cx)
                .with_qol(self.qol.clone(), window, cx)
                .with_game_config(exile_platform::instance::documents_dir, cx)
            })?;
            let view = open.handle().update(cx, |_, _, cx| cx.entity())?;
            let events = cx.subscribe(
                &view,
                settings_events(self.tx.clone(), id, close_requested.clone()),
            );
            let character = view.read(cx).character.clone();
            let section = view.read(cx).section_handle();
            let model = self.model.clone();
            let slots = self.slots.clone();
            let tx = self.tx.clone();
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
            let observer = cx.observe(self.settings, move |_, _| {
                let _ = changed_tx.try_send(());
            });
            cx.spawn(async move |cx| {
                let _observer = observer;
                let mut applied = (work, scale, font_size);
                loop {
                    // GPUI does not expose work-area-only changes, such as changes to the taskbar.
                    select(
                        pin!(changed.recv()),
                        cx.background_executor().timer(Duration::from_millis(250)),
                    )
                    .await;
                    let Ok(font_size) = handle.read_with(cx, |view, cx| view.live(cx).ui.font_size)
                    else {
                        break;
                    };
                    let mut update = || {
                        let (work, scale) = window::settings_work_area(Some(hwnd))?;
                        resize_if_changed(&mut applied, (work, scale, font_size), |size| {
                            follow_font_size(cx, handle, hwnd, work, size)
                        })
                    };
                    if let Err(error) = update() {
                        log::warn!("설정 창의 크기를 조정하지 못했습니다: {error:#}");
                    }
                }
            })
        });
        Ok((
            OpenSettings {
                character,
                window: open,
                _events: events,
                close_requested,
                resize,
            },
            section,
        ))
    }

    fn alive(&mut self, open: &OpenSettings) -> bool {
        open.window.handle().update(self.cx, |_, _, _| ()).is_ok()
    }

    fn select(&mut self, open: &OpenSettings, section: SettingsSection) -> Result<()> {
        open.window.handle().update(self.cx, |view, window, cx| {
            if view.section_handle().get() != section {
                view.select_section(section, window, cx);
            }
        })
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
        self.model.update(self.cx, |model, _| {
            self.slots
                .borrow_mut()
                .cancel_origin(&mut model.session, ImportOrigin::Settings(id))
        });
    }

    fn close(&mut self, id: u64, open: OpenSettings) {
        drop(open.resize);
        self.gone(id);
        open.window.close(self.cx);
    }

    fn activate_game(&mut self) -> Result<()> {
        if let Some(game) = self.game {
            window::activate_game_after_settings(game.hwnd, game.pid);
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

fn resize_if_changed(
    applied: &mut (PhysicalRect, f32, u8),
    inputs: (PhysicalRect, f32, u8),
    resize: impl FnOnce((u32, u32)) -> Result<()>,
) -> Result<()> {
    // 배율만 바뀌어도 Windows가 창 크기를 바꾸므로 물리 크기를 다시 맞춘다.
    if *applied != inputs {
        resize(SettingsWindow::content_size(inputs.2))?;
        *applied = inputs;
    }
    Ok(())
}

fn follow_font_size(
    cx: &mut AsyncApp,
    handle: OverlayHandle<SettingsWindow>,
    hwnd: Hwnd,
    work: PhysicalRect,
    size: (u32, u32),
) -> Result<()> {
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

#[test]
fn dpi_change_restores_settings_size_once() {
    let work = PhysicalRect {
        x: 1920,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let mut applied = (work, 1.5, 14);
    let mut resizes = Vec::new();
    for scale in [1.5, 1.0, 1.0] {
        resize_if_changed(&mut applied, (work, scale, 14), |size| {
            resizes.push((scale, size));
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(resizes, [(1.0, (780, 620))]);
}
