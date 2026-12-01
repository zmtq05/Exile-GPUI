use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use anyhow::{Context as _, Result};
use exile_core::{
    geometry::PhysicalRect,
    input::{Action, ActionKey, ActionPhase},
};
use exile_platform::{Hwnd, hook::HookEvent, window};
use gpui::{App, AsyncApp, Entity, Subscription, Task, WindowHandle};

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
        settings_window::{
            SettingsEvent, SettingsFit, SettingsSection, SettingsWindow, UiSettings,
        },
    },
};

/// 설정 창을 실제로 열고 보이고 닫는 쪽. 앱에서는 GPUI 창과 `platform`의 설정 창 전용 함수다.
pub(super) trait SettingsHost {
    type Window;
    /// 창을 숨긴 채 만들고 배치한다. `id`는 그 창의 닫기 입력에 붙는다.
    fn open(&mut self, id: u64, section: SettingsSection) -> Result<Self::Window>;
    fn section_handle(&self, window: &Self::Window) -> Rc<Cell<SettingsSection>>;
    fn alive(&mut self, window: &Self::Window) -> bool;
    /// The window vanished without a close input. Its imports end with it.
    fn gone(&mut self, id: u64);
    /// 보이고 활성화한다.
    fn show(&mut self, window: &Self::Window) -> Result<()>;
    /// 창만 없앤다. 게임이나 다른 창의 활성화를 요청하지 않는다.
    fn close(&mut self, window: Self::Window);
    fn activate_game(&mut self) -> Result<()>;
}

/// 설정 창 하나의 수명. 트레이, `toggle_settings`, 재시작 모두 [`SettingsDoor::open`]으로 연다.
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

    /// 없으면 지정 항목으로 열고, 있으면 그 창을 다시 앞으로 올린다. 활성화 실패는 기록만 한다.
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

    /// 재시작·종료 때문에 창을 닫을 때는 전경을 바꾸지 않는다.
    pub(super) fn close(&mut self, host: &mut impl SettingsHost<Window = W>, id: Option<u64>) {
        self.finish_close(host, id, false);
    }

    /// 이미 닫고 다시 연 창을 옛 닫기 입력이 닫거나 게임을 활성화하지 않게 한다.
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

/// 설정 창 여닫기 입력이면 처리하고 `Some`(여는 데 실패하면 그 오류)을 돌려준다. 훅 입력은
/// [`super::RuntimeAppState::next_menu_input`]이 게임 연결·전경·세대를 확인한 것만 온다.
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
            ActionPhase::Press if door.is_open(host) => {
                door.finish_close(host, None, true);
                Ok(())
            }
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

/// 창의 값 변경은 실행 중 값과 저장으로, 닫기와 재시작은 조정 작업으로 보낸다.
pub(super) fn settings_events(
    settings: Entity<UiSettings>,
    tx: async_channel::Sender<MenuInput>,
    id: u64,
) -> impl FnMut(Entity<SettingsWindow>, &SettingsEvent, &mut App) + 'static {
    move |_, event, cx| match event {
        SettingsEvent::Changed(ui) => {
            settings.update(cx, |settings, cx| settings.apply(ui.clone(), cx));
        }
        SettingsEvent::Close => {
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
    resize: Task<()>,
}

/// 설정 창을 열 때 쓰는 앱 쪽 값. 실행 중 설정과 창의 입력을 받을 곳.
pub(super) struct SettingsWiring {
    pub(super) model: Entity<SessionModel>,
    pub(super) slots: Rc<RefCell<SlotOverlay>>,
    pub(super) settings: Entity<UiSettings>,
    pub(super) tx: async_channel::Sender<MenuInput>,
}

/// 조정 작업(App 대여 밖 메인 스레드)에서만 만든다.
pub(super) struct NativeSettings<'a> {
    pub(super) cx: &'a mut AsyncApp,
    pub(super) wiring: &'a SettingsWiring,
    pub(super) game: Option<Hwnd>,
}

impl SettingsHost for NativeSettings<'_> {
    type Window = OpenSettings;

    fn open(&mut self, id: u64, section: SettingsSection) -> Result<OpenSettings> {
        let (work, scale) = window::settings_work_area(self.game)?;
        // The first hidden draw measures the real content, independently of these seed bounds.
        let rect = settings_rect(work, (420, 320), None);
        let (updates, changed) = async_channel::bounded(1);
        let fit = Rc::new(SettingsFit {
            limits: Cell::new((work.width, work.height)),
            measured: Cell::default(),
            updates,
        });
        let wiring = self.wiring;
        let (open, character, events, section) = self.cx.update(|cx| -> Result<_> {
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
                .fit_to_work_area(fit.clone())
            })?;
            let view = open.handle().update(cx, |_, _, cx| cx.entity())?;
            let events = cx.subscribe(
                &view,
                settings_events(wiring.settings.clone(), wiring.tx.clone(), id),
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
            Ok((open, character, [events, edits], section))
        })?;
        let hwnd = open.hwnd();
        let handle = open.handle();
        if let Err(error) = place_initial_settings(hwnd, work, &fit) {
            open.close(self.cx);
            return Err(error);
        }
        // Skip the first notification: the hidden window has already used that sample.
        let _ = changed.try_recv();
        let resize = self.cx.update(|cx| {
            cx.spawn(async move |cx| {
                while changed.recv().await.is_ok() {
                    if handle.update(cx, |_, _, _| ()).is_err() {
                        break;
                    }
                    if let Err(error) = resize_settings(cx, handle, hwnd, &fit) {
                        log::warn!("설정 창의 크기를 조정하지 못했습니다: {error:#}");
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
        if let Some(game) = self.game {
            window::activate_game_after_settings(game)?;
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

fn content_limits(work: PhysicalRect, (frame_w, frame_h): (u32, u32)) -> (u32, u32) {
    (
        work.width.saturating_sub(frame_w),
        work.height.saturating_sub(frame_h),
    )
}

fn place_initial_settings(hwnd: Hwnd, work: PhysicalRect, fit: &SettingsFit) -> Result<()> {
    let (_, size) = fit
        .measured
        .get()
        .context("설정 창의 첫 크기를 재지 못했습니다")?;
    let native_rect = window::outer_rect(hwnd).context("설정 창 위치를 읽지 못했습니다")?;
    let frame = window::settings_frame(hwnd, native_rect)?;
    let first = settings_rect(work, with_frame(size, frame), None);
    let actual = place_overlay_and_measure(hwnd, first).context("설정 창을 배치하지 못했습니다")?;
    // Moving the hidden window can change its native frame at the destination DPI.
    let frame = window::settings_frame(hwnd, actual)?;
    fit.limits.set(content_limits(work, frame));
    let rect = settings_rect(work, with_frame(size, frame), None);
    if rect != actual {
        place_overlay_and_measure(hwnd, rect).context("설정 창을 배치하지 못했습니다")?;
    }
    Ok(())
}

fn resize_settings(
    cx: &mut AsyncApp,
    handle: WindowHandle<SettingsWindow>,
    hwnd: Hwnd,
    fit: &SettingsFit,
) -> Result<()> {
    let (_, size) = fit
        .measured
        .get()
        .context("설정 창 크기를 재지 못했습니다")?;
    let current = window::outer_rect(hwnd).context("설정 창 위치를 읽지 못했습니다")?;
    let (work, _) = window::settings_work_area(Some(hwnd))?;
    let frame = window::settings_frame(hwnd, current)?;
    let limits = content_limits(work, frame);
    if fit.limits.replace(limits) != limits {
        handle.update(cx, |view, window, _| view.remeasure(window))?;
    }
    let rect = settings_rect(work, with_frame(size, frame), Some(current));
    if rect != current {
        place_overlay_and_measure(hwnd, rect).context("설정 창을 배치하지 못했습니다")?;
    }
    Ok(())
}
