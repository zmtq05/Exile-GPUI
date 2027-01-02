use std::rc::Rc;

use anyhow::Result;
use exile_core::{
    detect::{CaptureContext, CaptureMethod},
    game_config::GameKeys,
    geometry::{PhysicalPoint, PhysicalRect, PhysicalSize, clamp_into},
    settings::OverlayKind,
    state::AppState,
};
use exile_platform::{
    Hwnd,
    game::{self, Game},
    hook::{HookEvent, HookHandle},
    log_reader::LogReaderHandle,
    window,
};
use gpui::{App, AsyncApp, Entity, Task};

use super::pumps::HookFeedback;
use crate::{
    capture_worker::{CaptureJob, CaptureResult, CaptureWorker, current_context},
    copy::notice,
    omni::{self, MenuState},
    overlay::{place_overlay_and_measure, request_place},
    paste::{PasteRequest, PasteWorker},
    session::{NoticeLevel, UiNotice},
    ui::{
        SessionModel,
        guide_select::{self, GuideSelect},
        map_info::MapInfoWindow,
        notepad::{QUICK_DRAFT_WIDTH, QUICK_NOTE_PADDING, QuickPanel},
        theme::{self, FontSizes},
        toast::NoticeWindows,
        tree_view::TreeTarget,
    },
};

/// 창 목록을 한 번만 적어, 새 창이 [`Panel::ALL`]에서 빠지지 않게 한다.
macro_rules! panels {
    ($($panel:ident),* $(,)?) => {
        /// 앱을 켤 때 만들어 두고 보였다 숨기는 창.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum Panel {
            $($panel),*
        }

        impl Panel {
            /// 선언한 차례와 같다. [`PanelMap`]이 이 차례를 자리로 쓴다.
            const ALL: [Self; [$(stringify!($panel)),*].len()] = [$(Self::$panel),*];
        }
    };
}

panels![
    Guide,
    Debug,
    Search,
    Calibrate,
    GuideSelect,
    Notepad,
    PobNotes,
    QuickNote,
];

/// 창마다 하나씩 있는 값.
#[derive(Clone, Copy)]
pub(super) struct PanelMap<T>([T; Panel::ALL.len()]);

impl<T> PanelMap<T> {
    pub(super) fn new(value: impl FnMut(Panel) -> T) -> Self {
        Self(Panel::ALL.map(value))
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.0.iter()
    }
}

impl<T> std::ops::Index<Panel> for PanelMap<T> {
    type Output = T;

    fn index(&self, panel: Panel) -> &T {
        &self.0[panel as usize]
    }
}

const NOTES_GAP: i64 = 4;

pub(super) fn notes_rect(
    client: PhysicalRect,
    guide: PhysicalRect,
    PhysicalSize { width, height }: PhysicalSize,
) -> PhysicalRect {
    let right = i64::from(guide.x) + i64::from(guide.width);
    let above = i64::from(guide.y) - NOTES_GAP - i64::from(height);
    let y = if above >= i64::from(client.y) {
        above
    } else {
        i64::from(guide.y) + i64::from(guide.height) + NOTES_GAP
    };
    clamp_into(
        PhysicalRect {
            x: (right - i64::from(width)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            width,
            height,
        },
        client,
    )
}

pub(super) fn notes_limits(
    client: PhysicalRect,
    guide: PhysicalRect,
    font_size: u8,
) -> PhysicalSize {
    let scaled = |base: u32| theme::ceil_px(base, font_size);
    let above = i64::from(guide.y) - i64::from(client.y);
    let below = i64::from(client.y) + i64::from(client.height)
        - i64::from(guide.y)
        - i64::from(guide.height);
    let room = (above.max(below) - NOTES_GAP).clamp(0, i64::from(client.height)) as u32;
    PhysicalSize {
        width: guide.width.max(scaled(360)).min(client.width),
        height: room.min(client.height * 3 / 5).max(scaled(120)),
    }
}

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

/// 게임 클라이언트의 왼쪽 위를 기준으로 저장한 가이드 위치.
pub(super) const GUIDE_IN_CLIENT: &str = "guide_in_client";
/// 이전 버전이 화면 기준으로 저장한 가이드 위치. 가이드를 끌거나 위치를 초기화하면 지운다.
pub(super) const GUIDE_ON_SCREEN: &str = "guide";

pub(super) const NOTEPAD_IN_CLIENT: &str = "notepad_in_client";
pub(super) const ALARM_IN_CLIENT: &str = "alarm_in_client";
pub(super) const CHEATSHEET_IN_CLIENT: &str = "cheatsheet_in_client";

/// 게임 클라이언트 기준으로 저장한 위치를 화면 기준으로 바꾼다.
pub(super) fn saved_in_client(
    state: &AppState,
    key: &str,
    client: PhysicalRect,
) -> Option<PhysicalRect> {
    let saved = state.window_rects.get(key)?;
    Some(PhysicalRect {
        x: client.x.saturating_add(saved.x),
        y: client.y.saturating_add(saved.y),
        width: saved.width,
        height: saved.height,
    })
}

fn saved_guide_rect(state: &AppState, client: PhysicalRect) -> Option<PhysicalRect> {
    saved_in_client(state, GUIDE_IN_CLIENT, client).or_else(|| {
        state
            .window_rects
            .get(GUIDE_ON_SCREEN)
            .cloned()
            .map(Into::into)
    })
}

/// 끄는 동안에는 `preview`가 저장한 위치보다 앞선다.
pub(super) fn guide_rect(
    state: &AppState,
    client: PhysicalRect,
    preview: Option<PhysicalRect>,
    size: PhysicalSize,
    font_size: u8,
) -> PhysicalRect {
    let saved = preview.or_else(|| saved_guide_rect(state, client));
    crate::overlay::guide_rect(client, saved, size, font_size)
}

pub(super) fn debug_rect(
    state: &AppState,
    client: PhysicalRect,
    height: u32,
    font_size: u8,
) -> PhysicalRect {
    let width = theme::ceil_px(640, font_size);
    let saved = state.window_rects.get("debug").cloned().map(Into::into);
    let rect = saved.unwrap_or(PhysicalRect {
        x: (i64::from(client.x) + i64::from(client.width) - i64::from(width) - 24)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        y: client.y.saturating_add(24),
        width,
        height,
    });
    clamp_into(PhysicalRect { height, ..rect }, client)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelVisibilityInput {
    pub attached: bool,
    pub foreground: bool,
    pub guide_open: bool,
    pub debug: bool,
    pub menu_open: bool,
    pub calibrating: bool,
    pub slots_open: bool,
    pub acquire_open: bool,
    pub notepad_pinned: bool,
    pub has_pob_notes: bool,
    pub quick_note: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelVisibility {
    pub guide: bool,
    pub debug: bool,
    pub search: bool,
    pub calibrate: bool,
    pub guide_select: bool,
    pub acquire: bool,
    pub notepad: bool,
    pub pob_notes: bool,
    pub quick_note: bool,
}

impl PanelVisibility {
    fn shown(&mut self, panel: Panel) -> &mut bool {
        match panel {
            Panel::Guide => &mut self.guide,
            Panel::Debug => &mut self.debug,
            Panel::Search => &mut self.search,
            Panel::Calibrate => &mut self.calibrate,
            Panel::GuideSelect => &mut self.guide_select,
            Panel::Notepad => &mut self.notepad,
            Panel::PobNotes => &mut self.pob_notes,
            Panel::QuickNote => &mut self.quick_note,
        }
    }

    pub(super) fn sync_fixed_windows(
        mut self,
        mut previous: Self,
        mut place: impl FnMut(Panel, bool) -> bool,
        mut hide: impl FnMut(Panel),
    ) -> (Self, bool) {
        let mut raised = false;
        for panel in Panel::ALL {
            let was = *previous.shown(panel);
            let visible = self.shown(panel);
            *visible = *visible && place(panel, was);
            if was && !*visible {
                hide(panel);
            }
            raised |= *visible && !was;
        }
        (self, raised)
    }
}

pub fn panel_visibility(input: PanelVisibilityInput) -> PanelVisibility {
    let visible = input.attached && input.foreground;
    PanelVisibility {
        guide: visible && input.guide_open,
        debug: visible && input.debug,
        search: visible && input.menu_open && !input.slots_open,
        calibrate: visible && input.calibrating && !input.slots_open,
        guide_select: visible && input.slots_open,
        acquire: visible && input.acquire_open,
        notepad: visible && input.notepad_pinned,
        pob_notes: visible && input.guide_open && input.has_pob_notes && !input.calibrating,
        quick_note: visible && input.quick_note,
    }
}

/// 원본 퀵메모처럼 게임 화면 위쪽 가운데에 글 길이만큼의 한 줄 창을 둔다.
/// 창이 글자를 재지 않으므로 넓은 글자(한글·한자)는 넉넉히, 나머지는 반쯤으로 어림한다.
pub(super) fn quick_note_rect(
    client: PhysicalRect,
    panel: &QuickPanel,
    font_size: u8,
) -> PhysicalRect {
    let scaled = |base: u32| theme::ceil_px(base, font_size);
    let base = match panel {
        QuickPanel::Typing => QUICK_DRAFT_WIDTH,
        QuickPanel::Note(note) => {
            let text: u32 = note.chars().map(|c| if is_wide(c) { 19 } else { 11 }).sum();
            text + 2 * QUICK_NOTE_PADDING as u32
        }
        QuickPanel::Hidden => 0,
    };
    let width = scaled(base).min(client.width);
    let height = scaled(40).min(client.height);
    clamp_into(
        PhysicalRect {
            x: client.x.saturating_add(((client.width - width) / 2) as i32),
            y: client.y,
            width,
            height,
        },
        client,
    )
}

fn is_wide(c: char) -> bool {
    matches!(
        u32::from(c),
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6
    )
}

fn notepad_row_and_padding(font_size: u8, scale: f32) -> (f64, f64) {
    // 고정 GPUI처럼 f32로 계산한다. 여백과 줄 높이는 장치 픽셀로 반올림(절반은 0 쪽)하고,
    // 줄마다 잰 글자 높이는 장치 픽셀로 올림하므로 줄 높이가 한 픽셀 커질 수 있다.
    let device = |base: f32| {
        let logical = base * f32::from(font_size) / theme::FONT_SIZE / scale;
        ((logical * scale).abs() - 0.5).ceil()
    };
    let row = f64::from((device(20.) / scale * scale).ceil());
    let pad = f64::from(device(8.));
    (row, pad)
}

/// 옮긴 메모는 가이드와 겹쳐도 비키지 않고 `moved`의 왼쪽 위에 둔다.
fn notepad_rect(
    client: PhysicalRect,
    moved: Option<PhysicalRect>,
    guide: Option<PhysicalRect>,
    rows: usize,
    font_size: u8,
    scale: f32,
) -> PhysicalRect {
    let (row, pad) = notepad_row_and_padding(font_size, scale);
    let width = theme::ceil_px(300, font_size);
    let height = (2. * pad + row * rows as f64) as u32;
    if let Some(PhysicalRect { x, y, .. }) = moved {
        return clamp_into(
            PhysicalRect {
                x,
                y,
                width,
                height,
            },
            client,
        );
    }
    let left = clamp_into(
        PhysicalRect {
            x: client.x.saturating_add(24),
            y: client.y.saturating_add(24),
            width: width.min(client.width.saturating_sub(24)),
            height: height.min(client.height.saturating_sub(24)),
        },
        client,
    );
    let Some(guide) = guide.filter(|rect| rect.width > 0 && rect.height > 0) else {
        return left;
    };
    let right_edge = |rect: PhysicalRect| i64::from(rect.x) + i64::from(rect.width);
    let bottom = |rect: PhysicalRect| i64::from(rect.y) + i64::from(rect.height);
    let overlaps = |rect: PhysicalRect| {
        i64::from(rect.x) < right_edge(guide) + 8
            && right_edge(rect) > i64::from(guide.x) - 8
            && i64::from(rect.y) < bottom(guide) + 8
            && bottom(rect) > i64::from(guide.y) - 8
    };
    if !overlaps(left) {
        return left;
    }
    let right = clamp_into(
        PhysicalRect {
            x: (right_edge(client) - 24 - i64::from(left.width)) as i32,
            ..left
        },
        client,
    );
    if !overlaps(right) {
        return right;
    }

    let fit = |space: i64, size: u32| space.clamp(0, i64::from(size)) as u32;
    let right_width = fit(right_edge(right) - right_edge(guide) - 8, right.width);
    let below = bottom(guide) + 8;
    [
        PhysicalRect {
            height: fit(i64::from(guide.y) - i64::from(left.y) - 8, left.height),
            ..left
        },
        PhysicalRect {
            width: fit(i64::from(guide.x) - i64::from(left.x) - 8, left.width),
            ..left
        },
        PhysicalRect {
            x: (right_edge(right) - i64::from(right_width)) as i32,
            width: right_width,
            ..right
        },
        PhysicalRect {
            y: below.min(bottom(client)) as i32,
            height: fit(bottom(client) - below, left.height),
            ..left
        },
    ]
    .into_iter()
    .max_by_key(|rect| u64::from(rect.width) * u64::from(rect.height))
    .unwrap_or(left)
}

/// 고정 메모 패널 안에서 메모마다 차지한 영역 중 페이지가 여럿인 메모의 것. `notes`는 메모마다
/// (제목 포함 줄 수, 페이지가 여럿인지)다. 휠 훅이 순번으로 메모를 찾으므로 패널 밖으로 잘린
/// 메모도 높이 0인 영역으로 자리를 지킨다. `scale`은 메모 창 자체의 DPI 배율이다.
pub(super) fn notepad_page_rects(
    panel: PhysicalRect,
    notes: &[(usize, bool)],
    font_size: u8,
    scale: f32,
) -> Vec<PhysicalRect> {
    let (row, pad) = notepad_row_and_padding(font_size, scale);
    let bottom = f64::from(panel.y) + f64::from(panel.height);
    let mut top = f64::from(panel.y) + pad;
    let mut rects = Vec::new();
    for &(rows, paged) in notes {
        let next = top + row * rows as f64;
        if paged {
            let (y, end) = (top.min(bottom), next.min(bottom));
            rects.push(PhysicalRect {
                x: panel.x,
                y: y as i32,
                width: panel.width,
                height: (end - y).max(0.) as u32,
            });
        }
        top = next;
    }
    rects
}

pub(super) struct Windows {
    pub(super) picker: gpui::WeakEntity<GuideSelect>,
    pub(super) hwnds: PanelMap<Hwnd>,
    pub(super) notices: NoticeWindows,
    pub(super) guide_size: PhysicalSize,
    pub(super) guide_placement: Option<PhysicalRect>,
    pub(super) guide_preview: Option<PhysicalRect>,
    pub(super) notepad_preview: Option<PhysicalRect>,
    pub(super) debug_height: u32,
    pub(super) notepad_rows: usize,
    pub(super) quick_note: QuickPanel,
    pub(super) select_size: (u32, u32),
    pub(super) notes_size: Option<PhysicalSize>,
    pub(super) menu_rect: PhysicalRect,
    pub(super) font_sizes: FontSizes,
}

impl Windows {
    pub(super) fn new(
        picker: gpui::WeakEntity<GuideSelect>,
        hwnds: PanelMap<Hwnd>,
        initial: PhysicalRect,
    ) -> Self {
        Self {
            picker,
            hwnds,
            notepad_rows: 0,
            quick_note: Default::default(),
            notices: NoticeWindows::default(),
            select_size: guide_select::physical_size(14, 1, false),
            notes_size: None,
            guide_size: PhysicalSize {
                width: 0,
                height: initial.height,
            },
            guide_placement: None,
            guide_preview: None,
            notepad_preview: None,
            debug_height: initial.height,
            menu_rect: initial,
            font_sizes: FontSizes {
                global: 14,
                overlays: Default::default(),
            },
        }
    }

    fn guide_rect(&self, state: &AppState, client: PhysicalRect) -> PhysicalRect {
        guide_rect(
            state,
            client,
            self.guide_preview,
            self.guide_size,
            self.font_sizes.of(OverlayKind::Guide),
        )
    }

    pub(super) fn rect(
        &self,
        state: &AppState,
        client: PhysicalRect,
        panel: Panel,
        guide_visible: bool,
    ) -> PhysicalRect {
        match panel {
            Panel::Notepad => notepad_rect(
                client,
                self.notepad_preview
                    .or_else(|| saved_in_client(state, NOTEPAD_IN_CLIENT, client)),
                guide_visible.then(|| self.guide_rect(state, client)),
                self.notepad_rows,
                self.font_sizes.of(OverlayKind::Notepad),
                game::dpi_scale(self.hwnds[Panel::Notepad]),
            ),
            Panel::PobNotes => notes_rect(
                client,
                self.guide_rect(state, client),
                self.notes_size.unwrap_or(PhysicalSize {
                    width: 1,
                    height: 1,
                }),
            ),
            Panel::QuickNote => quick_note_rect(
                client,
                &self.quick_note,
                self.font_sizes.of(OverlayKind::Notepad),
            ),
            Panel::Search => self.menu_rect,
            Panel::Calibrate => client,
            Panel::GuideSelect => guide_select_rect(client, self.select_size),
            Panel::Guide => self.guide_rect(state, client),
            Panel::Debug => debug_rect(state, client, self.debug_height, self.font_sizes.global),
        }
    }

    pub(super) fn place(
        &self,
        cx: &mut App,
        state: &AppState,
        client: PhysicalRect,
        panels: &[Panel],
    ) {
        for &panel in panels {
            request_place(
                cx,
                self.hwnds[panel],
                self.rect(state, client, panel, false),
            );
        }
    }

    pub(super) fn show_panel(
        &mut self,
        panel: Panel,
        rect: PhysicalRect,
        foreground: impl FnOnce() -> bool,
    ) -> bool {
        let hwnd = self.hwnds[panel];
        self.apply_panel_placement(panel, rect, || {
            if !foreground() {
                return false;
            }
            if let Err(error) = window::try_show(hwnd) {
                log::warn!("SetWindowPos(topmost, {hwnd:?}) failed: {error}");
                window::hide(hwnd);
                return false;
            }
            true
        })
    }

    pub(super) fn place_panel(&mut self, panel: Panel, rect: PhysicalRect) -> bool {
        self.apply_panel_placement(panel, rect, || true)
    }

    /// DPI 변경 메시지가 동기로 들어올 수 있으므로 App 대여 밖의 메인 스레드에서 호출한다.
    fn apply_panel_placement(
        &mut self,
        panel: Panel,
        rect: PhysicalRect,
        reveal: impl FnOnce() -> bool,
    ) -> bool {
        let hwnd = self.hwnds[panel];
        confirm_panel_placement(
            rect,
            place_overlay_and_measure(hwnd, rect),
            (panel == Panel::Guide).then_some(&mut self.guide_placement),
            reveal,
        )
    }

    pub(super) fn hide(&self) {
        for &hwnd in self.hwnds.values() {
            window::hide(hwnd);
        }
    }
}

fn confirm_panel_placement(
    rect: PhysicalRect,
    measured: Option<PhysicalRect>,
    guide_placement: Option<&mut Option<PhysicalRect>>,
    reveal: impl FnOnce() -> bool,
) -> bool {
    if measured != Some(rect) || !reveal() {
        return false;
    }
    if let Some(guide_placement) = guide_placement {
        *guide_placement = measured;
    }
    true
}

pub(super) struct Attached {
    pub(super) attachment_id: u64,
    pub(super) game: Game,
    pub(super) rect: PhysicalRect,
    pub(super) scale: f32,
    pub(super) hook: Option<Rc<HookHandle>>,
    pub(super) hook_rx: Option<async_channel::Receiver<HookEvent>>,
    pub(super) hook_feedback: Option<Rc<HookFeedback>>,
    pub(super) log: Option<LogReaderHandle>,
    /// 지금 읽는 게임 로그. 설정을 바꿔 경로가 달라지면 읽기를 다시 시작한다.
    pub(super) log_path: std::path::PathBuf,
    /// 로그 메시지를 세션으로 넘기는 펌프. 로그 경로를 바꾸면 버려 남은 메시지를 처리하지 않는다.
    pub(super) log_pump: Option<Task<()>>,
    pub(super) pumps: Vec<Task<()>>,
    pub(super) capture: CaptureWorker,
    pub(super) captures: async_channel::Receiver<(u64, CaptureResult)>,
    /// 지금 훅의 단축키 표를 만들 때 쓴 게임 설정 키.
    pub(super) game_keys: GameKeys,
}

fn window_in_foreground(game: &Game) -> bool {
    game::foreground_pid() == Some(game.pid) && game::is_alive(game)
}

impl Attached {
    pub(super) fn in_foreground(&self) -> bool {
        window_in_foreground(&self.game)
    }

    pub(super) fn hold_foreground(
        &self,
        model: &Entity<SessionModel>,
    ) -> impl Fn(&App) -> bool + use<> {
        let model = model.downgrade();
        let game = self.game.clone();
        move |cx| {
            model
                .read_with(cx, |model, _| model.debug.game_foreground)
                .unwrap_or(false)
                && window_in_foreground(&game)
        }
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
        self.capture.request_stop();
        if let Some(hook) = &self.hook {
            hook.request_stop();
        }
        if let Some(log) = &self.log {
            log.request_stop();
        }
    }

    pub(super) async fn stop(self, cx: &mut AsyncApp) {
        self.request_stop();
        let hook = self.hook.and_then(|hook| {
            let owned = std::rc::Rc::into_inner(hook);
            if owned.is_none() {
                log::error!("게임 훅 참조가 남아 종료를 기다릴 수 없습니다");
            }
            owned
        });
        drop(self.captures);
        cx.background_executor()
            .spawn(async move {
                self.capture.stop();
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
        if let Some(pump) = self.log_pump {
            pump.await;
        }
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

pub(super) fn finish_map_info_open(
    opened: Result<MapInfoWindow>,
    menu: &mut MenuState,
    paste: &mut omni::PasteState,
    hook: Option<Rc<HookHandle>>,
    worker: &PasteWorker,
    recall: bool,
) -> Result<MapInfoWindow> {
    let mut popup = opened?;
    // 검색창의 바깥 클릭 감시를 먼저 해제해야 맵 창의 감시가 지워지지 않는다.
    menu.close_search();
    if recall {
        worker.cancel_view_requests();
        menu.clear_omni();
    } else if let Some(epoch) = paste.wheel.as_ref().and_then(|wheel| wheel.epoch) {
        worker.cancel_wheel(epoch);
    }
    paste.clear();
    reset_wheel(hook.as_deref());
    if let Some(hook) = hook {
        popup.watch(hook);
    }
    Ok(popup)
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
    pub(super) generation: u64,
    pub(super) context: Option<CaptureContext>,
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

pub(super) fn start_calibration(
    attached: Option<&Attached>,
    menu: &mut MenuState,
    generation: u64,
    target: omni::CalibrationTarget,
) -> Result<CalibrationCapture, UiNotice> {
    menu.clear_omni();
    menu.open = None;
    let current = attached
        .ok_or_else(|| calibration_notice(notice::CALIBRATION_NEEDS_GAME, NoticeLevel::Error))?;
    let context = attached_context(current).ok();
    let id = menu.reserve_capture_id();
    current.capture.submit(id, CaptureJob::FullClient);
    Ok(CalibrationCapture {
        id,
        generation,
        context,
        target,
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_note_sits_at_the_top_center_and_grows_with_its_text() {
        let client = PhysicalRect {
            x: -800,
            y: 100,
            width: 800,
            height: 600,
        };
        let note = |text: &str| QuickPanel::Note(text.into());
        let short = quick_note_rect(client, &note("포탈"), 14);
        assert_eq!((short.y, short.height), (100, 40));
        assert_eq!(short.width, 2 * 19 + 24);
        assert_eq!(short.x - client.x, (800 - short.width as i32) / 2);
        let latin = quick_note_rect(client, &note("ab"), 14);
        assert!(latin.width < short.width);
        let large = quick_note_rect(client, &note("포탈"), 28);
        assert_eq!((large.width, large.height), (2 * short.width, 80));
        let long = quick_note_rect(client, &note(&"가".repeat(100)), 14);
        assert_eq!((long.x, long.width), (client.x, client.width));
        let typing = quick_note_rect(client, &QuickPanel::Typing, 14);
        assert_eq!((typing.y, typing.width, typing.height), (100, 460, 40));
        for quick_note in [false, true] {
            let shown = panel_visibility(PanelVisibilityInput {
                attached: true,
                foreground: true,
                quick_note,
                ..Default::default()
            });
            assert_eq!(shown.quick_note, quick_note);
        }
        assert!(
            !panel_visibility(PanelVisibilityInput {
                attached: true,
                quick_note: true,
                ..Default::default()
            })
            .quick_note
        );
    }

    #[test]
    fn pinned_notes_require_attach_and_foreground() {
        for attached in [false, true] {
            for foreground in [false, true] {
                for notepad_pinned in [false, true] {
                    let input = PanelVisibilityInput {
                        attached,
                        foreground,
                        notepad_pinned,
                        ..Default::default()
                    };
                    assert_eq!(
                        panel_visibility(input).notepad,
                        attached && foreground && notepad_pinned
                    );
                }
            }
        }
    }

    #[test]
    fn paged_note_wheel_areas_follow_the_pinned_rows_and_keep_their_order() {
        let panel = PhysicalRect {
            x: 24,
            y: 124,
            width: 300,
            height: 200,
        };
        // 제목+2줄(한 페이지), 제목+3줄(여러 페이지), 패널 밖으로 잘린 여러 페이지 메모.
        let rects = notepad_page_rects(panel, &[(3, false), (4, true), (5, true)], 14, 1.);
        assert_eq!(
            rects,
            [
                PhysicalRect {
                    x: 24,
                    y: 192,
                    width: 300,
                    height: 80
                },
                PhysicalRect {
                    x: 24,
                    y: 272,
                    width: 300,
                    height: 52
                },
            ]
        );
        let cut = notepad_page_rects(panel, &[(10, false), (2, true)], 14, 1.);
        assert_eq!(cut[0].height, 0);
    }

    #[test]
    fn paged_note_wheel_areas_add_rows_snapped_like_the_screen() {
        let panel = PhysicalRect {
            x: 0,
            y: 0,
            width: 300,
            height: 2000,
        };
        // 글자 15px이면 줄 높이 21.43px는 화면에서 21px, 여백 8.57px는 9px이다.
        let rects = notepad_page_rects(panel, &[(39, false), (2, true)], 15, 1.25);
        assert_eq!(rects[0].y, 9 + 39 * 21);
        assert_eq!(rects[0].height, 2 * 21);
        // 글자 40px·배율 175%: 줄 높이 57px를 배율로 나눴다 곱하면 57을 조금 넘어 58px로 잰다.
        let rects = notepad_page_rects(panel, &[(3, false), (2, true)], 40, 1.75);
        assert_eq!(rects[0].y, 23 + 3 * 58);
        assert_eq!(rects[0].height, 2 * 58);
    }

    #[test]
    fn pinned_rect_fits_the_last_paged_row_and_bottom_padding() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
        };
        for (font_size, scale, rows_per_note, row, pad) in [
            (13, 1., 32, 19, 7),
            (14, 1., 32, 20, 8),
            (15, 1.25, 32, 21, 9),
            (40, 1.75, 10, 58, 23),
        ] {
            let notes = [(rows_per_note, false), (rows_per_note, true)];
            let panel = notepad_rect(client, None, None, 2 * rows_per_note, font_size, scale);
            assert_eq!(panel.height, 2 * pad + 2 * rows_per_note as u32 * row);
            let wheel = notepad_page_rects(panel, &notes, font_size, scale)[0];
            assert_eq!(
                wheel.y + wheel.height as i32,
                panel.y + (panel.height - pad) as i32
            );
        }
    }

    #[test]
    fn pinned_rect_stays_in_the_top_left_and_above_a_wide_guide() {
        let client = PhysicalRect {
            x: -800,
            y: 100,
            width: 800,
            height: 600,
        };
        let guide = PhysicalRect {
            x: -700,
            y: 500,
            width: 600,
            height: 180,
        };
        let rect = notepad_rect(client, None, Some(guide), 40, 14, 1.);
        assert_eq!(
            rect,
            PhysicalRect {
                x: -776,
                y: 124,
                width: 300,
                height: 368
            }
        );
    }

    #[test]
    fn saved_guide_keeps_its_margins_when_the_game_window_moves() {
        let mut state = AppState::default();
        let saved = PhysicalRect {
            x: 1400,
            y: 500,
            width: 440,
            height: 200,
        };
        state
            .window_rects
            .insert(GUIDE_IN_CLIENT.into(), saved.into());
        for (x, y) in [(0, 0), (1920, 100), (-1920, -100)] {
            let client = PhysicalRect {
                x,
                y,
                width: 1920,
                height: 1080,
            };
            for width in [440, 600] {
                let size = PhysicalSize { width, height: 200 };
                let guide = guide_rect(&state, client, None, size, 14);
                assert_eq!(guide.x + guide.width as i32, x + 1920 - 80);
                assert_eq!(guide.y, y + 500);
            }
        }
    }

    #[test]
    fn a_guide_position_saved_on_the_screen_stays_there_until_it_is_dragged() {
        let client = PhysicalRect {
            x: 1920,
            y: 100,
            width: 1920,
            height: 1080,
        };
        let size = PhysicalSize {
            width: 440,
            height: 200,
        };
        let on_screen = PhysicalRect {
            x: 2660,
            y: 860,
            width: 440,
            height: 200,
        };
        let mut state = AppState::default();
        state.window_rects.insert("guide".into(), on_screen.into());
        let guide = guide_rect(&state, client, None, size, 14);
        assert_eq!(guide, on_screen);
        let dragged = PhysicalRect {
            x: 100,
            y: 50,
            ..on_screen
        };
        state
            .window_rects
            .insert(GUIDE_IN_CLIENT.into(), dragged.into());
        let guide = guide_rect(&state, client, None, size, 14);
        assert_eq!((guide.x, guide.y), (2020, 150));
    }

    #[test]
    fn pinned_rect_uses_top_right_only_when_top_left_guide_is_visible() {
        let client = PhysicalRect {
            x: -1000,
            y: 100,
            width: 1000,
            height: 600,
        };
        let left = PhysicalRect {
            x: -976,
            y: 124,
            width: 300,
            height: 56,
        };
        let mut state = AppState::default();
        let guide = PhysicalRect {
            x: 24,
            y: 24,
            ..left
        };
        state
            .window_rects
            .insert(GUIDE_IN_CLIENT.into(), guide.into());
        let mut windows = Windows {
            guide_size: PhysicalSize {
                width: 440,
                height: 220,
            },
            notepad_rows: 2,
            ..Windows::new(
                gpui::WeakEntity::new_invalid(),
                PanelMap::new(|_| Hwnd(0)),
                client,
            )
        };
        assert_eq!(
            windows.rect(&state, client, Panel::Notepad, true),
            PhysicalRect { x: -324, ..left }
        );
        assert_eq!(windows.rect(&state, client, Panel::Notepad, false), left);

        // 옮긴 메모는 가이드를 피하지 않고, 끄는 동안에는 저장한 위치보다 미리보기가 앞선다.
        let mut moved = state.clone();
        moved.window_rects.insert(
            NOTEPAD_IN_CLIENT.into(),
            PhysicalRect {
                x: 200,
                y: 90,
                width: 1,
                height: 1,
            }
            .into(),
        );
        let at = |x, y| PhysicalRect { x, y, ..left };
        assert_eq!(
            windows.rect(&moved, client, Panel::Notepad, true),
            at(client.x + 200, client.y + 90)
        );
        windows.notepad_preview = Some(at(client.x + 5000, client.y));
        assert_eq!(
            windows.rect(&moved, client, Panel::Notepad, true),
            at(client.x + client.width as i32 - 300, client.y)
        );
        windows.notepad_preview = None;

        // 창 크기는 그 오버레이의 개별 글자 크기만 따른다.
        let overlays = &mut windows.font_sizes.overlays;
        overlays.set(OverlayKind::Guide, Some(28));
        assert_eq!(windows.rect(&state, client, Panel::Notepad, false), left);
        let overlays = &mut windows.font_sizes.overlays;
        overlays.set(OverlayKind::Notepad, Some(28));
        let large = windows.rect(&state, client, Panel::Notepad, false);
        assert_eq!((large.width, large.height), (600, 112));
    }

    #[test]
    fn pob_notes_sit_above_the_guide_or_below_it_when_there_is_no_room() {
        let client = PhysicalRect {
            x: 0,
            y: 0,
            width: 1000,
            height: 800,
        };
        let low_guide = PhysicalRect {
            x: 300,
            y: 600,
            width: 440,
            height: 180,
        };
        let measured = PhysicalSize {
            width: 80,
            height: 30,
        };
        assert_eq!(
            notes_rect(client, low_guide, measured),
            PhysicalRect {
                x: 660,
                y: 566,
                width: 80,
                height: 30,
            }
        );
        let top_guide = PhysicalRect { y: 10, ..low_guide };
        assert_eq!(notes_rect(client, top_guide, measured).y, 194);
        let limits = PhysicalSize {
            width: 440,
            height: 480,
        };
        assert_eq!(notes_limits(client, low_guide, 14), limits);
        assert_eq!(notes_limits(client, top_guide, 14), limits);

        let input = PanelVisibilityInput {
            attached: true,
            foreground: true,
            has_pob_notes: true,
            ..Default::default()
        };
        assert!(!panel_visibility(input).pob_notes);
        assert!(
            panel_visibility(PanelVisibilityInput {
                guide_open: true,
                ..input
            })
            .pob_notes
        );
    }

    #[test]
    fn pob_notes_stay_hidden_during_calibration_across_focus_changes() {
        let mut shown = PanelVisibility::default();
        for (foreground, calibrating, notes_visible) in [
            (true, false, true),
            (true, true, false),
            (false, true, false),
            (true, true, false),
            (true, false, true),
        ] {
            let desired = panel_visibility(PanelVisibilityInput {
                attached: true,
                foreground,
                guide_open: true,
                calibrating,
                has_pob_notes: true,
                ..Default::default()
            });
            (shown, _) = desired.sync_fixed_windows(shown, |_, _| true, |_| {});
            assert_eq!(shown.calibrate, foreground && calibrating);
            assert_eq!(shown.pob_notes, notes_visible);
        }
    }

    #[test]
    fn a_panel_map_finds_the_value_made_for_each_panel() {
        let map = PanelMap::new(|panel| panel);
        for panel in Panel::ALL {
            assert_eq!(map[panel], panel);
        }
        assert!(map.values().copied().eq(Panel::ALL));
    }

    #[test]
    fn acquire_request_alone_does_not_raise_notices() {
        let desired = PanelVisibility {
            acquire: true,
            ..Default::default()
        };
        let (_, raised) =
            desired.sync_fixed_windows(PanelVisibility::default(), |_, _| panic!(), |_| panic!());
        assert!(!raised);
    }

    #[test]
    fn each_fixed_panel_raises_notices_only_on_first_show() {
        type Enable = fn(&mut PanelVisibility);
        let cases: [(Enable, Panel); 8] = [
            (|p| p.guide = true, Panel::Guide),
            (|p| p.debug = true, Panel::Debug),
            (|p| p.search = true, Panel::Search),
            (|p| p.calibrate = true, Panel::Calibrate),
            (|p| p.guide_select = true, Panel::GuideSelect),
            (|p| p.notepad = true, Panel::Notepad),
            (|p| p.pob_notes = true, Panel::PobNotes),
            (|p| p.quick_note = true, Panel::QuickNote),
        ];
        for (enable, panel) in cases {
            let mut desired = PanelVisibility::default();
            enable(&mut desired);
            for previous in [PanelVisibility::default(), desired] {
                let mut placed = vec![];
                let (shown, raised) = desired.sync_fixed_windows(
                    previous,
                    |i, _| {
                        placed.push(i);
                        true
                    },
                    |_| panic!(),
                );
                assert_eq!(placed, [panel]);
                assert_eq!(shown, desired);
                assert_eq!(raised, previous != desired);
            }
        }
    }

    #[test]
    fn guide_waits_for_matching_bounds_before_showing() {
        let desired = PanelVisibility {
            guide: true,
            ..Default::default()
        };
        let rect = PhysicalRect {
            x: -1280,
            y: 20,
            width: 640,
            height: 480,
        };
        let shifted = PhysicalRect { x: -1260, ..rect };
        let mut shown = PanelVisibility::default();
        let mut guide_placement = None;
        for (measured, show_succeeds) in [
            (None, false),
            (Some(shifted), false),
            (Some(rect), false),
            (Some(rect), true),
        ] {
            let mut revealed = false;
            let previous = shown;
            let raised;
            (shown, raised) = desired.sync_fixed_windows(
                previous,
                |panel, was_shown| {
                    assert_eq!(panel, Panel::Guide);
                    assert!(!was_shown);
                    confirm_panel_placement(rect, measured, Some(&mut guide_placement), || {
                        revealed = true;
                        show_succeeds
                    })
                },
                |_| panic!("the guide was already hidden"),
            );
            let placed = measured == Some(rect) && show_succeeds;
            assert_eq!(revealed, measured == Some(rect));
            assert_eq!(shown.guide, placed);
            assert_eq!(raised, placed);
            assert_eq!(guide_placement, placed.then_some(rect));
        }
    }

    #[test]
    fn failed_reposition_hides_the_panel_and_retries_as_hidden() {
        let desired = PanelVisibility {
            debug: true,
            ..Default::default()
        };
        let mut hidden = None;
        let (shown, _) = desired.sync_fixed_windows(
            desired,
            |panel, was_shown| {
                assert_eq!(panel, Panel::Debug);
                assert!(was_shown);
                false
            },
            |panel| hidden = Some(panel),
        );
        assert_eq!(hidden, Some(Panel::Debug));
        assert!(!shown.debug);

        let (retried, _) = desired.sync_fixed_windows(
            shown,
            |panel, was_shown| {
                assert_eq!(panel, Panel::Debug);
                assert!(!was_shown);
                true
            },
            |_| panic!("the debug panel was already hidden"),
        );
        assert!(retried.debug);
    }
}
