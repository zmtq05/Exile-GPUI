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
        GroupId, PriceCache, PriceGroup,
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
    pub(super) rune_expiry: Option<u64>,
    requests: Requests,
    auto_retries: BTreeMap<(String, GroupId), u64>,
    issued_revision: u64,
    league_revision: u64,
    disk: Disk,
    saves: Option<async_channel::Sender<PriceCache>>,
}

/// 설정 창에서 부른 리그 목록 조회의 끝.
#[derive(Debug, PartialEq, Eq)]
enum LeagueLookup {
    /// 그 뒤에 연 창이 있어 버렸다.
    Superseded,
    Failed,
    /// 자동 리그가 확정되거나 임시 리그가 바뀌면 시세를 다시 받는다.
    Updated {
        refresh: bool,
    },
}

/// 한 번에 받을 묶음들. 리그 하나를 함께 쓴다.
#[derive(Debug)]
struct Batch {
    groups: Vec<(GroupId, Arc<str>)>,
    /// 비었으면 활성 리그를 먼저 찾는다.
    league: String,
    /// 활성 리그가 캐시와 같을 때 다시 받을 필요가 없는 묶음.
    cached: BTreeMap<String, Vec<GroupId>>,
    /// 활성 리그를 찾지 못했을 때 쓸 리그.
    fallback: String,
}

impl PriceState {
    fn next_revision(&mut self) -> u64 {
        self.issued_revision += 1;
        self.issued_revision
    }

    fn accept_prices(
        &mut self,
        group: GroupId,
        league: &str,
        incoming: Option<PriceGroup>,
        now: u64,
    ) {
        if let Some(incoming) = incoming {
            if !self.cache.groups.get(&group).is_some_and(|cached| {
                cached.league == league
                    && !cached.prices.is_empty()
                    && cached.fetched_unix_secs > incoming.fetched_unix_secs
            }) {
                self.cache
                    .store(group, league, incoming.fetched_unix_secs, incoming.prices);
            }
            // 이미 갱신 주기를 넘긴 미러 시세는 즉시 다시 요청하지 않는다.
            if self.cache.stale(group, league, now) {
                self.cache.failed(group, league, now);
            }
        }
        self.requests.use_prices(group, league, &self.cache);
        if let Some(deadline) = self.auto_retries.get_mut(&(league.into(), group))
            && let Some(refresh) = self
                .cache
                .groups
                .get(&group)
                .and_then(|g| g.refresh_at(league))
        {
            *deadline = (*deadline).min(refresh);
        }
    }

    /// 새 창이 열렸으면 이전 조회가 목록까지 되돌리지 못하게 한다.
    /// 창을 닫기만 했다면 성공한 목록은 다음에 쓰도록 저장한다.
    fn finish_leagues(
        &mut self,
        latest_window: u64,
        requested_by: u64,
        setting: &str,
        result: Option<poe_ninja::LeagueList>,
    ) -> LeagueLookup {
        if requested_by != latest_window {
            return LeagueLookup::Superseded;
        }
        let Some(list) = result else {
            return LeagueLookup::Failed;
        };
        if !list.confirmed && !self.requests.league("").is_empty() {
            return LeagueLookup::Updated { refresh: false };
        }
        let previous = self.display_league(setting);
        self.league_revision = self.next_revision();
        self.cache.leagues = list.leagues;
        let refresh = if list.confirmed {
            self.cache
                .leagues
                .first()
                .is_some_and(|league| self.requests.confirm_auto(setting, &league.name))
        } else if previous != self.display_league(setting) {
            // 임시 리그끼리는 설정이 모두 빈 문자열이므로 이전 요청과 재시도 시각을 버린다.
            self.requests = Requests::default();
            true
        } else {
            false
        };
        LeagueLookup::Updated { refresh }
    }

    fn finish_request(
        &mut self,
        group: GroupId,
        request: Arc<str>,
        setting: &str,
        league: &str,
        discovery: Option<&(u64, poe_ninja::LeagueList)>,
        now: u64,
    ) -> PriceReply {
        // 목록을 못 받았거나 이전 목록이면 요청을 시작할 때 고른 리그가 이미 바뀌었을 수 있다.
        let can_select = discovery
            .is_some_and(|(revision, list)| list.confirmed || *revision >= self.league_revision);
        if request.is_empty() && !can_select {
            let current = self.display_league(setting);
            if !current.is_empty() && current != league {
                if self.requests.remove_pending(group, &request) && setting.trim().is_empty() {
                    return PriceReply::LeagueMismatch;
                }
                return PriceReply::Stale;
            }
        }
        let confirmed = discovery.is_some_and(|(_, list)| list.confirmed);
        let reply = self
            .requests
            .finish(group, request, setting, league, confirmed, now);
        if reply.accepted() && self.requests.league(setting).is_empty() {
            self.auto_retries.insert(
                (league.into(), group),
                now.saturating_add(exile_core::stash_ninja::RETRY_SECS),
            );
        }
        reply
    }

    fn discovered_leagues(
        &mut self,
        revision: u64,
        leagues: Vec<NinjaLeague>,
        replies: &[(GroupId, PriceReply)],
    ) -> bool {
        // 자동 리그를 처음 확정한 원본 응답은 그사이 갱신된 임시 목록보다 우선한다.
        if revision < self.league_revision
            && !replies
                .iter()
                .any(|(_, reply)| *reply == PriceReply::LeagueSelected)
        {
            return false;
        }
        self.league_revision = self.league_revision.max(revision);
        self.cache.leagues = leagues;
        true
    }

    /// 설정 창에서 목록이 먼저 도착한 경우 합쳐진 캐시를 저장한다.
    fn accept_disk(&mut self, disk: PriceCache) -> bool {
        // 읽는 중 도착한 시세가 우선이다.
        for (group, entry) in disk.groups {
            self.cache.groups.entry(group).or_insert(entry);
        }
        self.disk = Disk::Ready;
        if self.cache.leagues.is_empty() {
            self.cache.leagues = disk.leagues;
            false
        } else {
            self.cache.leagues != disk.leagues
        }
    }

    pub(super) fn cancel_other_leagues(&mut self, setting: &str) {
        self.requests.cancel_other_leagues(setting);
        if !setting.trim().is_empty() {
            self.auto_retries.clear();
        }
    }

    /// 상류 `Stash_PriceFetch`: 61분이 지났거나 리그가 바뀐 묶음만 다시 받는다.
    fn begin(&mut self, groups: &[GroupId], setting: &str, now: u64) -> Option<Batch> {
        if self.disk == Disk::Loading {
            return None;
        }
        self.cancel_other_leagues(setting);
        let league = self.requests.league(setting);
        self.auto_retries.retain(|_, at| *at > now);
        let fallback = if league.is_empty() {
            self.requests
                .fallback_league(&self.cache)
                .unwrap_or("Standard")
                .to_owned()
        } else {
            String::new()
        };
        let mut pending = Vec::new();
        for &group in groups {
            let needed = if league.is_empty() {
                !self.auto_retries.contains_key(&(fallback.clone(), group))
            } else {
                self.cache.stale(group, &league, now)
            };
            if needed && let Some(token) = self.requests.begin(group, setting) {
                pending.push((group, token));
            }
        }
        if pending.is_empty() {
            return None;
        }
        let mut cached = BTreeMap::<String, Vec<GroupId>>::new();
        if league.is_empty() {
            for &(group, _) in &pending {
                let Some(entry) = self.cache.groups.get(&group) else {
                    continue;
                };
                if !self.cache.stale(group, &entry.league, now) {
                    cached.entry(entry.league.clone()).or_default().push(group);
                }
                for (name, retry) in &entry.other_retries {
                    if now < *retry {
                        cached.entry(name.clone()).or_default().push(group);
                    }
                }
            }
        }
        Some(Batch {
            groups: pending,
            league,
            cached,
            fallback,
        })
    }

    fn display_league(&self, setting: &str) -> String {
        let league = self.requests.league(setting);
        if league.is_empty() {
            self.requests
                .fallback_league(&self.cache)
                .unwrap_or_default()
                .to_owned()
        } else {
            league
        }
    }

    /// 룬 닌자가 쓰는 영어 이름 → 엑잘티드 시세.
    pub(super) fn rune_prices(
        &self,
        setting: &str,
    ) -> BTreeMap<String, exile_core::stash_ninja::RuneQuote> {
        self.cache.exalted_by_name(&self.display_league(setting))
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

    pub(super) fn display_price_league(&self) -> String {
        self.prices.display_league(self.price_league_setting())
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

    pub(super) async fn handle_price_input(&mut self, cx: &mut AsyncApp, input: PriceInput) {
        match input {
            PriceInput::Disk(cache) => {
                if self.prices.accept_disk(cache) {
                    self.save_prices(cx);
                }
                self.sync_price_leagues(cx, None);
                self.refresh_open_stash_prices(cx).await;
                self.update_rune_index(cx);
                self.refresh_rune_prices(cx, false);
            }
            PriceInput::Fetched {
                groups,
                league,
                leagues,
                results,
            } => {
                self.handle_fetched_prices(cx, groups, &league, leagues, results)
                    .await
            }
            PriceInput::Leagues(id, result) => {
                let setting = self.price_league_setting().to_owned();
                let lookup =
                    self.prices
                        .finish_leagues(self.settings_door.last_id, id, &setting, result);
                let failed = match lookup {
                    LeagueLookup::Superseded => return,
                    LeagueLookup::Failed => true,
                    LeagueLookup::Updated { refresh } => {
                        if refresh {
                            self.refresh_open_stash_prices(cx).await;
                            self.start_rune_prices(cx);
                        }
                        if self.prices.disk != Disk::Loading {
                            self.save_prices(cx);
                        }
                        false
                    }
                };
                self.sync_price_leagues(cx, Some(failed));
            }
        }
    }

    pub(super) fn refresh_prices(&mut self, cx: &AsyncApp, groups: &[GroupId], notify: bool) {
        let setting = self.price_league_setting().to_owned();
        let Some(batch) = self.prices.begin(groups, &setting, poe_ninja::unix()) else {
            return;
        };
        if notify {
            self.windows.notices.push(UiNotice::new(
                FETCH_NOTICE,
                "poe.ninja 시세 갱신 중…",
                NoticeLevel::Info,
            ));
        }
        let revision = self.prices.next_revision();
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let mut mirror = None;
                let mut leagues = if batch.league.is_empty() {
                    poe_ninja::fetch_leagues(game, &mut mirror)
                        .inspect_err(|e| log::warn!("poe.ninja 리그 목록: {e}"))
                        .ok()
                } else {
                    None
                };
                let league = match leagues.as_ref().and_then(|list| list.leagues.first()) {
                    Some(league) => league.name.clone(),
                    None if batch.league.is_empty() => batch.fallback,
                    None => batch.league,
                };
                let cached = batch.cached.get(&league).map_or(&[][..], Vec::as_slice);
                poe_ninja::fetch_groups(
                    game,
                    batch.groups,
                    &league,
                    cached,
                    mirror,
                    |groups, results| {
                        let _ = tx.try_send(MenuInput::Prices(PriceInput::Fetched {
                            groups,
                            league: league.clone(),
                            leagues: leagues.take().map(|list| (revision, list)),
                            results,
                        }));
                    },
                );
            })
            .detach();
    }

    async fn handle_fetched_prices(
        &mut self,
        cx: &mut AsyncApp,
        groups: Vec<(GroupId, Arc<str>)>,
        league: &str,
        leagues: Option<(u64, poe_ninja::LeagueList)>,
        results: Vec<poe_ninja::GroupResult>,
    ) {
        let now = poe_ninja::unix();
        let setting = self.price_league_setting().to_owned();
        let visible = self.open_stash_group();
        let previous_league = self.display_price_league();
        let mut replies = Vec::with_capacity(groups.len());
        let mut prices_changed = false;
        for ((group, request), result) in groups.into_iter().zip(results) {
            let reply =
                self.prices
                    .finish_request(group, request, &setting, league, leagues.as_ref(), now);
            if reply.accepted() {
                prices_changed |= !matches!(result, Ok(None));
                match result {
                    Ok(prices) => {
                        if prices.is_some() {
                            self.windows.notices.remove(&error_notice(group));
                        }
                        self.prices.accept_prices(group, league, prices, now);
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
        if replies.iter().any(|(_, reply)| reply.accepted()) {
            let mut save = prices_changed;
            // 버린 요청의 목록이 다음 자동 선택의 기준을 덮지 않게 한다.
            if let Some((revision, list)) = leagues
                && (list.confirmed || self.prices.requests.league("").is_empty())
                && self
                    .prices
                    .discovered_leagues(revision, list.leagues, &replies)
            {
                self.sync_price_leagues(cx, None);
                save = true;
            }
            if save {
                self.save_prices(cx);
            }
            if prices_changed || previous_league != self.display_price_league() {
                self.update_rune_index(cx);
            }
        }
        if visible.is_some_and(|visible| {
            previous_league != self.display_price_league()
                || replies
                    .iter()
                    .any(|&(group, reply)| reply.refreshes(group, visible))
        }) {
            self.refresh_open_stash_prices(cx).await;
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
    pub(super) fn load_price_leagues(&self, cx: &AsyncApp, id: u64) {
        let game = self.app_state.game;
        let tx = self.menu_tx.clone();
        cx.background_executor()
            .spawn(async move {
                let leagues = poe_ninja::fetch_leagues(game, &mut None)
                    .inspect_err(|e| log::warn!("poe.ninja 리그 목록: {e}"))
                    .ok();
                let _ = tx.try_send(MenuInput::Prices(PriceInput::Leagues(id, leagues)));
            })
            .detach();
    }

    /// 방금 연 설정 창에 리그 목록과 창고 탭 설정을 보인다. 게임에 연결하기 전이면 목록을 먼저 읽는다.
    pub(super) fn sync_opened_settings(&mut self, cx: &mut AsyncApp) {
        self.load_prices(cx);
        self.sync_price_leagues(cx, None);
        self.sync_stash_settings(cx);
    }

    fn sync_price_leagues(&self, cx: &mut AsyncApp, failed: Option<bool>) {
        let Some((_, settings)) = self.settings_door.open.as_ref() else {
            return;
        };
        let leagues = self.prices.cache.leagues.clone();
        let _ = settings.handle().update(cx, |view, _, cx| {
            if let Some(failed) = failed {
                view.set_price_leagues(leagues, failed, cx);
            } else {
                view.set_cached_price_leagues(leagues, cx);
            }
        });
    }
}

#[cfg(all(test, windows))]
#[path = "../../../tests/race_stress/omni_private.rs"]
mod race_stress;

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::stash_ninja::Price;

    fn league(name: &str) -> NinjaLeague {
        NinjaLeague {
            name: name.into(),
            display_name: name.into(),
        }
    }

    fn primary(leagues: Vec<NinjaLeague>) -> Option<poe_ninja::LeagueList> {
        Some(poe_ninja::LeagueList {
            leagues,
            confirmed: true,
        })
    }

    fn prices(name: &str) -> BTreeMap<String, Price> {
        [(
            "iron-rune".into(),
            Price {
                name: name.into(),
                units: [Some(1.); 3],
                trend: vec![],
            },
        )]
        .into()
    }

    fn names(batch: &Batch) -> Vec<GroupId> {
        batch.groups.iter().map(|&(group, _)| group).collect()
    }

    #[test]
    fn auto_retry_follows_the_fallback_league() {
        let mut state = PriceState::default();
        let group = GroupId::Runes;
        state.cache.leagues = vec![league("A")];
        let token = request(&mut state, group, "", 100).unwrap();
        assert!(
            state
                .finish_request(group, token, "", "A", None, 101)
                .accepted()
        );
        assert!(state.begin(&[group], "", 102).is_none());
        state.cache.leagues = vec![league("B")];
        assert_eq!(
            state
                .begin(&[group], "", 103)
                .expect("B must not wait for A")
                .fallback,
            "B"
        );
    }

    #[test]
    fn old_mirror_preserves_newer_prices_and_delays_retry() {
        let mut state = PriceState::default();
        let group = GroupId::Runes;
        state.cache.store(group, "A", 200, prices("new"));
        let old = PriceGroup {
            league: "A".into(),
            fetched_unix_secs: 100,
            prices: prices("old"),
            ..Default::default()
        };
        state.accept_prices(group, "A", Some(old.clone()), 10_000);
        assert_eq!(state.cache.groups[&group].prices, prices("new"));
        assert_eq!(state.cache.groups[&group].fetched_unix_secs, 200);
        assert!(!state.cache.stale(group, "A", 10_001));
        state.cache.store(group, "B", 300, prices("other"));
        state.accept_prices(group, "A", Some(old), 10_000);
        assert_eq!(state.cache.groups[&group].prices, prices("old"));
        assert_eq!(state.cache.groups[&group].fetched_unix_secs, 100);
        assert!(!state.cache.stale(group, "A", 10_001));
        assert!(state.cache.stale(group, "A", 11_000));
    }

    #[test]
    fn fallback_without_a_list_must_match_the_current_league() {
        let group = GroupId::Runes;
        for (current, expected) in [
            (None, PriceReply::Accepted),
            (Some("Standard"), PriceReply::Accepted),
            (Some("B"), PriceReply::LeagueMismatch),
        ] {
            let mut state = PriceState::default();
            let batch = state.begin(&[group], "", 100).unwrap();
            let (_, token) = batch.groups.into_iter().next().unwrap();
            if let Some(name) = current {
                let revision = state.next_revision();
                assert!(state.discovered_leagues(revision, vec![league(name)], &[]));
            }
            let reply = state.finish_request(group, token, "", &batch.fallback, None, 101);
            assert_eq!(reply, expected);
            assert!(state.requests.idle());
            assert_eq!(state.requests.waiting(group, 102), reply.accepted());
            if !reply.accepted() {
                assert_eq!(state.begin(&[group], "", 102).unwrap().fallback, "B");
            }
        }
    }

    #[test]
    fn an_old_fallback_cannot_cancel_a_newer_request_or_override_a_fixed_league() {
        let group = GroupId::Runes;
        let mut state = PriceState::default();
        state.cache.leagues = vec![league("A")];
        let old = request(&mut state, group, "", 100).unwrap();
        let fixed = request(&mut state, group, "Fixed", 101).unwrap();
        assert_eq!(
            state.finish_request(group, old, "Fixed", "A", None, 102),
            PriceReply::Stale
        );
        assert_eq!(
            state.finish_request(group, fixed, "Fixed", "Fixed", None, 103),
            PriceReply::Accepted
        );
    }

    #[test]
    fn repeated_mirror_list_keeps_pending_prices_for_the_same_league() {
        let mut state = PriceState::default();
        state.cache.leagues = vec![league("A")];
        let group = GroupId::Runes;
        let token = request(&mut state, group, "", 101).unwrap();
        let old = (
            state.next_revision(),
            poe_ninja::LeagueList {
                leagues: vec![league("A"), league("Old")],
                confirmed: false,
            },
        );
        let current = poe_ninja::LeagueList {
            leagues: vec![league("A"), league("New")],
            confirmed: false,
        };
        assert_eq!(
            state.finish_leagues(1, 1, "", Some(current)),
            LeagueLookup::Updated { refresh: false }
        );
        let reply = state.finish_request(group, token, "", "A", Some(&old), 102);
        assert_eq!(reply, PriceReply::Accepted);
        assert!(!state.discovered_leagues(old.0, old.1.leagues, &[(group, reply)]));
        assert_eq!(state.cache.leagues, [league("A"), league("New")]);
    }

    #[test]
    fn parallel_price_requests_keep_the_newer_mirror_list() {
        let mut state = PriceState::default();
        let first = state.next_revision();
        let second = state.next_revision();
        assert!(state.discovered_leagues(second, vec![league("B")], &[]));
        assert!(!state.discovered_leagues(first, vec![league("A")], &[]));
        assert_eq!(state.display_league(""), "B");
    }

    #[test]
    fn rejected_mirror_list_cannot_replace_current_prices() {
        let mut state = PriceState::default();
        let group = GroupId::Runes;
        state.cache.store(group, "A", 100, prices("Current"));
        let token = request(&mut state, group, "", 101).unwrap();
        let mirror = |name| poe_ninja::LeagueList {
            leagues: vec![league(name)],
            confirmed: false,
        };
        let previous = (state.league_revision, mirror("B"));
        assert_eq!(
            state.finish_leagues(1, 1, "", Some(mirror("A"))),
            LeagueLookup::Updated { refresh: false }
        );
        assert_eq!(
            state.finish_request(group, token, "", "B", Some(&previous), 102),
            PriceReply::LeagueMismatch
        );
        assert!(state.requests.idle());
        assert!(state.rune_prices("").contains_key("Current"));
        assert!(request(&mut state, group, "", 103).is_some());
    }

    #[test]
    fn primary_selection_replaces_a_repeated_mirror_list() {
        let mut state = PriceState::default();
        state.cache.leagues = vec![league("A")];
        let group = GroupId::Runes;
        let token = request(&mut state, group, "", 100).unwrap();
        let revision = state.league_revision;
        let mirror = poe_ninja::LeagueList {
            leagues: vec![league("A")],
            confirmed: false,
        };
        assert_eq!(
            state.finish_leagues(1, 1, "", Some(mirror)),
            LeagueLookup::Updated { refresh: false }
        );
        let list = (revision, primary(vec![league("B")]).unwrap());
        let reply = state.finish_request(group, token, "", "B", Some(&list), 101);
        assert_eq!(reply, PriceReply::LeagueSelected);
        assert!(state.discovered_leagues(revision, vec![league("B")], &[(group, reply)]));
        assert_eq!(state.display_league(""), "B");
        assert_eq!(state.cache.leagues, [league("B")]);
    }

    #[test]
    fn new_mirror_league_invalidates_pending_prices_and_refreshes_runes() {
        let mut state = PriceState::default();
        let group = GroupId::Runes;
        state.cache.store(group, "A", 100, prices("Old rune"));
        let pending = request(&mut state, group, "", 101).unwrap();
        let revision = state.league_revision;
        let mirror = || {
            Some(poe_ninja::LeagueList {
                leagues: vec![league("B")],
                confirmed: false,
            })
        };
        assert!(state.rune_prices("").contains_key("Old rune"));
        assert_eq!(
            state.finish_leagues(1, 1, "", mirror()),
            LeagueLookup::Updated { refresh: true }
        );
        assert!(state.rune_prices("").is_empty());
        assert!(!state.discovered_leagues(revision, vec![league("A")], &[]));
        let batch = state.begin(&[group], "", 102).unwrap();
        assert_eq!(batch.fallback, "B");
        assert_eq!(
            state.requests.finish(group, pending, "", "A", false, 103),
            PriceReply::Stale
        );
        assert_eq!(
            state.finish_leagues(1, 1, "", mirror()),
            LeagueLookup::Updated { refresh: false }
        );
        assert_eq!(state.display_league(""), "B");
        assert!(!state.requests.idle());
    }

    #[test]
    fn mirror_league_is_provisional_until_primary_recovers() {
        let mut state = PriceState::default();
        let group = GroupId::Runes;
        let mirror = poe_ninja::LeagueList {
            leagues: vec![league("Last season")],
            confirmed: false,
        };
        assert_eq!(
            state.finish_leagues(1, 1, "", Some(mirror)),
            LeagueLookup::Updated { refresh: true }
        );
        let batch = state.begin(&[group], "", 100).unwrap();
        assert!(batch.league.is_empty());
        assert_eq!(batch.fallback, "Last season");
        let (_, token) = batch.groups.into_iter().next().unwrap();
        assert_eq!(
            state.finish_request(group, token, "", "Last season", None, 100),
            PriceReply::Accepted
        );
        assert!(state.begin(&[group], "", 101).is_none());
        let retry = state.begin(&[group], "", 1000).unwrap();
        assert!(retry.league.is_empty());
        let (_, token) = retry.groups.into_iter().next().unwrap();
        assert_eq!(
            state
                .requests
                .finish(group, token, "", "New season", true, 1000),
            PriceReply::LeagueSelected
        );
        assert_eq!(state.display_league(""), "New season");
    }

    #[test]
    fn delayed_discovery_keeps_the_explicit_league_refresh() {
        let mut state = PriceState::default();
        assert!(state.discovered_leagues(0, vec![league("First")], &[]));
        assert_eq!(
            state.finish_leagues(1, 1, "Fixed", primary(vec![league("New")])),
            LeagueLookup::Updated { refresh: false }
        );
        assert!(!state.discovered_leagues(0, vec![league("Old")], &[]));
        assert_eq!(state.cache.leagues, [league("New")]);
    }

    #[test]
    fn closed_window_league_replies_cannot_finish_or_replace_the_new_lookup() {
        let mut state = PriceState::default();
        let (old, current) = (1, 2);
        assert_eq!(
            state.finish_leagues(current, old, "Fixed", None),
            LeagueLookup::Superseded
        );
        assert_eq!(
            state.finish_leagues(current, current, "Fixed", primary(vec![league("New")])),
            LeagueLookup::Updated { refresh: false }
        );
        assert_eq!(
            state.finish_leagues(current, old, "Fixed", None),
            LeagueLookup::Superseded
        );
        assert_eq!(
            state.finish_leagues(current, old, "Fixed", primary(vec![league("Old")])),
            LeagueLookup::Superseded
        );
        assert_eq!(state.cache.leagues, [league("New")]);
        assert_eq!(
            state.finish_leagues(current, current, "Fixed", None),
            LeagueLookup::Failed
        );
        assert_eq!(state.cache.leagues, [league("New")]);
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
    fn auto_lookup_reuses_only_matching_fresh_prices_and_retry_delays() {
        let mut state = PriceState::default();
        let groups = [GroupId::Runes, GroupId::Idols, GroupId::Currency];
        state.cache.leagues = vec![league("A")];
        state
            .cache
            .store(groups[0], "A", 10_000, prices("Iron Rune"));
        state.cache.failed(groups[1], "A", 10_000);
        state
            .cache
            .store(groups[2], "B", 10_000, prices("Chaos Orb"));

        let batch = state.begin(&groups, "", 10_001).unwrap();
        assert_eq!(batch.cached["A"], groups[..2]);
        assert_eq!(batch.cached["B"], groups[2..]);
        assert!(state.begin(&groups, "", 10_002).is_none());
        for (group, request) in batch.groups {
            assert!(
                state
                    .finish_request(group, request, "", "A", None, 10_002)
                    .accepted()
            );
        }
        let retry = state.begin(&groups, "", 10_002 + 11 * 60).unwrap();
        assert_eq!(retry.cached["A"], groups[..1]);
        assert!(state.rune_prices("").contains_key("Iron Rune"));
        assert!(!state.rune_prices("").contains_key("Chaos Orb"));
    }

    #[test]
    fn reused_prices_keep_the_earlier_cache_or_discovery_deadline() {
        let mut state = PriceState::default();
        let groups = [
            GroupId::Runes,
            GroupId::Idols,
            GroupId::Currency,
            GroupId::Ritual,
        ];
        let [expiring, failed, other, fresh] = groups;
        state.cache.leagues = vec![league("A")];
        state.cache.store(expiring, "A", 1000, prices("Iron Rune"));
        state.cache.failed(failed, "A", 4000);
        state.cache.store(other, "B", 4000, prices("Chaos Orb"));
        state.cache.failed(other, "A", 4000);
        state.cache.store(fresh, "A", 4000, prices("Ritual"));
        let batch = state.begin(&groups, "", 4600).unwrap();
        assert_eq!(batch.cached["A"], groups);
        for (group, token) in batch.groups {
            assert!(
                state
                    .finish_request(group, token, "", "A", None, 4601)
                    .accepted()
            );
            state.accept_prices(group, "A", None, 4601);
        }
        assert!(state.begin(&groups, "", 4659).is_none());
        let due = state.begin(&groups, "", 4660).unwrap();
        assert_eq!(names(&due), [expiring, failed, other]);
        assert!(!due.cached.contains_key("A"));
        assert!(state.begin(&[fresh], "", 5260).is_none());
        assert!(state.begin(&[fresh], "", 5261).is_some());
    }

    #[test]
    fn successful_fallback_shows_only_its_league_until_a_list_arrives() {
        let mut state = PriceState::default();
        let groups = [GroupId::Runes, GroupId::Currency];
        state.cache.store(groups[0], "Standard", 100, prices("Old"));
        state.cache.store(groups[1], "B", 4000, prices("Chaos Orb"));
        let batch = state.begin(&groups, "", 4000).unwrap();
        assert_eq!(batch.fallback, "Standard");
        assert!(state.rune_prices("").is_empty());
        for (group, token) in batch.groups {
            assert!(
                state
                    .finish_request(group, token, "", "Standard", None, 4001)
                    .accepted()
            );
            if group == groups[0] {
                let incoming = PriceGroup {
                    league: "Standard".into(),
                    fetched_unix_secs: 4001,
                    prices: prices("Iron Rune"),
                    ..Default::default()
                };
                state.accept_prices(group, "Standard", Some(incoming), 4001);
            } else {
                state.cache.failed(group, "Standard", 4001);
            }
        }
        assert_eq!(state.display_league(""), "Standard");
        let visible = state.rune_prices("");
        assert!(visible.contains_key("Iron Rune"));
        assert!(!visible.contains_key("Chaos Orb"));
        assert!(state.discovered_leagues(1, vec![league("B")], &[]));
        let visible = state.rune_prices("");
        assert!(visible.contains_key("Chaos Orb"));
        assert!(!visible.contains_key("Iron Rune"));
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
        assert_eq!(state.display_league(""), "Fate");
    }

    #[test]
    fn auto_selection_shows_primary_prices_while_the_mirror_is_pending() {
        let mut state = PriceState::default();
        let groups = [GroupId::Currency, GroupId::Runes];
        state.cache.store(groups[1], "A", 100, prices("Iron Rune"));
        let batch = state.begin(&groups, "", 10_000).unwrap();
        let mut requests = batch.groups.into_iter();
        let (currency, first) = requests.next().unwrap();
        let (runes, late) = requests.next().unwrap();
        let discovery = (state.next_revision(), primary(vec![league("A")]).unwrap());
        let reply = state.finish_request(currency, first, "", "A", Some(&discovery), 10_001);
        assert_eq!(reply, PriceReply::LeagueSelected);
        state.accept_prices(
            currency,
            "A",
            Some(PriceGroup {
                league: "A".into(),
                prices: prices("Chaos Orb"),
                fetched_unix_secs: 10_001,
                ..Default::default()
            }),
            10_001,
        );
        assert!(state.discovered_leagues(discovery.0, discovery.1.leagues, &[(currency, reply)]));
        let visible = state.rune_prices("");
        assert!(visible["Chaos Orb"].expires > 10_001);
        assert!(visible["Iron Rune"].expires < 10_001);
        assert!(state.begin(&groups, "", 10_001).is_none());
        assert_eq!(
            state.finish_request(runes, late, "", "A", None, 10_010),
            PriceReply::Accepted
        );
        state.cache.failed(runes, "A", 10_010);
        let visible = state.rune_prices("");
        assert!(visible["Chaos Orb"].expires > 10_010);
        assert_eq!(visible["Iron Rune"].expires, 0);
        assert!(state.cache.league_line(runes, "A", 10_010).failed);
        assert!(!state.cache.league_line(currency, "A", 10_010).failed);
        assert!(state.begin(&groups, "", 10_011).is_none());
        assert_eq!(
            names(&state.begin(&groups, "", 10_010 + 11 * 60).unwrap()),
            [runes]
        );
    }

    #[test]
    fn a_late_mirror_cannot_complete_a_reopened_or_switched_request() {
        for setting in ["", "B"] {
            let mut state = PriceState::default();
            let groups = [GroupId::Currency, GroupId::Runes];
            let batch = state.begin(&groups, "", 100).unwrap();
            let mut requests = batch.groups.into_iter();
            let (currency, first) = requests.next().unwrap();
            let (runes, late) = requests.next().unwrap();
            let discovery = (state.next_revision(), primary(vec![league("A")]).unwrap());
            assert_eq!(
                state.finish_request(currency, first, "", "A", Some(&discovery), 101),
                PriceReply::LeagueSelected
            );
            if setting.is_empty() {
                state.cancel(&mut NoticeWindows::default());
            }
            let current = request(&mut state, runes, setting, 102).unwrap();
            assert_eq!(
                state.finish_request(runes, late, setting, "A", None, 103),
                PriceReply::Stale
            );
            let selected = state.display_league(setting);
            assert_eq!(
                state.finish_request(runes, current, setting, &selected, None, 104),
                PriceReply::Accepted
            );
        }
    }

    #[test]
    fn settings_leagues_resolve_auto_during_fallback_backoff() {
        let mut state = PriceState::default();
        let group = GroupId::Runes;
        let fallback = request(&mut state, group, "", 1000).unwrap();
        assert_eq!(
            state.finish_request(group, fallback, "", "Standard", None, 1000),
            PriceReply::Accepted
        );
        state
            .cache
            .store(group, "Standard", 1000, prices("Iron Rune"));
        assert!(state.rune_prices("").contains_key("Iron Rune"));
        assert!(request(&mut state, group, "", 1001).is_none());

        assert_eq!(
            state.finish_leagues(1, 1, "", primary(vec![league("Fate"), league("Standard")])),
            LeagueLookup::Updated { refresh: true }
        );
        assert!(!state.requests.waiting(group, 1001));
        assert_eq!(state.display_league(""), "Fate");
        assert!(state.rune_prices("").is_empty());
        assert_eq!(state.begin(&[group], "", 1001).unwrap().league, "Fate");

        assert_eq!(
            state.finish_leagues(1, 1, "", primary(vec![league("Standard")])),
            LeagueLookup::Updated { refresh: false }
        );
        assert_eq!(state.display_league(""), "Fate");
        assert!(state.rune_prices("").is_empty());
    }

    #[test]
    fn stale_runes_never_beat_a_fresh_reward() {
        use exile_core::{
            rune_ninja::{PriceIndex, RowHighlight, evaluate_rewards, parse_reward_line},
            stash_ninja::PRICE_TTL_SECS,
        };
        let pack = exile_core::datapack::DataPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../core/tests/fixtures/datapack-mini"),
            exile_core::game::Game::Poe1,
        )
        .unwrap();
        let mut state = PriceState::default();
        let mut old = prices("Iron Rune");
        old.get_mut("iron-rune").unwrap().units[1] = Some(100.);
        state.cache.store(GroupId::Runes, "A", 1000, old);
        state
            .cache
            .store(GroupId::Currency, "A", 1100, prices("Chaos Orb"));
        let check = |state: &PriceState, now: u64, stale: bool| {
            let index = PriceIndex::from_quotes(&state.rune_prices("A"), &pack, now);
            let rows = evaluate_rewards(
                ["1x Iron Rune", "20x Chaos Orb"]
                    .into_iter()
                    .map(|s| parse_reward_line(s, false, &[])),
                &index,
            );
            assert_eq!(rows[0].unit_price, Some(100.));
            assert_eq!(rows[1].highlight == RowHighlight::High, stale, "{now}");
            assert_eq!(rows[0].highlight == RowHighlight::High, !stale);
            assert_eq!(rows[0].display_price.contains("이전"), stale);
        };
        check(&state, 999 + PRICE_TTL_SECS, false);
        check(&state, 1000 + PRICE_TTL_SECS, true);
        state.cache.failed(GroupId::Runes, "A", 1200);
        check(&state, 1201, true);
    }

    #[test]
    fn returning_to_auto_retries_after_manual_prices() {
        let mut state = PriceState::default();
        let group = GroupId::Runes;
        state.cache.leagues = vec![league("A")];
        let old = request(&mut state, group, "", 1000).unwrap();
        assert_eq!(
            state.finish_request(group, old, "", "A", None, 1000),
            PriceReply::Accepted
        );
        assert!(request(&mut state, group, "", 1001).is_none());
        let b = request(&mut state, group, "B", 1001).unwrap();
        assert_eq!(
            state.finish_request(group, b, "B", "B", None, 1001),
            PriceReply::Accepted
        );
        state.cache.store(group, "B", 1001, prices("Iron Rune"));
        assert_eq!(
            state.finish_leagues(1, 1, "B", primary(vec![league("A")])),
            LeagueLookup::Updated { refresh: false }
        );
        let batch = state.begin(&[group], "", 1002).expect("자동 리그 재조회");
        assert_eq!(batch.fallback, "A");
        assert_eq!(state.display_league(""), "A");
        assert!(state.rune_prices("").is_empty());
    }

    #[test]
    fn unresolved_auto_never_combines_cached_leagues() {
        let mut state = PriceState::default();
        state
            .cache
            .store(GroupId::Currency, "A", 1000, prices("Chaos Orb"));
        state.cache.failed(GroupId::Idols, "B", 1000);
        state
            .cache
            .store(GroupId::Fragments, "B", 1000, prices("x"));
        assert!(state.rune_prices("").contains_key("Chaos Orb"));
        state
            .cache
            .store(GroupId::Runes, "B", 1000, prices("Iron Rune"));
        assert!(state.rune_prices("").is_empty());

        // 수동 선택 중 받은 목록은 자동 리그를 확정하지 않는다.
        assert_eq!(
            state.finish_leagues(1, 1, "B", primary(vec![league("A"), league("B")])),
            LeagueLookup::Updated { refresh: false }
        );
        let explicit = state.rune_prices("B");
        assert!(explicit.contains_key("Iron Rune"));
        assert!(!explicit.contains_key("Chaos Orb"));

        // 자동으로 바꾸면 두 화면 모두 목록의 첫 리그를 쓴다.
        assert_eq!(state.display_league(""), "A");
        let auto = state.rune_prices("");
        assert!(auto.contains_key("Chaos Orb"));
        assert!(!auto.contains_key("Iron Rune"));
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
            assert_eq!(state.display_league(""), "Standard");
            let mut replies = [
                (GroupId::Runes, runes, "Standard", false),
                (GroupId::Currency, currency, "Fate", true),
            ];
            if !fallback_first {
                replies.reverse();
            }
            let mut retried = Vec::new();
            for (group, request, name, confirmed) in replies {
                let discovery = confirmed.then(|| (1, primary(vec![league(name)]).unwrap()));
                let reply =
                    state.finish_request(group, request, "", name, discovery.as_ref(), 10_000);
                if reply.accepted() {
                    state.cache.store(group, name, 10_000, prices("x"));
                }
                if reply.refreshes(group, GroupId::Runes) {
                    retried.extend(state.begin(&[GroupId::Runes], "", 10_000).map(|b| b.league));
                }
            }
            assert_eq!(retried, ["Fate"]);
            assert_eq!(state.display_league(""), "Fate");
            assert!(
                state
                    .cache
                    .price(GroupId::Runes, "Fate", "iron-rune")
                    .is_err()
            );
        }
    }

    #[test]
    fn a_faster_settings_lookup_saves_the_new_list_with_disk_prices() {
        let mut state = PriceState {
            disk: Disk::Loading,
            ..Default::default()
        };
        let mut disk = PriceCache {
            leagues: vec![league("Old")],
            ..Default::default()
        };
        disk.store(GroupId::Runes, "A", 100, prices("Iron Rune"));
        assert_eq!(
            state.finish_leagues(1, 1, "", primary(vec![league("A")])),
            LeagueLookup::Updated { refresh: true }
        );
        assert!(state.accept_disk(disk));
        assert_eq!(state.cache.leagues, [league("A")]);
        assert!(state.rune_prices("").contains_key("Iron Rune"));
        assert!(state.begin(&[GroupId::Runes], "", 101).is_none());
    }

    #[test]
    fn disk_prices_merge_before_the_first_request() {
        let mut state = PriceState {
            disk: Disk::Loading,
            ..Default::default()
        };
        assert!(request(&mut state, GroupId::Runes, "A", 10_000).is_none());
        let mut disk = PriceCache {
            leagues: vec![league("A")],
            ..Default::default()
        };
        disk.failed(GroupId::Runes, "A", 10_000);
        disk.store(GroupId::Currency, "A", 10_000, prices("x"));
        disk.store(GroupId::Fragments, "A", 9_900, prices("x"));
        disk.failed(GroupId::Fragments, "B", 9_901);
        state
            .cache
            .store(GroupId::Fragments, "A", 10_000, prices("x"));
        assert!(!state.accept_disk(disk));
        assert!(state.cache.stale(GroupId::Fragments, "B", 10_001));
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
