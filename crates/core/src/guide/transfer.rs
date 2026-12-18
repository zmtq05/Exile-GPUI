//! 가이드를 막 파일을 이어 붙인 텍스트 하나로 주고받는다.
//!
//! 내보낸 텍스트는 `act-N.toml` 파일마다 [`SEPARATOR`]로 시작하는 주석 줄을 앞에 붙여
//! 막 순서로 이어 붙인 것이다. 가져올 때는 그 줄에서 나누고, 파싱한 `meta.act`로 막을 정한다.
//! 구분 줄이 없으면 막 파일 하나로 보므로 막 파일 하나를 그대로 복사해도 가져올 수 있다.

use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use super::sources::{SourceDirs, lock_copies, resolve_all};
use super::view::act_number;
use super::{Guide, GuideFile, check, parse_file};
use crate::datapack::DataPack;
use crate::state::{guide_copies::GuideCopies, store::update_atomic};
use crate::{Diagnostic, Severity};

/// 내보낸 텍스트에서 각 막 파일 앞에 붙는 구분 줄의 시작. TOML 주석이라 파일 내용과 섞여도 뜻이 없다.
pub const SEPARATOR: &str = "# ==== exile-gpui guide ";

#[derive(Debug)]
pub enum ImportError {
    NoGuide,
    DuplicateAct(u8),
    InvalidAct,
    Separators,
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
            Self::Separators => f.write_str(
                "구분 줄의 막 번호가 내용과 맞지 않습니다. 내보낸 텍스트를 고치지 말고 그대로 붙여 넣으세요",
            ),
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
        text.push_str(&format!("{SEPARATOR}{} ====\n", file.name));
        text.push_str(body.trim_start_matches('\u{feff}').trim_end());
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
    let chunks = match split_acts(text) {
        Ok(chunks) => chunks,
        Err(bad) if bad.is_empty() => return Err(ImportError::Separators),
        Err(bad) => {
            for chunk in bad {
                let path = target_dir.join(match peek_act(chunk) {
                    Some(act) => format!("act-{act}.toml"),
                    None => "가져온 가이드".to_owned(),
                });
                diagnostics.extend(parse_file(&path, chunk).err().unwrap_or_default());
            }
            return Err(ImportError::Diagnostics(diagnostics));
        }
    };
    for (mut file, chunk) in chunks {
        let act = file.meta.act;
        if act == 0 {
            return Err(ImportError::InvalidAct);
        }
        if imported.iter().any(|(other, _)| other.meta.act == act) {
            return Err(ImportError::DuplicateAct(act));
        }
        file.path = target_dir.join(format!("act-{act}.toml"));
        imported.push((file, chunk));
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

/// 내보낸 텍스트를 구분 줄로 나눠 막 파일과 그 원문을 돌려준다.
///
/// 구분 줄은 `{SEPARATOR}act-N.toml ====` 전체가 한 줄인 것만 후보로 본다. 각 조각이 가이드로
/// 파싱되고 `meta.act`가 앞 구분 줄의 `N`과 같도록 나누는 방법을 찾으므로, 문자열이나 주석에
/// 같은 줄이 있어도 막 내용이 다른 막으로 옮겨지지 않는다. 첫 구분 줄 앞에 내용이 있거나
/// 구분 줄이 없으면 텍스트 전체를 막 파일 하나로 본다.
///
/// 실패하면 구분 줄마다 나눈 조각 가운데 파싱되지 않는 것을 `Err`로 돌려준다. 모두 파싱되면
/// 막 번호가 맞지 않는 것이므로 빈 목록이다.
fn split_acts(text: &str) -> Result<Vec<(GuideFile, &str)>, Vec<&str>> {
    let mut marks = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some(act) = separator_act(line) {
            marks.push((offset, offset + line.len(), act));
        }
        offset += line.len();
    }
    if marks
        .first()
        .is_none_or(|&(first, _, _)| !text[..first].trim().is_empty())
    {
        if text.trim().is_empty() {
            return Ok(Vec::new());
        }
        return match parse_file(Path::new(""), text) {
            Ok(file) => Ok(vec![(file, text)]),
            Err(_) => Err(vec![text]),
        };
    }
    let mut failed = vec![false; marks.len()];
    if let Some(chunks) = partition(text, &marks, 0, &mut failed) {
        return Ok(chunks);
    }
    let ends = marks.iter().skip(1).map(|&(start, _, _)| start);
    let bad: Vec<&str> = marks
        .iter()
        .zip(ends.chain([text.len()]))
        .map(|(&(_, body, _), end)| &text[body..end])
        .filter(|chunk| parse_file(Path::new(""), chunk).is_err())
        .collect();
    Err(bad)
}

/// `marks[from]`부터 끝까지 나누는 방법을 찾는다. 실패한 시작점은 `failed`에 기억한다.
fn partition<'a>(
    text: &'a str,
    marks: &[(usize, usize, u8)],
    from: usize,
    failed: &mut [bool],
) -> Option<Vec<(GuideFile, &'a str)>> {
    if from == marks.len() {
        return Some(Vec::new());
    }
    if failed[from] {
        return None;
    }
    let (_, body, act) = marks[from];
    // 막 둘이 한 조각에 들어가면 [meta]가 겹쳐 파싱되지 않으므로, 긴 조각부터 보면 막 파일 하나 전체를 고른다.
    for next in (from + 1..=marks.len()).rev() {
        let end = marks.get(next).map_or(text.len(), |&(start, _, _)| start);
        let chunk = &text[body..end];
        let Ok(file) = parse_file(Path::new(""), chunk) else {
            continue;
        };
        if file.meta.act != act {
            continue;
        }
        if let Some(mut rest) = partition(text, marks, next, failed) {
            rest.insert(0, (file, chunk));
            return Some(rest);
        }
    }
    failed[from] = true;
    None
}

/// `{SEPARATOR}act-N.toml ====` 한 줄이면 `N`을 돌려준다.
fn separator_act(line: &str) -> Option<u8> {
    let name = line
        .trim_end()
        .strip_prefix(SEPARATOR)?
        .strip_suffix(" ====")?;
    act_number(name).filter(|act| *act > 0)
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
    fn separator_needs_the_whole_line_and_a_positive_act() {
        assert_eq!(
            separator_act(&format!("{SEPARATOR}act-12.toml ====\r\n")),
            Some(12)
        );
        for line in [
            format!("{SEPARATOR}act-1.toml ==== 메모"),
            format!("{SEPARATOR}정리"),
            format!("{SEPARATOR}act-0.toml ===="),
            format!("{SEPARATOR}act-01.toml ===="),
        ] {
            assert_eq!(separator_act(&line), None, "{line}");
        }
    }

    #[test]
    fn unparsable_text_reports_each_separated_chunk() {
        let text =
            format!("\n{SEPARATOR}act-1.toml ====\nact = 1\n{SEPARATOR}act-2.toml ====\nact = 2\n");
        assert_eq!(split_acts(&text).unwrap_err(), ["act = 1\n", "act = 2\n"]);
        assert!(split_acts(" \n").unwrap().is_empty());
        assert_eq!(
            split_acts("[meta]\n[meta]\n").unwrap_err(),
            ["[meta]\n[meta]\n"],
            "without separators the text is one file"
        );
    }

    #[test]
    fn peeks_act_only_inside_meta() {
        assert_eq!(peek_act("[meta]\nact = 3 # 셋\n[[section]]\n"), Some(3));
        assert_eq!(peek_act("[meta] # 안내\nact = 4\n"), Some(4));
        assert_eq!(peek_act("[[section]]\nact = 3\n"), None);
        assert_eq!(peek_act("[meta]\nact = 0\n"), None);
    }
}
