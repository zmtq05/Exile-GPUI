use std::path::Path;

use anyhow::Context;
use exile_core::anoints::{AnointDatabase, AnointRecipe, tiers};
use exile_core::game::Game;

use super::raw::{self, load_rows};
use super::stat_text::StatText;

/// 게임의 조합 표로 목걸이(노터블)와 반지(타워) 조합을 만든다. 효과는 게임의 한국어 문구다.
pub(super) fn build(
    raw_dir: &Path,
    game: Game,
    passives: &[raw::PassiveSkills],
    english_fallback: &mut Vec<String>,
) -> anyhow::Result<AnointDatabase> {
    let items: Vec<raw::BlightCraftingItems> =
        load_rows(raw_dir, "English", "BlightCraftingItems")?;
    let recipes: Vec<raw::BlightCraftingRecipes> =
        load_rows(raw_dir, "English", "BlightCraftingRecipes")?;
    let results: Vec<raw::BlightCraftingResults> =
        load_rows(raw_dir, "English", "BlightCraftingResults")?;
    let stats: Vec<raw::Stats> = load_rows(raw_dir, "English", "Stats")?;
    let mods: Vec<raw::Mods> = match game {
        Game::Poe1 => load_rows(raw_dir, "English", "Mods")?,
        // PoE2 감정은 반지에 붙지 않아 속성 부여 결과가 없다.
        Game::Poe2 => Vec::new(),
    };
    let text = StatText::load(raw_dir)?;
    let mut lines = |values: Vec<(usize, i32)>| {
        let values = values
            .into_iter()
            .map(|(stat, value)| {
                let stat = stats
                    .get(stat)
                    .with_context(|| format!("없는 Stats 행 {stat}"))?;
                Ok((stat.Id.as_str(), value))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        text.lines(&values, english_fallback)
    };

    let mut db = AnointDatabase::default();
    for recipe in &recipes {
        let context = || format!("BlightCraftingRecipes {}", recipe.Id);
        let result = results
            .get(recipe.BlightCraftingResult)
            .with_context(context)?;
        let (name, values) = if let Some(index) = result.PassiveSkill {
            let passive = passives.get(index).with_context(context)?;
            let values = [
                passive.Stat1Value,
                passive.Stat2Value,
                passive.Stat3Value,
                passive.Stat4Value,
                passive.Stat5Value,
                passive.Stat6Value,
                passive.Stat7Value,
            ];
            (
                Some(passive.Name.trim().to_owned()),
                passive.Stats.iter().copied().zip(values).collect(),
            )
        } else if let Some(index) = result.Mod
            // 하나짜리는 역병 지도에 바르는 성유다.
            && recipe.BlightCraftingItems.len() == 2
        {
            let enchant = mods.get(index).with_context(context)?;
            let values = [
                (enchant.StatsKey1, enchant.Stat1Min),
                (enchant.StatsKey2, enchant.Stat2Min),
                (enchant.StatsKey3, enchant.Stat3Min),
                (enchant.StatsKey4, enchant.Stat4Min),
            ];
            (
                None,
                values
                    .into_iter()
                    .filter_map(|(stat, value)| Some((stat?, value)))
                    .collect(),
            )
        } else {
            // 역병 지도 조합이거나 결과가 지워진 옛 조합.
            continue;
        };
        let oils = recipe
            .BlightCraftingItems
            .iter()
            .map(|&item| {
                let word = &items.get(item)?.NameShort;
                let tier = tiers(game).iter().position(|tier| tier == word)?;
                u8::try_from(tier + 1).ok()
            })
            .collect::<Option<Vec<_>>>()
            .with_context(|| format!("{}: 모르는 성유 · 감정", context()))?;
        let is_ring = name.is_none();
        let recipe = AnointRecipe {
            name,
            oils,
            stats: lines(values).with_context(context)?,
        };
        if is_ring {
            db.rings.push(recipe);
        } else {
            db.amulets.push(recipe);
        }
    }
    db.amulets.sort_by(|a, b| a.name.cmp(&b.name));
    // 앱이 읽을 때와 같은 검사를 거친다.
    AnointDatabase::parse(game, &serde_json::to_string(&db)?).context("성유 · 감정 자료 검증 실패")
}
