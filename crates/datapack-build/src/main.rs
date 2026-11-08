//! `datapack-build` 명령줄. 각 명령의 일은 라이브러리에 있다.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use datapack_build::{config, convert_route, exceptions, tables};

#[derive(Debug, Parser)]
#[command(name = "datapack-build", about = "Exile-GPUI 데이터 팩 빌드 도구")]
struct Cli {
    /// 패치 번호. 없으면 `tools/datapack/build.toml`의 `patch`.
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
    /// 추출한 표를 조인해 `game/*.json`과 `build-cache/area_bosses.json`을 만든다.
    Tables,
    /// 경로 JSON을 git에서 비교할 가이드 TOML로 변환한다. guide/는 건드리지 않는다.
    ConvertRoute,
}

fn main() -> ExitCode {
    env_logger::init();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let mut cfg = config::load(&cli.repo)?;
    if let Some(patch) = cli.patch {
        cfg.patch = patch;
    }
    match cli.command {
        Command::Tables => {
            let ex = exceptions::load(&cli.repo)?;
            let raw_dir = cli.build_dir.join("raw").join(&cfg.patch);
            let out_dir = cli.build_dir.join("pack-staging").join(&cfg.patch);
            let report = tables::run(&raw_dir, &cfg, &ex, &out_dir)?;
            println!("{report}");
            println!("출력: {}", out_dir.display());
        }
        Command::ConvertRoute => {
            let ex = exceptions::load(&cli.repo)?;
            convert_route::run(&cli.build_dir, &cli.repo, &cfg.patch, &ex)?;
        }
    }
    Ok(())
}
