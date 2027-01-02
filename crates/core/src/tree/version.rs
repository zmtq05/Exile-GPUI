use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;

use crate::datapack::DataPack;

#[cfg_attr(not(test), expect(clippy::expect_used, reason = "고정 정규식 리터럴"))]
static TREE_VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d+)_(\d+)(_ruthless)?(_alternate)?$").expect("고정 정규식 리터럴")
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRef {
    /// 실제로 읽을 자료의 버전.
    pub version: String,
    pub tag: String,
    pub path: PathBuf,
    /// PoB 버전이 데이터 팩에 없어 `tree/changes.json`의 `target`으로 대신 그릴 때 PoB 버전.
    pub legacy: Option<String>,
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
                write!(
                    f,
                    "트리 버전 {}이 데이터 팩에 없음(있는 버전: ",
                    league_label(version)
                )?;
                if available.is_empty() {
                    f.write_str("없음")?;
                }
                for (i, version) in available.iter().enumerate() {
                    if i != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{}", league_label(version))?;
                }
                f.write_str(")")
            }
        }
    }
}

impl std::error::Error for TreeVersionError {}

pub fn league_label(version: &str) -> impl fmt::Display + '_ {
    fmt::from_fn(move |f| match version.split_once('_') {
        Some((major, minor)) => write!(f, "{major}.{minor}"),
        None => f.write_str(version),
    })
}

type OrderedDigits<'a> = (usize, &'a str);

fn version_order(version: &str) -> Option<(OrderedDigits<'_>, OrderedDigits<'_>)> {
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
    let (version, legacy) = match pack.tree_changes.as_ref() {
        Some(changes)
            if !index.is_some_and(|index| index.versions.contains_key(tree_version))
                && changes.versions.contains_key(tree_version) =>
        {
            (changes.target.as_str(), Some(tree_version.to_owned()))
        }
        _ => (tree_version, None),
    };
    let Some(entry) = index.and_then(|index| index.versions.get(version)) else {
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
        version: version.to_owned(),
        tag: entry.tag.clone(),
        path,
        legacy,
    })
}

/// `tref`가 지난 리그 버전을 대신 그리는 것이면 그 버전에서 바뀐 노드 번호.
pub fn changed_nodes<'a>(tref: &TreeRef, pack: &'a DataPack) -> Option<&'a BTreeSet<u32>> {
    let legacy = tref.legacy.as_ref()?;
    Some(&pack.tree_changes.as_ref()?.versions.get(legacy)?.changed)
}
