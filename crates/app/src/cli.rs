use std::{
    collections::BTreeSet,
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use clap::{Parser, Subcommand};
use exile_core::{
    datapack::Names,
    game::Game,
    guide::{
        sources::{CopyOutcome, copy_act, guide_acts_in, reset_act},
        suggest::suggest,
        view::try_guide_acts_in,
    },
    settings::Settings,
    state::store::utc_civil,
};

use crate::{app, diag_export, dirs::AppDirs, pack_loader};

pub struct CliEnv {
    pub home: PathBuf,
    pub game: Game,
    pub user_guide: PathBuf,
    pub guide_copies_file: PathBuf,
    pub pack_dir: PathBuf,
    pub override_pack_dir: Option<PathBuf>,
    pub guide_dir_set: bool,
}

#[derive(Parser)]
#[command(
    name = "exile-gpui",
    version,
    about = "이름 Id 검색, 사용자 가이드 관리, 진단 보고서 출력"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 개인 정보를 가린 진단 보고서를 출력합니다.
    Diag {
        /// 보고서를 저장할 파일입니다. 생략하면 표준 출력으로 보냅니다.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// 각 로그에서 가져올 마지막 줄 수입니다.
        #[arg(long, default_value_t = 300)]
        lines: usize,
    },
    /// 한국어·영어 이름으로 가이드 참조 Id를 찾습니다.
    Id { name: String },
    /// 사용자 가이드 사본을 관리합니다.
    Guide {
        #[command(subcommand)]
        command: GuideCommand,
    },
}

#[derive(Subcommand)]
enum GuideCommand {
    /// 팩 가이드를 사용자 폴더로 복사합니다.
    Copy { act: Acts },
    /// 사용자 사본을 백업으로 옮깁니다.
    Reset { act: Acts },
}

#[derive(Clone)]
enum Acts {
    All,
    One(u8),
}

impl std::str::FromStr for Acts {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value == "all" {
            return Ok(Self::All);
        }
        match value.parse::<u8>() {
            Ok(act @ 1..) => Ok(Self::One(act)),
            _ => Err("막은 1 이상 또는 all이어야 합니다"),
        }
    }
}

pub fn main() -> i32 {
    let mut out = io::stdout().lock();
    let code = match parse_command(std::env::args_os(), &mut out) {
        Ok(command) => run_with_home(command, &mut out).unwrap_or(1),
        Err(code) => code,
    };
    if out.flush().is_err() { 1 } else { code }
}

fn diagnostic_settings(home: &Path) -> Settings {
    let path = AppDirs::settings_path(home);
    // 실행 중인 앱이 설정을 교체하는 동안 백업을 원래 위치로 옮기지 않는다.
    std::fs::read_to_string(&path)
        .or_else(|_| std::fs::read_to_string(home.join("settings.toml.saving-backup")))
        .ok()
        .and_then(|text| Settings::parse(&path, &text).ok())
        .unwrap_or_default()
}

fn run_with_home(command: Command, out: &mut dyn Write) -> io::Result<i32> {
    let mut game_dirs = Vec::new();
    let prepared = (|| -> anyhow::Result<CliEnv> {
        let home = AppDirs::resolve_home()?;
        let mut notices = Vec::new();
        let diagnostic = matches!(command, Command::Diag { .. });
        let settings = if diagnostic {
            diagnostic_settings(&home)
        } else {
            app::startup_settings(&home, &mut notices)?
        };
        let (game, game_source) = app::startup_game(&home, &settings.paths);
        let dirs = AppDirs::new(home, game);
        if !diagnostic {
            dirs.ensure()?;
        }
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
            .try_init()?;
        log::info!("게임 감지: {} ({game_source})", game.label());
        if diagnostic {
            if !settings.paths.game_dir.is_empty() {
                game_dirs.push(PathBuf::from(&settings.paths.game_dir));
            }
            if let Some(active) = exile_platform::game::find_game(&settings.paths.game_exe_names)
                && let Some(dir) = active.exe_path.parent()
            {
                game_dirs.push(dir.to_owned());
            }
        } else {
            for notice in notices {
                writeln!(out, "{}", notice.text)?;
            }
        }
        let pack_dir = exile_core::paths::datapack_dir(
            &pack_loader::executable_directory()?,
            &dirs.home,
            game,
        );
        let override_pack_dir = (!settings.paths.datapack_dir.is_empty())
            .then(|| PathBuf::from(&settings.paths.datapack_dir));
        Ok(CliEnv {
            home: dirs.home,
            game,
            user_guide: dirs.user_guide,
            guide_copies_file: dirs.guide_copies_file,
            pack_dir,
            override_pack_dir,
            guide_dir_set: !settings.paths.guide_dir.is_empty(),
        })
    })();
    match prepared {
        Ok(env) => {
            let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
            let stamp = format!("{y:04}{m:02}{d:02}{h:02}{min:02}{s:02}");
            dispatch(command, &env, &game_dirs, &stamp, out)
        }
        Err(error) => {
            writeln!(out, "{error:#}")?;
            Ok(1)
        }
    }
}

pub fn run(args: Vec<OsString>, env: &CliEnv, stamp: &str, out: &mut dyn Write) -> i32 {
    match parse_command(args, out) {
        Ok(command) => dispatch(command, env, &[], stamp, out).unwrap_or(1),
        Err(code) => code,
    }
}

fn parse_command(
    args: impl IntoIterator<Item = OsString>,
    out: &mut dyn Write,
) -> Result<Command, i32> {
    match Cli::try_parse_from(args) {
        Ok(cli) => Ok(cli.command),
        Err(error) => {
            write!(out, "{error}").map_err(|_| 1)?;
            Err(error.exit_code())
        }
    }
}

fn dispatch(
    command: Command,
    env: &CliEnv,
    game_dirs: &[PathBuf],
    stamp: &str,
    out: &mut dyn Write,
) -> io::Result<i32> {
    if let Command::Diag { output, lines } = command {
        let dirs = AppDirs::new(env.home.clone(), env.game);
        let report = diag_export::collect_bundle(&dirs, env.game, game_dirs, lines);
        if let Some(path) = output {
            if let Err(error) = diag_export::write_bundle(&path, &report) {
                writeln!(out, "진단 보고서를 저장하지 못했습니다. {error}")?;
                return Ok(1);
            }
            writeln!(out, "진단 보고서를 저장했습니다. {}", path.display())?;
        } else {
            out.write_all(report.as_bytes())?;
        }
        return Ok(0);
    }
    let (pack_dir, pack) =
        pack_loader::load_startup_pack(&env.pack_dir, env.override_pack_dir.as_deref(), env.game);
    let acts = if let Command::Guide { command } = &command {
        let guide_dir = pack_dir.join("guide");
        let mut available: BTreeSet<_> = if matches!(command, GuideCommand::Copy { act: Acts::All })
        {
            match try_guide_acts_in(&guide_dir) {
                Ok(acts) => acts.into_iter().collect(),
                Err(_) => {
                    writeln!(out, "가이드 폴더를 열거하지 못했습니다")?;
                    return Ok(1);
                }
            }
        } else {
            guide_acts_in(&guide_dir).collect()
        };
        let act = match command {
            GuideCommand::Copy { act } => act,
            GuideCommand::Reset { act } => {
                available.extend(guide_acts_in(&env.user_guide));
                act
            }
        };
        if let Acts::One(act) = act {
            if !available.contains(act) {
                if available.is_empty()
                    && let Err(error) = &pack
                {
                    writeln!(out, "{error}")?;
                    return Ok(1);
                }
                writeln!(out, "error: 가이드에 없는 막입니다: {act}")?;
                return Ok(2);
            }
            available.retain(|&n| n == *act);
        }
        available
    } else {
        BTreeSet::new()
    };
    let pack = match pack {
        Ok(pack) => pack,
        Err(error) => {
            writeln!(out, "{error}")?;
            return Ok(1);
        }
    };
    match command {
        Command::Diag { .. } => unreachable!("diagnostics run before loading the pack"),
        Command::Id { name } => find_id(&name, &pack.names, out),
        Command::Guide { command } => {
            if crate::dirs::guide_in_managed_pack(&env.home, &env.user_guide, &Game::ALL) {
                writeln!(out, "{}", crate::copy::notice::GUIDE_IN_DATAPACK)?;
                return Ok(1);
            }
            if acts.is_empty() {
                writeln!(out, "가이드 파일이 없습니다")?;
            }
            let mut code = 0;
            for act in acts {
                let result = match command {
                    GuideCommand::Copy { .. } => copy_act(
                        act,
                        &env.user_guide,
                        &pack.dir,
                        &env.guide_copies_file,
                        &pack.meta.patch,
                    )
                    .map(|outcome| match outcome {
                        CopyOutcome::Copied => format!("복사: act-{act}.toml"),
                        CopyOutcome::SkippedExists => {
                            code = 1;
                            format!(
                                "이미 사본이 있습니다: {}",
                                env.user_guide.join(format!("act-{act}.toml")).display()
                            )
                        }
                    }),
                    GuideCommand::Reset { .. } => {
                        reset_act(act, &env.user_guide, &env.guide_copies_file, stamp).map(
                            |moved| {
                                if moved {
                                    format!("백업으로 옮김: act-{act}.toml")
                                } else {
                                    format!("사본이 없습니다: {act}막")
                                }
                            },
                        )
                    }
                };
                match result {
                    Ok(message) => writeln!(out, "{message}")?,
                    Err(error) => {
                        code = 1;
                        writeln!(out, "{act}막: {error}")?;
                    }
                }
            }
            if env.guide_dir_set {
                writeln!(
                    out,
                    "사용자 가이드 폴더를 지정해 두어 기본 폴더의 사본은 읽지 않습니다"
                )?;
            }
            Ok(code)
        }
    }
}

#[cfg(test)]
#[test]
fn cli_version_prints_package_version_and_exits_successfully() {
    let mut out = Vec::new();
    let args = ["exile-gpui", "--version"].map(OsString::from);
    assert!(matches!(parse_command(args, &mut out), Err(0)));
    assert_eq!(
        out,
        concat!("exile-gpui ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
}

fn find_id(query: &str, names: &Names, out: &mut dyn Write) -> io::Result<i32> {
    let query = query.to_lowercase();
    let mut count = 0;
    for (kind, id, en, ko) in names.guide_names().filter(|(_, _, en, ko)| {
        en.to_lowercase().contains(&query) || ko.to_lowercase().contains(&query)
    }) {
        if count < 20 {
            writeln!(out, "{kind}:{id}\t{ko}\t{en}")?;
        }
        count += 1;
    }
    if count > 20 {
        writeln!(out, "외 {}개", count - 20)?;
    }
    if count != 0 {
        return Ok(0);
    }
    let candidates: Vec<_> = names
        .guide_names()
        .map(|(kind, id, en, ko)| {
            (
                format!("{kind}:{id}"),
                en.to_lowercase(),
                ko.to_lowercase(),
                en,
                ko,
            )
        })
        .collect();
    for id in suggest(
        &query,
        candidates
            .iter()
            .map(|(id, en, ko, _, _)| (id.as_str(), en.as_str(), ko.as_str())),
    ) {
        if let Some((_, _, _, en, ko)) = candidates.iter().find(|(key, ..)| key == &id) {
            writeln!(out, "{id}\t{ko}\t{en}")?;
        }
    }
    Ok(1)
}
