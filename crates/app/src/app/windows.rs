use std::rc::Rc;

use anyhow::Result;
use exile_core::{
    detect::{CaptureContext, CaptureMethod},
    geometry::{PhysicalPoint, PhysicalRect, clamp_into},
    state::AppState,
};
use exile_platform::{
    Hwnd,
    game::{self, Game},
    hook::{HookEvent, HookHandle},
    log_reader::LogReaderHandle,
    window,
};
use gpui::{App, AsyncApp, Task};

use super::pumps::HookFeedback;
use crate::{
    capture_worker::{CaptureJob, CaptureWorker, current_context},
    omni::{self, CaptureKind, MenuState},
    overlay::request_place,
    paste::{PasteRequest, PasteWorker},
    session::{NoticeLevel, UiNotice},
    ui::{toast::NoticeWindows, tree_view::TreeTarget},
};

pub(super) const PANEL_GUIDE: usize = 0;
pub(super) const PANEL_DEBUG: usize = 1;
pub(super) const PANEL_SEARCH: usize = 2;
pub(super) const PANEL_CALIBRATE: usize = 3;
pub(super) const PANEL_GUIDE_SELECT: usize = 4;
pub(super) const PANEL_ACQUIRE: usize = 5;

/// Centered in the client area (builder decision): the top-right and top-center
/// default positions already belong to choice notices and the acquisition popup.
pub(super) fn guide_select_rect(client: PhysicalRect, (width, height): (u32, u32)) -> PhysicalRect {
    let center = client.center();
    clamp_into(
        PhysicalRect {
            x: center.x.saturating_sub((width / 2) as i32),
            y: center.y.saturating_sub((height / 2) as i32),
            width,
            height,
        },
        client,
    )
}

pub(super) fn panel_rect(
    state: &AppState,
    client: PhysicalRect,
    index: usize,
    guide_height: u32,
    debug_height: u32,
) -> PhysicalRect {
    let saved = |name| state.window_rects.get(name).cloned().map(Into::into);
    let w = i64::from(client.width);
    let (name, x, width, height) = match index {
        PANEL_GUIDE => return crate::overlay::guide_rect(client, saved("guide"), guide_height),
        PANEL_DEBUG => ("debug", w - 664, 640, debug_height),
        PANEL_GUIDE_SELECT => unreachable!("guide select size depends on its content"),
        _ => unreachable!("not a fixed panel"),
    };
    let rect = saved(name).unwrap_or(PhysicalRect {
        x: (i64::from(client.x) + x).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        y: client.y.saturating_add(24),
        width,
        height,
    });
    // 디버그 패널의 높이는 저장된 값이 아니라 내용이 정한다.
    clamp_into(PhysicalRect { height, ..rect }, client)
}

/// Visibility order: guide, debug, search, calibration, slots, acquisition.
#[allow(clippy::too_many_arguments)] // The inputs are the attachment and each panel's flags.
pub fn panel_visibility(
    attached: bool,
    foreground: bool,
    guide_open: bool,
    debug: bool,
    menu_open: bool,
    calibrating: bool,
    slots_open: bool,
    acquire_open: bool,
) -> [bool; 6] {
    let visible = attached && foreground;
    [
        visible && guide_open,
        visible && debug,
        visible && menu_open && !slots_open,
        visible && calibrating && !slots_open,
        visible && slots_open,
        visible && acquire_open,
    ]
}

pub(super) struct Windows {
    pub(super) hwnds: [Hwnd; 5],
    pub(super) notices: NoticeWindows,
    pub(super) guide_height: u32,
    pub(super) guide_placement: Option<PhysicalRect>,
    pub(super) debug_height: u32,
    /// Physical size of the guide selector for its current rows and font size.
    pub(super) select_size: (u32, u32),
    pub(super) menu_rect: PhysicalRect,
}

impl Windows {
    pub(super) fn rect(
        &self,
        state: &AppState,
        client: PhysicalRect,
        index: usize,
    ) -> PhysicalRect {
        match index {
            PANEL_GUIDE_SELECT => guide_select_rect(client, self.select_size),
            _ => panel_rect(state, client, index, self.guide_height, self.debug_height),
        }
    }

    pub(super) fn place(
        &mut self,
        cx: &mut App,
        state: &AppState,
        client: PhysicalRect,
        panels: &[usize],
    ) {
        for &index in panels {
            let rect = self.rect(state, client, index);
            if index == PANEL_GUIDE {
                self.guide_placement = Some(rect);
            }
            request_place(cx, self.hwnds[index], rect);
        }
    }

    // cx.spawn 전경 작업에서만 호출한다. hide가 줄인 크기를 표시 전에 복원한다.
    // 배치는 물리 픽셀이므로 DPI 배율을 다시 곱하지 않는다.
    pub(super) fn show_panel(&mut self, index: usize, state: &AppState, client: PhysicalRect) {
        let rect = match index {
            PANEL_SEARCH => self.menu_rect,
            PANEL_CALIBRATE => client,
            _ => self.rect(state, client, index),
        };
        window::place(self.hwnds[index], rect);
        window::flush_deferred();
        window::show(self.hwnds[index]);
        if index == PANEL_GUIDE {
            self.guide_placement = Some(rect);
        }
    }

    // 호출자는 반드시 cx.spawn 전경 작업이며 App 대여 밖이어야 한다.
    pub(super) fn hide(&self) {
        for hwnd in self.hwnds {
            window::hide(hwnd);
        }
    }
}

pub(super) struct Attached {
    pub(super) game: Game,
    pub(super) rect: PhysicalRect,
    pub(super) scale: f32,
    pub(super) hook: Option<Rc<HookHandle>>,
    pub(super) hook_rx: Option<async_channel::Receiver<HookEvent>>,
    pub(super) hook_feedback: Option<Rc<HookFeedback>>,
    pub(super) log: Option<LogReaderHandle>,
    pub(super) pumps: Vec<Task<()>>,
    pub(super) capture: Option<CaptureWorker>,
}

impl Attached {
    pub(super) fn in_foreground(&self) -> bool {
        game::foreground_pid() == Some(self.game.pid) && game::is_alive(&self.game)
    }

    pub(super) fn tree_target(
        &self,
        state: &AppState,
        font_size: u8,
        generation: u64,
    ) -> Option<TreeTarget<'_>> {
        let hook = self.hook.as_deref()?;
        self.in_foreground().then(|| TreeTarget {
            hook,
            pid: self.game.pid,
            client: self.rect,
            scale: self.scale,
            generation,
            saved: state.window_rects.get("tree").cloned().map(Into::into),
            opacity: state.tree_opacity,
            tree_scale: state.tree_scale,
            font_size,
        })
    }

    pub(super) fn request_stop(&self) {
        if let Some(hook) = &self.hook {
            hook.request_stop();
        }
        if let Some(log) = &self.log {
            log.request_stop();
        }
    }

    pub(super) async fn stop(self, cx: &mut AsyncApp) {
        self.request_stop();
        // The log pump only holds a Weak and uses it synchronously in the foreground.
        let hook = self
            .hook
            .map(|hook| std::rc::Rc::into_inner(hook).expect("게임 훅 단독 소유"));
        cx.background_executor()
            .spawn(async move {
                if let Some(capture) = self.capture {
                    capture.stop();
                }
                if let Some(hook) = hook
                    && hook.join().is_err()
                {
                    log::error!("훅 스레드 패닉");
                }
                if let Some(log) = self.log
                    && log.join().is_err()
                {
                    log::error!("로그 스레드 패닉");
                }
            })
            .await;
        // 닫힌 채널의 마지막 backlog까지 적용한 뒤에만 다시 연결/저장한다.
        for pump in self.pumps {
            pump.await;
        }
    }
}

pub(super) fn reset_wheel(hook: Option<&HookHandle>) {
    if let Some(hook) = hook.filter(|hook| hook.mode() == exile_core::input::Mode::Wheel) {
        hook.set_mode(exile_core::input::Mode::Default);
    }
}

pub(super) fn submit_search(
    request: Option<Result<PasteRequest, UiNotice>>,
    worker: &PasteWorker,
    notices: &mut NoticeWindows,
) {
    match request {
        Some(Ok(request)) => worker.submit(request),
        Some(Err(notice)) => notices.push(notice),
        None => {}
    }
}

pub(super) struct CalibrationCapture {
    pub(super) id: u64,
    pub(super) context: Result<CaptureContext, String>,
    /// 캡처 전에 고른 대상. 이 요청의 늦은 결과가 새 대상의 화면을 열지 못하게 요청과 함께 묶는다.
    pub(super) target: omni::CalibrationTarget,
}

pub(super) fn calibration_notice(text: impl Into<String>, level: NoticeLevel) -> UiNotice {
    UiNotice::new("calibrate", text, level)
}

pub(super) fn attached_context(current: &Attached) -> Result<CaptureContext, String> {
    let rect = game::client_rect(current.game.hwnd).map_err(|error| error.to_string())?;
    current_context(
        CaptureMethod::GraphicsCapture,
        current.game.hwnd,
        (rect.width, rect.height),
        game::dpi_scale(current.game.hwnd),
    )
}

/// 대상을 고른 뒤에만 호출한다. 대상 없이 화면을 먼저 잡는 경로는 없다.
pub(super) fn start_calibration(
    attached: Option<&Attached>,
    menu: &mut MenuState,
    generation: u64,
    target: omni::CalibrationTarget,
) -> Result<CalibrationCapture, UiNotice> {
    menu.capture.clear();
    menu.open = None;
    let current = attached.ok_or_else(|| {
        calibration_notice("게임에 연결된 뒤 보정할 수 있습니다", NoticeLevel::Error)
    })?;
    let context = attached_context(current);
    let id = menu.capture.begin(CaptureKind::FullClient, generation);
    current
        .capture
        .as_ref()
        .expect("연결된 캡처 작업자")
        .submit(id, CaptureJob::FullClient);
    Ok(CalibrationCapture {
        id,
        context,
        target,
    })
}

/// 다른 요청(다른 대상 포함)이 대기 자리를 차지했거나 전경 세대가 바뀌었으면 멈춘 화면을 열지 않는다.
pub(super) fn finish_calibration_capture(
    menu: &mut MenuState,
    pending: &mut Option<CalibrationCapture>,
    id: u64,
    generation: u64,
) -> Option<(Result<CaptureContext, String>, omni::CalibrationTarget)> {
    if pending.as_ref()?.id != id {
        return None;
    }
    let request = menu.capture.finish(id, generation);
    let pending = pending.take()?;
    (request == Some(CaptureKind::FullClient)).then_some((pending.context, pending.target))
}

/// 목록 창 위치. 높이는 내용에 맞추고 클라이언트 안으로 민다.
pub(super) fn menu_rect_at(
    client: PhysicalRect,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> PhysicalRect {
    clamp_into(
        PhysicalRect {
            x,
            y,
            width,
            height,
        },
        client,
    )
}

/// 처음 열 때는 커서 옆(오른쪽 아래 12px), 같은 목록 창 안에서 바뀔 때는 `anchor` 자리 그대로.
pub(super) fn menu_rect(
    client: PhysicalRect,
    anchor: Option<PhysicalRect>,
    width: u32,
    height: u32,
) -> PhysicalRect {
    if let Some(anchor) = anchor {
        return menu_rect_at(client, anchor.x, anchor.y, width, height);
    }
    cursor_menu_rect(
        client,
        exile_platform::mouse_pos::cursor_physical(),
        width,
        height,
    )
}

pub(super) fn cursor_menu_rect(
    client: PhysicalRect,
    cursor: Option<PhysicalPoint>,
    width: u32,
    height: u32,
) -> PhysicalRect {
    menu_rect_at(
        client,
        cursor.map_or(client.x, |p| p.x).saturating_add(12),
        cursor.map_or(client.y, |p| p.y).saturating_add(12),
        width,
        height,
    )
}
