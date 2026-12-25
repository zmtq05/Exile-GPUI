use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};
use datapack_build::{
    anonymize, assets, check, config, content, convert_route, exceptions, hints, layouts, pack,
    patch_server, replay, replay_log, tables, tree, wiki,
};
use exile_core::game::Game;

#[derive(Debug, Parser)]
#[command(name = "datapack-build", about = "Exile-GPUI 데이터 팩 빌드 도구")]
struct Cli {
    /// 사용할 게임 (poe1 또는 poe2).
    #[arg(long, default_value = "poe1", value_parser = parse_game)]
    game: Game,
    /// CDN 패치 번호 또는 `latest`.
    #[arg(long)]
    patch: Option<String>,
    /// 추출 결과와 가공 산출물 폴더.
    #[arg(long, default_value = "build")]
    build_dir: PathBuf,
    /// `tools/datapack/` 설정을 찾을 저장소 루트.
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// GGG 패치 서버에 물어 최신 패치 번호를 출력한다.
    LatestPatch,
    /// 추출한 표를 조인해 `game/*.json`과 `build-cache/area_bosses.json`을 만든다.
    Tables,
    /// 추출한 DDS 시트로 `icons/*.png`를 만든다.
    Assets {
        /// 에셋 원본을 읽을 `build/raw/<패치>`의 패치 번호. 없으면 `--patch`와 같다.
        #[arg(long)]
        from: Option<String>,
    },
    /// Wiki Cargo를 순차 수집해 상인 판매 자료와 P0-5 보고서를 만든다.
    Wiki,
    /// GGG 패시브 트리와 궤도 각도 자료를 staging에 넣는다.
    Tree,
    /// 경로 JSON을 git에서 비교할 가이드 TOML로 변환한다. guide/는 건드리지 않는다.
    ConvertRoute,
    /// 데이터 팩의 가이드와 패시브 트리 자료를 검사한다.
    Check {
        #[arg(long)]
        pack: PathBuf,
    },
    /// 두 데이터 팩의 배포 자료를 비교한다.
    Diff { old: PathBuf, new: PathBuf },
    /// 가이드의 조건 조합과 경로 변형을 재생한다.
    Replay {
        #[arg(long)]
        pack: PathBuf,
        #[arg(long, default_value_t = 3)]
        lookahead: usize,
    },
    /// 가이드 경로를 더미 게임이 재생할 합성 로그로 쓴다.
    ReplayLog {
        #[arg(long)]
        pack: PathBuf,
        /// plain, town(마을 왕복), reentry(재진입).
        #[arg(long, default_value = "plain", value_parser = replay_log::parse_variant)]
        variant: exile_core::replay::Variant,
        output: PathBuf,
    },
    /// 로그의 허용된 이벤트만 익명화해 쓴다.
    AnonymizeLog {
        input: PathBuf,
        output: PathBuf,
        #[arg(long)]
        from_line: Option<usize>,
        #[arg(long)]
        to_line: Option<usize>,
    },
    /// 검사한 배포 폴더와 재현 가능한 zip을 만든다.
    Pack,
    /// Exile-UI `layouts` 브랜치에서 지역 배치 그림을 받아 `<build-dir>/layouts/`에 둔다.
    Layouts {
        /// 공개 팩을 푼 폴더. 상류에 접속하지 못하면 거기 있는 그림을 다시 쓴다.
        #[arg(long)]
        published: Option<PathBuf>,
    },
    /// 고정된 Exile-UI 커밋에서 그림 힌트를 받아 `<build-dir>/hints/`에 둔다.
    Hints {
        /// 공개 팩을 푼 폴더. 해시가 맞는 그림은 받지 않고 거기서 가져온다.
        #[arg(long)]
        published: Option<PathBuf>,
    },
}

fn parse_game(token: &str) -> Result<Game, String> {
    Game::from_token(token).ok_or_else(|| format!("지원하지 않는 게임: {token} (poe1 또는 poe2)"))
}

/// Wiki에 접속하지 못했을 때의 종료 코드. 받은 자료의 검증 실패는 1이다.
const WIKI_UNAVAILABLE_EXIT: u8 = 3;

fn main() -> ExitCode {
    env_logger::init();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            if e.downcast_ref::<wiki::Unavailable>().is_some() {
                ExitCode::from(WIKI_UNAVAILABLE_EXIT)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.command {
        Command::Layouts { published } => {
            let build_dir = match cli.game {
                Game::Poe1 => cli.build_dir.clone(),
                Game::Poe2 => cli.build_dir.join(cli.game.token()),
            };
            match layouts::run(&build_dir, cli.game, published.as_deref())? {
                layouts::Outcome::Synced(report) => println!(
                    "지역 배치 그림 버전 {}: {}장 중 {}장을 새로 받았습니다",
                    report.version, report.total, report.downloaded
                ),
                // datapack.yml이 이 줄 머리로 경고를 띄운다.
                layouts::Outcome::Reused { total, cause } => {
                    println!("공개 팩 재사용: 지역 배치 그림 {total}장 ({cause:#})");
                }
            }
            println!("출력: {}", layouts::cache_dir(&build_dir).display());
            Ok(())
        }
        Command::Hints { published } => {
            let build_dir = match cli.game {
                Game::Poe1 => cli.build_dir.clone(),
                Game::Poe2 => cli.build_dir.join(cli.game.token()),
            };
            let report = hints::run(&build_dir, &cli.repo, cli.game, published.as_deref())?;
            println!(
                "그림 힌트 {}장 중 {}장을 새로 받았습니다",
                report.total, report.downloaded
            );
            println!("출력: {}", hints::cache_dir(&build_dir).display());
            Ok(())
        }
        Command::LatestPatch => {
            println!("{}", patch_server::latest_patch(cli.game)?);
            Ok(())
        }
        Command::Check { pack } => {
            check::run(&pack, cli.game)?;
            match cli.game {
                Game::Poe1 => Ok(()),
                Game::Poe2 => {
                    check::rune_rewards(&exile_core::datapack::DataPack::load(&pack, cli.game)?)
                }
            }
        }
        Command::Diff { old, new } => content::diff(&old, &new),
        Command::Replay { pack, lookahead } => replay::run(&pack, cli.game, lookahead),
        Command::ReplayLog {
            pack: pack_dir,
            variant,
            output,
        } => {
            let pack = exile_core::datapack::DataPack::load(&pack_dir, cli.game)?;
            let guide = check::read_checked(&pack_dir, &pack)?;
            let text = replay_log::guide_log(
                &guide,
                &pack,
                &exile_core::guide::Conditions::default(),
                variant,
            );
            let mut file = std::fs::File::create_new(&output)
                .with_context(|| format!("재생 로그 파일 생성 실패: {}", output.display()))?;
            file.write_all(text.as_bytes())?;
            println!(
                "{}줄을 썼습니다: {}",
                text.lines().count(),
                output.display()
            );
            Ok(())
        }
        Command::AnonymizeLog {
            input,
            output,
            from_line,
            to_line,
        } => {
            let input = std::fs::read_to_string(input)?;
            let text = anonymize::anonymize_range(&input, from_line, to_line)?;
            let mut file = std::fs::File::create_new(&output)
                .with_context(|| format!("익명화 출력 파일 생성 실패: {}", output.display()))?;
            file.write_all(text.as_bytes())?;
            Ok(())
        }
        command @ (Command::Tables
        | Command::Assets { .. }
        | Command::Wiki
        | Command::Tree
        | Command::ConvertRoute
        | Command::Pack) => {
            if cli.game == Game::Poe2 && matches!(command, Command::Wiki | Command::ConvertRoute) {
                anyhow::bail!("PoE2에서는 상인 자료와 exile-leveling 가이드를 만들지 않습니다");
            }
            if cli.game == Game::Poe2 && matches!(command, Command::Tree) {
                anyhow::bail!(
                    "PoE2는 패시브 트리 자료를 만들지 않습니다. 게임 안 빌드 플래너를 사용하세요"
                );
            }
            let mut cfg = config::load(&cli.repo, cli.game)?;
            let build_dir = match cli.game {
                Game::Poe1 => cli.build_dir.clone(),
                Game::Poe2 => cli.build_dir.join(cli.game.token()),
            };
            cfg.patch = match cli.patch {
                Some(patch) if patch != "latest" => patch,
                None if cli.game == Game::Poe2 => cfg.patch,
                _ => {
                    let latest = patch_server::latest_patch(cli.game)?;
                    println!("최신 패치: {latest}");
                    latest
                }
            };
            exile_core::patch::PatchVersion::parse(&cfg.patch)
                .map_err(|e| anyhow::anyhow!("잘못된 패치 번호 {:?}: {e}", cfg.patch))?;
            match command {
                Command::Tables => {
                    let raw_dir = build_dir.join("raw").join(&cfg.patch);
                    let out_dir = build_dir.join("pack-staging").join(&cfg.patch);
                    let report = match cfg.game {
                        Game::Poe1 => {
                            let ex = exceptions::load(&cli.repo)?;
                            tables::run(&raw_dir, &cfg, &ex, &out_dir)?
                        }
                        Game::Poe2 => tables::run_poe2(&raw_dir, &cfg, &out_dir)?,
                    };
                    println!("{report}");
                    println!("출력: {}", out_dir.display());
                }
                Command::Assets { from } => {
                    if let Some(source) = &from {
                        exile_core::patch::PatchVersion::parse(source).map_err(|e| {
                            anyhow::anyhow!("잘못된 에셋 원본 패치 번호 {source:?}: {e}")
                        })?;
                    }
                    assets::run(&build_dir, &cfg, from.as_deref().unwrap_or(&cfg.patch))?;
                }
                Command::Wiki => {
                    let report = wiki::run(&build_dir, &cli.repo, &cfg)?;
                    println!(
                        "server_count={:?} rows={} duplicate_rows={} requests={} wiki_gems={} matched_gems={} P0-5={}",
                        report.server_count,
                        report.rows,
                        report.duplicate_rows,
                        report.requests,
                        report.wiki_gems,
                        report.matched_gems,
                        report.passes_p05()
                    );
                    anyhow::ensure!(
                        report.passes_p05(),
                        "P0-5 실패: 서버 COUNT 일치·중복 0·고유 젬 95% 조건을 확인하세요"
                    );
                }
                Command::Tree => {
                    let report = tree::run(&build_dir, &cfg)?;
                    for (tag, bytes) in report.tags.iter().zip(&report.bytes) {
                        println!("트리 태그: {tag} ({bytes} 바이트)");
                    }
                }
                Command::ConvertRoute => {
                    let ex = exceptions::load(&cli.repo)?;
                    convert_route::run(&build_dir, &cli.repo, &cfg, &ex)?;
                }
                Command::Pack => {
                    let output = pack::run(&build_dir, &cli.repo, &cfg)?;
                    println!("출력: {}", output.display());
                }
                Command::LatestPatch
                | Command::Check { .. }
                | Command::Diff { .. }
                | Command::Replay { .. }
                | Command::ReplayLog { .. }
                | Command::AnonymizeLog { .. }
                | Command::Layouts { .. }
                | Command::Hints { .. } => unreachable!("설정이 필요 없는 명령은 위에서 처리한다"),
            }
            Ok(())
        }
    }
}
