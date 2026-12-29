use super::{GroupId, Price, PriceGroup, view};
use crate::{
    game::Game,
    rune_ninja::{NinjaLeague, parse_index_state_leagues},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MIRROR_FORMAT_VERSION: u32 = 1;
pub const MIRROR_MAX_AGE_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MarketMirror {
    pub format_version: u32,
    pub game: String,
    pub generated_at: u64,
    pub index_fetched_at: Option<u64>,
    pub index_state: Option<String>,
    pub leagues: BTreeMap<String, BTreeMap<String, MirrorEntry>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MirrorEntry {
    pub fetched_at: u64,
    pub body: String,
}

impl MarketMirror {
    pub fn parse(bytes: &[u8], expected_game: Game, now: u64) -> Result<Self, String> {
        let mut mirror: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if mirror.format_version != MIRROR_FORMAT_VERSION {
            return Err("지원하지 않는 시세 미러 형식".into());
        }
        if mirror.game != expected_game.token() {
            return Err("시세 미러 게임 불일치".into());
        }
        if now.saturating_sub(mirror.generated_at) > MIRROR_MAX_AGE_SECS {
            return Err("시세 미러 유효 기간 만료".into());
        }
        if mirror
            .index_fetched_at
            .is_some_and(|at| now.saturating_sub(at) > MIRROR_MAX_AGE_SECS)
        {
            mirror.index_state = None;
        }
        Ok(mirror)
    }

    pub fn leagues(&self) -> Result<Vec<NinjaLeague>, String> {
        let index = self.index_state.as_deref().ok_or("미러 리그 목록 없음")?;
        parse_index_state_leagues(index).map_err(|e| e.to_string())
    }

    pub fn collect_group(
        &self,
        game: Game,
        group: GroupId,
        league: &str,
        now: u64,
    ) -> Result<BTreeMap<String, Price>, String> {
        self.collect_price_group(game, group, league, now)
            .map(|group| group.prices)
    }

    pub fn collect_price_group(
        &self,
        game: Game,
        group: GroupId,
        league: &str,
        now: u64,
    ) -> Result<PriceGroup, String> {
        let entries = self.leagues.get(league).ok_or("미러 리그 없음")?;
        let mut fetched_unix_secs = now;
        let responses = group
            .fetch_types(game)
            .iter()
            .map(|&kind| {
                let body = match entries.get(kind) {
                    None => Err("미러 시세 없음".into()),
                    Some(entry) if now.saturating_sub(entry.fetched_at) > MIRROR_MAX_AGE_SECS => {
                        Err("미러 시세 유효 기간 만료".into())
                    }
                    Some(entry) => {
                        fetched_unix_secs = fetched_unix_secs.min(entry.fetched_at);
                        Ok(entry.body.clone())
                    }
                };
                (kind, body)
            })
            .collect();
        Ok(PriceGroup {
            league: league.into(),
            fetched_unix_secs,
            prices: view::collect_group(game, group, &responses)?,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 100_000;
    const LIMIT: u64 = NOW - 86_400;

    fn snapshot() -> serde_json::Value {
        let entry = json!({
            "fetched_at": LIMIT,
            "body": r#"{"core":{"primary":"chaos"},"lines":[{"id":"orb","primaryValue":3}]}"#
        });
        json!({
            "format_version": 1, "game": "poe2", "generated_at": LIMIT,
            "index_state": r#"{"economyLeagues":[{"name":"Test","displayName":"Test"}]}"#,
            "leagues": {"Test": {"Currency": entry, "Runes": entry}}
        })
    }

    fn parse(value: serde_json::Value) -> Result<MarketMirror, String> {
        MarketMirror::parse(&serde_json::to_vec(&value).unwrap(), Game::Poe2, NOW)
    }

    #[test]
    fn accepts_leagues_and_prices_at_age_limit() {
        let mirror = parse(snapshot()).unwrap();
        assert_eq!(mirror.leagues().unwrap()[0].name, "Test");
        let prices = mirror
            .collect_group(Game::Poe2, GroupId::Currency, "Test", NOW)
            .unwrap();
        assert_eq!(prices["orb"].units[0], Some(3.0));
    }

    #[test]
    fn rejects_expired_or_incompatible_files() {
        for (key, value) in [
            ("generated_at", json!(LIMIT - 1)),
            ("game", json!("poe1")),
            ("format_version", json!(2)),
        ] {
            let mut file = snapshot();
            file[key] = value;
            assert!(parse(file).is_err(), "{key}");
        }
    }

    #[test]
    fn expired_index_does_not_invalidate_fresh_prices() {
        let mut file = snapshot();
        file["generated_at"] = json!(NOW);
        file["index_fetched_at"] = json!(LIMIT - 1);
        let mirror = parse(file).unwrap();
        assert!(mirror.leagues().is_err());
        assert!(
            mirror
                .collect_group(Game::Poe2, GroupId::Runes, "Test", NOW)
                .is_ok()
        );
    }

    #[test]
    fn group_uses_oldest_required_entry() {
        let mut mirror = parse(snapshot()).unwrap();
        let entries = mirror.leagues.get_mut("Test").unwrap();
        let mut fresh = entries["Currency"].clone();
        fresh.fetched_at = NOW;
        entries.insert("Verisium".into(), entries["Runes"].clone());
        entries.insert("Expedition".into(), fresh);
        let group = mirror
            .collect_price_group(Game::Poe2, GroupId::Expedition, "Test", NOW)
            .unwrap();
        assert_eq!(group.fetched_unix_secs, LIMIT);
    }

    #[test]
    fn expired_entry_only_invalidates_its_group() {
        let mut file = snapshot();
        file["generated_at"] = json!(NOW);
        file["leagues"]["Test"]["Runes"]["fetched_at"] = json!(LIMIT - 1);
        let mirror = parse(file).unwrap();
        assert!(
            mirror
                .collect_group(Game::Poe2, GroupId::Runes, "Test", NOW)
                .is_err()
        );
        assert!(
            mirror
                .collect_group(Game::Poe2, GroupId::Currency, "Test", NOW)
                .is_ok()
        );
    }
}
