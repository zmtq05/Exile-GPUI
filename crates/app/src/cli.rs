//! GUI와 단일 실행 잠금을 공유하지 않는 콘솔 명령.

use std::{
    ffi::OsString,
    io::{self, Write},
    ops::RangeInclusive,
    path::PathBuf,
    time::SystemTime,
};

use clap::{Parser, Subcommand};
use exile_core::{
    datapack::{DataPack, Names},
    guide::{
        sources::{CopyOutcome, copy_act, reset_act},
        suggest::suggest,
    },
    state::store::utc_civil,
};

use crate::{app, dirs::AppDirs};

pub struct CliEnv {
    pub user_guide: PathBuf,
    pub guide_copies_file: PathBuf,
    pub pack_dir: PathBuf,
    pub guide_dir_set: bool,
}

#[derive(Parser)]
#[command(name = "exile-gpui", about = "이름 Id 검색과 사용자 가이드 관리")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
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
struct Acts(RangeInclusive<u8>);

impl std::str::FromStr for Acts {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value == "all" {
            return Ok(Self(1..=10));
        }
        match value.parse::<u8>() {
            Ok(act @ 1..=10) => Ok(Self(act..=act)),
            _ => Err("막은 1~10 또는 all이어야 합니다"),
        }
    }
}

pub fn main() -> i32 {
    let mut out = io::stdout().lock();
    let prepared = (|| -> anyhow::Result<CliEnv> {
        let dirs = AppDirs::resolve()?;
        dirs.ensure()?;
        let mut notices = Vec::new();
        let settings = app::startup_settings(&dirs, &mut notices)?;
        for notice in notices {
            writeln!(out, "{}", notice.text)?;
        }
        let pack_dir = app::pack_directory(&dirs, &settings)?;
        Ok(CliEnv {
            user_guide: dirs.user_guide,
            guide_copies_file: dirs.guide_copies_file,
            pack_dir,
            guide_dir_set: !settings.paths.guide_dir.is_empty(),
        })
    })();
    let code = match prepared {
        Ok(env) => {
            let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
            let stamp = format!("{y:04}{m:02}{d:02}{h:02}{min:02}{s:02}");
            run(std::env::args_os().collect(), &env, &stamp, &mut out)
        }
        Err(error) => {
            let _ = writeln!(out, "{error:#}");
            1
        }
    };
    if out.flush().is_err() { 1 } else { code }
}

pub fn run(args: Vec<OsString>, env: &CliEnv, stamp: &str, out: &mut dyn Write) -> i32 {
    run_inner(args, env, stamp, out).unwrap_or(1)
}

fn run_inner(
    args: Vec<OsString>,
    env: &CliEnv,
    stamp: &str,
    out: &mut dyn Write,
) -> io::Result<i32> {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => {
            write!(out, "{error}")?;
            return Ok(if error.use_stderr() { 2 } else { 0 });
        }
    };
    let pack = match DataPack::load(&env.pack_dir) {
        Ok(pack) => pack,
        Err(error) => {
            writeln!(out, "{error}")?;
            return Ok(1);
        }
    };
    match cli.command {
        Command::Id { name } => find_id(&name, &pack.names, out),
        Command::Guide { command } => {
            let (GuideCommand::Copy { act } | GuideCommand::Reset { act }) = &command;
            let mut code = 0;
            for act in act.0.clone() {
                let result = match command {
                    GuideCommand::Copy { .. } => copy_act(
                        act,
                        &env.user_guide,
                        &env.pack_dir,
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
                writeln!(out, "guide_dir가 설정되어 있어 사용자 사본은 읽지 않습니다")?;
            }
            Ok(code)
        }
    }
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
        writeln!(out, "외 {}건", count - 20)?;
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
