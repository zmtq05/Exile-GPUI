//! 가이드를 막 파일을 이어 붙인 텍스트 하나로 주고받는다.
//!
//! 내보낸 텍스트는 `act-N.toml` 파일을 막 순서로 이어 붙인 것이다. 가져올 때는 줄 전체가
//! `[meta]`인 곳에서 나누고, 각 조각의 `meta.act`로 막을 정한다. 그래서 막 파일 하나를
//! 그대로 복사해도 가져올 수 있다.

use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use super::sources::{SourceDirs, lock_copies, resolve_all};
use super::{Guide, GuideFile, check, parse_file};
use crate::datapack::DataPack;
use crate::state::{guide_copies::GuideCopies, store::update_atomic};
use crate::{Diagnostic, Severity};

#[derive(Debug)]
pub enum ImportError {
    NoGuide,
    DuplicateAct(u8),
    InvalidAct,
    Diagnostics(Vec<Diagnostic>),
    Io(String),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoGuide => f.write_str(
                "클립보드에 가이드가 없습니다. 내보낸 가이드나 막 파일 내용을 복사하세요",
            ),
            Self::DuplicateAct(act) => write!(f, "{act}막이 두 번 들어 있습니다"),
            Self::InvalidAct => f.write_str("막 번호는 1 이상이어야 합니다"),
            Self::Diagnostics(diagnostics) => write!(f, "가이드 오류 {}개", diagnostics.len()),
            Self::Io(error) => f.write_str(error),
        }
    }
}

/// 지금 읽히는 막 파일을 막 순서로 이어 붙인다.
pub fn export_text(dirs: &SourceDirs<'_>) -> Result<String, String> {
    let files = resolve_all(dirs);
    if files.is_empty() {
        return Err("내보낼 가이드 파일이 없습니다".to_owned());
    }
    let mut text = String::new();
    for file in files {
        let body =
            fs::read_to_string(&file.path).map_err(|error| format!("{}: {error}", file.name))?;
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(body.trim_end());
        text.push('\n');
    }
    Ok(text)
}

/// 텍스트를 검사한 뒤 막 파일로 저장하고 저장한 막 번호를 돌려준다.
///
/// 지금 읽히는 다른 막과 합쳐 검사해 오류가 하나라도 있으면 아무것도 쓰지 않는다.
/// `guide_dir`가 있으면 그 폴더에, 없으면 사용자 사본 폴더에 쓴다. 덮어쓰는 파일은
/// 같은 폴더의 `backup/act-N.toml.<stamp>`에 먼저 복사한다.
pub fn import_text(
    text: &str,
    dirs: &SourceDirs<'_>,
    pack: &DataPack,
    copies_file: &Path,
    stamp: &str,
) -> Result<Vec<u8>, ImportError> {
    let text = text.trim_start_matches('\u{feff}');
    let target_dir = dirs.guide_dir.unwrap_or(dirs.user_dir);
    let mut imported: Vec<(GuideFile, &str)> = Vec::new();
    let mut diagnostics = Vec::new();
    for chunk in split_acts(text) {
        let path = target_dir.join(match peek_act(chunk) {
            Some(act) => format!("act-{act}.toml"),
            None => "가져온 가이드".to_owned(),
        });
        match parse_file(&path, chunk) {
            Ok(file) if file.meta.act == 0 => return Err(ImportError::InvalidAct),
            Ok(file) => {
                let act = file.meta.act;
                if imported.iter().any(|(other, _)| other.meta.act == act) {
                    return Err(ImportError::DuplicateAct(act));
                }
                imported.push((file, chunk));
            }
            Err(errors) => diagnostics.extend(errors),
        }
    }
    if !diagnostics.is_empty() {
        return Err(ImportError::Diagnostics(diagnostics));
    }
    if imported.is_empty() {
        return Err(ImportError::NoGuide);
    }

    let mut files: Vec<GuideFile> = Vec::new();
    for resolved in resolve_all(dirs) {
        let kept = !imported
            .iter()
            .any(|(file, _)| format!("act-{}.toml", file.meta.act) == resolved.name);
        if kept {
            match super::read_guide_files(std::slice::from_ref(&resolved.path)) {
                Ok(guide) => files.extend(guide.files),
                Err(errors) => diagnostics.extend(errors),
            }
        }
    }
    files.extend(imported.iter().map(|(file, _)| file.clone()));
    diagnostics.extend(check(&Guide::new(files), pack));
    diagnostics.retain(|d| d.severity == Severity::Error);
    if !diagnostics.is_empty() {
        return Err(ImportError::Diagnostics(diagnostics));
    }

    imported.sort_by_key(|(file, _)| file.meta.act);
    let acts: Vec<u8> = imported.iter().map(|(file, _)| file.meta.act).collect();
    let io = |error: io::Error| ImportError::Io(error.to_string());
    let _lock = lock_copies(copies_file).map_err(io)?;
    fs::create_dir_all(target_dir).map_err(io)?;
    for act in &acts {
        backup(target_dir, *act, stamp)?;
    }
    for (file, chunk) in &imported {
        write_atomic(&file.path, chunk).map_err(io)?;
    }
    if dirs.guide_dir.is_none() {
        // 가져온 막은 팩 사본이 아니므로 팩 변경 알림 대상에서 뺀다.
        update_atomic::<GuideCopies>(copies_file, |copies| {
            for act in &acts {
                copies.files.remove(&format!("act-{act}.toml"));
            }
        })
        .map_err(|error| ImportError::Io(error.to_string()))?;
    }
    Ok(acts)
}

/// 줄 전체가 `[meta]`인 곳마다 나눈다. 첫 `[meta]` 앞의 주석은 첫 조각에 붙인다.
fn split_acts(text: &str) -> Vec<&str> {
    let mut starts = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim() == "[meta]" {
            starts.push(offset);
        }
        offset += line.len();
    }
    if starts.is_empty() {
        return if text.trim().is_empty() {
            Vec::new()
        } else {
            vec![text]
        };
    }
    starts[0] = 0;
    starts.push(text.len());
    starts
        .windows(2)
        .map(|pair| &text[pair[0]..pair[1]])
        .collect()
}

/// 문법 오류가 있어도 진단에 막 파일 이름을 붙이도록 `[meta]` 바로 아래의 `act = N`을 찾는다.
fn peek_act(chunk: &str) -> Option<u8> {
    let mut in_meta = false;
    for line in chunk.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_meta = line == "[meta]";
        } else if in_meta
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "act"
        {
            let value = value.split('#').next()?.trim();
            return value.parse().ok().filter(|act| *act > 0);
        }
    }
    None
}

fn backup(dir: &Path, act: u8, stamp: &str) -> Result<(), ImportError> {
    let name = format!("act-{act}.toml");
    let source = dir.join(&name);
    if !source.is_file() {
        return Ok(());
    }
    let backup_dir = dir.join("backup");
    let target: PathBuf = backup_dir.join(format!("{name}.{stamp}"));
    let io = |error: io::Error| ImportError::Io(error.to_string());
    fs::create_dir_all(&backup_dir).map_err(io)?;
    if target.try_exists().map_err(io)? {
        return Err(ImportError::Io(format!(
            "백업 파일이 이미 있습니다: {}",
            target.display()
        )));
    }
    fs::copy(&source, &target).map_err(io)?;
    Ok(())
}

fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_meta_lines_and_keeps_leading_comments() {
        let text = "# 내 가이드\n[meta]\nact = 1\n\n[meta]\nact = 2\n";
        assert_eq!(
            split_acts(text),
            ["# 내 가이드\n[meta]\nact = 1\n\n", "[meta]\nact = 2\n"]
        );
        assert!(split_acts(" \n").is_empty());
        assert_eq!(split_acts("act = 1"), ["act = 1"]);
    }

    #[test]
    fn peeks_act_only_inside_meta() {
        assert_eq!(peek_act("[meta]\nact = 3 # 셋\n[[section]]\n"), Some(3));
        assert_eq!(peek_act("[[section]]\nact = 3\n"), None);
        assert_eq!(peek_act("[meta]\nact = 0\n"), None);
    }
}
