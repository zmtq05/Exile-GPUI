//! 가이드를 막 파일을 이어 붙인 텍스트 하나로 주고받는다.
//!
//! 내보낸 텍스트는 `act-N.toml` 파일을 막 순서로 이어 붙인 것이다. 가져올 때는 줄 전체가
//! `[meta]`인 곳 가운데 앞 조각이 가이드로 파싱되는 곳에서 나누고, 파싱한 `meta.act`로
//! 막을 정한다. 그래서 막 파일 하나를 그대로 복사해도 가져올 수 있다.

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
        match chunk {
            Ok((file, _)) if file.meta.act == 0 => return Err(ImportError::InvalidAct),
            Ok((mut file, chunk)) => {
                let act = file.meta.act;
                if imported.iter().any(|(other, _)| other.meta.act == act) {
                    return Err(ImportError::DuplicateAct(act));
                }
                file.path = target_dir.join(format!("act-{act}.toml"));
                imported.push((file, chunk));
            }
            Err(chunk) => {
                let path = target_dir.join(match peek_act(chunk) {
                    Some(act) => format!("act-{act}.toml"),
                    None => "가져온 가이드".to_owned(),
                });
                diagnostics.extend(parse_file(&path, chunk).err().unwrap_or_default());
            }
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
    let mut backups = Vec::new();
    for act in &acts {
        backups.push(backup(target_dir, *act, stamp)?);
    }
    let mut written = Vec::new();
    let mut result = Ok(());
    for ((file, chunk), backup) in imported.iter().zip(&backups) {
        if let Err(error) = write_atomic(&file.path, chunk) {
            result = Err(error.to_string());
            break;
        }
        written.push((file.path.as_path(), backup.as_deref()));
    }
    if result.is_ok() && dirs.guide_dir.is_none() {
        // 가져온 막은 팩 사본이 아니므로 팩 변경 알림 대상에서 뺀다.
        result = update_atomic::<GuideCopies>(copies_file, |copies| {
            for act in &acts {
                copies.files.remove(&format!("act-{act}.toml"));
            }
        })
        .map(|_| ())
        .map_err(|error| error.to_string());
    }
    if let Err(error) = result {
        return Err(ImportError::Io(rollback(&written, error)));
    }
    Ok(acts)
}

/// 이미 쓴 막을 백업으로 되돌리거나, 새로 만든 막이면 지운다.
fn rollback(written: &[(&Path, Option<&Path>)], error: String) -> String {
    let failed: Vec<String> = written
        .iter()
        .filter_map(|(path, backup)| {
            let restored = match backup {
                Some(backup) => fs::read(backup).and_then(|bytes| write_atomic(path, &bytes)),
                None => fs::remove_file(path),
            };
            restored.err().map(|_| match backup {
                Some(backup) => format!("{} (백업: {})", path.display(), backup.display()),
                None => path.display().to_string(),
            })
        })
        .collect();
    if failed.is_empty() {
        format!("{error}. 가이드 파일은 바뀌지 않았습니다")
    } else {
        format!("{error}. 되돌리지 못한 파일: {}", failed.join(", "))
    }
}

/// 줄 전체가 `[meta]`인 곳을 막 경계 후보로 보고, 가이드로 파싱되는 가장 짧은 조각씩 자른다.
/// 여러 줄 문자열 안의 `[meta]` 줄에서 자르면 앞 조각이 파싱되지 않으므로 다음 후보로 넘어간다.
/// 어느 후보에서도 파싱되지 않는 조각은 첫 후보까지 잘라 `Err`로 돌려준다.
/// 첫 `[meta]` 앞의 주석은 첫 조각에 붙인다.
fn split_acts(text: &str) -> Vec<Result<(GuideFile, &str), &str>> {
    let mut ends = Vec::new();
    let mut offset = 0;
    let mut seen_meta = false;
    for line in text.split_inclusive('\n') {
        if line.trim() == "[meta]" {
            if seen_meta {
                ends.push(offset);
            }
            seen_meta = true;
        }
        offset += line.len();
    }
    ends.push(text.len());
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut next = 0;
    while next < ends.len() {
        if text[start..].trim().is_empty() {
            break;
        }
        let parsed = ends[next..].iter().enumerate().find_map(|(skip, &end)| {
            let chunk = &text[start..end];
            parse_file(Path::new(""), chunk)
                .ok()
                .map(|file| (next + skip, Ok((file, chunk))))
        });
        let (used, chunk) = parsed.unwrap_or((next, Err(&text[start..ends[next]])));
        chunks.push(chunk);
        start = ends[used];
        next = used + 1;
    }
    chunks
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

fn backup(dir: &Path, act: u8, stamp: &str) -> Result<Option<PathBuf>, ImportError> {
    let name = format!("act-{act}.toml");
    let source = dir.join(&name);
    if !source.is_file() {
        return Ok(None);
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
    Ok(Some(target))
}

fn write_atomic(path: &Path, text: impl AsRef<[u8]>) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_ref())?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unparsable_chunks_split_at_each_meta_line_and_keep_leading_comments() {
        let text = "# 내 가이드\n[meta]\nact = 1\n\n[meta]\nact = 2\n";
        let chunks: Vec<_> = split_acts(text)
            .into_iter()
            .map(Result::unwrap_err)
            .collect();
        assert_eq!(
            chunks,
            ["# 내 가이드\n[meta]\nact = 1\n\n", "[meta]\nact = 2\n"]
        );
        assert!(split_acts(" \n").is_empty());
        assert_eq!(
            split_acts("act = 1")
                .into_iter()
                .map(Result::unwrap_err)
                .collect::<Vec<_>>(),
            ["act = 1"]
        );
    }

    #[test]
    fn peeks_act_only_inside_meta() {
        assert_eq!(peek_act("[meta]\nact = 3 # 셋\n[[section]]\n"), Some(3));
        assert_eq!(peek_act("[[section]]\nact = 3\n"), None);
        assert_eq!(peek_act("[meta]\nact = 0\n"), None);
    }
}
