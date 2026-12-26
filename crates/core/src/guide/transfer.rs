//! 가이드를 막 파일을 이어 붙인 텍스트 하나로 주고받는다.
//!
//! 내보낸 텍스트는 `act-N.toml` 파일마다 막 번호와 줄 수를 적은 구분 줄
//! (`# ==== exile-gpui guide act-N.toml lines=K ====`)을 앞에 붙여 막 순서로 이어 붙인 것이다.
//! 가져올 때는 줄 수대로 자르므로 본문과 경계가 섞이지 않는다. 첫 줄이 구분 줄이 아니면
//! 막 파일 하나로 보므로 막 파일 하나를 그대로 복사해도 가져올 수 있다.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use super::sources::{SourceDirs, lock_copies, resolve_all, watch_dirs};
use super::view::{act_file_entries, act_number};
use super::{Guide, GuideFile, check, parse_file};
use crate::datapack::DataPack;
use crate::state::{guide_copies::GuideCopies, store::update_atomic};
use crate::{Diagnostic, Severity};

/// 내보낸 텍스트에서 각 막 파일 앞에 붙는 구분 줄의 시작.
pub const SEPARATOR: &str = "# ==== exile-gpui guide ";

#[derive(Debug)]
pub enum ImportError {
    NoGuide,
    DuplicateAct(u8),
    FileConflict(String),
    Separators,
    Diagnostics(Vec<Diagnostic>),
    Io(String),
    /// 되돌리지 못한 막 번호, 파일 이름, 백업 이름. 새로 만든 파일이면 백업이 없다.
    Rollback(Vec<(u8, String, Option<String>)>),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoGuide => f.write_str(
                "클립보드에 가이드가 없습니다. 내보낸 가이드나 막 파일 내용을 복사하세요",
            ),
            Self::DuplicateAct(act) => write!(f, "{act}막이 두 번 들어 있습니다"),
            Self::FileConflict(name) => write!(
                f,
                "{name}에 두 막을 함께 쓸 수 없습니다. 파일 이름을 막 번호에 맞춘 뒤 다시 가져오세요"
            ),
            Self::Separators => f.write_str(
                "구분 줄의 막 번호나 줄 수가 내용과 맞지 않습니다. 내보낸 텍스트를 고치지 말고 그대로 붙여 넣으세요",
            ),
            Self::Diagnostics(diagnostics) => write!(f, "가이드 오류 {}개", diagnostics.len()),
            Self::Io(error) => f.write_str(error),
            Self::Rollback(files) => {
                let names: Vec<_> = files
                    .iter()
                    .map(|(act, name, backup)| match backup {
                        Some(backup) => format!("{act}막 {name} (백업 {backup})"),
                        None => format!("{act}막 {name} (새 파일)"),
                    })
                    .collect();
                write!(f, "다음 파일을 되돌리지 못했습니다. {}", names.join(", "))
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("내보낼 가이드 파일이 없습니다")]
    NoGuide,
    #[error("{0}: 가이드 파일을 읽을 수 없습니다")]
    InvalidFile(String),
    #[error("{0}막이 두 번 들어 있습니다")]
    DuplicateAct(u8),
    #[error("가이드를 내보내지 못했습니다. 가이드 파일을 확인하세요")]
    Read(#[source] io::Error),
}

/// 지금 읽히는 막 파일을 막 순서로 이어 붙인다.
pub fn export_text(dirs: &SourceDirs<'_>) -> Result<String, ExportError> {
    let mut files = BTreeMap::new();
    // 사용자 사본을 먼저 찾는다. 읽지 못한 사본 대신 팩 원본을 내보내면 안 된다.
    for dir in watch_dirs(dirs) {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(ExportError::Read(error)),
        };
        for entry in act_file_entries(entries) {
            let (act, path) = entry.map_err(ExportError::Read)?;
            files.entry(act).or_insert(path);
        }
    }
    if files.is_empty() {
        return Err(ExportError::NoGuide);
    }
    let mut text = String::new();
    let mut acts = BTreeSet::new();
    for (number, path) in files {
        let body = fs::read_to_string(&path).map_err(ExportError::Read)?;
        let body = format!("{}\n", body.trim_start_matches('\u{feff}').trim_end());
        let count = body.split_inclusive('\n').count();
        // 앱은 파일 이름이 아니라 `meta.act`로 막을 정하므로 제목도 그 번호를 쓴다.
        let act = parse_file(&path, &body)
            .map_err(|_| ExportError::InvalidFile(format!("act-{number}.toml")))?
            .meta
            .act;
        if !acts.insert(act) {
            return Err(ExportError::DuplicateAct(act));
        }
        text.push_str(&format!(
            "{SEPARATOR}act-{act}.toml lines={count} ====\n{body}"
        ));
    }
    Ok(text)
}

/// 텍스트를 검사한 뒤 막 파일로 저장하고 저장한 막 번호를 돌려준다.
///
/// 지금 읽히는 다른 막과 합쳐 검사해 오류가 하나라도 있으면 아무것도 쓰지 않는다.
/// `guide_dir`가 있으면 그 폴더에, 없으면 사용자 사본 폴더에 쓴다. 지금 읽히는 파일 가운데
/// 같은 `meta.act`인 파일이 있으면 이름이 달라도 그 이름으로 덮어쓰고, 없으면 `act-N.toml`로
/// 쓴다. `act-N.toml`이 다른 막으로 읽히면 아무것도 쓰지 않고 [`ImportError::FileConflict`]를
/// 돌려준다. 덮어쓰는 파일은 같은 폴더의 `backup/<파일 이름>.<stamp>`에 먼저 복사한다.
pub fn import_text(
    text: &str,
    dirs: &SourceDirs<'_>,
    pack: &DataPack,
    copies_file: &Path,
    stamp: &str,
) -> Result<Vec<u8>, ImportError> {
    let text = text.trim_start_matches('\u{feff}');
    let target_dir = dirs.guide_dir.unwrap_or(dirs.user_dir);
    let mut parsed: Vec<(GuideFile, &str)> = Vec::new();
    let mut diagnostics = Vec::new();
    for (header, chunk) in split_acts(text).ok_or(ImportError::Separators)? {
        let act = header.or_else(|| peek_act(chunk));
        let path = target_dir.join(match act {
            Some(act) => format!("act-{act}.toml"),
            None => "가져온 가이드".to_owned(),
        });
        let file = match parse_file(&path, chunk) {
            Ok(file) => file,
            Err(errors) => {
                diagnostics.extend(errors);
                continue;
            }
        };
        let act = file.meta.act;
        if header.is_some_and(|header| header != act) {
            return Err(ImportError::Separators);
        }
        if parsed.iter().any(|(other, _)| other.meta.act == act) {
            return Err(ImportError::DuplicateAct(act));
        }
        parsed.push((file, chunk));
    }
    if !diagnostics.is_empty() {
        return Err(ImportError::Diagnostics(diagnostics));
    }
    if parsed.is_empty() {
        return Err(ImportError::NoGuide);
    }

    // 앱은 파일 이름이 아니라 `meta.act`로 막을 정하므로 같은 막이 든 파일을 바꾼다.
    let existing: Vec<_> = resolve_all(dirs)
        .into_iter()
        .map(|resolved| {
            let read = super::read_guide_files(std::slice::from_ref(&resolved.path));
            (resolved.name, read)
        })
        .collect();
    let mut imported: Vec<(GuideFile, &str, String)> = Vec::with_capacity(parsed.len());
    for (mut file, chunk) in parsed {
        let act = file.meta.act;
        let same_act = existing.iter().find(|(_, read)| {
            read.as_ref()
                .is_ok_and(|guide| guide.files.iter().any(|file| file.meta.act == act))
        });
        let name = match same_act {
            Some((name, _)) => name.clone(),
            None => {
                let name = format!("act-{act}.toml");
                // 같은 막이 든 파일이 없으니 이 이름으로 읽히는 파일은 다른 막을 담고 있다.
                if existing
                    .iter()
                    .any(|(other, read)| *other == name && read.is_ok())
                {
                    return Err(ImportError::FileConflict(name));
                }
                name
            }
        };
        if imported.iter().any(|(_, _, other)| *other == name) {
            return Err(ImportError::FileConflict(name));
        }
        file.path = target_dir.join(&name);
        imported.push((file, chunk, name));
    }
    let mut files: Vec<GuideFile> = Vec::new();
    for (name, read) in existing {
        if imported.iter().any(|(_, _, imported)| *imported == name) {
            continue;
        }
        match read {
            Ok(guide) => files.extend(guide.files),
            Err(errors) => diagnostics.extend(errors),
        }
    }
    files.extend(imported.iter().map(|(file, _, _)| file.clone()));
    diagnostics.extend(check(&Guide::new(files), pack));
    diagnostics.retain(|d| d.severity == Severity::Error);
    if !diagnostics.is_empty() {
        return Err(ImportError::Diagnostics(diagnostics));
    }

    imported.sort_by_key(|(file, _, _)| file.meta.act);
    let acts: Vec<u8> = imported.iter().map(|(file, _, _)| file.meta.act).collect();
    let io = |error: io::Error| ImportError::Io(error.to_string());
    let _lock = lock_copies(copies_file).map_err(io)?;
    fs::create_dir_all(target_dir).map_err(io)?;
    let mut backups = Vec::new();
    for (_, _, name) in &imported {
        backups.push(backup(target_dir, name, stamp)?);
    }
    let mut written = Vec::new();
    let mut result = Ok(());
    for ((file, chunk, _), backup) in imported.iter().zip(&backups) {
        if let Err(error) = write_atomic(&file.path, chunk) {
            result = Err(error.to_string());
            break;
        }
        written.push((file.meta.act, file.path.as_path(), backup.as_deref()));
    }
    if result.is_ok() && dirs.guide_dir.is_none() {
        // 가져온 막은 팩 사본이 아니므로 팩 변경 알림 대상에서 뺀다.
        result = update_atomic::<GuideCopies>(copies_file, |copies| {
            for (_, _, name) in &imported {
                copies.files.remove(name);
            }
        })
        .map(|_| ())
        .map_err(|error| error.to_string());
    }
    if let Err(error) = result {
        return Err(rollback(&written, error));
    }
    Ok(acts)
}

/// 이미 쓴 막을 백업으로 되돌리거나, 새로 만든 막이면 지운다.
fn rollback(written: &[(u8, &Path, Option<&Path>)], error: String) -> ImportError {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let failed: Vec<_> = written
        .iter()
        .filter_map(|&(act, path, backup)| {
            let restored = match backup {
                Some(backup) => fs::read(backup).and_then(|bytes| write_atomic(path, &bytes)),
                None => fs::remove_file(path),
            };
            restored.err().map(|_| (act, name(path), backup.map(name)))
        })
        .collect();
    if failed.is_empty() {
        ImportError::Io(format!("{error}. 가이드 파일은 바뀌지 않았습니다"))
    } else {
        ImportError::Rollback(failed)
    }
}

/// 내보낸 텍스트를 구분 줄에 적힌 줄 수대로 잘라 (구분 줄의 막 번호, 막 파일 원문)을 돌려준다.
///
/// 줄 수로 자르므로 막 파일 안에 구분 줄과 같은 줄이 있어도 경계로 보지 않는다. 첫 내용 줄이
/// 구분 줄이 아니면 텍스트 전체를 막 파일 하나로 본다. 줄 수가 맞지 않으면 `None`이다.
fn split_acts(text: &str) -> Option<Vec<(Option<u8>, &str)>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    let mut lines = text.split_inclusive('\n').peekable();
    let mut offset = 0;
    while let Some(line) = lines.next_if(|line| line.trim().is_empty()) {
        offset += line.len();
    }
    if lines.peek().and_then(|line| separator(line)).is_none() {
        return Some(vec![(None, text)]);
    }
    let mut chunks = Vec::new();
    while let Some(line) = lines.next() {
        offset += line.len();
        let Some((act, count)) = separator(line) else {
            return (line.trim().is_empty() && lines.all(|line| line.trim().is_empty()))
                .then_some(chunks);
        };
        let start = offset;
        for _ in 0..count {
            offset += lines.next()?.len();
        }
        chunks.push((Some(act), &text[start..offset]));
    }
    Some(chunks)
}

/// `{SEPARATOR}act-N.toml lines=K ====` 한 줄이면 `(N, K)`를 돌려준다.
fn separator(line: &str) -> Option<(u8, usize)> {
    let rest = line
        .trim_end()
        .strip_prefix(SEPARATOR)?
        .strip_suffix(" ====")?;
    let (name, count) = rest.split_once(" lines=")?;
    let act = act_number(name).filter(|act| *act > 0)?;
    if count.is_empty() || count.starts_with('0') || !count.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((act, count.parse().ok()?))
}

/// 문법 오류가 있어도 진단에 막 파일 이름을 붙이도록 `[meta]` 바로 아래의 `act = N`을 찾는다.
fn peek_act(chunk: &str) -> Option<u8> {
    let mut in_meta = false;
    for line in chunk.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_meta = line.split('#').next().map(str::trim) == Some("[meta]");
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

fn backup(dir: &Path, name: &str, stamp: &str) -> Result<Option<PathBuf>, ImportError> {
    let source = dir.join(name);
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
    fn incomplete_rollback_names_only_unrestored_acts_and_backups() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("act-7.toml");
        let second = dir.path().join("act-2.toml");
        write_atomic(&first, "수정본").unwrap();
        write_atomic(&second, "신규").unwrap();
        let missing = dir.path().join("backup/act-7.toml.123");
        let written = [
            (1, first.as_path(), Some(missing.as_path())),
            (2, second.as_path(), None),
        ];
        let parent = dir.path().display().to_string();
        let error = rollback(&written, parent);
        assert!(matches!(error, ImportError::Rollback(_)));
        assert_eq!(
            error.to_string(),
            "다음 파일을 되돌리지 못했습니다. 1막 act-7.toml (백업 act-7.toml.123)"
        );
        assert!(!second.exists());
    }

    #[test]
    fn separator_needs_the_whole_line_act_and_count() {
        assert_eq!(
            separator(&format!("{SEPARATOR}act-12.toml lines=3 ====\r\n")),
            Some((12, 3))
        );
        for line in [
            format!("{SEPARATOR}act-1.toml ===="),
            format!("{SEPARATOR}act-1.toml lines=3 ==== 메모"),
            format!("{SEPARATOR}act-0.toml lines=3 ===="),
            format!("{SEPARATOR}act-1.toml lines=03 ===="),
            format!("{SEPARATOR}act-1.toml lines= ===="),
        ] {
            assert_eq!(separator(&line), None, "{line}");
        }
    }

    #[test]
    fn splits_by_counted_lines() {
        let inner = format!("{SEPARATOR}act-2.toml lines=1 ====");
        let text = format!(
            "\n{SEPARATOR}act-1.toml lines=2 ====\n{inner}\nb\n{SEPARATOR}act-2.toml lines=1 ====\nc\n\n"
        );
        assert_eq!(
            split_acts(&text).unwrap(),
            [
                (Some(1), format!("{inner}\nb\n").as_str()),
                (Some(2), "c\n")
            ]
        );
        assert_eq!(split_acts("a\n").unwrap(), [(None, "a\n")]);
        assert!(split_acts(" \n").unwrap().is_empty());
        let short = format!("{SEPARATOR}act-1.toml lines=3 ====\na\n");
        assert_eq!(split_acts(&short), None);
        let trailing = format!("{SEPARATOR}act-1.toml lines=1 ====\na\nextra\n");
        assert_eq!(split_acts(&trailing), None);
    }

    #[test]
    fn peeks_act_only_inside_meta() {
        assert_eq!(peek_act("[meta]\nact = 3 # 셋\n[[section]]\n"), Some(3));
        assert_eq!(peek_act("[meta] # 안내\nact = 4\n"), Some(4));
        assert_eq!(peek_act("[[section]]\nact = 3\n"), None);
        assert_eq!(peek_act("[meta]\nact = 0\n"), None);
    }
}
