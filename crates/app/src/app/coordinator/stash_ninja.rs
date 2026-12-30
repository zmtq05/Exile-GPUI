//! 창고 시세 오버레이를 여닫고, 커서·숫자키를 받아 다시 그린다.

use super::{Coordinator, overlays::overlay_open_failed};
use crate::{
    app::{MenuInput, StashInput},
    copy::{feature, notice},
    poe_ninja,
    save_queue::SaveTarget,
    session::{NoticeLevel, UiNotice},
    stash_ninja::{self as sn, Frame, OpenTab},
    ui::{stash_ninja::StashNinjaWindow, theme},
};
use exile_core::input::scene::{DigitRow, DigitTarget, Digits, Surface};
use exile_core::{
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect},
    stash_ninja::{
        GroupId, SlotKind, Tab, active_profile,
        config::{Config, Edit, Scope},
        view::{self, Mode},
    },
    state::store::to_json_bytes,
};
use exile_platform::hook::{StashKey, StashKeys};
use gpui::{AsyncApp, Task};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// 상류 주 반복문의 커서 확인 간격과 비슷하게 둔다.
const CURSOR_POLL: Duration = Duration::from_millis(30);

#[derive(Default)]
enum ConfigStatus {
    #[default]
    Unloaded,
    Loading(u64),
    Ready,
    Failed(String),
}

#[derive(Default)]
pub(super) struct StashState {
    /// 탭마다 고른 프로필(상류 `settings.stash[tab].profile`)과 공통 프로필에서 고른 것
    /// (`global_profile_active`). 상류처럼 실행 동안만 기억한다.
    profiles: BTreeMap<Scope, usize>,
    /// 탭별 간격·폴더·프로필과 공통 프로필(상류 `stash-ninja.ini`).
    config: Config,
    config_status: ConfigStatus,
    /// 상류 시험 표시: 간격을 고친 뒤 칸마다 번호를 적는다. 커서가 칸을 바꾸거나 숫자키를 누르면 끝난다.
    numbers: bool,
    /// 탭마다 고른 북마크 묶음(상류 `settings.stash[tab].bookmark`). 실행 동안만 기억한다.
    bookmark_sets: BTreeMap<Tab, usize>,
    next_id: u64,
    open: Option<OpenStash>,
    /// 게임 창이 뒤로 가서 닫은 탭. 다시 앞으로 오면 연다.
    suspended: Option<StashTab>,
}

/// 띄울 탭과 그 창의 앞뒤 순서.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StashTab {
    index: usize,
    /// 먼저 떠 있던 창에서 이어받은 순서. 하위 탭을 바꾸거나 게임으로 돌아와 창을 새로 만들어도,
    /// 그 사이에 위로 연 창보다 앞에 오지 않는다. 사용자가 새로 열었으면 없다.
    raised: Option<u64>,
}

struct OpenStash {
    id: u64,
    watch: Option<u64>,
    rect: PhysicalRect,
    tab: Arc<OpenTab>,
    hover: Option<usize>,
    /// 창을 연 뒤 아직 커서를 한 번도 보지 않았다. 첫 위치는 이동이 아니라 기준이다.
    first_cursor: bool,
    down: bool,
    window: StashNinjaWindow,
    _poll: Task<()>,
}

fn pressed_sub_tab(
    current: &OpenTab,
    watch_id: u64,
    press_id: u64,
    rect: PhysicalRect,
    point: PhysicalPoint,
) -> Option<usize> {
    if watch_id != press_id || !rect.contains(point) {
        return None;
    }
    let client = PhysicalPoint {
        x: point.x - rect.x,
        y: point.y - rect.y,
    };
    let i = view::hover_at(&current.slots, client, current.height, current.offset)?;
    match &current.slots[i].kind {
        SlotKind::Button { tab } if *tab != current.id => sn::layout(current.game).tab(*tab),
        SlotKind::Button { .. } | SlotKind::Item { .. } => None,
    }
}

impl StashState {
    pub(super) fn surface(&self) -> Option<Surface> {
        let open = self.open.as_ref()?;
        let mut surface = open.window.surface()?;
        surface.digits = Some(Digits {
            keys: DigitRow::first(5),
            target: DigitTarget::Stash(open.id),
            needs_cursor: false,
        });
        Some(surface)
    }

    /// 열린 창을 바꿔 띄울 때 쓸 탭과 순서.
    fn open_tab(&self) -> Option<StashTab> {
        let open = self.open.as_ref()?;
        Some(StashTab {
            index: open.tab.tab,
            raised: self.surface().map(|surface| surface.raised),
        })
    }

    fn opened(
        &mut self,
        id: u64,
        watch: Option<u64>,
        rect: PhysicalRect,
        tab: Arc<OpenTab>,
        window: StashNinjaWindow,
        poll: Task<()>,
    ) {
        self.open = Some(OpenStash {
            id,
            watch,
            rect,
            tab,
            hover: None,
            first_cursor: true,
            down: exile_platform::mouse_pos::primary_button_down(),
            window,
            _poll: poll,
        });
    }

    fn close_window(&mut self, cx: &mut AsyncApp) -> bool {
        let Some(open) = self.open.take() else {
            return false;
        };
        open.window.close(cx);
        true
    }

    /// 창을 닫고 다시 열 탭도 잊는다.
    fn close(&mut self, cx: &mut AsyncApp) -> bool {
        self.suspended = None;
        self.close_window(cx)
    }

    fn suspend(&mut self, cx: &mut AsyncApp) -> bool {
        let tab = self.open_tab();
        if !self.close_window(cx) {
            return false;
        }
        self.suspended = tab;
        true
    }

    pub(super) fn surfaces(&self, out: &mut Vec<Surface>) {
        out.extend(self.surface());
        out.extend(
            self.open
                .as_ref()
                .and_then(|open| open.window.button_surface()),
        );
    }

    /// 상태 폴더처럼 게임마다 따로다. 읽기 전에도 그 게임의 기본 프로필로 그린다.
    pub(super) fn new(game: Game) -> Self {
        Self {
            config: Config::new(game),
            ..Self::default()
        }
    }

    pub(super) fn essence_prices_open(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.tab.id == Tab::Essences)
    }

    fn allocate_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    // 하위 탭을 연달아 누르면 두 누름이 같은 감시 ID로 도착한다. 키는 새 창마다 구별한다.
    fn tab_ids(&mut self, previous_watch: Option<u64>) -> (u64, u64) {
        let id = self.allocate_id();
        (id, previous_watch.unwrap_or(id))
    }

    fn begin_disk(&mut self) -> Option<u64> {
        if matches!(
            self.config_status,
            ConfigStatus::Loading(_) | ConfigStatus::Ready
        ) {
            return None;
        }
        let id = self.allocate_id();
        self.config_status = ConfigStatus::Loading(id);
        Some(id)
    }

    fn can_edit(&self) -> bool {
        matches!(self.config_status, ConfigStatus::Ready)
    }

    /// 그 탭에서 고른 프로필. 꺼진 프로필이면 켜진 첫 프로필이다.
    fn profile(&self, tab: Tab) -> Option<usize> {
        let index = self.profiles.get(&self.config.scope(tab)).copied();
        active_profile(&self.config.profiles(tab), index.unwrap_or(0))
    }

    /// 칸 간격만 게임 창 높이가 있어야 고칠 수 있다. 나머지는 게임을 끈 뒤에도 고친다.
    fn apply_edit(&mut self, edit: &Edit, height: Option<i32>) -> bool {
        let layout = sn::layout(self.config.game);
        let default_gap = |id| {
            layout
                .tab(id)
                .zip(height)
                .map_or(0, |(i, height)| layout.tabs[i].default_gap(height))
        };
        if let Edit::Gap { tab, wider } = edit {
            let gap = self
                .config
                .tab(*tab)
                .gap
                .unwrap_or_else(|| default_gap(*tab));
            if height.is_none() || (*wider && gap >= exile_core::stash_ninja::MAX_GAP) {
                return false;
            }
        }
        self.config.apply(edit, default_gap)
    }

    fn disable(&mut self) {
        if matches!(self.config_status, ConfigStatus::Loading(_)) {
            self.config_status = ConfigStatus::Unloaded;
        }
    }

    fn accept_disk(&mut self, id: u64, config: Result<Config, String>) -> bool {
        if !matches!(self.config_status, ConfigStatus::Loading(current) if current == id) {
            return false;
        }
        self.config_status = match config {
            Ok(config) => {
                self.config = config;
                ConfigStatus::Ready
            }
            Err(error) => ConfigStatus::Failed(error),
        };
        true
    }
}

impl Coordinator {
    pub(super) fn load_stash(&mut self, cx: &AsyncApp) {
        self.load_prices(cx);
        let Some(id) = self.stash.begin_disk() else {
            return;
        };
        let dir = self.dirs.state.clone();
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = tx.try_send(MenuInput::Stash(StashInput::Disk(
                    id,
                    Box::new(sn::load_config(&dir, game)),
                )));
            })
            .detach();
    }

    pub(super) async fn handle_stash_disk(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        config: Result<Config, String>,
    ) {
        if !self.stash.accept_disk(id, config) {
            return;
        }
        if let ConfigStatus::Failed(message) = &self.stash.config_status {
            self.windows.notices.push(UiNotice::new(
                "stash-config",
                format!("{message} 기본값을 사용합니다"),
                NoticeLevel::Error,
            ));
        }
        if let Some(tab) = self.stash.open_tab() {
            self.show_stash_tab(cx, tab).await;
        }
        self.sync_stash_settings(cx);
    }

    pub(super) fn open_stash_group(&self) -> Option<GroupId> {
        self.stash.open.as_ref().map(|o| o.tab.group)
    }

    /// 열린 탭의 시세가 낡았으면 받고, 바뀐 시세로 다시 그린다.
    pub(super) async fn refresh_open_stash_prices(&mut self, cx: &mut AsyncApp) {
        if let Some(group) = self.open_stash_group() {
            self.refresh_prices(cx, &[group], false);
            self.redraw_stash(cx).await;
        }
    }

    /// 옴니키를 길게 누른 곳의 탭을 연다. `cursor`는 화면 물리 좌표다.
    pub(super) async fn open_stash(
        &mut self,
        cx: &mut AsyncApp,
        name: &str,
        cursor: Option<PhysicalPoint>,
    ) {
        let Some(rect) = self
            .attached
            .as_ref()
            .filter(|a| a.in_foreground())
            .map(|a| a.rect)
        else {
            return;
        };
        let client = cursor.map(|p| PhysicalPoint {
            x: p.x - rect.x,
            y: p.y - rect.y,
        });
        let settings = &self.settings.stash_ninja;
        match sn::pick_tab(
            self.app_state.game,
            name,
            client,
            rect.size(),
            self.settings.prices.controller_mode,
            &self.stash.config,
            |tab| settings.opens_dedicated_tab(tab),
        ) {
            Some(index) => {
                self.stash.numbers = false;
                let raised = None;
                self.show_stash_tab(cx, StashTab { index, raised }).await;
                if let Some(open) = self.stash.surface() {
                    exile_platform::window::count_open(open.id.kind);
                }
            }
            None => log::info!("보관함 시세: {name}이 든 탭을 고르지 못함"),
        }
    }

    async fn show_stash_tab(&mut self, cx: &mut AsyncApp, tab: StashTab) {
        self.replace_stash_tab(cx, tab, None).await;
    }

    async fn replace_stash_tab(
        &mut self,
        cx: &mut AsyncApp,
        tab: StashTab,
        previous_watch: Option<u64>,
    ) {
        self.close_stash_window(cx, previous_watch.is_some());
        self.stash.suspended = None;
        self.open_stash_tab(cx, tab, previous_watch).await;
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
            hook.watch_stash_tabs(self.stash.open.as_ref().and_then(|o| o.watch));
        }
    }

    async fn open_stash_tab(
        &mut self,
        cx: &mut AsyncApp,
        tab: StashTab,
        previous_watch: Option<u64>,
    ) {
        let Some((rect, scale)) = self
            .attached
            .as_ref()
            .filter(|a| a.in_foreground())
            .map(|a| (a.rect, a.scale))
        else {
            return;
        };
        let layout = sn::layout(self.app_state.game);
        let config = self.stash.config.tab(layout.tabs[tab.index].id);
        let open = OpenTab::new(
            layout,
            tab.index,
            rect.size(),
            self.settings.prices.controller_mode,
            &config,
        );
        self.refresh_prices(cx, &[open.group], true);
        let frame = self.stash_frame(cx, &open, None);
        let has_sub_tabs = !frame.buttons.is_empty();
        let foreground = || self.attached.as_ref().is_some_and(|a| a.in_foreground());
        let tx = self.menu_tx.clone();
        let on_copied = move |ok| {
            let _ = tx.try_send(MenuInput::Stash(StashInput::RegexCopied(ok)));
        };
        let window =
            match StashNinjaWindow::open(cx, rect, scale, frame, tab.raised, foreground, on_copied)
                .await
            {
                Ok(Some(window)) => window,
                Ok(None) => {
                    // 게임이 다시 앞으로 오면 `resume_stash`가 연다.
                    self.stash.suspended = Some(tab);
                    self.sync_stash_settings(cx);
                    return;
                }
                Err(e) => {
                    log::warn!("보관함 시세 창: {e:#}");
                    self.windows
                        .notices
                        .push(overlay_open_failed(feature::STASH_PRICES));
                    return;
                }
            };
        let (id, watch) = self.stash.tab_ids(previous_watch);
        let tab = Arc::new(open);
        if self.stash.can_edit()
            && config.bookmarking
            && let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref())
        {
            hook.watch_stash_keys(Some(StashKeys {
                id,
                rect,
                tab: Arc::clone(&tab),
            }));
        }
        let watch = has_sub_tabs.then_some(watch);
        let poll = self.poll_stash_cursor(cx, id);
        self.stash.opened(id, watch, rect, tab, window, poll);
        self.sync_stash_settings(cx);
    }

    /// 커서 위치나 왼쪽 버튼이 바뀔 때만 알린다.
    fn poll_stash_cursor(&self, cx: &AsyncApp, id: u64) -> Task<()> {
        let tx = self.menu_tx.clone();
        let executor = cx.background_executor().clone();
        cx.background_executor().spawn(async move {
            let mut last = None;
            loop {
                executor.timer(CURSOR_POLL).await;
                let state = (
                    exile_platform::mouse_pos::cursor_physical(),
                    exile_platform::mouse_pos::primary_button_down(),
                );
                if last == Some(state) {
                    continue;
                }
                match tx.try_send(MenuInput::Stash(StashInput::Cursor {
                    id,
                    point: state.0,
                    down: state.1,
                })) {
                    Ok(()) => last = Some(state),
                    Err(async_channel::TrySendError::Closed(_)) => break,
                    Err(async_channel::TrySendError::Full(_)) => {}
                }
            }
        })
    }

    pub(super) async fn handle_stash_cursor(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        point: Option<PhysicalPoint>,
        down: bool,
    ) {
        let Some(game) = &self.attached else {
            return;
        };
        let Some(open) = self.stash.open.as_mut().filter(|o| o.id == id) else {
            return;
        };
        let client = point.map(|p| PhysicalPoint {
            x: p.x - open.rect.x,
            y: p.y - open.rect.y,
        });
        let hover = client
            .and_then(|p| view::hover_at(&open.tab.slots, p, open.tab.height, open.tab.offset));
        let pressed = down && !open.down;
        open.down = down;
        // 마우스 훅 설치에 실패한 동안에만 기존 표본으로 누름을 감지한다.
        let fallback = pressed
            && game
                .hook
                .as_ref()
                .is_none_or(|hook| !hook.stats().mouse_hook_installed)
            && game.in_foreground();
        // 간격을 고치고 게임으로 돌아올 때 커서가 이미 칸 위에 있어도 번호를 남긴다.
        let watch = open.watch;
        let first = std::mem::take(&mut open.first_cursor);
        if hover != open.hover {
            open.hover = hover;
            if !first {
                self.stash.numbers = false;
            }
            self.redraw_stash(cx).await;
        }
        if fallback
            && let (Some(point), Some(watch)) = (point, watch)
            && self.scene(cx).stash_uncovered(point)
        {
            self.handle_stash_press(cx, watch, point).await;
        }
    }

    pub(super) async fn handle_stash_press(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        point: PhysicalPoint,
    ) {
        let Some(open) = &self.stash.open else {
            return;
        };
        if let Some(watch) = open.watch
            && let Some(index) = pressed_sub_tab(&open.tab, watch, id, open.rect, point)
            && let Some(shown) = self.stash.open_tab()
        {
            self.stash.numbers = false;
            self.replace_stash_tab(cx, StashTab { index, ..shown }, Some(id))
                .await;
        }
    }

    /// 상류 `Stash_Hotkeys`의 숫자키 1~5.
    pub(super) async fn handle_stash_digit(&mut self, cx: &mut AsyncApp, id: u64, index: usize) {
        let Some(tab) = self
            .stash
            .open
            .as_ref()
            .filter(|open| open.id == id)
            .map(|o| o.tab.id)
        else {
            return;
        };
        let profiles = self.stash.config.profiles(tab);
        let current = self.stash.profile(tab);
        // 시험 표시에서는 고른 프로필이 없어 상류처럼 아무 숫자키나 시세로 돌아간다.
        let current = (!self.stash.numbers).then_some(current).flatten();
        if let Some(next) = view::digit_profile(&profiles, current, index) {
            self.stash
                .profiles
                .insert(self.stash.config.scope(tab), next);
            self.stash.numbers = false;
            self.redraw_stash(cx).await;
        }
    }

    fn stash_frame(&self, cx: &AsyncApp, open: &OpenTab, hover: Option<usize>) -> Frame {
        let profiles = self.stash.config.profiles(open.id);
        let tab = self.stash.config.tab(open.id);
        let bookmarks = tab.bookmarking.then(|| {
            let set = self.stash_bookmark_set(open.id);
            view::Bookmarks {
                set,
                items: &tab.bookmarks[set],
            }
        });
        // 정규식 복사와 같이 데이터 팩의 한국어 이름으로 적는다.
        let pack = self
            .model
            .read_with(cx, |model, _| std::sync::Arc::clone(model.session.pack()));
        let names = |name: &str| exile_core::stash_ninja::local_name(&pack, name).to_owned();
        let mode = if self.stash.numbers {
            Mode::Numbers
        } else {
            Mode::Prices(self.stash.profile(open.id))
        };
        let group = open.group;
        let league = self.display_price_league();
        let app_font = cx.update(|cx| cx.global::<theme::Theme>().font_size);
        let mut frame = view::frame(view::Scene {
            open,
            profiles: &profiles,
            mode,
            bookmarks,
            hover,
            league: self
                .prices
                .cache
                .league_line(group, &league, poe_ninja::unix()),
            settings: &self.settings.stash_ninja,
            app_font: u32::from(app_font),
            prices: &|id| self.prices.cache.price(group, &league, id),
            names: &names,
        });
        if let (Some(detail), Some(slot)) = (&mut frame.detail, hover) {
            detail.essence_key = view::essence_key(open, slot, &self.settings);
        }
        frame
    }

    async fn redraw_stash(&mut self, cx: &mut AsyncApp) {
        let Some(open) = &self.stash.open else {
            return;
        };
        let frame = self.stash_frame(cx, &open.tab, open.hover);
        if let Some(open) = &mut self.stash.open {
            open.window
                .update(cx, frame, || {
                    self.attached.as_ref().is_some_and(|a| a.in_foreground())
                })
                .await;
        }
    }

    fn stash_bookmark_set(&self, tab: Tab) -> usize {
        self.stash.bookmark_sets.get(&tab).copied().unwrap_or(0)
    }

    /// Shift/Ctrl+1~5는 북마크 묶음을 고르고, Space와 왼쪽 Alt는 커서 아래 아이템을 더하고 뺀다.
    /// `cursor`는 키를 누른 때의 커서다. 마지막 커서 확인 뒤에 칸을 옮겼어도 누른 칸을 고친다.
    pub(super) async fn handle_stash_key(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        key: StashKey,
        cursor: Option<PhysicalPoint>,
    ) {
        let Some(open) = self.stash.open.as_ref().filter(|o| o.id == id) else {
            return;
        };
        let tab = open.tab.id;
        if !self.stash.can_edit() || !self.stash.config.tab(tab).bookmarking {
            return;
        }
        let set = self.stash_bookmark_set(tab);
        match key {
            StashKey::Bookmark(n) => {
                let next = usize::from(n.saturating_sub(1)).min(4);
                if next == set {
                    return;
                }
                self.stash.bookmark_sets.insert(tab, next);
            }
            StashKey::Add | StashKey::Remove => {
                let Some(item) = cursor.and_then(|p| open.tab.item_at(open.rect, p)) else {
                    return;
                };
                if !self
                    .stash
                    .config
                    .bookmark(tab, set, item, key == StashKey::Add)
                {
                    return;
                }
                self.save_stash_config();
            }
        }
        self.redraw_stash(cx).await;
    }

    pub(super) fn handle_stash_regex_copied(&mut self, copied: bool) {
        self.windows.notices.push(stash_regex_notice(copied));
    }

    fn close_stash_window(&mut self, cx: &mut AsyncApp, keep_watch: bool) {
        if self.stash.close_window(cx) {
            self.stop_stash_keys(keep_watch);
        }
    }

    fn stop_stash_keys(&self, keep_watch: bool) {
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
            hook.watch_stash_keys(None);
            if !keep_watch {
                hook.watch_stash_tabs(None);
            }
        }
    }

    /// 설정 창의 "열린 탭"은 열렸거나 게임 창이 뒤로 가서 접힌 탭이다.
    /// 상류 설정 메뉴는 게임 창 묶음이라 오버레이가 남지만, 이 앱은 설정 창이 앞이면 접는다.
    pub(super) fn stash_settings_tab(&self) -> Option<usize> {
        self.stash
            .open
            .as_ref()
            .map(|o| o.tab.tab)
            .or(self.stash.suspended.map(|tab| tab.index))
    }

    pub(super) fn sync_stash_settings(&self, cx: &mut AsyncApp) {
        let Some((_, settings)) = self.settings_door.open.as_ref() else {
            return;
        };
        let height = self.attached.as_ref().map(|a| a.rect.height as i32);
        let tab = self.stash_settings_tab().zip(height).map(|(tab, height)| {
            let layout = &sn::layout(self.app_state.game).tabs[tab];
            let gap = self
                .stash
                .config
                .tab(layout.id)
                .gap
                .unwrap_or_else(|| layout.default_gap(height));
            (layout.id, gap)
        });
        let config = match &self.stash.config_status {
            ConfigStatus::Ready => Ok(Some(self.stash.config.clone())),
            ConfigStatus::Failed(error) => Err(error.clone()),
            ConfigStatus::Unloaded | ConfigStatus::Loading(_) => Ok(None),
        };
        let _ = settings.handle().update(cx, |view, _, cx| {
            view.set_stash_config(config, tab, cx);
        });
    }

    /// 상류 `Settings_stash2`: 고치는 즉시 저장하고 오버레이를 다시 그린다.
    /// 간격을 고치면 칸마다 번호를 적어 맞는지 보게 한다.
    pub(super) async fn handle_stash_edit(&mut self, cx: &mut AsyncApp, edit: &Edit) {
        if !self.stash.can_edit() {
            return;
        }
        let height = self.attached.as_ref().map(|a| a.rect.height as i32);
        if !self.stash.apply_edit(edit, height) {
            self.sync_stash_settings(cx);
            return;
        }
        self.save_stash_config();
        if matches!(edit, Edit::Gap { .. } | Edit::GapReset(_)) {
            self.stash.numbers = true;
        }
        if let Some(tab) = self.stash.open_tab() {
            self.show_stash_tab(cx, tab).await;
        } else {
            self.sync_stash_settings(cx);
        }
    }

    fn save_stash_config(&self) {
        if let Some(queue) = self.saves.queue.borrow().as_ref() {
            queue.write(
                SaveTarget::StashConfig,
                sn::config_path(&self.dirs.state),
                to_json_bytes(&self.stash.config),
            );
        }
    }

    pub(super) fn close_stash(&mut self, cx: &mut AsyncApp) {
        if self.stash.close(cx) {
            self.stop_stash_keys(false);
        }
        self.sync_stash_settings(cx);
    }

    /// 상류는 게임 창이 뒤로 가면 오버레이를 숨기고 앞으로 오면 다시 보인다.
    pub(super) fn suspend_stash(&mut self, cx: &mut AsyncApp) {
        if self.stash.suspend(cx) {
            self.stop_stash_keys(false);
            self.sync_stash_settings(cx);
        }
    }

    pub(super) async fn resume_stash(&mut self, cx: &mut AsyncApp) {
        if let Some(tab) = self.stash.suspended.take() {
            self.show_stash_tab(cx, tab).await;
        }
    }

    /// 설정이 바뀌면 끄거나, 연 탭을 새 설정으로 다시 그린다.
    pub(super) async fn apply_stash_ninja(
        &mut self,
        cx: &mut AsyncApp,
        previous: &exile_core::settings::Settings,
    ) {
        let next = &self.settings.stash_ninja;
        if !next.enabled {
            if previous.stash_ninja.enabled {
                self.stash.disable();
                self.remove_price_errors();
                self.cancel_unused_prices();
                self.close_stash(cx);
            }
            return;
        }
        if *next == previous.stash_ninja && self.settings.prices == previous.prices {
            return;
        }
        if !previous.stash_ninja.enabled && self.attached.is_some() {
            self.load_stash(cx);
        }
        if let Some(tab) = self.stash.open_tab() {
            self.show_stash_tab(cx, tab).await;
        }
    }
}

fn stash_regex_notice(copied: bool) -> UiNotice {
    let (text, level) = if copied {
        (
            "북마크 정규식을 클립보드에 복사했습니다.",
            NoticeLevel::Success,
        )
    } else {
        (notice::COPY_FAILED, NoticeLevel::Error)
    };
    UiNotice::new("stash-regex", text, level)
}

#[cfg(all(test, windows))]
#[path = "../../../tests/race_stress/attachment.rs"]
mod race_stress;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::overlay::TestHwnd;
    #[cfg(windows)]
    use exile_core::{
        geometry::PhysicalRect,
        input::scene::{Scene, SurfaceKind},
    };
    #[cfg(windows)]
    use exile_platform::window::{self, WindowMode};

    #[cfg(windows)]
    const CLIENT: PhysicalRect = PhysicalRect {
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    };

    /// `show_stash_tab`이 하듯 떠 있던 창을 닫고 `tab`의 창을 새로 띄운다.
    #[cfg(windows)]
    pub(super) async fn show(cx: &mut AsyncApp, state: &mut StashState, tab: StashTab) -> TestHwnd {
        state.close_window(cx);
        let native = TestHwnd::hidden();
        let window = StashNinjaWindow::test_open(cx, native.hwnd(), CLIENT, tab.raised).await;
        let layout = sn::layout(Game::Poe1);
        let open = OpenTab::new(
            layout,
            tab.index,
            CLIENT.size(),
            false,
            &state.config.tab(layout.tabs[tab.index].id),
        );
        let id = state.allocate_id();
        state.opened(id, None, CLIENT, Arc::new(open), window, Task::ready(()));
        native
    }

    #[cfg(windows)]
    #[gpui::test]
    async fn graceful_quit_closes_stash_before_waiting_for_workers(app: &mut gpui::TestAppContext) {
        let mut c = super::super::user_window_tests::coordinator(app);
        let mut cx = app.to_async();
        let before = app.windows();
        let _native = show(
            &mut cx,
            &mut c.stash,
            StashTab {
                index: 0,
                raised: None,
            },
        )
        .await;
        let stash = app
            .windows()
            .into_iter()
            .filter(|w| !before.contains(w))
            .collect::<Vec<_>>();
        assert!(!stash.is_empty());

        let mut quit = std::pin::pin!(c.graceful_quit(&mut cx));
        assert!(futures::poll!(&mut quit).is_pending());
        assert!(app.windows().iter().all(|w| !stash.contains(w)));
    }

    #[cfg(windows)]
    #[gpui::test]
    async fn user_window_stash_counts_across_suspension_until_closed(
        app: &mut gpui::TestAppContext,
    ) {
        let mut c = super::super::user_window_tests::coordinator(app);
        let mut cx = app.to_async();
        let _stash = show(
            &mut cx,
            &mut c.stash,
            StashTab {
                index: 0,
                raised: None,
            },
        )
        .await;
        assert!(c.any_user_window(&cx, true));
        c.stash.suspend(&mut cx);
        assert!(c.open_stash_group().is_none());
        assert!(c.any_user_window(&cx, true));
        c.close_stash(&mut cx);
        assert!(!c.any_user_window(&cx, true));
    }

    #[cfg(windows)]
    #[gpui::test]
    async fn a_replaced_or_resumed_stash_stays_behind_the_sheet_opened_over_it(
        app: &mut gpui::TestAppContext,
    ) {
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let mut cx = app.to_async();
        let mut state = StashState::new(Game::Poe1);
        let fresh = |index| StashTab {
            index,
            raised: None,
        };
        let first = show(&mut cx, &mut state, fresh(0)).await;
        let native_sheet = TestHwnd::hidden();
        window::adopt(
            native_sheet.hwnd(),
            WindowMode::Interactive,
            Some(SurfaceKind::CheatSheet),
        )
        .unwrap();
        window::place_now(native_sheet.hwnd(), CLIENT).unwrap();
        window::try_show(native_sheet.hwnd()).unwrap();
        let sheet = Surface {
            digits: Some(Digits {
                keys: DigitRow::first(3),
                target: DigitTarget::CheatSheet(9),
                needs_cursor: true,
            }),
            ..window::surface(native_sheet.hwnd()).unwrap()
        };
        let check = |step: &str, state: &StashState, native: &TestHwnd, sheet_in_front: bool| {
            assert_eq!(
                native.is_behind(&native_sheet),
                sheet_in_front,
                "{step}: 실제 창 순서"
            );
            assert_eq!(native_sheet.is_behind(native), !sheet_in_front);
            let stash = state.surface().unwrap();
            let scene = Scene::new(vec![stash, sheet]);
            let front = if sheet_in_front { sheet } else { stash };
            assert_eq!(scene.escape(false), Some(front.id));
            assert_eq!(
                scene.digit(1, false, || Some(sheet.rect.center())),
                front.digits.map(|digits| digits.target)
            );
            let outside = PhysicalPoint { x: -1, y: -1 };
            assert_eq!(
                scene.digit(1, false, || Some(outside)),
                stash.digits.map(|digits| digits.target),
                "치트시트 밖의 숫자는 시세 창이 받는다"
            );
        };
        check("처음", &state, &first, true);

        // 치트시트 밖에서 하위 탭을 누르기를 되풀이한다. 떠 있는 창이 닫히지 않게 남겨 둔다.
        let mut natives = Vec::new();
        for index in [1, 2] {
            let tab = state.open_tab().unwrap();
            let next = show(&mut cx, &mut state, StashTab { index, ..tab }).await;
            check("하위 탭", &state, &next, true);
            natives.push(next);
        }

        assert!(state.suspend(&mut cx));
        assert!(state.surface().is_none());
        let resumed = state.suspended.take().unwrap();
        assert_eq!(resumed.index, 2);
        let back = show(&mut cx, &mut state, resumed).await;
        check("복귀", &state, &back, true);

        let opened = show(&mut cx, &mut state, fresh(1)).await;
        check("새로 엶", &state, &opened, false);
    }

    #[cfg(windows)]
    #[gpui::test]
    async fn an_escape_followed_by_alt_tab_does_not_bring_the_stash_back(
        app: &mut gpui::TestAppContext,
    ) {
        use crate::app::{TrackingInput, tests::pump_hooks};
        use exile_platform::hook::HookEvent;

        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let cx = &mut app.to_async();
        let mut state = StashState::new(Game::Poe1);
        let tab = StashTab {
            index: 0,
            raised: None,
        };
        let _native = show(cx, &mut state, tab).await;
        let stash = state.surface().unwrap().id;
        let (hooks, hook_rx) = async_channel::unbounded();
        let (menus, menu_rx) = async_channel::unbounded();
        let _pump = pump_hooks(app, hook_rx, menus);
        for event in [
            HookEvent::Close(stash),
            HookEvent::Foreground(false),
            HookEvent::Foreground(true),
        ] {
            hooks.try_send(event).unwrap();
        }
        app.run_until_parked();

        while let Ok(input) = menu_rx.try_recv() {
            if let MenuInput::Hook {
                event: HookEvent::Close(id),
                ..
            } = input
            {
                assert!(Scene::new(state.surface().into_iter().collect()).contains(id));
                state.close(cx);
            } else if let MenuInput::Tracking(TrackingInput::Foreground { on: false, .. }) = input {
                state.suspend(cx);
            }
        }
        assert_eq!(state.suspended, None);
        assert!(state.surface().is_none());

        let _again = show(cx, &mut state, tab).await;
        let reopened = Scene::new(state.surface().into_iter().collect());
        assert!(
            !reopened.contains(stash),
            "늦은 ESC가 다시 연 창을 닫지 않는다"
        );
    }

    #[test]
    fn only_a_current_stash_press_switches_idols_to_desert_rune() {
        let layout = sn::layout(Game::Poe2);
        let rect = PhysicalRect {
            x: -100,
            y: 50,
            width: 2560,
            height: 1440,
        };
        let open = |index| OpenTab::new(layout, index, rect.size(), false, &Default::default());
        let idols = open(layout.tab(Tab::Idols).unwrap());
        let item = PhysicalPoint { x: 145, y: 320 };
        let item_at =
            |tab: &OpenTab| view::hover_at(&tab.slots, item, tab.height, tab.offset).unwrap();
        assert_eq!(idols.slots[item_at(&idols)].item_name(), Some("snake idol"));

        // 화면 (179, 262)는 게임 창의 룬 버튼 (279, 212)이다.
        let point = PhysicalPoint { x: 179, y: 262 };
        assert_eq!(pressed_sub_tab(&idols, 41, 40, rect, point), None);
        assert_eq!(
            pressed_sub_tab(&idols, 41, 41, rect, PhysicalPoint { x: 45, y: 370 }),
            None
        );
        let runes = open(pressed_sub_tab(&idols, 41, 41, rect, point).unwrap());
        assert_eq!(runes.id, Tab::Runes1);
        assert_eq!(runes.group, GroupId::Runes);
        assert_eq!(
            runes.slots[item_at(&runes)].item_name(),
            Some("desert rune")
        );
        assert_eq!(pressed_sub_tab(&runes, 42, 42, rect, point), None);

        let mut state = StashState::new(Game::Poe2);
        let (first, queued) = state.tab_ids(None);
        let (second, watch) = state.tab_ids(Some(queued));
        assert_ne!(first, second);
        let back = runes
            .slots
            .iter()
            .find(|s| matches!(s.kind, SlotKind::Button { tab: Tab::Idols }))
            .unwrap();
        let point = PhysicalPoint {
            x: rect.x + back.x + back.width / 2,
            y: rect.y + back.y + back.height / 2,
        };
        assert_eq!(
            pressed_sub_tab(&runes, watch, queued, rect, point),
            Some(idols.tab)
        );
        let (_, reopened) = state.tab_ids(None);
        assert_eq!(pressed_sub_tab(&runes, reopened, queued, rect, point), None);
    }

    #[test]
    fn stash_regex_copy_uses_success_level_and_failure_uses_error() {
        let ok = stash_regex_notice(true);
        assert_eq!(ok.key, "stash-regex");
        assert_eq!(ok.level, NoticeLevel::Success);

        let err = stash_regex_notice(false);
        assert_eq!(err.key, "stash-regex");
        assert_eq!(err.level, NoticeLevel::Error);
    }

    #[test]
    fn disabling_stash_invalidates_the_disk_read_until_reenabled() {
        let mut state = StashState::new(Game::Poe1);
        let old = state.begin_disk().unwrap();
        state.disable();
        assert!(!state.can_edit());
        assert!(!state.accept_disk(old, Ok(Config::new(Game::Poe1))));
        let new = state.begin_disk().unwrap();
        assert_ne!(new, old);
        assert!(!state.can_edit());
        assert!(state.accept_disk(new, Ok(Config::new(Game::Poe1))));
        assert!(state.can_edit());
    }

    #[test]
    fn global_profile_choice_is_shared_and_keeps_tab_choices() {
        let mut state = StashState::new(Game::Poe2);
        state.profiles.insert(state.config.scope(Tab::Runes1), 2);
        assert_eq!(state.profile(Tab::Runes1), Some(2));

        state.config.use_global = true;
        state.profiles.insert(state.config.scope(Tab::Runes1), 1);
        assert_eq!(state.profile(Tab::Runes2), Some(1));

        state.config.use_global = false;
        assert_eq!(state.profile(Tab::Runes1), Some(2));
        assert_eq!(state.profile(Tab::Runes2), Some(0));
    }

    #[test]
    fn only_gap_edits_need_the_game_window() {
        let mut state = StashState::new(Game::Poe2);
        assert!(state.apply_edit(&Edit::UseGlobal(true), None));
        assert!(state.config.use_global);

        let wider = Edit::Gap {
            tab: Tab::Ritual,
            wider: true,
        };
        assert!(!state.apply_edit(&wider, None));
        assert!(state.apply_edit(&wider, Some(1440)));
    }

    #[test]
    fn reattach_does_not_reopen_adopted_config() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = StashState::new(Game::Poe2);
        let first = state.begin_disk().unwrap();
        assert!(!state.can_edit());
        assert!(state.begin_disk().is_none());
        assert!(state.accept_disk(first, Err("unreadable".into())));
        assert!(!state.can_edit());
        let retry = state.begin_disk().unwrap();
        assert!(!state.accept_disk(first, Ok(Config::new(Game::Poe2))));
        assert!(state.accept_disk(retry, sn::load_config(dir.path(), Game::Poe2)));
        assert!(state.can_edit());
        let path = dir.path().join("stash_ninja.json");
        std::fs::write(&path, "{").unwrap();
        if let Some(id) = state.begin_disk() {
            state.accept_disk(id, sn::load_config(dir.path(), Game::Poe2));
        }
        assert!(path.exists(), "재연결이 이미 채택한 설정 파일을 옮겼다");
    }
}
