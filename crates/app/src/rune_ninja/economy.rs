use exile_core::{game::Game, rune_ninja::*, state::store::save_atomic};
use futures::{AsyncReadExt, executor::block_on};
use http_client::{AsyncBody, HttpClient, HttpRequestExt, Request};
use reqwest_client::ReqwestClient;
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
const TIMEOUT: Duration = Duration::from_secs(10);
const PRICE_TTL_SECS: u64 = 3600;
const PRICES: &str = "poe_ninja_prices.json";
const LEAGUES: &str = "poe_ninja_leagues.json";
pub(crate) fn unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn client(agent: &str) -> Result<ReqwestClient, String> {
    ReqwestClient::proxy_user_agent_and_read_timeout(None, agent, Some(TIMEOUT))
        .map_err(|e| e.to_string())
}
async fn get_async(client: &ReqwestClient, url: &str) -> Result<String, String> {
    let request = Request::get(url)
        .timeout(TIMEOUT)
        .body(AsyncBody::empty())
        .map_err(|e| e.to_string())?;
    let response = client.send(request).await.map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(response.status().to_string());
    }
    let mut body = String::new();
    response
        .into_body()
        .take(16 * 1024 * 1024)
        .read_to_string(&mut body)
        .await
        .map_err(|e| e.to_string())?;
    Ok(body)
}
/// poe.ninja의 그 게임 경제 리그 목록.
pub fn fetch_leagues(game: Game, user_agent: &str) -> Result<Vec<NinjaLeague>, String> {
    let _runtime = reqwest_client::runtime().enter();
    let client = client(user_agent)?;
    let url = format!("https://poe.ninja/{}/api/data/index-state", game.token());
    let body = block_on(get_async(&client, &url))?;
    parse_index_state_leagues(&body).map_err(|e| e.to_string())
}
pub fn fetch_prices(
    league: &str,
    previous: BTreeMap<String, f64>,
    user_agent: &str,
) -> Result<PriceSnapshot, String> {
    let urls = POE2_EXCHANGE_CATEGORIES
        .iter()
        .map(|cat| {
            url::Url::parse_with_params(
                "https://poe.ninja/poe2/api/economy/exchange/current/overview",
                &[("league", league), ("type", *cat)],
            )
            .map(|u| (*cat, u.to_string()))
            .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    collect_prices(league, previous, get_all(&urls, user_agent)?, unix())
}

/// 주소들을 한꺼번에 받아 이름표와 함께 돌려준다.
pub(crate) fn get_all<'a>(
    urls: &[(&'a str, String)],
    user_agent: &str,
) -> Result<Vec<Fetched<'a>>, String> {
    let _runtime = reqwest_client::runtime().enter();
    let client = client(user_agent)?;
    Ok(block_on(futures::future::join_all(urls.iter().map(
        |(name, url)| {
            let client = &client;
            async move { (*name, get_async(client, url).await) }
        },
    ))))
}
#[test]
fn empty_categories_fail() {
    let empty = r#"{"core":{"primary":"exalted","rates":{}},"items":[{"id":"exalted","name":"Exalted Orb"}],"lines":[]}"#;
    assert!(
        collect_prices(
            "A",
            [("Iron Rune".into(), 12.)].into(),
            vec![
                ("Rune", Ok(empty.into())),
                ("Currency", Err("offline".into()))
            ],
            10_000,
        )
        .is_err()
    );
}
#[test]
fn a_failed_category_is_fetched_again_after_ten_minutes() {
    let currency = r#"{"core":{"primary":"exalted"},"items":[{"id":"a","name":"Chaos Orb"}],"lines":[{"id":"a","primaryValue":2}]}"#;
    let cache = |runes| EconomyCache {
        snapshot: collect_prices(
            "A",
            BTreeMap::new(),
            vec![("Currency", Ok(currency.into())), ("Runes", runes)],
            10_000,
        )
        .ok(),
        leagues: Vec::new(),
    };
    let partial = cache(Err("offline".into()));
    assert!(partial.fresh("A", 10_599));
    assert!(!partial.fresh("A", 10_600));
    assert!(partial.prices("A").is_some());
    let complete = cache(Ok(currency.into()));
    assert!(complete.fresh("A", 13_599));
    assert!(!complete.fresh("A", 13_600));
}

#[gpui::test]
fn an_empty_category_is_retried_after_ten_minutes(cx: &mut gpui::TestAppContext) {
    let currency = r#"{"core":{"primary":"exalted"},"items":[{"id":"c","name":"Chaos Orb"}],"lines":[{"id":"c","primaryValue":2}]}"#;
    let runes =
        r#"{"core":{"primary":"exalted"},"items":[{"id":"r","name":"Iron Rune"}],"lines":[]}"#;
    let responses = vec![
        ("Currency", Ok(currency.into())),
        ("Runes", Ok(runes.into())),
    ];
    let snapshot = collect_prices("A", BTreeMap::new(), responses, 10_000)
        .expect("룬 시세가 비어도 화폐 시세는 사용할 수 있어야 한다");
    let mut controller = super::RuneNinjaController {
        prices: super::PricePhase::Ready,
        ..Default::default()
    };
    controller.cache.snapshot = Some(snapshot);
    let app = cx.to_async();
    let now = app.background_executor().now();
    controller.begin_prices("A", 10_599, now, &app);
    assert!(
        !controller.prices_busy(),
        "10분 전에는 재조회하지 않아야 한다"
    );
    controller.begin_prices("A", 10_600, now + Duration::from_secs(1), &app);
    assert!(
        controller.prices_busy(),
        "룬 시세가 비었으면 10분 뒤 재조회해야 한다"
    );
}

#[test]
fn a_failed_category_keeps_its_previous_prices() {
    let currency = r#"{"core":{"primary":"exalted"},"items":[{"id":"c","name":"Chaos Orb"}],"lines":[{"id":"c","primaryValue":5}]}"#;
    let collect = |runes| {
        collect_prices(
            "A",
            [("Iron Rune".into(), 12.), ("Chaos Orb".into(), 2.)].into(),
            vec![("Runes", runes), ("Currency", Ok(currency.into()))],
            10_000,
        )
        .unwrap()
    };
    let pack = super::tests::price_pack();
    let rows = ["1x Iron Rune", "1x Chaos Orb"].map(|text| ScannedRow {
        raw_text: text.into(),
        high_tier: false,
    });
    let mut controller = super::RuneNinjaController::default();
    for runes in [Err("연결 실패".into()), Ok("{".into())] {
        controller.cache.snapshot = Some(collect(runes));
        controller.reindex("A", &pack);
        let priced = controller.price(&rows);
        assert_eq!(
            priced
                .iter()
                .map(|row| (row.display_price.as_str(), row.highlight))
                .collect::<Vec<_>>(),
            [("12.0", RowHighlight::High), ("5.0", RowHighlight::Normal)],
            "룬 조회가 실패해도 이전 철 룬 가격과 새 카오스 오브 가격을 비교해 최고가를 강조해야 한다"
        );
    }
    let complete = collect(Ok(currency.into()));
    assert!(!complete.items.contains_key("Iron Rune"));
}
fn collect_prices(
    league: &str,
    previous: BTreeMap<String, f64>,
    responses: Vec<(&str, Result<String, String>)>,
    now: u64,
) -> Result<PriceSnapshot, String> {
    let mut items = BTreeMap::new();
    let mut failed = false;
    for (cat, response) in responses {
        match response.and_then(|s| parse_exchange_overview(&s).map_err(|e| e.to_string())) {
            Ok(rows) if !rows.is_empty() => items.extend(rows),
            Ok(_) => {
                log::warn!("poe.ninja {cat}: 빈 응답");
                failed = true;
            }
            Err(e) => {
                log::warn!("poe.ninja {cat}: {e}");
                failed = true;
            }
        }
    }
    if items.is_empty() {
        return Err("poe.ninja 시세를 가져오지 못했습니다".into());
    }
    let mut fetched_unix_secs = now;
    if failed {
        // 못 받은 종류는 이전 시세로 채우고 10분 뒤에 다시 받는다.
        for (name, price) in previous {
            items.entry(name).or_insert(price);
        }
        fetched_unix_secs = fetched_unix_secs.saturating_sub(PRICE_TTL_SECS - 600);
    }
    Ok(PriceSnapshot {
        league: league.into(),
        items,
        fetched_unix_secs,
    })
}
#[derive(Default, Clone)]
pub(crate) struct EconomyCache {
    pub snapshot: Option<PriceSnapshot>,
    pub leagues: Vec<NinjaLeague>,
}
impl EconomyCache {
    pub fn league<'a>(&'a self, setting: &'a str) -> &'a str {
        select_league(&self.leagues, setting)
    }
    pub fn prices(&self, setting: &str) -> Option<&PriceSnapshot> {
        self.snapshot
            .as_ref()
            .filter(|snapshot| snapshot.league == self.league(setting))
    }
    pub fn fresh(&self, setting: &str, time: u64) -> bool {
        self.prices(setting).is_some_and(|snapshot| {
            time.checked_sub(snapshot.fetched_unix_secs)
                .is_some_and(|age| age < PRICE_TTL_SECS)
        })
    }
    pub fn load(dir: &Path) -> Self {
        let snapshot = std::fs::read(dir.join(PRICES))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<PriceSnapshot>(&bytes).ok())
            .filter(|s| !s.items.is_empty());
        let leagues = std::fs::read_to_string(dir.join(LEAGUES))
            .ok()
            .and_then(|s| parse_index_state_leagues(&s).ok())
            .unwrap_or_default();
        Self { snapshot, leagues }
    }
    pub fn save(&self, dir: &Path) {
        if let Some(prices) = &self.snapshot
            && let Err(e) = save_atomic(&dir.join(PRICES), prices)
        {
            log::warn!("poe.ninja prices: {e}")
        }
        if !self.leagues.is_empty() {
            let leagues = self
                .leagues
                .iter()
                .map(|l| serde_json::json!({"name":l.name,"displayName":l.display_name}))
                .collect::<Vec<_>>();
            if let Err(e) = save_atomic(
                &dir.join(LEAGUES),
                &serde_json::json!({"economyLeagues":leagues}),
            ) {
                log::warn!("poe.ninja leagues: {e}")
            }
        }
    }
}

pub fn select_league<'a>(leagues: &'a [NinjaLeague], setting: &'a str) -> &'a str {
    match setting.trim() {
        "" => leagues.first().map_or("Standard", |l| l.name.as_str()),
        league => league,
    }
}

/// 주소 이름과 응답 본문 또는 오류.
pub(crate) type Fetched<'a> = (&'a str, Result<String, String>);
