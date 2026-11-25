use std::fmt;
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;

use crate::datapack::DataPack;

static TREE_VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)_(\d+)(_ruthless)?(_alternate)?$").unwrap());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRef {
    pub version: String,
    pub tag: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeVersionError {
    Malformed(String),
    UnsupportedVariant(String),
    Missing {
        version: String,
        available: Vec<String>,
    },
}

impl fmt::Display for TreeVersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(value) => {
                write!(f, "트리 버전 또는 파일 경로가 올바르지 않습니다: {value}")
            }
            Self::UnsupportedVariant(version) => write!(f, "지원하지 않는 트리 종류: {version}"),
            Self::Missing { version, available } => {
                f.write_str("트리 버전 ")?;
                write_league(f, version)?;
                f.write_str("이 데이터 팩에 없음(있는 버전: ")?;
                if available.is_empty() {
                    f.write_str("없음")?;
                }
                for (i, version) in available.iter().enumerate() {
                    if i != 0 {
                        f.write_str(", ")?;
                    }
                    write_league(f, version)?;
                }
                f.write_str(")")
            }
        }
    }
}

impl std::error::Error for TreeVersionError {}

fn write_league(f: &mut fmt::Formatter<'_>, version: &str) -> fmt::Result {
    match version.split_once('_') {
        Some((major, minor)) => write!(f, "{major}.{minor}"),
        None => f.write_str(version),
    }
}

type OrderedDigits<'a> = (usize, &'a str);

fn version_order(version: &str) -> Option<(OrderedDigits<'_>, OrderedDigits<'_>)> {
    // 자릿수와 문자열로 비교해 정수 범위를 넘는 버전에도 순서를 매긴다.
    fn digits(value: &str) -> OrderedDigits<'_> {
        let value = value.trim_start_matches('0');
        (value.len(), value)
    }
    let (major, minor) = version.split_once('_')?;
    Some((digits(major), digits(minor)))
}

pub fn resolve(tree_version: &str, pack: &DataPack) -> Result<TreeRef, TreeVersionError> {
    if !TREE_VERSION.is_match(tree_version) {
        return Err(TreeVersionError::Malformed(tree_version.to_owned()));
    }
    if tree_version.ends_with("_ruthless") || tree_version.ends_with("_alternate") {
        return Err(TreeVersionError::UnsupportedVariant(
            tree_version.to_owned(),
        ));
    }

    let index = pack.tree_index.as_ref();
    let Some(entry) = index.and_then(|index| index.versions.get(tree_version)) else {
        let mut available: Vec<_> = index
            .map(|index| index.versions.keys().cloned().collect())
            .unwrap_or_default();
        available.sort_unstable_by(|a, b| version_order(b).cmp(&version_order(a)));
        return Err(TreeVersionError::Missing {
            version: tree_version.to_owned(),
            available,
        });
    };
    if !entry.has_relative_file() {
        return Err(TreeVersionError::Malformed(entry.file.clone()));
    }
    let mut path = pack.dir.join("tree");
    path.push(&entry.file);
    Ok(TreeRef {
        version: tree_version.to_owned(),
        tag: entry.tag.clone(),
        path,
    })
}
