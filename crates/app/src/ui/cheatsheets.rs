use crate::ui::widgets::{HintInput, MousePart, Pressable as _};
use exile_core::input::scene::{DigitRow, DigitTarget, Digits, Surface, SurfaceKind, TextTarget};
use std::{
    fs,
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
};

use exile_core::{
    cheatsheets::{
        Highlight, RewardRank, RewardRanks, SheetColumn, SheetRow, SheetTab, cell_rank,
        filter_tab_rows, quick_filters, retain_typed_rows, reward_key, sheet,
    },
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect, clamp_into},
    input::Mode,
    settings::OverlayKind,
    typed_text::TypedText,
};
use exile_platform::{clipboard::ClipboardImage, hook::TextKey};
use gpui::{
    AnyElement, App, AsyncApp, Context, Div, EventEmitter, FontWeight, MouseButton, Render, Rgba,
    ScrollDelta, ScrollEvent, ScrollHandle, SharedString, Subscription, Task, Window, WindowId,
    div, img, point, prelude::*, px,
};
use image::{ImageEncoder as _, RgbaImage, codecs::png::PngEncoder};

use super::{
    guide_hint::{DecodedPicture, load_picture},
    keep_all::keep_all,
    rank_digit::RankDigit,
    theme::{self, Theme},
    widgets::{self, ButtonKind, HoldButton, HoldConfirm, HoldOwner, OverlayMessage},
};
use crate::copy::{action, feature};
#[cfg(test)]
use crate::overlay::WindowTheme;
use crate::overlay::{OverlayWindow, TransientPlacement, open_subscribed};
use crate::session::NoticeLevel;

pub struct UserSheetEntry {
    pub name: String,
    pub path: PathBuf,
}

/// 치트시트 탭에 보이는 사용자 이미지 수. 더 많으면 이름순으로 앞의 것만 읽는다.
pub const MAX_USER_SHEETS: usize = 16;
const USER_SHEET_MAX_SIDE: u32 = 4096;
const USER_SHEET_MAX_BYTES: u64 = 16 * 1024 * 1024;
const PASTE_PREFIX: &str = "붙여넣기";
pub const NO_CLIPBOARD_IMAGE: &str =
    "클립보드에 그림이 없습니다. Win+Shift+S로 캡처하거나 그림을 복사하세요";

enum SheetScan {
    BestEffort,
    Complete,
}

pub fn scan_user_sheets(dir: &Path) -> Vec<UserSheetEntry> {
    fs::read_dir(dir)
        .and_then(|entries| collect_user_sheets(entries, SheetScan::BestEffort))
        .unwrap_or_default()
}

pub(super) fn try_scan_user_sheets(dir: &Path) -> std::io::Result<Vec<UserSheetEntry>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    collect_user_sheets(entries, SheetScan::Complete)
}

fn user_sheet_path(entry: fs::DirEntry) -> std::io::Result<Option<PathBuf>> {
    let path = entry.path();
    if !path.extension().is_some_and(|ext| {
        ["png", "jpg", "jpeg"]
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
    }) {
        return Ok(None);
    }
    let meta = entry.metadata()?;
    Ok((meta.is_file() && meta.len() <= USER_SHEET_MAX_BYTES).then_some(path))
}

fn collect_user_sheets(
    entries: impl Iterator<Item = std::io::Result<fs::DirEntry>>,
    mode: SheetScan,
) -> std::io::Result<Vec<UserSheetEntry>> {
    let mut paths = Vec::new();
    for entry in entries {
        match entry.and_then(user_sheet_path) {
            Ok(Some(path)) => paths.push(path),
            Err(error) if matches!(mode, SheetScan::Complete) => return Err(error),
            _ => {}
        }
    }
    paths.sort_unstable_by(|a, b| {
        a.file_stem()
            .cmp(&b.file_stem())
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });
    Ok(paths
        .into_iter()
        .take(MAX_USER_SHEETS)
        .map(|path| UserSheetEntry {
            name: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path,
        })
        .collect())
}

pub type ClipboardReader = fn() -> Result<Option<ClipboardImage>, String>;

pub fn read_clipboard_image() -> Result<Option<ClipboardImage>, String> {
    exile_platform::clipboard::try_read_image()
        .map(|(_, image)| image)
        .map_err(|error| {
            if matches!(error, exile_platform::clipboard::ClipboardError::TooLarge) {
                "그림이 너무 큽니다. 더 작은 영역을 캡처하세요".to_owned()
            } else {
                error.to_string()
            }
        })
}

/// `read`가 준 그림을 `dir`에 새 PNG로 저장한다. 같은 이름의 파일은 덮어쓰지 않는다.
pub fn paste_user_sheet(dir: &Path, read: ClipboardReader) -> Result<PathBuf, String> {
    let image = read()?.ok_or_else(|| NO_CLIPBOARD_IMAGE.to_owned())?;
    save_user_sheet(dir, image.width, image.height, image.rgba)
}

/// RGBA 픽셀을 `dir`의 "붙여넣기 NN.png"로 저장하고 그 경로를 반환한다.
pub fn save_user_sheet(
    dir: &Path,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) -> Result<PathBuf, String> {
    if width == 0 || height == 0 {
        return Err(NO_CLIPBOARD_IMAGE.to_owned());
    }
    if width > USER_SHEET_MAX_SIDE || height > USER_SHEET_MAX_SIDE {
        return Err(format!(
            "그림이 너무 큽니다({width}×{height}). {USER_SHEET_MAX_SIDE}×{USER_SHEET_MAX_SIDE} 이하로 캡처하세요"
        ));
    }
    let save_failed = |error| {
        crate::startup_messages::report_error(
            "그림을 저장하지 못했습니다. 이미지 폴더의 쓰기 권한과 여유 공간을 확인하세요",
            error,
        )
        .to_owned()
    };
    if try_scan_user_sheets(dir).map_err(save_failed)?.len() >= MAX_USER_SHEETS {
        return Err(format!(
            "이미지는 {MAX_USER_SHEETS}개까지 표시됩니다. 폴더에서 안 쓰는 그림을 지우세요"
        ));
    }
    let image = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "그림의 픽셀 수가 크기와 맞지 않습니다".to_owned())?;
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&image, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| {
            crate::startup_messages::report_error(
                "그림을 PNG로 바꾸지 못했습니다. 다시 캡처하세요",
                error,
            )
        })?;
    if png.len() as u64 > USER_SHEET_MAX_BYTES {
        return Err("그림 파일이 16MB를 넘습니다. 더 작게 캡처하세요".to_owned());
    }
    fs::create_dir_all(dir).map_err(save_failed)?;
    for n in 1..=99 {
        let stem = format!("{PASTE_PREFIX} {n:02}");
        if ["png", "jpg", "jpeg"]
            .iter()
            .any(|ext| dir.join(format!("{stem}.{ext}")).exists())
        {
            continue;
        }
        let path = dir.join(format!("{stem}.png"));
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(save_failed(error)),
        };
        if let Err(error) = file.write_all(&png).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(save_failed(error));
        }
        return Ok(path);
    }
    Err("붙여넣기 이름을 모두 썼습니다. 폴더의 그림 이름을 바꾸세요".to_owned())
}

fn user_sheet_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(USER_SHEET_MAX_SIDE);
    limits.max_image_height = Some(USER_SHEET_MAX_SIDE);
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankCell {
    pub row: usize,
    pub col: usize,
}

impl RankCell {
    pub fn key(self) -> Option<String> {
        let row = sheet(SheetTab::Betrayal).rows.get(self.row)?;
        Some(reward_key(row, row.cells.get(self.col)?))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheatSheetEvent {
    DragStart,
    SelectPreset(String),
    Close,
    Hover(Option<u64>),
    ClearRank {
        cell: RankCell,
        revision: u64,
    },
    ResetRanks {
        revision: u64,
    },
    DigitKeys(Option<(u8, u64)>),
    /// 검색칸이 글쇠를 받기 시작하거나(ID) 끝냈다.
    TextKeys(Option<u64>),
}

const WHEEL_LINE_PX: f32 = 40.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Builtin(SheetTab),
    User(usize),
}

#[derive(Clone, Copy)]
struct TitlePress {
    grab: PhysicalPoint,
    releases: Option<u64>,
}

pub struct CheatSheetView {
    presets: Vec<crate::presets::PresetChip>,
    game: Game,
    active_tab: ActiveTab,
    selection_revision: u64,
    last_builtin: SheetTab,
    user_sheets: Vec<UserSheetEntry>,
    initial_sheet_scan: Option<Task<()>>,
    picture: Option<anyhow::Result<DecodedPicture>>,
    picture_task: Option<Task<()>>,
    high_only: bool,
    selected_filter: Option<&'static str>,
    search: TypedText,
    input: widgets::SearchInput,
    pointer_inside: bool,
    scroll: ScrollHandle,
    tabs_scroll: ScrollHandle,
    ranks: Option<RewardRanks>,
    cell_hover: Option<RankCell>,
    ranked: Option<RankDigit<RankCell>>,
    preset_revision: u64,
    reset_hold: HoldConfirm<()>,
    title_press: Option<TitlePress>,
    mouse_hook: Option<Arc<exile_platform::hook::HookStats>>,
    game_in_front: Box<dyn Fn(&App) -> bool>,
    user_dir: Option<PathBuf>,
    clipboard: ClipboardReader,
    paste_task: Option<Task<()>>,
    paste_error: Option<String>,
    sheet_list_id: u64,
    claimed_digits: Option<(u8, u64)>,
    wheel_lines: f32,
}

impl CheatSheetView {
    pub(crate) fn with_mouse_hook(
        mut self,
        hook: Option<Arc<exile_platform::hook::HookStats>>,
    ) -> Self {
        self.mouse_hook = hook;
        self
    }

    fn primary_releases(&self) -> Option<u64> {
        self.mouse_hook.as_ref()?.primary_releases()
    }

    fn release_title(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.title_press = None;
    }

    const RESET_HOLD: HoldOwner<Self, ()> = HoldOwner {
        hold: |view| &mut view.reset_hold,
        generation: |view, _| view.preset_revision,
        button: MouseButton::Left,
        valid: |view, _, cx| (view.game_in_front)(cx),
        confirmed: |view, (), _, cx| {
            cx.emit(CheatSheetEvent::ResetRanks {
                revision: view.preset_revision,
            });
        },
    };

    fn rank_digit_id(&self) -> Option<u64> {
        self.ranked.as_ref().map(|digit| digit.id)
    }

    fn resolve_rank_digit(&self, id: u64, preset: &str, revision: u64) -> Option<RankCell> {
        self.ranked
            .as_ref()?
            .resolve(id, self.rank_target(), preset, revision)
    }

    pub fn with_presets(mut self, presets: Vec<crate::presets::PresetChip>, revision: u64) -> Self {
        self.set_betrayal_presets(presets, revision);
        self
    }

    pub fn set_betrayal_presets(
        &mut self,
        presets: Vec<crate::presets::PresetChip>,
        revision: u64,
    ) -> bool {
        let switched = self.preset_revision != revision;
        self.presets = presets;
        self.preset_revision = revision;
        if switched {
            // GPUI는 바뀐 호버만 알리므로, 커서가 그대로인 칸은 남겨 다음 숫자를 받는다.
            self.ranked = None;
            self.reset_hold.clear();
        }
        switched
    }

    pub fn with_game_in_front(mut self, check: impl Fn(&App) -> bool + 'static) -> Self {
        self.game_in_front = Box::new(check);
        self
    }

    pub fn new(game: Game, initial_tab: SheetTab) -> Self {
        let tabs = SheetTab::for_game(game);
        let initial_tab = if tabs.contains(&initial_tab) {
            initial_tab
        } else {
            tabs[0]
        };
        Self {
            presets: Vec::new(),
            game,
            active_tab: ActiveTab::Builtin(initial_tab),
            selection_revision: 0,
            last_builtin: initial_tab,
            user_sheets: Vec::new(),
            initial_sheet_scan: None,
            picture: None,
            picture_task: None,
            high_only: false,
            selected_filter: None,
            search: TypedText::default(),
            input: widgets::SearchInput::Ready,
            pointer_inside: false,
            scroll: ScrollHandle::new(),
            tabs_scroll: ScrollHandle::new(),
            ranks: None,
            cell_hover: None,
            ranked: None,
            preset_revision: 0,
            reset_hold: HoldConfirm::default(),
            title_press: None,
            mouse_hook: None,
            game_in_front: Box::new(|_| false),
            user_dir: None,
            clipboard: read_clipboard_image,
            paste_task: None,
            paste_error: None,
            sheet_list_id: 0,
            claimed_digits: None,
            wheel_lines: 0.,
        }
    }

    pub fn with_betrayal_ranks(mut self, ranks: Option<RewardRanks>) -> Self {
        self.ranks = ranks;
        self
    }

    pub fn set_betrayal_ranks(&mut self, ranks: Option<RewardRanks>, cx: &mut Context<Self>) {
        if self.ranks != ranks {
            self.ranks = ranks;
            if self.ranks.is_none() {
                self.reset_hold.clear();
            }
            self.drop_hidden_hover(cx);
            cx.notify();
        }
    }

    /// The reward under the cursor that the 1~4 keys would rank, if the sheet still shows it.
    pub fn rank_target(&self) -> Option<RankCell> {
        self.cell_hover.filter(|&cell| self.shows_rank_cell(cell))
    }

    fn shows_rank_cell(&self, cell: RankCell) -> bool {
        let tab = SheetTab::Betrayal;
        let Some(row) = sheet(tab).rows.get(cell.row) else {
            return false;
        };
        let Some(column) = row.cells.get(cell.col) else {
            return false;
        };
        self.active_tab == ActiveTab::Builtin(tab)
            && tab
                .focused_header(self.selected_filter)
                .is_none_or(|header| column.header == header)
            && self
                .visible_rows(tab)
                .0
                .into_iter()
                .any(|shown| std::ptr::eq(shown, row))
    }

    fn visible_rows(&self, tab: SheetTab) -> (Vec<&'static SheetRow>, Option<String>) {
        let mut rows = filter_tab_rows(
            tab,
            self.high_only,
            self.selected_filter,
            self.ranks.as_ref(),
        );
        let reading = retain_typed_rows(tab, &mut rows, self.selected_filter, &self.search);
        (
            rows,
            (!self.search.is_empty()).then(|| reading.label(&self.search)),
        )
    }

    pub fn set_search_input(
        &mut self,
        mode: Option<Mode>,
        quick_note: bool,
        cx: &mut Context<Self>,
    ) {
        let typing = self.input.id().is_some();
        if self.input.sync(mode, quick_note) {
            if typing {
                cx.emit(CheatSheetEvent::TextKeys(None));
            }
            cx.notify();
        }
    }

    pub fn typing(&self) -> Option<u64> {
        self.input.id()
    }

    /// 검색칸을 누른 것과 같다. 이미 받는 중이면 그 ID를 그대로 돌려준다.
    pub fn start_typing(&mut self, cx: &mut Context<Self>) -> Option<u64> {
        if self.input == widgets::SearchInput::Ready {
            self.selection_revision += 1;
            self.input = widgets::SearchInput::Typing(super::next_digit_id());
            cx.emit(CheatSheetEvent::TextKeys(self.input.id()));
            cx.notify();
        }
        self.input.id()
    }

    fn stop_typing(&mut self, cx: &mut Context<Self>) {
        if self.input.id().is_some() {
            self.input = widgets::SearchInput::Ready;
            cx.emit(CheatSheetEvent::TextKeys(None));
            cx.notify();
        }
    }

    /// 훅이 `id`번 입력에 보낸 글쇠. 끝난 입력에 늦게 온 글쇠는 버린다.
    pub fn type_key(&mut self, id: u64, key: TextKey, cx: &mut Context<Self>) {
        if self.input.id() != Some(id) {
            return;
        }
        match key {
            TextKey::Char(key) => self.search.push(key),
            TextKey::Backspace => self.search.pop(),
            TextKey::Enter | TextKey::Escape => return self.stop_typing(cx),
            TextKey::Language => return,
        }
        self.rows_changed(cx);
    }

    fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.search = TypedText::default();
        self.rows_changed(cx);
    }

    /// 커서가 창을 나가면 글쇠를 게임에 돌려준다.
    fn sync_typing(&mut self, window: &Window, cx: &mut Context<Self>) {
        let inside = window.is_window_hovered();
        if std::mem::replace(&mut self.pointer_inside, inside) && !inside {
            self.reset_hold.clear();
            self.stop_typing(cx);
        }
    }

    fn search_field(
        &self,
        text: Option<String>,
        theme: &Theme,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        widgets::typed_search(
            "cheatsheet-search",
            text,
            self.input,
            cx.listener(|view, _, _, cx| {
                view.start_typing(cx);
            }),
            cx.listener(|view, _, _, cx| {
                view.clear_search(cx);
            }),
            theme,
            scale,
        )
    }

    fn drop_hidden_hover(&mut self, cx: &mut Context<Self>) {
        if self
            .cell_hover
            .is_some_and(|cell| !self.shows_rank_cell(cell))
        {
            self.cell_hover = None;
            if self.ranked.take().is_some() {
                cx.emit(CheatSheetEvent::Hover(None));
            }
        }
    }

    fn hover_cell(&mut self, cell: RankCell, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.cell_hover = Some(cell);
        } else if self.cell_hover == Some(cell) {
            self.cell_hover = None;
        } else {
            return;
        }
        cx.notify();
    }

    fn sync_ranked(&mut self, window: &Window, cx: &mut Context<Self>) {
        let ranked = self
            .cell_hover
            .filter(|_| self.active_tab == ActiveTab::Builtin(SheetTab::Betrayal))
            .filter(|_| window.is_window_hovered());
        if self.ranked.as_ref().map(|digit| digit.target) != ranked {
            self.arm_rank_digit(ranked);
            cx.emit(CheatSheetEvent::Hover(self.rank_digit_id()));
        }
    }

    fn arm_rank_digit(&mut self, ranked: Option<RankCell>) {
        self.ranked =
            ranked.and_then(|cell| RankDigit::new(cell, &self.presets, self.preset_revision));
    }

    fn replace_user_sheets(&mut self, sheets: Vec<UserSheetEntry>) {
        self.user_sheets = sheets;
        self.sheet_list_id = super::next_digit_id();
    }

    pub fn with_user_sheets(mut self, sheets: Vec<UserSheetEntry>) -> Self {
        self.replace_user_sheets(sheets);
        self
    }

    /// 붙여넣은 그림을 저장할 폴더. 없으면 붙여넣기 버튼을 숨긴다.
    pub fn with_user_dir(mut self, dir: PathBuf) -> Self {
        self.user_dir = Some(dir);
        self
    }

    fn start_initial_sheet_scan(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.user_dir.clone() else {
            return;
        };
        let scan = cx
            .background_executor()
            .spawn(async move { scan_user_sheets(&dir) });
        self.await_initial_sheet_scan(scan, cx);
    }

    fn await_initial_sheet_scan(
        &mut self,
        scan: Task<Vec<UserSheetEntry>>,
        cx: &mut Context<Self>,
    ) {
        self.initial_sheet_scan = Some(cx.spawn(async move |view, cx| {
            let sheets = scan.await;
            let _ = view.update(cx, |view, cx| {
                if view.initial_sheet_scan.take().is_some() && !sheets.is_empty() {
                    view.replace_user_sheets(sheets);
                    cx.notify();
                }
            });
        }));
    }

    pub fn with_clipboard(mut self, read: ClipboardReader) -> Self {
        self.clipboard = read;
        self
    }

    /// 숫자 키로 고른 `index`번째 사용자 이미지를 보여 준다.
    pub fn select_user_digit(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.user_sheets.len() {
            self.select_user_sheet(index, cx);
        }
    }

    pub fn paste_error(&self) -> Option<&str> {
        self.paste_error.as_deref()
    }

    fn tab_order(&self) -> impl Iterator<Item = ActiveTab> + '_ {
        SheetTab::for_game(self.game)
            .iter()
            .map(|&tab| ActiveTab::Builtin(tab))
            .chain((0..self.user_sheets.len()).map(ActiveTab::User))
    }

    fn select(&mut self, tab: ActiveTab, cx: &mut Context<Self>) {
        match tab {
            ActiveTab::Builtin(tab) => self.select_tab(tab, cx),
            ActiveTab::User(index) => self.select_user_sheet(index, cx),
        }
    }

    fn on_tabs_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        // 한 칸은 보통 여러 줄로 오므로 한 줄 이상 모이면 한 탭만 넘기고 나머지는 버린다.
        self.wheel_lines += match event.delta {
            ScrollDelta::Lines(steps) | ScrollDelta::Pages(steps) => steps.y,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / WHEEL_LINE_PX,
        };
        let steps: isize = if self.wheel_lines >= 1. {
            -1
        } else if self.wheel_lines <= -1. {
            1
        } else {
            0
        };
        if steps != 0 {
            self.wheel_lines = 0.;
        }
        if steps == 0 {
            return;
        }
        let order: Vec<_> = self.tab_order().collect();
        let Some(current) = order.iter().position(|&tab| tab == self.active_tab) else {
            return;
        };
        let next = current
            .saturating_add_signed(steps)
            .min(order.len().saturating_sub(1));
        if next != current {
            self.select(order[next], cx);
        }
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.user_dir.clone() else {
            return;
        };
        if self.paste_task.is_some() {
            return;
        }
        self.paste_error = None;
        let selection = self.selection_revision;
        let read = self.clipboard;
        let save = cx.background_executor().spawn(async move {
            let saved = paste_user_sheet(&dir, read)?;
            Ok::<_, String>((saved, scan_user_sheets(&dir)))
        });
        self.paste_task = Some(cx.spawn(async move |view, cx| {
            let result = save.await;
            let _ = view.update(cx, |view, cx| {
                view.paste_task = None;
                match result {
                    Ok((saved, sheets)) => view.show_pasted(&saved, sheets, selection, cx),
                    Err(error) => view.paste_error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show_pasted(
        &mut self,
        saved: &Path,
        sheets: Vec<UserSheetEntry>,
        selection: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = sheets.iter().position(|sheet| sheet.path == saved) else {
            self.paste_error =
                Some("그림을 저장했지만 목록에 없습니다. 이미지 폴더를 확인하세요".into());
            return;
        };
        // 저장 직후 다시 읽은 목록이 창을 열 때의 목록보다 최신이다.
        self.initial_sheet_scan = None;
        let open_saved = self.selection_revision == selection;
        if !open_saved && let ActiveTab::User(current) = self.active_tab {
            let path = &self.user_sheets[current].path;
            if let Some(moved) = sheets.iter().position(|sheet| &sheet.path == path) {
                self.active_tab = ActiveTab::User(moved);
            } else {
                self.select_tab(self.last_builtin, cx);
            }
        }
        self.replace_user_sheets(sheets);
        if open_saved {
            self.active_tab = ActiveTab::Builtin(self.last_builtin);
            self.select_user_sheet(index, cx);
        }
    }

    fn user_digits(&self) -> Option<(u8, u64)> {
        let count = self.user_sheets.len().min(9) as u8;
        (count > 0).then_some((count, self.sheet_list_id))
    }

    fn sync_digits(&mut self, window: &Window, cx: &mut Context<Self>) {
        let wanted = if window.is_window_hovered() {
            self.user_digits()
        } else {
            None
        };
        if self.claimed_digits != wanted {
            self.claimed_digits = wanted;
            cx.emit(CheatSheetEvent::DigitKeys(wanted));
        }
    }

    pub fn active_tab(&self) -> SheetTab {
        self.last_builtin
    }

    fn clear_picture(&mut self, cx: &mut Context<Self>) {
        self.picture_task = None;
        if let Some(Ok(picture)) = self.picture.take() {
            // 갱신 중인 창은 GPUI의 창 목록에서 빠져 있으므로 갱신이 끝난 뒤 해제한다.
            cx.defer(move |cx| cx.drop_image(picture.image, None));
        }
    }

    pub fn select_tab(&mut self, tab: SheetTab, cx: &mut Context<Self>) {
        if self.active_tab != ActiveTab::Builtin(tab)
            && SheetTab::for_game(self.game).contains(&tab)
        {
            self.active_tab = ActiveTab::Builtin(tab);
            self.last_builtin = tab;
            self.reset_hold.clear();
            self.clear_picture(cx);
            self.selected_filter = None;
            self.stop_typing(cx);
            self.clear_search(cx);
            self.paste_error = None;
            cx.notify();
        }
    }

    fn select_user_sheet(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = ActiveTab::User(index);
        if self.active_tab == tab
            && self.picture.as_ref().is_none_or(|result| {
                result
                    .as_ref()
                    .is_ok_and(|picture| picture.width != 0 && picture.height != 0)
            })
        {
            return;
        }
        self.active_tab = tab;
        self.reset_hold.clear();
        self.clear_picture(cx);
        self.stop_typing(cx);
        self.clear_search(cx);
        self.paste_error = None;

        let path = self.user_sheets[index].path.clone();
        let decode = cx.background_executor().spawn(async move {
            let picture = load_picture(&path, "사용자 시트 이미지", Some(user_sheet_limits()));
            (path, picture)
        });
        self.picture_task = Some(cx.spawn(async move |view, cx| {
            let (path, picture) = decode.await;
            let _ = view.update(cx, |view, cx| {
                if let ActiveTab::User(index) = view.active_tab
                    && view.user_sheets[index].path == path
                {
                    view.picture = Some(picture);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn user_sheet_body(
        &self,
        index: usize,
        window: &Window,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Div {
        let scale = window.scale_factor();
        let border = theme::border_width(scale);
        let padding = theme.px(14., scale);
        let gutter = theme::px(4., scale);
        let content_w =
            f32::from(window.viewport_size().width - (border + padding) * 2. - gutter).max(0.);
        let content = match &self.picture {
            Some(Ok(picture)) if picture.width != 0 && picture.height != 0 => {
                let natural_w = (picture.width as f32 / scale).max(1.);
                let draw_w = content_w.min(natural_w);
                let draw_h = draw_w * (picture.height as f32 / picture.width as f32);
                div().child(
                    img(Arc::clone(&picture.image))
                        .w(px(draw_w))
                        .h(px(draw_h))
                        .debug_selector(|| "cheatsheet-user-image".into()),
                )
            }
            Some(result) => {
                let list = self.sheet_list_id;
                let message = result.as_ref().err().map_or_else(
                    || "사용자 시트 이미지 해석 실패".to_owned(),
                    ToString::to_string,
                );
                div()
                    .text_color(theme.colors.danger_text)
                    .debug_selector(|| "cheatsheet-user-error".into())
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(theme.px(8., scale))
                    .child(div().debug_selector(|| message.clone()).child(message))
                    .child(
                        widgets::button(action::RELOAD, ButtonKind::Normal, theme, scale)
                            .debug_selector(|| "cheatsheet-user-retry".into())
                            .pressable(
                                ("cheatsheet-user-retry", index),
                                true,
                                cx.listener(move |view, _, _, cx| {
                                    if view.sheet_list_id == list
                                        && view.active_tab == ActiveTab::User(index)
                                    {
                                        view.select_user_sheet(index, cx);
                                    }
                                }),
                            ),
                    )
            }
            None => div()
                .text_color(theme.colors.muted_text)
                .debug_selector(|| "cheatsheet-user-loading".into())
                .child("이미지 불러오는 중…"),
        };
        let filename = self.user_sheets[index]
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(padding)
            .py(theme.px(10., scale))
            .gap(theme.px(8., scale))
            .child(
                div()
                    .flex_shrink_0()
                    .truncate()
                    .text_color(theme.colors.muted_text)
                    .debug_selector({
                        let filename = filename.clone();
                        move || format!("cheatsheet-user-file:{filename}")
                    })
                    .child(filename),
            )
            .child(
                widgets::scroll_area_in_gutter(
                    div()
                        .id(("cheat-sheet-user-scroll", index))
                        .flex_1()
                        .pr(gutter)
                        .child(content),
                    &self.scroll,
                    "cheatsheet",
                    scale,
                )
                .flex_1(),
            )
    }

    fn rows_changed(&mut self, cx: &mut Context<Self>) {
        self.selection_revision += 1;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }
}

impl EventEmitter<CheatSheetEvent> for CheatSheetView {}

pub(crate) fn clipboard_image_hint(theme: &Theme, scale: f32, compact: bool) -> Div {
    const CAPTURE_KEYS: &str = "Win+Shift+S";
    let (reason, recovery) = if compact {
        ("그림 없음", "캡처")
    } else {
        NO_CLIPBOARD_IMAGE
            .split_once(CAPTURE_KEYS)
            .unwrap_or((NO_CLIPBOARD_IMAGE, ""))
    };
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(theme.px(4., scale))
        .child(div().min_w_0().truncate().child(reason.trim_end()))
        .child(widgets::key_combo(CAPTURE_KEYS, theme, scale))
        .child(div().min_w_0().truncate().child(recovery))
}

fn user_sheet_hint(count: usize, theme: &Theme, scale: f32) -> Div {
    let keys = format!("1~{}", count.min(9));
    let pairs: [(&[HintInput<'_>], _); 2] = [
        (&[HintInput::Key(&keys)], "고르기"),
        (&[HintInput::Mouse(MousePart::Wheel)], "탭 줄에서 넘기기"),
    ];
    let from = usize::from(count < 2);
    widgets::input_hint(None, &pairs[from..], theme, scale)
}

pub fn rank_color(rank: RewardRank, theme: &Theme) -> Rgba {
    match rank {
        RewardRank::First => theme.colors.text,
        RewardRank::Second => theme.colors.warning_text,
        RewardRank::Third => theme.colors.info_text,
        RewardRank::Avoid => theme.colors.danger_text,
    }
}

struct SheetTooltip(SharedString);

impl Render for SheetTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::CheatSheet);
        let text = keep_all(&self.0);
        let mut style = window.text_style();
        style.font_family = theme.font_family.clone();
        let text_width = window
            .text_system()
            .shape_line(
                text.clone(),
                theme.px(theme::TEXT_SUB, scale),
                &[style.to_run(text.len())],
                None,
            )
            .width;
        let max_width = theme.px(320., scale);
        let wraps = text_width > max_width - theme.px(theme::PADDING * 2., scale);
        // 툴팁은 루트 뷰 바깥 레이어에서 그려지므로 글꼴을 직접 지정한다.
        widgets::panel(theme, scale)
            .font(theme.font())
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(theme.colors.text)
            .debug_selector({
                let full = self.0.clone();
                move || format!("cheatsheet-tooltip:{full}")
            })
            .map(|panel| {
                if wraps {
                    panel.w(max_width)
                } else {
                    panel.whitespace_nowrap()
                }
            })
            .child(text)
    }
}

fn cell_value(
    tab: SheetTab,
    name: &'static str,
    cell: &SheetColumn,
    rank: Option<RewardRank>,
    theme: &Theme,
    scale: f32,
) -> Div {
    let header = cell.header;
    let color = match (rank, tab, cell.highlight) {
        (Some(rank), _, _) => rank_color(rank, theme),
        (None, SheetTab::Betrayal, _) => theme.colors.muted_text,
        (None, _, Highlight::Muted) => theme.colors.danger_text,
        (None, _, Highlight::High | Highlight::Normal) => theme.colors.muted_text,
    };
    div()
        .debug_selector(move || format!("cheatsheet-cell-{name}-{header}"))
        .flex()
        .items_start()
        .flex_1()
        .min_w_0()
        .gap(theme.px(4., scale))
        .text_color(color)
        .when_some(rank, |value, rank| {
            let shape = widgets::rank_icon_shape_name(rank);
            value
                .when(rank.is_recommended(), |value| {
                    value.font_weight(FontWeight::BOLD)
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .pt(theme.px(3., scale))
                        .debug_selector(move || {
                            format!("cheatsheet-rank-{name}-{header}-{}", rank.number())
                        })
                        .child(
                            widgets::rank_icon(rank, theme.px(11., scale), color).debug_selector(
                                move || format!("cheatsheet-rank-shape-{name}-{header}-{shape}"),
                            ),
                        ),
                )
        })
        .child(
            div()
                .min_w_0()
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .child(keep_all(cell.text)),
        )
}

struct RankTarget<'a> {
    row: usize,
    revision: u64,
    hovered: Option<RankCell>,
    cx: &'a Context<'a, CheatSheetView>,
}

/// 한 표의 모든 줄이 같이 쓰는 모양.
struct SheetStyle<'a> {
    tab: SheetTab,
    matrix: bool,
    focus: Option<&'a str>,
    ranks: Option<&'a RewardRanks>,
    name_width: gpui::Pixels,
    theme: &'a Theme,
    scale: f32,
}

fn sheet_row(style: &SheetStyle<'_>, row: &SheetRow, target: Option<RankTarget<'_>>) -> Div {
    let &SheetStyle {
        tab,
        matrix,
        focus,
        ranks,
        name_width,
        theme,
        scale,
    } = style;
    let name = row.name;
    let cell_element = |col: usize, cell: &SheetColumn| -> AnyElement {
        let value = cell_value(
            tab,
            name,
            cell,
            cell_rank(tab, ranks, row, cell),
            theme,
            scale,
        );
        let Some(target) = &target else {
            return value.into_any_element();
        };
        let revision = target.revision;
        let rank_cell = RankCell {
            row: target.row,
            col,
        };
        value
            .when(target.hovered == Some(rank_cell), |value| {
                value.bg(theme.colors.fill_strong)
            })
            .id(("cheatsheet-rank-cell", target.row * 8 + col))
            .on_hover(target.cx.listener(move |view, hovered: &bool, _, cx| {
                view.hover_cell(rank_cell, *hovered, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                target.cx.listener(move |_, _, _, cx| {
                    cx.emit(CheatSheetEvent::ClearRank {
                        cell: rank_cell,
                        revision,
                    });
                }),
            )
            .into_any_element()
    };
    let cells = || {
        row.cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| focus.is_none_or(|header| cell.header == header))
    };
    div()
        .flex()
        .items_start()
        .gap(theme.px(10., scale))
        .min_h(theme.px(34., scale))
        .py(theme.px(8., scale))
        .border_b(theme::border_width(scale))
        .border_color(theme.colors.line)
        .child(
            div()
                .w(name_width)
                .flex_shrink_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .debug_selector(move || format!("cheat-sheet-row-{name}"))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.colors.text)
                        .child(keep_all(name)),
                )
                .when(!row.subtitle.is_empty(), |col| {
                    col.child(
                        div()
                            .text_size(theme.px(theme::TEXT_SUB, scale))
                            .text_color(theme.colors.muted_text)
                            .child(keep_all(row.subtitle)),
                    )
                }),
        )
        .when(matrix, |r| {
            r.children(cells().map(|(col, cell)| cell_element(col, cell)))
        })
        .when(!matrix, |r| {
            r.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(theme.px(4., scale))
                    .children(cells().map(|(col, cell)| {
                        div()
                            .flex()
                            .items_start()
                            .gap(theme.px(10., scale))
                            .child(
                                div()
                                    .w(theme.px(90., scale))
                                    .flex_shrink_0()
                                    .text_size(theme.px(theme::TEXT_SUB, scale))
                                    .text_color(theme.colors.muted_text)
                                    .child(keep_all(cell.header)),
                            )
                            .child(cell_element(col, cell))
                    })),
            )
        })
}

fn legend_mark(
    rank: RewardRank,
    label: &'static str,
    color: Rgba,
    theme: &Theme,
    scale: f32,
) -> Div {
    let shape = widgets::rank_icon_shape_name(rank);
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(theme.px(4., scale))
        .whitespace_nowrap()
        .debug_selector(move || format!("cheatsheet-legend-{label}:{shape}"))
        .child(widgets::rank_icon(rank, theme.px(11., scale), color))
        .child(div().text_color(color).child(label))
}

impl Render for CheatSheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Leaving the window refreshes it, so this also releases the rank keys then. A filter
        // or tab change can hide the hovered reward without a hover-out event.
        self.drop_hidden_hover(cx);
        self.sync_ranked(window, cx);
        self.sync_digits(window, cx);
        self.sync_typing(window, cx);
        if self.reset_hold.is_animating(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::CheatSheet);
        let tab = self.active_tab();
        let pasting = self.paste_task.is_some();
        let tabs = div()
            .id("cheat-sheet-tabs")
            .on_scroll(cx.listener(|view, event: &ScrollEvent, _, cx| {
                view.on_tabs_wheel(event, cx);
            }))
            .flex()
            .flex_1()
            .min_w_0()
            .when(self.user_sheets.is_empty(), |tabs| tabs.justify_end())
            .items_center()
            .gap(theme.px(2., scale))
            .ml(theme.px(4., scale))
            .children(SheetTab::for_game(self.game).iter().copied().map(|choice| {
                let label = choice.label();
                widgets::ledger_tab(
                    label,
                    self.active_tab == ActiveTab::Builtin(choice),
                    true,
                    theme,
                    scale,
                )
                .debug_selector(move || format!("cheat-sheet-tab-{label}"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .pressable(
                    label,
                    true,
                    cx.listener(move |view, _, _, cx| {
                        view.select_tab(choice, cx);
                    }),
                )
            }))
            .children(self.user_sheets.iter().enumerate().map(|(index, sheet)| {
                let list = self.sheet_list_id;
                widgets::ledger_tab(
                    sheet.name.clone(),
                    self.active_tab == ActiveTab::User(index),
                    true,
                    theme,
                    scale,
                )
                .flex_shrink(1.)
                .min_w(theme.px(34., scale))
                .max_w(theme.px(160., scale))
                .debug_selector(move || format!("cheat-sheet-user-tab-{index}"))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // 시트가 많으면 이름 끝의 번호부터 잘린다.
                .pressable(
                    Arc::<Path>::from(sheet.path.as_path()),
                    true,
                    cx.listener(move |view, _, _, cx| {
                        if view.sheet_list_id == list {
                            view.select_user_sheet(index, cx);
                        }
                    }),
                )
                .tooltip({
                    let name = SharedString::from(sheet.name.clone());
                    move |_, cx| cx.new(|_| SheetTooltip(name.clone())).into()
                })
            }));
        let open_tab = self
            .tab_order()
            .position(|tab| tab == self.active_tab)
            .unwrap_or(0);
        let tabs = widgets::tab_strip(tabs, &self.tabs_scroll, open_tab);
        let paste = self.user_dir.is_some().then(|| {
            widgets::button(
                if pasting {
                    "붙이는 중…"
                } else {
                    "+ 붙여넣기"
                },
                ButtonKind::Normal.enabled(!pasting),
                theme,
                scale,
            )
            .debug_selector(|| "cheat-sheet-paste".into())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .pressable(
                "cheat-sheet-paste",
                !pasting,
                cx.listener(|view, _, _, cx| view.paste(cx)),
            )
        });
        let start = cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
            let scale = window.scale_factor();
            view.title_press = Some(TitlePress {
                grab: PhysicalPoint {
                    x: (f32::from(event.position.x) * scale).round() as i32,
                    y: (f32::from(event.position.y) * scale).round() as i32,
                },
                releases: view.primary_releases(),
            });
            cx.emit(CheatSheetEvent::DragStart);
        });
        let release = cx.listener(Self::release_title);
        let release_out = cx.listener(Self::release_title);
        let view = cx.weak_entity();
        let close = widgets::OverlayTitleBar::new(
            feature::CHEAT_SHEETS,
            widgets::CloseAction::new(
                "cheat-sheet-close",
                cx.listener(|_, _, _, cx| cx.emit(CheatSheetEvent::Close)),
            ),
        )
        .draggable(move |bar| {
            bar.on_mouse_down(MouseButton::Left, start)
                .on_mouse_up(MouseButton::Left, release)
                .on_mouse_up_out(MouseButton::Left, release_out)
                .child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, cx| {
                                if phase == gpui::DispatchPhase::Capture {
                                    let _ = view.update(cx, |view, _| {
                                        if view.primary_releases().is_none() {
                                            view.title_press = None;
                                        }
                                    });
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
        })
        .middle(tabs)
        .trailing(div().flex_shrink_0().children(paste));
        // 기본값 복원 버튼과 데이터 버전을 제외하고도 캡처 키 세 개가 들어가도록 한다.
        let compact = window.viewport_size().width < theme.px(690., scale);
        let paste_footer = |hint| {
            let message = self.paste_error.clone().map(|error| OverlayMessage {
                level: NoticeLevel::Error,
                text: error.into(),
            });
            match message {
                Some(error) if error.text.as_ref() == NO_CLIPBOARD_IMAGE => {
                    widgets::footer_message(
                        error,
                        clipboard_image_hint(theme, scale, compact),
                        theme,
                        scale,
                    )
                }
                _ => widgets::footer_line(message, hint, theme, scale),
            }
        };
        if let ActiveTab::User(index) = self.active_tab {
            let footer = widgets::OverlayFooter::row(theme, scale, |footer| {
                footer
                    .px(theme.px(14., scale))
                    .debug_selector(|| "cheatsheet-user-footer".into())
                    .child(paste_footer(
                        user_sheet_hint(self.user_sheets.len(), theme, scale)
                            .debug_selector(|| "cheatsheet-user-hint".into()),
                    ))
            });
            return widgets::overlay_panel(
                close,
                widgets::OverlayBody::Fixed(self.user_sheet_body(index, window, theme, cx)),
                Some(footer),
                theme,
                scale,
            )
            .size_full();
        }
        let sheet = sheet(tab);
        let focus = tab.focused_header(self.selected_filter);
        let mut matrix_headers = sheet.matrix_headers();
        if let (Some(headers), Some(selected)) = (&mut matrix_headers, focus) {
            headers.retain(|&header| header == selected);
        }
        let matrix = matrix_headers.is_some();
        let name_width = theme.px(
            if tab == SheetTab::Betrayal {
                106.
            } else {
                124.
            },
            scale,
        );
        let filters = std::iter::once((None, "전체", "cheatsheet-filter-all".to_owned())).chain(
            quick_filters(tab)
                .iter()
                .enumerate()
                .map(|(idx, &label)| (Some(label), label, format!("cheatsheet-filter-{idx}"))),
        );
        let betrayal = tab == SheetTab::Betrayal;
        let trials = tab == SheetTab::AscendancyTrials;
        let high_label = if trials {
            "중요 항목만"
        } else {
            "추천만"
        };
        let ranks = self.ranks.as_ref().filter(|_| betrayal);
        let (rows, search_label) = self.visible_rows(tab);
        let customized = betrayal && self.ranks.is_some();
        let revision = self.preset_revision;
        let hovered = self.cell_hover;
        let cx_ref: &Context<Self> = cx;
        let summary = sheet.summary;
        let info_button = div()
            .id("cheatsheet-info")
            .debug_selector(|| "cheatsheet-info".into())
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(theme.px(22., scale))
            .rounded(theme.radius(theme::Radius::Control, scale))
            .cursor_pointer()
            .hover(|style| style.bg(theme.colors.fill_strong))
            .tooltip(move |_, cx| cx.new(|_| SheetTooltip(summary.into())).into())
            .child(widgets::notice_icon(
                NoticeLevel::Info,
                theme.px(14., scale),
                theme,
            ));
        let top = div()
            .flex()
            .flex_col()
            .gap(theme.px(8., scale))
            .when(
                betrayal && self.game == Game::Poe1 && self.presets.len() >= 2,
                |col| {
                    col.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .flex_wrap()
                            .gap(theme.px(4., scale))
                            .children(self.presets.iter().map(|chip| {
                                let id = chip.id.clone();
                                let active = chip.active;
                                let selector = format!("betrayal-preset-{id}");
                                widgets::filter_chip(
                                    chip.name.clone(),
                                    widgets::ChipState::on(active),
                                    true,
                                    widgets::Surface::Overlay,
                                    theme,
                                    scale,
                                )
                                .pressable(
                                    selector.clone(),
                                    true,
                                    cx.listener(move |_, _, _, cx| {
                                        if !active {
                                            cx.emit(CheatSheetEvent::SelectPreset(id.clone()));
                                        }
                                    }),
                                )
                                .debug_selector(move || selector)
                            })),
                    )
                },
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(
                        self.search_field(search_label, theme, scale, cx)
                            .flex_wrap(),
                    )
                    .child(info_button),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .debug_selector(move || format!("cheatsheet-filter:{high_label}"))
                    .child(
                        widgets::filter_chip(
                            high_label,
                            widgets::ChipState::on(self.high_only),
                            true,
                            widgets::Surface::Overlay,
                            theme,
                            scale,
                        )
                        .debug_selector(|| "cheatsheet-filter-high".into())
                        .pressable(
                            "cheatsheet-filter-high",
                            true,
                            cx.listener(|view, _, _, cx| {
                                view.high_only = !view.high_only;
                                view.rows_changed(cx);
                            }),
                        ),
                    )
                    .child(
                        widgets::joined_group(widgets::Surface::Overlay, theme, scale)
                            .debug_selector(|| "cheatsheet-filter-group".into())
                            .children(filters.map(|(filter, label, selector)| {
                                widgets::joined_cell(
                                    label,
                                    self.selected_filter == filter,
                                    true,
                                    widgets::Surface::Overlay,
                                    theme,
                                    scale,
                                )
                                .pressable(
                                    selector.clone(),
                                    true,
                                    cx.listener(move |view, _, _, cx| {
                                        if view.selected_filter != filter {
                                            view.selected_filter = filter;
                                            view.rows_changed(cx);
                                        }
                                    }),
                                )
                                .debug_selector(move || selector)
                            })),
                    ),
            )
            .when_some(matrix_headers, |body, headers| {
                body.child(
                    div()
                        .debug_selector(|| "cheatsheet-matrix-header".into())
                        .flex()
                        .flex_shrink_0()
                        .items_start()
                        .gap(theme.px(10., scale))
                        .pr(theme.px(4., scale))
                        .pb(theme.px(5., scale))
                        .border_b(theme::border_width(scale))
                        .border_color(theme.colors.line_strong)
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.colors.muted_text)
                        .child(div().w(name_width).flex_shrink_0().child(
                            if tab == SheetTab::Betrayal {
                                "구성원"
                            } else {
                                "항목"
                            },
                        ))
                        .children(headers.into_iter().map(|header| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .debug_selector(move || format!("cheatsheet-column-{header}"))
                                .child(header)
                        })),
                )
            });
        let style = SheetStyle {
            tab,
            matrix,
            focus,
            ranks,
            name_width,
            theme,
            scale,
        };
        let list = div()
            .id(("cheat-sheet-scroll", tab as usize))
            .flex_1()
            .pr(theme::px(4., scale))
            .when(rows.is_empty(), |list| {
                let hint = if !self.search.is_blank() {
                    "검색 결과가 없습니다. 검색어나 필터를 바꾸세요."
                } else if self.high_only && trials {
                    "중요 항목이 없습니다. ‘중요 항목만’을 끄세요."
                } else if self.high_only {
                    "추천 항목이 없습니다. ‘추천만’을 끄세요."
                } else {
                    "필터 결과가 없습니다"
                };
                list.child(widgets::empty_state(hint, theme, scale))
            })
            .children(rows.into_iter().map(|row| {
                let target = betrayal
                    .then(|| sheet.rows.iter().position(|r| std::ptr::eq(r, row)))
                    .flatten()
                    .map(|row| RankTarget {
                        row,
                        revision,
                        hovered,
                        cx: cx_ref,
                    });
                sheet_row(&style, row, target)
            }));
        let body = widgets::OverlayBody::Scroll(
            widgets::OverlayScroll::new(
                list,
                &self.scroll,
                "cheatsheet",
                widgets::OverlayScrollbar::InGutter,
            )
            .top(top)
            .padding(14., 10., 10.)
            .gap(8.),
        );
        let has_muted = !betrayal
            && sheet.rows.iter().any(|row| {
                row.cells
                    .iter()
                    .any(|cell| cell.highlight == Highlight::Muted)
            });
        let reset_button = customized.then(|| {
            let base = widgets::button("", ButtonKind::Danger, theme, scale);
            self.reset_hold.button(
                base,
                HoldButton {
                    target: (),
                    label: action::RESTORE_DEFAULTS.into(),
                    id: "cheatsheet-rank-reset".into(),
                    selector: "cheatsheet-rank-reset".into(),
                    fill_selector: "cheatsheet-rank-reset-fill".into(),
                    generation: revision,
                    enabled: true,
                },
                Self::RESET_HOLD,
                theme,
                scale,
                cx_ref,
            )
        });
        let legend = div()
            .flex()
            .items_center()
            .gap(theme.px(10., scale))
            .when(!betrayal, |legend| {
                legend
                    .child(legend_mark(
                        RewardRank::First,
                        if trials { "중요" } else { "우선 배치" },
                        theme.colors.text,
                        theme,
                        scale,
                    ))
                    .when(has_muted, |legend| {
                        legend.child(legend_mark(
                            RewardRank::Avoid,
                            RewardRank::Avoid.label(),
                            theme.colors.danger_text,
                            theme,
                            scale,
                        ))
                    })
            })
            .when(betrayal, |legend| {
                legend
                    .child(widgets::input_hint(Some("커서를 둔 칸"), &[], theme, scale))
                    .children(RewardRank::ALL.into_iter().zip(["1", "2", "3", "4"]).map(
                        |(rank, key)| {
                            let mark = legend_mark(
                                rank,
                                rank.label(),
                                rank_color(rank, theme),
                                theme,
                                scale,
                            );
                            widgets::hint_pair(&[HintInput::Key(key)], mark, theme, scale)
                        },
                    ))
                    .child(
                        widgets::hint_pair(
                            &[HintInput::Mouse(MousePart::Right)],
                            "해제",
                            theme,
                            scale,
                        )
                        .debug_selector(|| "cheatsheet-rank-hint".into()),
                    )
            });
        let footer = widgets::OverlayFooter::row(theme, scale, |footer| {
            footer
                .px(theme.px(14., scale))
                .gap(theme.px(10., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .text_color(theme.colors.muted_text)
                .debug_selector(|| "cheatsheet-legend".into())
                .child(paste_footer(legend))
                .children(reset_button)
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .debug_selector(move || format!("cheatsheet-data-{}", sheet.data_version))
                        .child(format!("데이터 {}", sheet.data_version)),
                )
        });
        widgets::overlay_panel(close, body, Some(footer), theme, scale)
            .size_full()
            .child(widgets::hold_tracker(Self::RESET_HOLD, cx))
    }
}

pub(crate) struct CheatSheetWindow {
    window: OverlayWindow<CheatSheetView>,
    rank_hover: Option<u64>,
    _subscription: Subscription,
    pub(crate) generation: u64,
    placement: TransientPlacement,
    position: SheetPosition,
    pub(crate) digits: Option<(u8, u64)>,
    pub(crate) text: Option<u64>,
}

#[derive(Default)]
struct SheetPosition {
    dragging: bool,
    offset: Option<PhysicalPoint>,
}

impl SheetPosition {
    fn rect(&self, client: PhysicalRect, font_size: u8) -> PhysicalRect {
        let centered = cheat_sheet_rect(client, font_size);
        let Some(offset) = self.offset else {
            return centered;
        };
        clamp_into(
            PhysicalRect {
                x: client.x.saturating_add(offset.x),
                y: client.y.saturating_add(offset.y),
                ..centered
            },
            client,
        )
    }

    fn poll_title(
        &mut self,
        client: PhysicalRect,
        font_size: u8,
        press: Option<TitlePress>,
        cursor: Option<PhysicalPoint>,
        down: bool,
    ) {
        let Some(press) = press.filter(|_| down) else {
            self.dragging = false;
            return;
        };
        if let Some(cursor) = cursor {
            let current = self.rect(client, font_size);
            if press.releases.is_none() && !current.contains(cursor) {
                self.dragging = false;
                return;
            }
            let moved = clamp_into(
                PhysicalRect {
                    x: cursor.x.saturating_sub(press.grab.x),
                    y: cursor.y.saturating_sub(press.grab.y),
                    ..current
                },
                client,
            );
            if moved != current {
                self.offset = Some(PhysicalPoint {
                    x: moved.x.saturating_sub(client.x),
                    y: moved.y.saturating_sub(client.y),
                });
            }
        }
    }
}

fn cheat_sheet_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    let width = (760 * u32::from(font_size)).div_ceil(14).min(client.width);
    let height = (540 * u32::from(font_size)).div_ceil(14).min(client.height);
    PhysicalRect {
        x: client.x.saturating_add_unsigned((client.width - width) / 2),
        y: client
            .y
            .saturating_add_unsigned((client.height - height) / 2),
        width,
        height,
    }
}

impl CheatSheetWindow {
    pub(crate) fn surface(&self) -> Option<Surface> {
        Some(Surface {
            digits: self.digit_keys(),
            text: self.text_claim().map(TextTarget::CheatSheet),
            ..self.window.surface()?
        })
    }

    pub async fn open(
        cx: &mut AsyncApp,
        mut view: CheatSheetView,
        client: PhysicalRect,
        scale: f32,
        generation: u64,
        mut on_event: impl FnMut(WindowId, CheatSheetEvent) + 'static,
    ) -> anyhow::Result<Self> {
        let (opened, subscription, _) = open_subscribed(
            cx,
            OverlayKind::CheatSheet,
            SurfaceKind::CheatSheet,
            scale,
            move |font| cheat_sheet_rect(client, font),
            move |cx| {
                view.start_initial_sheet_scan(cx);
                view
            },
            move |id, event: &CheatSheetEvent| on_event(id, event.clone()),
        )
        .await?;
        Ok(Self {
            window: opened,
            rank_hover: None,
            _subscription: subscription,
            generation,
            placement: TransientPlacement::Hidden,
            position: SheetPosition::default(),
            digits: None,
            text: None,
        })
    }

    #[cfg(all(test, windows))]
    pub(crate) fn test_open(app: &mut gpui::TestAppContext, hwnd: exile_platform::Hwnd) -> Self {
        Self {
            window: OverlayWindow::test_window(
                app,
                WindowTheme::Overlay(OverlayKind::CheatSheet),
                CheatSheetView::new(Game::Poe1, SheetTab::Betrayal),
            )
            .with_test_hwnd(hwnd),
            rank_hover: None,
            _subscription: Subscription::new(|| {}),
            generation: 0,
            placement: TransientPlacement::Hidden,
            position: SheetPosition::default(),
            digits: None,
            text: None,
        }
    }

    pub fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub(crate) fn resolve_rank_digit(
        &self,
        cx: &gpui::App,
        id: u64,
        preset: &str,
        revision: u64,
    ) -> Option<RankCell> {
        if self.rank_hover != Some(id) || self.placement.rect().is_none() {
            return None;
        }
        self.window
            .handle()
            .read_with(cx, |view, _| view.resolve_rank_digit(id, preset, revision))
            .ok()
            .flatten()
    }

    pub(crate) fn hover_rank(&mut self, cx: &mut AsyncApp, id: Option<u64>) {
        self.rank_hover = id.filter(|&id| {
            self.window
                .handle()
                .read_with(&*cx, |view, _| view.rank_digit_id() == Some(id))
                .unwrap_or(false)
        });
    }

    pub(crate) fn set_betrayal_presets(
        &mut self,
        cx: &mut AsyncApp,
        presets: Vec<crate::presets::PresetChip>,
        revision: u64,
        ranks: Option<RewardRanks>,
    ) {
        let switched = self
            .window
            .handle()
            .update(cx, |view, _, cx| {
                let switched = view.set_betrayal_presets(presets, revision);
                view.set_betrayal_ranks(ranks, cx);
                cx.notify();
                switched
            })
            .unwrap_or(true);
        if switched {
            self.rank_hover = None;
        }
    }

    pub fn active_tab(&self, cx: &mut AsyncApp) -> Option<SheetTab> {
        self.window
            .handle()
            .update(cx, |view, _, _| view.active_tab())
            .ok()
    }

    /// `tab`으로 옮긴다. 이미 그 탭을 보이는 중이면 false.
    pub(crate) fn show_tab(&self, cx: &mut AsyncApp, tab: SheetTab) -> bool {
        self.window
            .handle()
            .update(cx, |view, _, cx| {
                let moved = view.active_tab != ActiveTab::Builtin(tab);
                view.select_tab(tab, cx);
                moved
            })
            .unwrap_or(false)
    }

    /// 뷰가 요청한 키는 보관하되 실제 위치가 확인된 동안만 훅에 게시한다.
    pub(crate) fn digit_keys(&self) -> Option<Digits> {
        self.placement.rect()?;
        let (count, target) = match self.rank_hover {
            Some(id) => {
                let images = self.digits.map_or(0, |(count, _)| count);
                (
                    images.max(RewardRank::ALL.len() as u8),
                    DigitTarget::Rank(id),
                )
            }
            None => {
                let (count, id) = self.digits?;
                (count, DigitTarget::CheatSheet(id))
            }
        };
        Some(Digits {
            keys: DigitRow::first(count),
            target,
            needs_cursor: true,
        })
    }

    /// 숫자 키처럼 실제 위치가 확인된 동안만 훅에 게시한다.
    fn text_claim(&self) -> Option<u64> {
        self.placement.rect()?;
        self.text
    }

    pub fn type_key(&self, cx: &mut AsyncApp, id: u64, key: TextKey) {
        let _ = self
            .window
            .handle()
            .update(cx, |view, _, cx| view.type_key(id, key, cx));
    }

    pub fn select_user_digit(&self, cx: &mut AsyncApp, list: u64, index: usize) {
        let Some(keys) = self.digit_keys() else {
            return;
        };
        if keys.target != DigitTarget::CheatSheet(list)
            || !u8::try_from(index + 1).is_ok_and(|row| keys.keys.contains(row))
        {
            return;
        }
        let _ = self.window.handle().update(cx, |view, _, cx| {
            if view.sheet_list_id == list {
                view.select_user_digit(index, cx);
            }
        });
    }

    pub(crate) fn start_drag(&mut self) {
        self.position.dragging = self.placement.rect().is_some();
    }

    pub(crate) fn dragging(&self) -> bool {
        self.position.dragging
    }

    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        mode: Option<Mode>,
        quick_note: bool,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let cursor = self
            .dragging()
            .then(exile_platform::mouse_pos::cursor_physical)
            .flatten();
        let down = self.dragging() && exile_platform::mouse_pos::primary_button_down();
        let press = self
            .window
            .handle()
            .update(cx, |view, _, cx| {
                view.set_search_input(mode, quick_note, cx);
                view.title_press
                    .filter(|press| press.releases == view.primary_releases())
            })
            .ok()
            .flatten();
        if self.dragging() {
            self.position
                .poll_title(client, font_size, press, cursor, down);
        }
        let rect = self.position.rect(client, font_size);
        self.placement
            .place_in_foreground(self.window.hwnd(), rect, foreground)
    }

    pub fn close(mut self, cx: &mut AsyncApp) {
        self.placement.hide(self.window.hwnd());
        self.window.close(cx);
    }
}

#[test]
fn each_betrayal_reward_arms_its_own_digit_id() {
    let mut view = CheatSheetView::new(Game::Poe1, SheetTab::Betrayal).with_presets(
        vec![crate::presets::PresetChip {
            id: "a".into(),
            name: "a".into(),
            active: true,
        }],
        0,
    );
    let mut last = None;
    for cell in [RankCell { row: 2, col: 2 }, RankCell { row: 0, col: 0 }] {
        view.cell_hover = Some(cell);
        view.arm_rank_digit(Some(cell));
        let id = view.rank_digit_id().unwrap();
        assert_ne!(last, Some(id));
        assert_eq!(view.resolve_rank_digit(id, "a", 0), Some(cell));
        last = Some(id);
    }
    assert_eq!(RankCell { row: 999, col: 0 }.key(), None);
}

#[test]
fn delayed_rank_digit_cannot_follow_a_betrayal_preset_switch() {
    let chip = |id: &str| crate::presets::PresetChip {
        id: id.into(),
        name: id.into(),
        active: true,
    };
    let mut view =
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal).with_presets(vec![chip("a")], 0);
    let cell = RankCell { row: 0, col: 0 };
    view.cell_hover = Some(cell);
    view.arm_rank_digit(Some(cell));
    let digit = view.rank_digit_id().unwrap();
    assert_eq!(view.resolve_rank_digit(digit, "a", 0), Some(cell));
    assert_eq!(view.resolve_rank_digit(digit, "a", 2), None);
    assert_eq!(view.resolve_rank_digit(digit, "b", 0), None);
    assert!(view.set_betrayal_presets(vec![chip("b")], 1));
    view.cell_hover = Some(cell);
    view.arm_rank_digit(Some(cell));
    assert_eq!(view.resolve_rank_digit(digit, "b", 1), None);
    assert_eq!(
        view.resolve_rank_digit(view.rank_digit_id().unwrap(), "b", 1),
        Some(cell)
    );
}

#[test]
fn switching_betrayal_presets_releases_queued_digit_target() {
    let chip = |id: &str| crate::presets::PresetChip {
        id: id.into(),
        name: id.into(),
        active: true,
    };
    let mut view =
        CheatSheetView::new(Game::Poe1, SheetTab::Betrayal).with_presets(vec![chip("a")], 0);
    let cell = RankCell { row: 0, col: 0 };
    view.cell_hover = Some(cell);
    view.arm_rank_digit(Some(cell));
    let queued = view.rank_digit_id().unwrap();
    assert!(view.set_betrayal_presets(vec![chip("b")], 1));
    assert_eq!(view.ranked, None);
    assert_eq!(view.resolve_rank_digit(queued, "b", 1), None);
    assert_eq!(view.rank_target(), Some(cell));
}

#[cfg(test)]
mod tests;
