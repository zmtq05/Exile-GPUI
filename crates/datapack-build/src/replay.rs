use std::path::Path;

use anyhow::bail;
use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::replay::replay_all;

pub fn run(pack_dir: &Path, game: Game, lookahead: usize) -> anyhow::Result<()> {
    let pack = DataPack::load(pack_dir, game)?;
    let guide = crate::check::read_checked(pack_dir, &pack)?;
    let failures = replay_all(&guide, &pack, lookahead);
    let uses_optionals = guide.uses_optionals();
    for (conditions, failure) in &failures {
        let flags = match game {
            Game::Poe1 => format!(
                "bandit={:?},league_start={},library={}",
                conditions.bandit, conditions.league_start, conditions.library
            ),
            Game::Poe2 => format!("league_start={}", conditions.league_start),
        };
        let optionals = match (uses_optionals, conditions.optionals) {
            (false, _) => "",
            (true, false) => ",optionals=false",
            (true, true) => ",optionals=true",
        };
        println!(
            "{flags}{optionals} {:?} {} {}",
            failure.variant, failure.step, failure.area
        );
    }
    println!("실패 수: {}", failures.len());
    if !failures.is_empty() {
        bail!("재생 검사에 실패했습니다");
    }
    Ok(())
}
