use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use exile_core::input::{Action, ActionKey, ActionPhase};
use exile_platform::{Hwnd, game, hook::HookEvent, window};
use gpui::{App, AsyncApp, Entity, Subscription, WindowHandle};

use super::{
    MenuInput,
    slots::{ImportOrigin, SlotOverlay, apply_slot_event},
};
use crate::{
    overlay::{close_overlay, open_settings_window, request_place, settings_rect},
    session::{NoticeLevel, UiNotice},
    ui::{
        SessionModel,
        character_settings::{CharacterEvent, CharacterSettings},
        settings_window::{SettingsEvent, SettingsSection, SettingsWindow, UiSettings},
    },
};

/// 설정 창을 실제로 열고 보이고 닫는 쪽. 앱에서는 GPUI 창과 `platform`의 설정 창 전용 함수다.
pub(super) trait SettingsHost {
    type Window;
    /// 창을 숨긴 채 만들고 배치한다. `id`는 그 창의 닫기 입력에 붙는다.
    fn open(&mut self, id: u64, section: SettingsSection) -> Result<Self::Window>;
    fn alive(&mut self, window: &Self::Window) -> bool;
    /// The window vanished without a close input. Its imports end with it.
    fn gone(&mut self, id: u64);
    /// 보이고 활성화한다. 앱이 창을 활성화하는 곳은 이것 하나다.
    fn show(&mut self, window: &Self::Window) -> Result<()>;
    /// 창만 없앤다. 게임이나 다른 창의 활성화를 요청하지 않는다.
    fn close(&mut self, window: Self::Window);
}

/// 설정 창 하나의 수명. 트레이, `toggle_settings`, 재시작 모두 [`SettingsDoor::open`]으로 연다.
pub(super) struct SettingsDoor<W> {
    pub(super) open: Option<(u64, W)>,
    pub(super) last_id: u64,
}

impl<W> Default for SettingsDoor<W> {
    fn default() -> Self {
        Self {
            open: None,
            last_id: 0,
        }
    }
}

impl<W> SettingsDoor<W> {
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
            self.open = Some((self.last_id, window));
        }
        let (_, window) = self.open.as_ref().expect("방금 연 설정 창");
        if let Err(error) = host.show(window) {
            log::warn!("설정 창을 활성화하지 못했습니다: {error:#}");
        }
        Ok(())
    }

    /// `id`가 있으면 그 창일 때만 닫는다. 이미 닫고 다시 연 창을 옛 닫기 입력이 닫지 않게 한다.
    pub(super) fn close(&mut self, host: &mut impl SettingsHost<Window = W>, id: Option<u64>) {
        if self
            .open
            .as_ref()
            .is_some_and(|(open, _)| id.is_none_or(|id| id == *open))
        {
            let (_, window) = self.open.take().expect("열린 설정 창");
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
                door.close(host, None);
                Ok(())
            }
            ActionPhase::Press => door.open(host, SettingsSection::Character),
            _ => Ok(()),
        }),
        MenuInput::SettingsClose(id) => {
            door.close(host, Some(*id));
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
    pub(super) handle: WindowHandle<SettingsWindow>,
    pub(super) id: u64,
    pub(super) character: Entity<CharacterSettings>,
    pub(super) hwnd: Hwnd,
    pub(super) _events: [Subscription; 2],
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
        let client = self.game.and_then(|hwnd| game::client_rect(hwnd).ok());
        let rect = settings_rect(client, work);
        let wiring = self.wiring;
        let (handle, hwnd, character, events) = self.cx.update(|cx| -> Result<_> {
            let fonts = cx.text_system().all_font_names();
            let (handle, hwnd) = open_settings_window(cx, rect, scale, |window, cx| {
                SettingsWindow::new(
                    wiring.settings.clone(),
                    wiring.model.clone(),
                    fonts,
                    section,
                    window,
                    cx,
                )
            })?;
            let view = handle.update(cx, |_, _, cx| cx.entity())?;
            let events = cx.subscribe(
                &view,
                settings_events(wiring.settings.clone(), wiring.tx.clone(), id),
            );
            let character = view.read(cx).character.clone();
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
            Ok((handle, hwnd, character, [events, edits]))
        })?;
        // 보이기 전에 물리 사각형을 맞춘다. 다른 DPI 모니터로 옮기면 GPUI가 `WM_DPICHANGED`의 제안
        // 사각형으로 크기를 바꾸므로(고정 `gpui_windows/src/events.rs` `handle_dpi_changed_msg`)
        // 옮긴 모니터에서 한 번 더 맞춘다.
        for _ in 0..2 {
            self.cx.update(|cx| request_place(cx, hwnd, rect));
            window::flush_deferred();
        }
        Ok(OpenSettings {
            id,
            character,
            handle,
            hwnd,
            _events: events,
        })
    }

    fn alive(&mut self, window: &OpenSettings) -> bool {
        window.handle.update(self.cx, |_, _, _| ()).is_ok()
    }

    fn show(&mut self, window: &OpenSettings) -> Result<()> {
        window::show_settings_window(window.hwnd)?;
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

    fn close(&mut self, window: OpenSettings) {
        self.gone(window.id);
        close_overlay(self.cx, &window.handle, Some(window.hwnd));
    }
}
