//! 창고 시세 오버레이를 여닫고, 커서·숫자키·시세 결과를 받아 다시 그린다.

use super::{Coordinator, overlays::overlay_open_failed};
use crate::{
    app::MenuInput,
    copy::{feature, notice},
    rune_ninja::economy,
    session::{NoticeLevel, UiNotice},
    stash_ninja::{self as sn, Frame, OpenTab},
    ui::{stash_ninja::StashNinjaWindow, text_input::TextInputClipboard, theme},
};
use exile_core::{
    game::Game,
    geometry::PhysicalPoint,
    http_identity,
    stash_ninja::{
        Price, PriceCache, SlotKind, active_profile,
        config::{Config, Edit, bookmark_regex},
        view::{self, Mode},
    },
};
use exile_platform::hook::{StashKey, StashKeys};
use gpui::{AsyncApp, Task};
use std::{collections::BTreeMap, time::Duration};

/// 상류 주 반복문의 커서 확인 간격과 비슷하게 둔다.
const CURSOR_POLL: Duration = Duration::from_millis(30);

const FETCH_NOTICE: &str = "stash-prices";

/// 오류 알림은 진행 알림과 따로, 시세 묶음마다 둔다. 버린 옛 응답이나 다른 묶음의 성공이 이 묶음의 오류를 지우지 않는다.
fn error_notice(group: &str) -> String {
    format!("stash-prices-error:{group}")
}

#[derive(Default)]
pub(super) struct StashState {
    cache: PriceCache,
    disk_request: u64,
    loading: bool,
    requests: view::Requests,
    /// 탭마다 고른 프로필(상류 `settings.stash[tab].profile`). 상류처럼 실행 동안만 기억한다.
    profiles: BTreeMap<String, usize>,
    /// 탭별 간격·폴더·프로필과 공통 프로필(상류 `stash-ninja.ini`).
    config: Config,
    /// 한 번 읽은 뒤에는 다시 읽지 않는다. 저장 중인 파일을 옛 값으로 덮지 않게 한다.
    /// 읽기 전이나 읽지 못했을 때는 고칠 수 없다.
    config_loaded: bool,
    /// 설정 파일을 읽지 못한 까닭. 원본을 덮지 않게 기본값으로 그리기만 한다.
    config_error: Option<String>,
    config_saves: Option<async_channel::Sender<Config>>,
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

struct OpenStash {
    id: u64,
    tab: OpenTab,
    hover: Option<usize>,
    /// 창을 연 뒤 아직 커서를 한 번도 보지 않았다. 첫 위치는 이동이 아니라 기준이다.
    first_cursor: bool,
    /// 마지막으로 그린 북마크 목록의 정규식 칸. 누르면 정규식을 복사한다.
    regex: Option<view::Rect>,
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

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

impl Coordinator {
    pub(super) fn load_stash_cache(&mut self, cx: &AsyncApp) {
        self.stash.disk_request += 1;
        let id = self.stash.disk_request;
        self.stash.loading = true;
        let dir = self.dirs.state.clone();
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = tx.try_send(MenuInput::StashNinjaDisk(
                    id,
                    sn::load_cache(&dir),
                    sn::load_config(&dir, game),
                ));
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
        if self.stash.disk_request != id {
            return;
        }
        self.stash.loading = false;
        if !self.stash.config_loaded {
            match config {
                Ok(config) => {
                    self.stash.config = config;
                    self.stash.config_loaded = true;
                    self.stash.config_error = None;
                }
                Err(e) => {
                    log::warn!("창고 시세 설정: {e}");
                    self.windows.notices.push(UiNotice::new(
                        "stash-config",
                        format!("창고 시세 탭 설정을 읽지 못해 기본값으로 보여 줍니다: {e}"),
                        NoticeLevel::Error,
                    ));
                    self.stash.config_error = Some(e);
                }
            }
            if let Some(tab) = self.stash.open.as_ref().map(|o| o.tab.tab) {
                self.show_stash_tab(cx, tab);
            }
            self.sync_stash_settings(cx);
        }
        // 디스크를 읽는 동안 받은 시세가 있으면 그쪽이 새것이다.
        for (group, entry) in cache.groups {
            self.stash.cache.groups.entry(group).or_insert(entry);
        }
        if let Some(group) = self.stash.open.as_ref().map(|o| o.tab.group().to_owned()) {
            self.refresh_stash_prices(cx, &group, false);
            self.redraw_stash(cx);
        }
    }

    /// 캐시를 견줄 리그. 빈 설정은 이번 실행에서 자동으로 고른 리그다.
    fn stash_league(&self) -> String {
        self.stash.requests.league(self.stash_league_setting())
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
        if self.stash.loading {
            return;
        }
        let league = self.stash_league();
        let now = economy::unix();
        let fresh = if league.is_empty() {
            self.stash.requests.waiting(group, now)
        } else {
            !self.stash.cache.stale(group, &league, now)
        };
        if fresh {
            return;
        }
        let setting = self.stash_league_setting().to_owned();
        if !self.stash.requests.begin(group, &setting) {
            return;
        }
        if notify {
            self.windows.notices.push(UiNotice::new(
                FETCH_NOTICE,
                "창고 시세 갱신 중…",
                NoticeLevel::Info,
            ));
        }
        // 설정값이나 이번 실행에서 확인한 리그가 있으면 목록을 다시 받지 않는다.
        let known = league;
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
                                    Some(league) => (league, true),
                                    None => ("Standard".to_owned(), false),
                                }
                            } else {
                                (known, false)
                            };
                            let result = sn::fetch_group(game, &group, &league, &agent);
                            (league, confirmed, result)
                        }
                        Err(e) => (known, false, Err(e.to_string())),
                    };
                let _ = tx.try_send(MenuInput::StashNinjaPrices {
                    group,
                    setting,
                    league,
                    confirmed,
                    result,
                });
            })
            .detach();
    }

    pub(super) fn handle_stash_prices(
        &mut self,
        cx: &mut AsyncApp,
        group: String,
        setting: String,
        league: String,
        confirmed: bool,
        result: Result<BTreeMap<String, Price>, String>,
    ) {
        // 받는 동안 리그 설정이 바뀌었으면 옛 설정의 응답은 버린다. 새 설정은 따로 받거나 캐시가 이미 신선하다.
        // 확인한 자동 리그와 다른 대체 응답도 버린다.
        let now = economy::unix();
        let current_setting = self.stash_league_setting().to_owned();
        let current = self.stash.requests.finish(
            &group,
            &setting,
            &current_setting,
            &league,
            confirmed.then_some(league.as_str()),
            now,
        );
        if self.stash.requests.idle() {
            self.windows.notices.remove(FETCH_NOTICE);
        }
        if !current {
            return;
        }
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
        if self
            .stash
            .open
            .as_ref()
            .is_some_and(|o| o.tab.group() == group)
        {
            self.redraw_stash(cx);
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
        let controller = self.settings.stash_ninja.controller_mode;
        match sn::pick_tab(
            self.app_state.game,
            name,
            client,
            rect.height as i32,
            controller,
            &self.stash.config,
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
            rect.height as i32,
            self.settings.stash_ninja.controller_mode,
            &self
                .stash
                .config
                .tab(&sn::layout(self.app_state.game).tabs[tab].id),
        );
        self.refresh_stash_prices(cx, open.group(), true);
        let frame = self.stash_frame(cx, &open, None);
        let regex = frame.bookmarks.as_ref().and_then(|b| b.regex);
        let window = match StashNinjaWindow::open(cx, rect, scale, frame) {
            Ok(window) => window,
            Err(e) => {
                log::warn!("창고 시세 창: {e:#}");
                self.windows
                    .notices
                    .push(overlay_open_failed(feature::STASH_NINJA));
                return;
            }
        };
        self.stash.next_id += 1;
        let id = self.stash.next_id;
        if let Some(hook) = self.attached.as_ref().and_then(|a| a.hook.as_deref()) {
            hook.watch_overlay_escape(Some(id));
        }
        self.stash.open = Some(OpenStash {
            id,
            tab: open,
            hover: None,
            first_cursor: true,
            regex,
            down: exile_platform::mouse_pos::primary_button_down(),
            window,
            _poll: self.poll_stash_cursor(cx, id),
        });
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
                match tx.try_send(MenuInput::StashNinjaCursor {
                    id,
                    point: state.0,
                    down: state.1,
                }) {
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
        let hover = point.and_then(|p| {
            let client = PhysicalPoint {
                x: p.x - origin.0,
                y: p.y - origin.1,
            };
            view::hover_at(&open.tab.slots, client, open.tab.height, open.tab.offset)
        });
        let pressed = down && !open.down;
        open.down = down;
        // 상류는 정규식 칸 클릭을 가로채지만 이 창은 클릭을 통과시켜 게임도 같은 클릭을 받는다.
        if pressed
            && let Some(p) = point
            && open.regex.is_some_and(|r| {
                r.contains(PhysicalPoint {
                    x: p.x - origin.0,
                    y: p.y - origin.1,
                })
            })
        {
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
    pub(super) fn handle_stash_digit(&mut self, cx: &mut AsyncApp, index: usize) {
        let Some(tab) = self.stash.open.as_ref().map(|o| o.tab.id().to_owned()) else {
            return;
        };
        let profiles = self.stash.config.profiles(&tab);
        let current = self.stash_profile(&tab);
        // 시험 표시에서는 고른 프로필이 없어 상류처럼 아무 숫자키나 시세로 돌아간다.
        let current = (!self.stash.numbers).then_some(current).flatten();
        if let Some(next) = view::digit_profile(&profiles, current, index) {
            self.stash.profiles.insert(tab, next);
            self.stash.numbers = false;
            self.redraw_stash(cx);
        }
    }

    /// 그 탭에서 고른 프로필. 꺼진 프로필이면 켜진 첫 프로필이다.
    fn stash_profile(&self, tab: &str) -> Option<usize> {
        active_profile(
            &self.stash.config.profiles(tab),
            self.stash.profiles.get(tab).copied().unwrap_or(0),
        )
    }

    fn stash_frame(&self, cx: &AsyncApp, open: &OpenTab, hover: Option<usize>) -> Frame {
        let profiles = self.stash.config.profiles(open.id());
        let tab = self.stash.config.tab(open.id());
        let set = self.stash_bookmark_set(open.id());
        // 정규식 복사와 같이 데이터 팩의 한국어 이름으로 적는다.
        let names: BTreeMap<String, String> = if tab.bookmarking {
            let pack = self
                .model
                .read_with(cx, |model, _| std::sync::Arc::clone(model.session.pack()));
            tab.bookmarks[set]
                .keys()
                .map(|n| {
                    let local = exile_core::stash_ninja::local_name(&pack.items, n);
                    (n.clone(), local.to_owned())
                })
                .collect()
        } else {
            BTreeMap::new()
        };
        let bookmarks = tab.bookmarking.then(|| view::Bookmarks {
            set,
            items: &tab.bookmarks[set],
            names: &names,
        });
        let mode = if self.stash.numbers {
            Mode::Numbers
        } else {
            Mode::Prices(self.stash_profile(open.id()))
        };
        let group = open.group();
        // 빈 설정의 리그를 아직 모르면 마지막으로 받은 시세를 그대로 보여 준다.
        let league = match self.stash_league() {
            league if league.is_empty() => self
                .stash
                .cache
                .groups
                .get(group)
                .map(|g| g.league.clone())
                .unwrap_or_default(),
            league => league,
        };
        let app_font = cx.update(|cx| cx.global::<theme::Theme>().font_size);
        view::frame(
            open,
            &profiles,
            mode,
            |id| self.stash.cache.price(group, &league, id),
            bookmarks,
            hover,
            &league,
            &self.settings.stash_ninja,
            u32::from(app_font),
        )
    }

    fn redraw_stash(&mut self, cx: &mut AsyncApp) {
        let Some(open) = &self.stash.open else {
            return;
        };
        let frame = self.stash_frame(cx, &open.tab, open.hover);
        let regex = frame.bookmarks.as_ref().and_then(|b| b.regex);
        open.window.update(cx, frame);
        if let Some(open) = self.stash.open.as_mut() {
            open.regex = regex;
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
                self.stash.config_loaded && self.stash.config.tab(open.tab.id()).bookmarking;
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
        if !self.stash.config_loaded || !self.stash.config.tab(&tab).bookmarking {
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
                self.save_stash_config(cx);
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
                let _ = tx.try_send(MenuInput::StashNinjaRegexCopied(copied));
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
            hook.watch_overlay_escape(None);
            hook.watch_stash_keys(StashKeys::default());
        }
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
        let config = if self.stash.config_loaded {
            Ok(Some(self.stash.config.clone()))
        } else {
            self.stash.config_error.clone().map_or(Ok(None), Err)
        };
        let _ = settings.handle().update(cx, |view, _, cx| {
            view.set_stash_config(config, tab, cx);
        });
    }

    /// 상류 `Settings_stash2`: 고치는 즉시 저장하고 오버레이를 다시 그린다.
    /// 간격을 고치면 칸마다 번호를 적어 맞는지 보게 한다.
    pub(super) fn handle_stash_edit(&mut self, cx: &mut AsyncApp, edit: &Edit) {
        if !self.stash.config_loaded {
            return;
        }
        let Some(height) = self.attached.as_ref().map(|a| a.rect.height as i32) else {
            return;
        };
        let layout = sn::layout(self.app_state.game);
        let default_gap = |id: &str| {
            layout
                .tab(id)
                .map_or(0, |i| layout.tabs[i].default_gap(height))
        };
        if !self.stash.config.apply(edit, default_gap) {
            self.sync_stash_settings(cx);
            return;
        }
        self.save_stash_config(cx);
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

    fn save_stash_config(&mut self, cx: &AsyncApp) {
        let tx = self.stash.config_saves.get_or_insert_with(|| {
            let dir = self.dirs.state.clone();
            let (tx, rx) = async_channel::bounded::<Config>(1);
            cx.background_executor()
                .spawn(async move {
                    while let Ok(config) = rx.recv().await {
                        sn::save_config(&dir, &config);
                    }
                })
                .detach();
            tx
        });
        let _ = tx.force_send(self.stash.config.clone());
    }

    /// 창을 닫고 다시 열 탭도 잊는다.
    pub(super) fn close_stash(&mut self, cx: &mut AsyncApp) {
        self.close_stash_window(cx);
        self.stash.suspended = None;
        self.sync_stash_settings(cx);
    }

    pub(super) fn handle_stash_escape(&mut self, cx: &mut AsyncApp, id: u64) {
        if self.stash.open.as_ref().is_some_and(|o| o.id == id) {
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
                self.close_stash(cx);
                self.stash.disk_request += 1;
                self.stash.loading = false;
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
