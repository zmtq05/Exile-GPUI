//! 창고 시세 오버레이를 여닫고, 커서·숫자키·시세 결과를 받아 다시 그린다.

use super::{Coordinator, overlays::overlay_open_failed};
use crate::{
    app::{MenuInput, StashInput},
    copy::{feature, notice},
    rune_ninja::economy,
    session::{NoticeLevel, UiNotice},
    stash_ninja::{self as sn, Frame, OpenTab},
    ui::{
        stash_ninja::StashNinjaWindow, text_input::TextInputClipboard, theme, toast::NoticeWindows,
    },
};
use exile_core::{
    game::Game,
    geometry::PhysicalPoint,
    http_identity,
    stash_ninja::{
        Price, PriceCache, SlotKind, active_profile,
        config::{Config, Edit, Scope, bookmark_regex},
        view::{self, Mode},
    },
    state::store::to_json_bytes,
};
use exile_platform::hook::{StashKey, StashKeys};
use gpui::{AsyncApp, Task};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// 상류 주 반복문의 커서 확인 간격과 비슷하게 둔다.
const CURSOR_POLL: Duration = Duration::from_millis(30);

const FETCH_NOTICE: &str = "stash-prices";

/// 오류 알림은 진행 알림과 따로, 시세 묶음마다 둔다. 버린 옛 응답이나 다른 묶음의 성공이 이 묶음의 오류를 지우지 않는다.
fn error_notice(group: &str) -> String {
    format!("stash-prices-error:{group}")
}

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
    cache: PriceCache,
    requests: view::Requests,
    /// 탭마다 고른 프로필(상류 `settings.stash[tab].profile`)과 공통 프로필에서 고른 것
    /// (`global_profile_active`). 상류처럼 실행 동안만 기억한다.
    profiles: BTreeMap<Scope, usize>,
    /// 탭별 간격·폴더·프로필과 공통 프로필(상류 `stash-ninja.ini`).
    config: Config,
    config_status: ConfigStatus,
    /// 상류 시험 표시: 간격을 고친 뒤 칸마다 번호를 적는다. 커서가 칸을 바꾸거나 숫자키를 누르면 끝난다.
    numbers: bool,
    /// 탭마다 고른 북마크 묶음(상류 `settings.stash[tab].bookmark`). 실행 동안만 기억한다.
    bookmark_sets: BTreeMap<String, usize>,
    next_id: u64,
    open: Option<OpenStash>,
    /// 게임 창이 뒤로 가서 닫은 탭. 다시 앞으로 오면 연다.
    suspended: Option<usize>,
    saves: Option<async_channel::Sender<PriceCache>>,
}

/// 훅의 ESC ID 중 성유 창의 것. 창고 시세는 1부터 세므로 겹치지 않는다.
const ANOINTS_ESCAPE: u64 = u64::MAX;

struct OpenStash {
    id: u64,
    tab: OpenTab,
    hover: Option<usize>,
    /// 창을 연 뒤 아직 커서를 한 번도 보지 않았다. 첫 위치는 이동이 아니라 기준이다.
    first_cursor: bool,
    down: bool,
    window: StashNinjaWindow,
    _poll: Task<()>,
}

impl StashState {
    /// 상태 폴더처럼 게임마다 따로다. 읽기 전에도 그 게임의 기본 프로필로 그린다.
    pub(super) fn new(game: Game) -> Self {
        Self {
            config: Config::new(game),
            ..Self::default()
        }
    }

    pub(super) fn open_id(&self) -> Option<u64> {
        self.open.as_ref().map(|open| open.id)
    }

    pub(super) fn essence_prices_open(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.tab.id() == "essences")
    }

    fn allocate_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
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
    fn profile(&self, tab: &str) -> Option<usize> {
        let index = self.profiles.get(&self.config.scope(tab)).copied();
        active_profile(&self.config.profiles(tab), index.unwrap_or(0))
    }

    /// 칸 간격만 게임 창 높이가 있어야 고칠 수 있다. 나머지는 게임을 끈 뒤에도 고친다.
    fn apply_edit(&mut self, edit: &Edit, height: Option<i32>) -> bool {
        if height.is_none() && matches!(edit, Edit::Gap { .. }) {
            return false;
        }
        let layout = sn::layout(self.config.game);
        self.config.apply(edit, |id| {
            layout
                .tab(id)
                .zip(height)
                .map_or(0, |(i, height)| layout.tabs[i].default_gap(height))
        })
    }

    fn disable(&mut self, notices: &mut NoticeWindows) {
        if matches!(self.config_status, ConfigStatus::Loading(_)) {
            self.config_status = ConfigStatus::Unloaded;
        }
        self.requests.cancel_pending();
        notices.remove(FETCH_NOTICE);
        for group in self.cache.groups.keys() {
            notices.remove(&error_notice(group));
        }
    }

    fn accept_disk(&mut self, id: u64, cache: PriceCache, config: Result<Config, String>) -> bool {
        if !matches!(self.config_status, ConfigStatus::Loading(current) if current == id) {
            return false;
        }
        // 열린 탭의 첫 갱신 전에 병합한다. 읽는 중 도착한 시세가 우선이다.
        for (group, entry) in cache.groups {
            self.cache.groups.entry(group).or_insert(entry);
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

    fn price_request(
        &mut self,
        group: &str,
        setting: &str,
        now: u64,
    ) -> Option<(Arc<str>, Arc<str>)> {
        if matches!(self.config_status, ConfigStatus::Loading(_)) {
            return None;
        }
        self.requests.cancel_other_leagues(setting);
        let league = self.requests.league(setting);
        let fresh = if league.is_empty() {
            self.requests.waiting(group, now)
        } else {
            !self.cache.stale(group, &league, now)
        };
        if fresh {
            return None;
        }
        let request = self.requests.begin(group, setting)?;
        let known = if request.is_empty() {
            Arc::<str>::from(league)
        } else {
            Arc::clone(&request)
        };
        Some((request, known))
    }

    fn display_league(&self, group: &str, setting: &str) -> String {
        let league = self.requests.league(setting);
        if league.is_empty()
            && let Some(last) = self.cache.groups.get(group)
        {
            return last.league.clone();
        }
        league
    }
}

impl Coordinator {
    pub(super) fn load_stash_cache(&mut self, cx: &AsyncApp) {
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
                    sn::load_cache(&dir),
                    sn::load_config(&dir, game),
                )));
            })
            .detach();
    }

    pub(super) fn handle_stash_disk(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        cache: PriceCache,
        config: Result<Config, String>,
    ) {
        if !self.stash.accept_disk(id, cache, config) {
            return;
        }
        if let ConfigStatus::Failed(e) = &self.stash.config_status {
            log::warn!("창고 시세 설정: {e}");
            self.windows.notices.push(UiNotice::new(
                "stash-config",
                format!("창고 시세 탭 설정을 읽지 못해 기본값으로 보여 줍니다: {e}"),
                NoticeLevel::Error,
            ));
        }
        if let Some(tab) = self.stash.open.as_ref().map(|o| o.tab.tab) {
            self.show_stash_tab(cx, tab);
        }
        self.sync_stash_settings(cx);
    }

    /// 설정 파일은 두 게임이 함께 쓰므로 리그 설정이 게임마다 따로다.
    fn stash_league_setting(&self) -> &str {
        let s = &self.settings.stash_ninja;
        match self.app_state.game {
            Game::Poe1 => &s.league_poe1,
            Game::Poe2 => &s.league,
        }
    }

    /// 상류 `Stash_PriceFetch`: 61분이 지났거나 리그가 바뀐 묶음만 다시 받는다.
    fn refresh_stash_prices(&mut self, cx: &AsyncApp, group: &str, notify: bool) {
        let setting = self.stash_league_setting().to_owned();
        let Some((request, known)) = self.stash.price_request(group, &setting, economy::unix())
        else {
            return;
        };
        if notify {
            self.windows.notices.push(UiNotice::new(
                FETCH_NOTICE,
                "창고 시세 갱신 중…",
                NoticeLevel::Info,
            ));
        }
        let group = group.to_owned();
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let (league, confirmed, result) =
                    match http_identity::user_agent(env!("CARGO_PKG_VERSION")) {
                        Ok(agent) => {
                            let (league, confirmed) = if known.is_empty() {
                                match sn::active_league(game, &agent) {
                                    Some(league) => (Arc::<str>::from(league), true),
                                    None => (Arc::from("Standard"), false),
                                }
                            } else {
                                (known, false)
                            };
                            let result = sn::fetch_group(game, &group, &league, &agent);
                            (league, confirmed, result)
                        }
                        Err(e) => (known, false, Err(e.to_string())),
                    };
                let _ = tx.try_send(MenuInput::Stash(StashInput::Prices {
                    group,
                    request,
                    league,
                    confirmed,
                    result,
                }));
            })
            .detach();
    }

    pub(super) fn handle_stash_prices(
        &mut self,
        cx: &mut AsyncApp,
        group: String,
        request: Arc<str>,
        league: Arc<str>,
        confirmed: bool,
        result: Result<BTreeMap<String, Price>, String>,
    ) {
        // 받는 동안 리그 설정이 바뀌었으면 옛 설정의 응답은 버린다. 새 설정은 따로 받거나 캐시가 이미 신선하다.
        // 확인한 자동 리그와 다른 대체 응답도 버린다.
        let now = economy::unix();
        let current_setting = self.stash_league_setting().to_owned();
        let reply =
            self.stash
                .requests
                .finish(&group, request, &current_setting, &league, confirmed, now);
        if reply.accepted() {
            match result {
                Ok(prices) => {
                    self.stash.cache.store(&group, &league, now, prices);
                    self.windows.notices.remove(&error_notice(&group));
                }
                Err(e) => {
                    log::warn!("창고 시세 {group}: {e}");
                    self.stash.cache.failed(&group, &league, now);
                    self.windows.notices.push(UiNotice::new(
                        error_notice(&group),
                        format!("창고 시세를 받지 못했습니다: {e}"),
                        NoticeLevel::Error,
                    ));
                }
            }
            self.save_stash_cache(cx);
        }
        if let Some(visible) = self
            .stash
            .open
            .as_ref()
            .map(|o| o.tab.group())
            .filter(|visible| reply.refreshes(&group, visible))
            .map(str::to_owned)
        {
            self.refresh_stash_prices(cx, &visible, false);
            self.redraw_stash(cx);
        }
        if self.stash.requests.idle() {
            self.windows.notices.remove(FETCH_NOTICE);
        }
    }

    fn save_stash_cache(&mut self, cx: &AsyncApp) {
        let tx = self.stash.saves.get_or_insert_with(|| {
            let dir = self.dirs.state.clone();
            let (tx, rx) = async_channel::bounded::<PriceCache>(1);
            cx.background_executor()
                .spawn(async move {
                    while let Ok(cache) = rx.recv().await {
                        sn::save_cache(&dir, &cache);
                    }
                })
                .detach();
            tx
        });
        let _ = tx.force_send(self.stash.cache.clone());
    }

    /// 옴니키를 길게 누른 곳의 탭을 연다. `cursor`는 화면 물리 좌표다.
    pub(super) fn open_stash(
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
            settings.controller_mode,
            &self.stash.config,
            |tab| settings.opens_dedicated_tab(tab),
        ) {
            Some(tab) => {
                self.stash.numbers = false;
                self.show_stash_tab(cx, tab);
            }
            None => log::info!("창고 시세: {name}이 든 탭을 고르지 못함"),
        }
    }

    fn show_stash_tab(&mut self, cx: &mut AsyncApp, tab: usize) {
        self.close_stash_window(cx);
        self.stash.suspended = None;
        let Some((rect, scale)) = self
            .attached
            .as_ref()
            .filter(|a| a.in_foreground())
            .map(|a| (a.rect, a.scale))
        else {
            return;
        };
        let open = OpenTab::new(
            sn::layout(self.app_state.game),
            tab,
            rect.size(),
            self.settings.stash_ninja.controller_mode,
            &self
                .stash
                .config
                .tab(&sn::layout(self.app_state.game).tabs[tab].id),
        );
        self.refresh_stash_prices(cx, open.group(), true);
        let frame = self.stash_frame(cx, &open, None);
        let foreground = || self.attached.as_ref().is_some_and(|a| a.in_foreground());
        let window = match StashNinjaWindow::open(cx, rect, scale, frame, foreground) {
            Ok(Some(window)) => window,
            Ok(None) => {
                // 게임이 다시 앞으로 오면 `resume_stash`가 연다.
                self.stash.suspended = Some(tab);
                self.sync_stash_settings(cx);
                return;
            }
            Err(e) => {
                log::warn!("창고 시세 창: {e:#}");
                self.windows
                    .notices
                    .push(overlay_open_failed(feature::STASH_NINJA));
                return;
            }
        };
        let id = self.stash.allocate_id();
        self.stash.open = Some(OpenStash {
            id,
            tab: open,
            hover: None,
            first_cursor: true,
            down: exile_platform::mouse_pos::primary_button_down(),
            window,
            _poll: self.poll_stash_cursor(cx, id),
        });
        self.publish_overlay_escape();
        self.publish_shared_digits();
        self.sync_stash_keys();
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

    pub(super) fn handle_stash_cursor(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        point: Option<PhysicalPoint>,
        down: bool,
    ) {
        let Some(origin) = self.attached.as_ref().map(|a| (a.rect.x, a.rect.y)) else {
            return;
        };
        let Some(open) = self.stash.open.as_mut().filter(|o| o.id == id) else {
            return;
        };
        let client = point.map(|p| PhysicalPoint {
            x: p.x - origin.0,
            y: p.y - origin.1,
        });
        let hover = client
            .and_then(|p| view::hover_at(&open.tab.slots, p, open.tab.height, open.tab.offset));
        let pressed = down && !open.down;
        open.down = down;
        // 커서가 정규식 칸 위면 창이 클릭을 받아 상류처럼 게임에 넘기지 않는다.
        let over_regex = open.window.track_cursor(cx, client, down);
        if pressed && over_regex {
            let tab = open.tab.id().to_owned();
            self.copy_stash_regex(cx, &tab);
            return;
        }
        // 게임도 같은 클릭으로 하위 탭을 바꾼다. 창은 클릭을 통과시킨다.
        if pressed
            && let Some(i) = hover
            && let SlotKind::Button { tab } = &open.tab.slots[i].kind
            && tab != open.tab.id()
            && let Some(next) = sn::layout(self.app_state.game).tab(tab)
        {
            self.stash.numbers = false;
            self.show_stash_tab(cx, next);
            return;
        }
        // 간격을 고치고 게임으로 돌아올 때 커서가 이미 칸 위에 있어도 번호를 남긴다.
        let first = std::mem::take(&mut open.first_cursor);
        if hover != open.hover {
            open.hover = hover;
            if !first {
                self.stash.numbers = false;
            }
            self.redraw_stash(cx);
            self.sync_stash_keys();
        }
    }

    /// 상류 `Stash_Hotkeys`의 숫자키 1~5.
    pub(super) fn handle_stash_digit(&mut self, cx: &mut AsyncApp, id: u64, index: usize) {
        let Some(tab) = self
            .stash
            .open
            .as_ref()
            .filter(|open| open.id == id)
            .map(|o| o.tab.id().to_owned())
        else {
            return;
        };
        let profiles = self.stash.config.profiles(&tab);
        let current = self.stash.profile(&tab);
        // 시험 표시에서는 고른 프로필이 없어 상류처럼 아무 숫자키나 시세로 돌아간다.
        let current = (!self.stash.numbers).then_some(current).flatten();
        if let Some(next) = view::digit_profile(&profiles, current, index) {
            self.stash
                .profiles
                .insert(self.stash.config.scope(&tab), next);
            self.stash.numbers = false;
            self.redraw_stash(cx);
        }
    }

    fn stash_frame(&self, cx: &AsyncApp, open: &OpenTab, hover: Option<usize>) -> Frame {
        let profiles = self.stash.config.profiles(open.id());
        let tab = self.stash.config.tab(open.id());
        let bookmarks = tab.bookmarking.then(|| {
            let set = self.stash_bookmark_set(open.id());
            view::Bookmarks {
                set,
                items: &tab.bookmarks[set],
            }
        });
        // 정규식 복사와 같이 데이터 팩의 한국어 이름으로 적는다.
        let pack = self
            .model
            .read_with(cx, |model, _| std::sync::Arc::clone(model.session.pack()));
        let names = |name: &str| exile_core::stash_ninja::local_name(&pack.items, name).to_owned();
        let mode = if self.stash.numbers {
            Mode::Numbers
        } else {
            Mode::Prices(self.stash.profile(open.id()))
        };
        let group = open.group();
        // 빈 설정의 리그를 아직 모르면 마지막으로 받은 시세를 그대로 보여 준다.
        let league = self
            .stash
            .display_league(group, self.stash_league_setting());
        let app_font = cx.update(|cx| cx.global::<theme::Theme>().font_size);
        let mut frame = view::frame(
            open,
            &profiles,
            mode,
            |id| self.stash.cache.price(group, &league, id),
            bookmarks,
            hover,
            self.stash
                .cache
                .league_line(group, &league, economy::unix()),
            &self.settings.stash_ninja,
            u32::from(app_font),
            names,
        );
        if let (Some(detail), Some(slot)) = (&mut frame.detail, hover) {
            detail.hint = view::essence_hint(open, slot, &self.settings);
        }
        frame
    }

    fn redraw_stash(&mut self, cx: &mut AsyncApp) {
        let Some(open) = &self.stash.open else {
            return;
        };
        let frame = self.stash_frame(cx, &open.tab, open.hover);
        if let Some(open) = &mut self.stash.open {
            open.window.update(cx, frame);
        }
    }

    fn stash_bookmark_set(&self, tab: &str) -> usize {
        self.stash.bookmark_sets.get(tab).copied().unwrap_or(0)
    }

    /// 상류 `Stash_Hotkeys`가 보는 키를 훅에 알린다. 북마크를 켠 탭에서만 보고,
    /// Space와 왼쪽 Alt는 커서가 아이템 칸 위일 때만 본다.
    fn sync_stash_keys(&self) {
        let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) else {
            return;
        };
        let keys = self.stash.open.as_ref().and_then(|open| {
            let bookmarking =
                self.stash.can_edit() && self.stash.config.tab(open.tab.id()).bookmarking;
            bookmarking.then(|| StashKeys {
                id: open.id,
                sets: true,
                item: open
                    .hover
                    .is_some_and(|i| open.tab.slots[i].item_name().is_some()),
            })
        });
        hook.watch_stash_keys(keys.unwrap_or_default());
    }

    /// Shift/Ctrl+1~5는 북마크 묶음을 고르고, Space와 왼쪽 Alt는 커서 아래 아이템을 더하고 뺀다.
    /// `cursor`는 키를 누른 때의 커서다. 마지막 커서 확인 뒤에 칸을 옮겼어도 누른 칸을 고친다.
    pub(super) fn handle_stash_key(
        &mut self,
        cx: &mut AsyncApp,
        id: u64,
        key: StashKey,
        cursor: Option<PhysicalPoint>,
    ) {
        let Some(origin) = self.attached.as_ref().map(|a| (a.rect.x, a.rect.y)) else {
            return;
        };
        let Some(open) = self.stash.open.as_ref().filter(|o| o.id == id) else {
            return;
        };
        let tab = open.tab.id().to_owned();
        let item = cursor
            .and_then(|p| {
                let client = PhysicalPoint {
                    x: p.x - origin.0,
                    y: p.y - origin.1,
                };
                view::hover_at(&open.tab.slots, client, open.tab.height, open.tab.offset)
            })
            .and_then(|i| open.tab.slots[i].item_name())
            .map(str::to_owned);
        if !self.stash.can_edit() || !self.stash.config.tab(&tab).bookmarking {
            return;
        }
        let set = self.stash_bookmark_set(&tab);
        match key {
            StashKey::Bookmark(n) => {
                let next = usize::from(n.saturating_sub(1)).min(4);
                if next == set {
                    return;
                }
                self.stash.bookmark_sets.insert(tab, next);
            }
            StashKey::Add | StashKey::Remove => {
                let Some(item) = item else {
                    return;
                };
                if !self
                    .stash
                    .config
                    .bookmark(&tab, set, &item, key == StashKey::Add)
                {
                    return;
                }
                self.save_stash_config();
            }
        }
        self.redraw_stash(cx);
    }

    /// 상류 북마크 정규식을 클립보드에 넣는다. 한국어 클라이언트에서 맞도록 데이터 팩의
    /// 한국어 이름을 쓴다.
    fn copy_stash_regex(&mut self, cx: &mut AsyncApp, tab: &str) {
        let set = self.stash_bookmark_set(tab);
        let names: Vec<String> = self.stash.config.tab(tab).bookmarks[set]
            .keys()
            .cloned()
            .collect();
        let pack = self
            .model
            .read_with(cx, |model, _| std::sync::Arc::clone(model.session.pack()));
        let regex = bookmark_regex(
            names
                .iter()
                .map(|n| exile_core::stash_ninja::local_name(&pack.items, n)),
        );
        // 설정 창의 복사와 같은 작업자에 넣어 요청 순서대로 쓴다. 먼저 고른 묶음이 늦게 끝나
        // 나중 묶음을 덮지 않는다. 다른 프로그램이 클립보드를 잡고 있으면 실패할 수 있다.
        let written = cx.update(|cx| TextInputClipboard::copy_text(regex, cx));
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let copied = written.await;
                let _ = tx.try_send(MenuInput::Stash(StashInput::RegexCopied(copied)));
            })
            .detach();
    }

    pub(super) fn handle_stash_regex_copied(&mut self, copied: bool) {
        let (text, level) = if copied {
            (
                "북마크 정규식을 클립보드에 복사했습니다.",
                NoticeLevel::Info,
            )
        } else {
            (notice::COPY_FAILED, NoticeLevel::Error)
        };
        self.windows
            .notices
            .push(UiNotice::new("stash-regex", text, level));
    }

    fn close_stash_window(&mut self, cx: &mut AsyncApp) -> Option<usize> {
        let open = self.stash.open.take()?;
        open.window.close(cx);
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
            hook.watch_stash_keys(StashKeys::default());
        }
        self.publish_overlay_escape();
        self.publish_shared_digits();
        Some(open.tab.tab)
    }

    /// 설정 창의 "열린 탭"은 열렸거나 게임 창이 뒤로 가서 접힌 탭이다.
    /// 상류 설정 메뉴는 게임 창 묶음이라 오버레이가 남지만, 이 앱은 설정 창이 앞이면 접는다.
    fn stash_settings_tab(&self) -> Option<usize> {
        self.stash
            .open
            .as_ref()
            .map(|o| o.tab.tab)
            .or(self.stash.suspended)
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
                .tab(&layout.id)
                .gap
                .unwrap_or_else(|| layout.default_gap(height));
            (layout.id.clone(), gap)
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
    pub(super) fn handle_stash_edit(&mut self, cx: &mut AsyncApp, edit: &Edit) {
        if !self.stash.can_edit() {
            return;
        }
        let height = self.attached.as_ref().map(|a| a.rect.height as i32);
        if !self.stash.apply_edit(edit, height) {
            self.sync_stash_settings(cx);
            return;
        }
        self.save_stash_config();
        self.sync_stash_keys();
        if matches!(edit, Edit::Gap { .. } | Edit::GapReset(_)) {
            self.stash.numbers = true;
        }
        if let Some(tab) = self.stash.open.as_ref().map(|o| o.tab.tab) {
            self.show_stash_tab(cx, tab);
        } else {
            self.sync_stash_settings(cx);
        }
    }

    fn save_stash_config(&self) {
        if let Some(queue) = self.saves.queue.borrow().as_ref() {
            queue.request(
                sn::config_path(&self.dirs.state),
                to_json_bytes(&self.stash.config),
            );
        }
    }

    /// 창을 닫고 다시 열 탭도 잊는다.
    pub(super) fn close_stash(&mut self, cx: &mut AsyncApp) {
        self.close_stash_window(cx);
        self.stash.suspended = None;
        self.sync_stash_settings(cx);
    }

    /// ESC로 닫을 창을 훅에 게시한다. 둘 다 열려 있으면 성유 창부터 닫는다.
    pub(super) fn publish_overlay_escape(&self) {
        let id = if self.overlays.anoints.is_open() {
            Some(ANOINTS_ESCAPE)
        } else {
            self.stash.open.as_ref().map(|open| open.id)
        };
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
            hook.watch_overlay_escape(id);
        }
    }

    pub(super) fn handle_overlay_escape(&mut self, cx: &mut AsyncApp, id: u64) {
        if id == ANOINTS_ESCAPE {
            self.close_anoints(cx);
        } else if self.stash.open.as_ref().is_some_and(|o| o.id == id) {
            self.close_stash(cx);
        }
    }

    /// 상류는 게임 창이 뒤로 가면 오버레이를 숨기고 앞으로 오면 다시 보인다.
    pub(super) fn suspend_stash(&mut self, cx: &mut AsyncApp) {
        if let Some(tab) = self.close_stash_window(cx) {
            self.stash.suspended = Some(tab);
            self.sync_stash_settings(cx);
        }
    }

    pub(super) fn resume_stash(&mut self, cx: &mut AsyncApp) {
        if let Some(tab) = self.stash.suspended.take() {
            self.show_stash_tab(cx, tab);
        }
    }

    /// 설정이 바뀌면 끄거나, 연 탭을 새 설정으로 다시 그린다.
    pub(super) fn apply_stash_ninja(
        &mut self,
        cx: &mut AsyncApp,
        previous: &exile_core::settings::StashNinjaSettings,
    ) {
        let next = &self.settings.stash_ninja;
        if !next.enabled {
            if previous.enabled {
                self.stash.disable(&mut self.windows.notices);
                self.close_stash(cx);
            }
            return;
        }
        if next == previous {
            return;
        }
        if !previous.enabled && self.attached.is_some() {
            self.load_stash_cache(cx);
        }
        if let Some(tab) = self.stash.open.as_ref().map(|o| o.tab.tab) {
            self.show_stash_tab(cx, tab);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prices() -> BTreeMap<String, Price> {
        [(
            "iron-rune".into(),
            Price {
                units: [1.; 3],
                trend: vec![],
            },
        )]
        .into()
    }

    #[test]
    fn disabling_stash_rejects_late_prices_and_releases_the_progress_notice() {
        let mut state = StashState::new(Game::Poe2);
        let disk = state.begin_disk().unwrap();
        assert!(state.accept_disk(disk, PriceCache::default(), Ok(Config::new(Game::Poe2))));
        let mut notices = NoticeWindows::default();
        let (success, _) = state.price_request("runes", "A", 10_000).unwrap();
        let (failure, _) = state.price_request("currency", "A", 10_000).unwrap();
        notices.queue_mut().push(
            UiNotice::new(FETCH_NOTICE, "갱신 중", NoticeLevel::Info),
            None,
        );
        state.cache.failed("fragments", "A", 10_000);
        state.cache.store("delirium", "A", 10_000, prices());
        notices.queue_mut().push(
            UiNotice::new(error_notice("fragments"), "실패", NoticeLevel::Error),
            None,
        );
        notices
            .queue_mut()
            .push(UiNotice::new("other", "유지", NoticeLevel::Info), None);
        state.disable(&mut notices);
        assert!(state.requests.idle());
        assert!(
            notices
                .queue_mut()
                .find(&error_notice("fragments"))
                .is_none()
        );
        assert!(notices.queue_mut().find("other").is_some());
        assert!(state.price_request("fragments", "A", 10_001).is_none());
        assert!(state.cache.price("delirium", "A", "iron-rune").is_ok());
        let still_showing = notices.queue_mut().find(FETCH_NOTICE).is_some();
        let late_success = state
            .requests
            .finish("runes", success, "A", "A", false, 10_001);
        let late_failure = state
            .requests
            .finish("currency", failure, "A", "A", false, 10_001);
        assert_eq!(
            (still_showing, late_success, late_failure),
            (false, view::PriceReply::Stale, view::PriceReply::Stale)
        );
        assert!(state.can_edit());
    }

    #[test]
    fn disabling_stash_allows_a_new_request_before_the_old_reply() {
        let mut state = StashState::new(Game::Poe2);
        let disk = state.begin_disk().unwrap();
        assert!(state.accept_disk(disk, PriceCache::default(), Ok(Config::new(Game::Poe2))));
        let (old, _) = state.price_request("runes", "A", 10_000).unwrap();
        state.disable(&mut NoticeWindows::default());
        let (new, _) = state
            .price_request("runes", "A", 10_001)
            .expect("다시 켠 뒤 새 요청");
        assert_eq!(
            state.requests.finish("runes", old, "A", "A", false, 10_002),
            view::PriceReply::Stale
        );
        assert!(!state.requests.idle());
        assert!(
            state
                .requests
                .finish("runes", new, "A", "A", false, 10_003)
                .accepted()
        );
    }

    #[test]
    fn returning_to_a_league_through_a_cached_one_does_not_reuse_its_old_request() {
        let mut state = StashState::new(Game::Poe2);
        let disk = state.begin_disk().unwrap();
        assert!(state.accept_disk(disk, PriceCache::default(), Ok(Config::new(Game::Poe2))));
        state.cache.store("runes", "B", 10_000, prices());
        let (old, _) = state.price_request("runes", "A", 10_000).unwrap();
        assert!(state.price_request("runes", "B", 10_001).is_none());
        let (new, _) = state
            .price_request("runes", "A", 10_002)
            .expect("돌아온 리그의 새 요청");
        assert_eq!(
            state.requests.finish("runes", old, "A", "A", false, 10_003),
            view::PriceReply::Stale
        );
        assert!(
            state
                .requests
                .finish("runes", new, "A", "A", false, 10_004)
                .accepted()
        );
    }

    #[test]
    fn disabling_stash_invalidates_the_disk_read_until_reenabled() {
        let mut state = StashState::new(Game::Poe1);
        let old = state.begin_disk().unwrap();
        state.disable(&mut NoticeWindows::default());
        assert!(!state.can_edit());
        assert!(!state.accept_disk(old, PriceCache::default(), Ok(Config::new(Game::Poe1))));
        let new = state.begin_disk().unwrap();
        assert_ne!(new, old);
        assert!(!state.can_edit());
        assert!(state.accept_disk(new, PriceCache::default(), Ok(Config::new(Game::Poe1))));
        assert!(state.can_edit());
    }

    #[test]
    fn stash_price_transition_rechecks_visible_group_in_both_reply_orders() {
        let mut outcomes = Vec::new();
        for fallback_first in [true, false] {
            let mut state = StashState::new(Game::Poe2);
            state.cache.store("runes", "Standard", 9_999, prices());
            let (currency, _) = state.price_request("currency", "", 10_000).unwrap();
            let (runes, _) = state.price_request("runes", "", 10_000).unwrap();
            let mut replies = [
                ("runes", runes, "Standard", false),
                ("currency", currency, "Fate", true),
            ];
            if !fallback_first {
                replies.reverse();
            }
            let mut displayed = state.display_league("runes", "");
            assert_eq!(displayed, "Standard");
            let mut retried = Vec::new();
            for (group, request, league, confirmed) in replies {
                let reply = state
                    .requests
                    .finish(group, request, "", league, confirmed, 10_000);
                if reply.accepted() {
                    state.cache.store(group, league, 10_000, prices());
                }
                if reply.refreshes(group, "runes") {
                    if let Some((_, known)) = state.price_request("runes", "", 10_000) {
                        retried.push(known.to_string());
                    }
                    displayed = state.display_league("runes", "");
                }
            }
            assert_eq!(retried, ["Fate"]);
            assert!(state.cache.price("runes", &displayed, "iron-rune").is_err());
            outcomes.push((displayed, state.requests.idle()));
        }
        assert_eq!(
            outcomes,
            [("Fate".to_owned(), false), ("Fate".to_owned(), false)]
        );
    }

    #[test]
    fn stash_price_transition_merges_disk_before_refreshing_open_tab() {
        let mut state = StashState::new(Game::Poe2);
        let id = state.begin_disk().unwrap();
        assert!(state.price_request("runes", "A", 10_000).is_none());
        let mut disk = PriceCache::default();
        disk.failed("runes", "A", 10_000);
        disk.store("currency", "A", 10_000, prices());
        disk.store("fragments", "A", 9_900, prices());
        state.cache.store("fragments", "A", 10_000, prices());
        assert!(state.accept_disk(id, disk, Ok(Config::new(Game::Poe2))));
        assert_eq!(state.cache.groups["fragments"].fetched_unix_secs, 10_000);
        assert!(!state.cache.stale("runes", "A", 10_001));
        assert!(state.price_request("runes", "A", 10_001).is_none());
        assert!(state.price_request("currency", "A", 10_001).is_none());
        assert!(state.requests.idle(), "실패 대기 중인 묶음에 다시 요청했다");
        assert!(
            state
                .price_request("runes", "A", 10_000 + 11 * 60)
                .is_some()
        );
        assert!(
            state
                .price_request("currency", "A", 10_000 + 61 * 60)
                .is_some()
        );
    }

    #[test]
    fn global_profile_choice_is_shared_and_keeps_tab_choices() {
        let mut state = StashState::new(Game::Poe2);
        state.profiles.insert(state.config.scope("runes1"), 2);
        assert_eq!(state.profile("runes1"), Some(2));

        state.config.use_global = true;
        state.profiles.insert(state.config.scope("runes1"), 1);
        assert_eq!(state.profile("runes2"), Some(1));

        state.config.use_global = false;
        assert_eq!(state.profile("runes1"), Some(2));
        assert_eq!(state.profile("runes2"), Some(0));
    }

    #[test]
    fn only_gap_edits_need_the_game_window() {
        let mut state = StashState::new(Game::Poe2);
        assert!(state.apply_edit(&Edit::UseGlobal(true), None));
        assert!(state.config.use_global);

        let wider = Edit::Gap {
            tab: "ritual".into(),
            wider: true,
        };
        assert!(!state.apply_edit(&wider, None));
        assert!(state.apply_edit(&wider, Some(1440)));
    }

    #[test]
    fn stash_price_transition_reattach_does_not_reopen_adopted_config() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = StashState::new(Game::Poe2);
        let first = state.begin_disk().unwrap();
        assert!(!state.can_edit());
        assert!(state.begin_disk().is_none());
        assert!(state.accept_disk(first, PriceCache::default(), Err("unreadable".into())));
        assert!(!state.can_edit());
        let retry = state.begin_disk().unwrap();
        assert!(!state.accept_disk(first, PriceCache::default(), Ok(Config::new(Game::Poe2))));
        assert!(state.accept_disk(
            retry,
            PriceCache::default(),
            sn::load_config(dir.path(), Game::Poe2)
        ));
        assert!(state.can_edit());
        let path = dir.path().join("stash_ninja.json");
        std::fs::write(&path, "{").unwrap();
        if let Some(id) = state.begin_disk() {
            state.accept_disk(
                id,
                PriceCache::default(),
                sn::load_config(dir.path(), Game::Poe2),
            );
        }
        assert!(path.exists(), "재연결이 이미 채택한 설정 파일을 옮겼다");
    }
}
