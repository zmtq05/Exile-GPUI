//! 룬 닌자와 창고 시세가 함께 읽는 poe.ninja 시세와 리그 목록. 받기, 저장, 알림을 여기서만 한다.

use super::Coordinator;
use crate::{
    app::{MenuInput, PriceInput},
    poe_ninja,
    session::{NoticeLevel, UiNotice},
    ui::toast::NoticeWindows,
};
use exile_core::{
    rune_ninja::NinjaLeague,
    stash_ninja::{
        GroupId, Price, PriceCache,
        view::{PriceReply, Requests},
    },
};
use gpui::AsyncApp;
use std::{collections::BTreeMap, sync::Arc};

const FETCH_NOTICE: &str = "prices";

/// 오류 알림은 진행 알림과 따로, 시세 묶음마다 둔다. 버린 옛 응답이나 다른 묶음의 성공이 이 묶음의 오류를 지우지 않는다.
fn error_notice(group: GroupId) -> String {
    format!("prices-error:{group}")
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Disk {
    #[default]
    Unloaded,
    Loading,
    Ready,
}

#[derive(Default)]
pub(super) struct PriceState {
    pub(super) cache: PriceCache,
    requests: Requests,
    disk: Disk,
    saves: Option<async_channel::Sender<PriceCache>>,
}

/// 한 번에 받을 묶음들. 리그 하나를 함께 쓴다.
#[derive(Debug)]
struct Batch {
    groups: Vec<(GroupId, Arc<str>)>,
    /// 비었으면 활성 리그를 먼저 찾는다.
    league: String,
    /// 활성 리그를 찾지 못했을 때 쓸 리그.
    fallback: String,
}

impl PriceState {
    fn accept_disk(&mut self, disk: PriceCache) {
        // 읽는 중 도착한 시세가 우선이다.
        for (group, entry) in disk.groups {
            self.cache.groups.entry(group).or_insert(entry);
        }
        if self.cache.leagues.is_empty() {
            self.cache.leagues = disk.leagues;
        }
        self.disk = Disk::Ready;
    }

    /// 상류 `Stash_PriceFetch`: 61분이 지났거나 리그가 바뀐 묶음만 다시 받는다.
    fn begin(&mut self, groups: &[GroupId], setting: &str, now: u64) -> Option<Batch> {
        if self.disk == Disk::Loading {
            return None;
        }
        self.requests.cancel_other_leagues(setting);
        let league = self.requests.league(setting);
        let groups: Vec<_> = groups
            .iter()
            .filter(|&&group| {
                if league.is_empty() {
                    !self.requests.waiting(group, now)
                } else {
                    self.cache.stale(group, &league, now)
                }
            })
            .copied()
            .collect();
        let groups: Vec<_> = groups
            .into_iter()
            .filter_map(|group| Some((group, self.requests.begin(group, setting)?)))
            .collect();
        // 목록을 못 받아도 저장해 둔 활성 리그의 시세를 Standard 시세로 덮지 않는다.
        let fallback = self
            .cache
            .leagues
            .first()
            .map_or("Standard", |league| &league.name)
            .to_owned();
        (!groups.is_empty()).then_some(Batch {
            groups,
            league,
            fallback,
        })
    }

    /// 빈 설정의 리그를 아직 모르면 마지막으로 받은 시세의 리그다.
    pub(super) fn display_league(&self, group: GroupId, setting: &str) -> String {
        let league = self.requests.league(setting);
        if league.is_empty()
            && let Some(last) = self.cache.groups.get(&group)
        {
            return last.league.clone();
        }
        league
    }

    /// 룬 닌자가 쓰는 영어 이름 → 엑잘티드 시세.
    pub(super) fn rune_prices(&self, setting: &str) -> BTreeMap<String, f64> {
        self.cache
            .exalted_by_name(|group| self.display_league(group, setting))
    }

    /// 시세를 쓰는 기능이 모두 꺼졌다. 받은 시세와 자동으로 고른 리그는 남긴다.
    fn cancel(&mut self, notices: &mut NoticeWindows) {
        self.requests.cancel_pending();
        notices.remove(FETCH_NOTICE);
    }
}

impl Coordinator {
    fn price_league_setting(&self) -> &str {
        self.settings.prices.league(self.app_state.game)
    }

    pub(super) fn display_price_league(&self, group: GroupId) -> String {
        self.prices
            .display_league(group, self.price_league_setting())
    }

    /// 실행하는 동안 한 번만 읽는다. 다 읽으면 열린 화면의 시세를 받는다.
    pub(super) fn load_prices(&mut self, cx: &AsyncApp) {
        if self.prices.disk != Disk::Unloaded {
            return;
        }
        self.prices.disk = Disk::Loading;
        let dir = self.dirs.state.clone();
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let cache = poe_ninja::load_cache(&dir, game);
                let _ = tx.try_send(MenuInput::Prices(PriceInput::Disk(cache)));
            })
            .detach();
    }

    pub(super) fn handle_price_input(&mut self, cx: &mut AsyncApp, input: PriceInput) {
        match input {
            PriceInput::Disk(cache) => {
                self.prices.accept_disk(cache);
                self.sync_price_leagues(cx, false);
                self.refresh_open_stash_prices(cx);
                self.update_rune_index(cx);
                self.refresh_rune_prices(cx, false);
            }
            PriceInput::Fetched {
                groups,
                league,
                leagues,
                results,
            } => self.handle_fetched_prices(cx, groups, &league, leagues, results),
            PriceInput::Leagues(result) => {
                let failed = result.is_none();
                if let Some(leagues) = result {
                    self.prices.cache.leagues = leagues;
                    self.save_prices(cx);
                }
                self.sync_price_leagues(cx, failed);
            }
        }
    }

    pub(super) fn refresh_prices(&mut self, cx: &AsyncApp, groups: &[GroupId], notify: bool) {
        let setting = self.price_league_setting().to_owned();
        let Some(Batch {
            groups,
            league: known,
            fallback,
        }) = self.prices.begin(groups, &setting, poe_ninja::unix())
        else {
            return;
        };
        if notify {
            self.windows.notices.push(UiNotice::new(
                FETCH_NOTICE,
                "poe.ninja 시세 갱신 중…",
                NoticeLevel::Info,
            ));
        }
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let leagues = if known.is_empty() {
                    poe_ninja::fetch_leagues(game)
                        .inspect_err(|e| log::warn!("poe.ninja 리그 목록: {e}"))
                        .ok()
                } else {
                    None
                };
                let league = match leagues.as_ref().and_then(|leagues| leagues.first()) {
                    Some(league) => league.name.clone(),
                    None if known.is_empty() => fallback,
                    None => known,
                };
                let names: Vec<_> = groups.iter().map(|&(group, _)| group).collect();
                let results = poe_ninja::fetch_groups(game, &names, &league);
                let _ = tx.try_send(MenuInput::Prices(PriceInput::Fetched {
                    groups,
                    league,
                    leagues,
                    results,
                }));
            })
            .detach();
    }

    fn handle_fetched_prices(
        &mut self,
        cx: &mut AsyncApp,
        groups: Vec<(GroupId, Arc<str>)>,
        league: &str,
        leagues: Option<Vec<NinjaLeague>>,
        results: Vec<Result<BTreeMap<String, Price>, String>>,
    ) {
        let now = poe_ninja::unix();
        let setting = self.price_league_setting().to_owned();
        let confirmed = leagues.is_some();
        let visible = self.open_stash_group();
        let mut replies = Vec::new();
        for ((group, request), result) in groups.into_iter().zip(results) {
            let reply = self
                .prices
                .requests
                .finish(group, request, &setting, league, confirmed, now);
            if reply.accepted() {
                match result {
                    Ok(prices) => {
                        self.prices.cache.store(group, league, now, prices);
                        self.windows.notices.remove(&error_notice(group));
                    }
                    Err(e) => {
                        log::warn!("poe.ninja 시세 {group}: {e}");
                        self.prices.cache.failed(group, league, now);
                        // 룬 닌자는 보상마다 시세 없음을 적으므로 보고 있는 창고 탭의 실패만 알린다.
                        if visible == Some(group) {
                            self.windows.notices.push(UiNotice::new(
                                error_notice(group),
                                "보관함 시세를 받지 못했습니다. 인터넷 연결을 확인하고 다시 시도하세요",
                                NoticeLevel::Error,
                            ));
                        }
                    }
                }
            }
            replies.push((group, reply));
        }
        if let Some(leagues) = leagues {
            self.prices.cache.leagues = leagues;
            self.sync_price_leagues(cx, false);
        }
        if replies.iter().any(|(_, reply)| reply.accepted()) {
            self.save_prices(cx);
            self.update_rune_index(cx);
        }
        if visible.is_some_and(|visible| {
            replies
                .iter()
                .any(|&(group, reply)| reply.refreshes(group, visible))
        }) {
            self.refresh_open_stash_prices(cx);
        }
        // 자동 리그가 정해졌으면 대체 리그로 받은 룬 시세를 다시 받는다.
        if replies.iter().any(|(_, reply)| {
            matches!(
                reply,
                PriceReply::LeagueMismatch | PriceReply::LeagueSelected
            )
        }) {
            self.refresh_rune_prices(cx, false);
        }
        if self.prices.requests.idle() {
            self.windows.notices.remove(FETCH_NOTICE);
        }
    }

    fn save_prices(&mut self, cx: &AsyncApp) {
        let tx = self.prices.saves.get_or_insert_with(|| {
            let dir = self.dirs.state.clone();
            let (tx, rx) = async_channel::bounded::<PriceCache>(1);
            cx.background_executor()
                .spawn(async move {
                    while let Ok(cache) = rx.recv().await {
                        poe_ninja::save_cache(&dir, &cache);
                    }
                })
                .detach();
            tx
        });
        let _ = tx.force_send(self.prices.cache.clone());
    }

    pub(super) fn remove_price_errors(&mut self) {
        for &group in self.prices.cache.groups.keys() {
            self.windows.notices.remove(&error_notice(group));
        }
    }

    /// 한 기능을 꺼도 다른 기능이 시세를 쓰고 있으면 계속 받는다.
    pub(super) fn cancel_unused_prices(&mut self) {
        if !self.settings.rune_ninja.enabled && !self.settings.stash_ninja.enabled {
            self.prices.cancel(&mut self.windows.notices);
        }
    }

    /// 설정 창의 리그 목록 새로 고침.
    pub(super) fn load_price_leagues(&self, cx: &AsyncApp) {
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let leagues = poe_ninja::fetch_leagues(game)
                    .inspect_err(|e| log::warn!("poe.ninja 리그 목록: {e}"))
                    .ok();
                let _ = tx.try_send(MenuInput::Prices(PriceInput::Leagues(leagues)));
            })
            .detach();
    }

    /// 방금 연 설정 창에 리그 목록과 창고 탭 설정을 보인다. 게임에 연결하기 전이면 목록을 먼저 읽는다.
    pub(super) fn sync_opened_settings(&mut self, cx: &mut AsyncApp) {
        self.load_prices(cx);
        self.sync_price_leagues(cx, false);
        self.sync_stash_settings(cx);
    }

    fn sync_price_leagues(&self, cx: &mut AsyncApp, failed: bool) {
        let Some((_, settings)) = self.settings_door.open.as_ref() else {
            return;
        };
        let leagues = self.prices.cache.leagues.clone();
        let _ = settings.handle().update(cx, |view, _, cx| {
            view.set_price_leagues(leagues, failed, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prices(name: &str) -> BTreeMap<String, Price> {
        [(
            "iron-rune".into(),
            Price {
                name: name.into(),
                units: [1.; 3],
                trend: vec![],
            },
        )]
        .into()
    }

    fn names(batch: &Batch) -> Vec<GroupId> {
        batch.groups.iter().map(|&(group, _)| group).collect()
    }

    fn request(
        state: &mut PriceState,
        group: GroupId,
        setting: &str,
        now: u64,
    ) -> Option<Arc<str>> {
        let batch = state.begin(&[group], setting, now)?;
        Some(Arc::clone(&batch.groups[0].1))
    }

    #[test]
    fn a_batch_asks_only_for_groups_that_are_stale_and_not_already_requested() {
        let mut state = PriceState::default();
        state
            .cache
            .store(GroupId::Runes, "A", 10_000, prices("Iron Rune"));
        state.cache.failed(GroupId::Idols, "A", 10_000);
        assert!(request(&mut state, GroupId::Currency, "A", 10_001).is_some());
        let groups = [
            GroupId::Runes,
            GroupId::Idols,
            GroupId::Currency,
            GroupId::Ritual,
            GroupId::Abyss,
        ];
        let batch = state.begin(&groups, "A", 10_001).unwrap();
        assert_eq!(names(&batch), [GroupId::Ritual, GroupId::Abyss]);
        assert_eq!(batch.league, "A");
        assert!(state.begin(&groups, "A", 10_001).is_none());
        assert_eq!(
            names(&state.begin(&groups, "A", 10_000 + 11 * 60).unwrap()),
            [GroupId::Idols]
        );
    }

    #[test]
    fn the_first_auto_league_reply_settles_the_whole_batch() {
        let mut state = PriceState::default();
        let batch = state
            .begin(&[GroupId::Runes, GroupId::Currency], "", 10_000)
            .unwrap();
        assert_eq!((&*batch.league, &*batch.fallback), ("", "Standard"));
        let replies: Vec<_> = batch
            .groups
            .into_iter()
            .map(|(group, request)| {
                state
                    .requests
                    .finish(group, request, "", "Fate", true, 10_000)
            })
            .collect();
        assert_eq!(replies, [PriceReply::LeagueSelected, PriceReply::Accepted]);
        assert_eq!(state.display_league(GroupId::Runes, ""), "Fate");
    }

    #[test]
    fn rune_prices_hide_another_league_and_return_with_it() {
        let mut state = PriceState::default();
        state
            .cache
            .store(GroupId::Runes, "A", 10_000, prices("Iron Rune"));
        assert!(state.rune_prices("A").contains_key("Iron Rune"));
        assert!(state.rune_prices("B").is_empty());
        // 자동으로 고를 리그를 아직 모르면 마지막 시세를 보여 준다.
        assert!(state.rune_prices("").contains_key("Iron Rune"));
        assert!(request(&mut state, GroupId::Runes, "B", 10_001).is_some());
        assert!(state.rune_prices("A").contains_key("Iron Rune"));
    }

    #[test]
    fn cancelling_rejects_late_prices_and_keeps_received_ones() {
        let mut state = PriceState::default();
        let mut notices = NoticeWindows::default();
        let late = request(&mut state, GroupId::Runes, "A", 10_000).unwrap();
        state
            .cache
            .store(GroupId::Delirium, "A", 10_000, prices("x"));
        for id in [FETCH_NOTICE, "other"] {
            notices
                .queue_mut()
                .push(UiNotice::new(id, "글", NoticeLevel::Info), None);
        }
        state.cancel(&mut notices);
        assert!(state.requests.idle());
        assert!(notices.queue_mut().find(FETCH_NOTICE).is_none());
        assert!(notices.queue_mut().find("other").is_some());
        assert!(
            state
                .cache
                .price(GroupId::Delirium, "A", "iron-rune")
                .is_ok()
        );
        // 다시 켜면 옛 응답을 기다리지 않고 새로 묻는다.
        let new = request(&mut state, GroupId::Runes, "A", 10_001).expect("새 요청");
        assert_eq!(
            state
                .requests
                .finish(GroupId::Runes, late, "A", "A", false, 10_002),
            PriceReply::Stale
        );
        assert!(
            state
                .requests
                .finish(GroupId::Runes, new, "A", "A", false, 10_003)
                .accepted()
        );
    }

    #[test]
    fn returning_to_a_league_through_a_cached_one_does_not_reuse_its_old_request() {
        let mut state = PriceState::default();
        state.cache.store(GroupId::Runes, "B", 10_000, prices("x"));
        let old = request(&mut state, GroupId::Runes, "A", 10_000).unwrap();
        assert!(request(&mut state, GroupId::Runes, "B", 10_001).is_none());
        let new = request(&mut state, GroupId::Runes, "A", 10_002).expect("돌아온 리그의 새 요청");
        assert_eq!(
            state
                .requests
                .finish(GroupId::Runes, old, "A", "A", false, 10_003),
            PriceReply::Stale
        );
        assert!(
            state
                .requests
                .finish(GroupId::Runes, new, "A", "A", false, 10_004)
                .accepted()
        );
    }

    #[test]
    fn a_confirmed_league_replaces_a_fallback_in_both_reply_orders() {
        for fallback_first in [true, false] {
            let mut state = PriceState::default();
            state
                .cache
                .store(GroupId::Runes, "Standard", 9_999, prices("x"));
            let currency = request(&mut state, GroupId::Currency, "", 10_000).unwrap();
            let runes = request(&mut state, GroupId::Runes, "", 10_000).unwrap();
            assert_eq!(state.display_league(GroupId::Runes, ""), "Standard");
            let mut replies = [
                (GroupId::Runes, runes, "Standard", false),
                (GroupId::Currency, currency, "Fate", true),
            ];
            if !fallback_first {
                replies.reverse();
            }
            let mut retried = Vec::new();
            for (group, request, league, confirmed) in replies {
                let reply = state
                    .requests
                    .finish(group, request, "", league, confirmed, 10_000);
                if reply.accepted() {
                    state.cache.store(group, league, 10_000, prices("x"));
                }
                if reply.refreshes(group, GroupId::Runes) {
                    retried.extend(state.begin(&[GroupId::Runes], "", 10_000).map(|b| b.league));
                }
            }
            assert_eq!(retried, ["Fate"]);
            assert_eq!(state.display_league(GroupId::Runes, ""), "Fate");
            assert!(
                state
                    .cache
                    .price(GroupId::Runes, "Fate", "iron-rune")
                    .is_err()
            );
        }
    }

    #[test]
    fn disk_prices_merge_before_the_first_request() {
        let mut state = PriceState {
            disk: Disk::Loading,
            ..Default::default()
        };
        assert!(request(&mut state, GroupId::Runes, "A", 10_000).is_none());
        let league = |name: &str| NinjaLeague {
            name: name.into(),
            display_name: name.into(),
        };
        let mut disk = PriceCache {
            leagues: vec![league("A")],
            ..Default::default()
        };
        disk.failed(GroupId::Runes, "A", 10_000);
        disk.store(GroupId::Currency, "A", 10_000, prices("x"));
        disk.store(GroupId::Fragments, "A", 9_900, prices("x"));
        state
            .cache
            .store(GroupId::Fragments, "A", 10_000, prices("x"));
        state.accept_disk(disk);
        assert_eq!(state.cache.leagues, [league("A")]);
        // 리그 목록을 다시 받지 못하면 저장해 둔 활성 리그로 받는다.
        assert_eq!(
            state.begin(&[GroupId::Idols], "", 10_001).unwrap().fallback,
            "A"
        );
        assert_eq!(
            state.cache.groups[&GroupId::Fragments].fetched_unix_secs,
            10_000
        );
        assert!(
            state
                .begin(&[GroupId::Runes, GroupId::Currency], "A", 10_001)
                .is_none()
        );
        assert!(request(&mut state, GroupId::Runes, "A", 10_000 + 11 * 60).is_some());
        assert!(request(&mut state, GroupId::Currency, "A", 10_000 + 61 * 60).is_some());
    }

    #[test]
    fn cached_prices_and_leagues_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = PriceCache {
            leagues: vec![NinjaLeague {
                name: "A".into(),
                display_name: "리그".into(),
            }],
            ..Default::default()
        };
        cache.store(GroupId::Runes, "A", 10_000, prices("Iron Rune"));
        poe_ninja::save_cache(dir.path(), &cache);
        assert_eq!(
            poe_ninja::load_cache(dir.path(), exile_core::game::Game::Poe2),
            cache
        );
    }
}
