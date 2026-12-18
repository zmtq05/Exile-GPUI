//! 상류 `stash-ninja.ini`의 탭별 값(간격, 폴더, 프로필)과 공통 프로필. 상태 폴더에 둔다.
//! 상류 설정 메뉴처럼 고치는 즉시 반영하고 저장한다.

use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 상류 `use global profiles`: 모든 탭이 공통 프로필 다섯 개를 쓴다.
    pub use_global: bool,
    pub global: [Profile; 5],
    pub tabs: BTreeMap<String, TabConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            use_global: false,
            global: default_profiles(Game::Poe2),
            tabs: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabConfig {
    /// 칸 간격(물리 픽셀). `None`이면 상류 기본값(창 높이에 비례)이다.
    pub gap: Option<i32>,
    /// 상류 `tab is in folder`: 폴더 안 탭은 칸이 47/1440만큼 아래에 있다.
    pub in_folder: bool,
    pub profiles: [Profile; 5],
}

impl Default for TabConfig {
    fn default() -> Self {
        Self {
            gap: None,
            in_folder: false,
            profiles: default_profiles(Game::Poe2),
        }
    }
}

/// 프로필을 고칠 곳.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Global,
    Tab(String),
}

/// 프로필 한 칸의 입력란(상류 `limits`의 bot·top·cur).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Bot,
    Top,
    Unit,
}

/// 설정 창에서 보낸 고침 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    UseGlobal(bool),
    /// 열린 탭의 칸 간격 1픽셀 더하기(`true`)나 빼기.
    Gap {
        tab: String,
        wider: bool,
    },
    GapReset(String),
    /// 그 탭이 든 폴더 묶음을 모두 바꾼다.
    Folder(String),
    /// 프로필 한 칸의 세 입력란. 하한과 상한을 함께 검사해 받을 수 있을 때만 보낸다.
    Profile {
        scope: Scope,
        index: usize,
        text: ProfileText,
    },
}

/// 프로필 한 칸의 입력란 글(상류 `limits`의 bot·top·cur).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileText {
    pub unit: String,
    pub top: String,
    pub bot: String,
}

impl ProfileText {
    /// 저장한 값을 입력란 글로 쓴다. 상류처럼 소수 끝의 0을 지운다.
    pub fn of(profile: &Profile) -> Self {
        let limit = |v: Option<f64>| v.map(|v| format!("{v}")).unwrap_or_default();
        Self {
            unit: profile.unit.map_or("", Unit::letter).into(),
            top: limit(profile.top),
            bot: limit(profile.bot),
        }
    }

    pub fn get(&self, field: Field) -> &str {
        match field {
            Field::Unit => &self.unit,
            Field::Top => &self.top,
            Field::Bot => &self.bot,
        }
    }

    pub fn set(&mut self, field: Field, text: String) {
        match field {
            Field::Unit => self.unit = text,
            Field::Top => self.top = text,
            Field::Bot => self.bot = text,
        }
    }

    /// 상류 `Settings_stash2`의 `limits` 검사. 쉼표는 마침표로 읽고, 빈 칸은 값이 없다.
    /// 하한은 상한보다 클 수 없다. 하나라도 받을 수 없으면 `None`이다.
    pub fn parse(&self) -> Option<Profile> {
        let profile = Profile {
            unit: parse_unit(&self.unit)?,
            top: parse_limit(&self.top)?,
            bot: parse_limit(&self.bot)?,
        };
        match (profile.bot, profile.top) {
            (Some(bot), Some(top)) if bot > top => None,
            _ => Some(profile),
        }
    }

    /// 빨간 테두리로 보일 칸. 하한이 상한보다 크면 둘 다다.
    pub fn invalid(&self, field: Field) -> bool {
        match field {
            Field::Unit => parse_unit(&self.unit).is_none(),
            Field::Top | Field::Bot => {
                let (Some(top), Some(bot)) = (parse_limit(&self.top), parse_limit(&self.bot))
                else {
                    return parse_limit(self.get(field)).is_none();
                };
                matches!((bot, top), (Some(bot), Some(top)) if bot > top)
            }
        }
    }
}

impl Config {
    pub fn tab(&self, id: &str) -> TabConfig {
        self.tabs.get(id).cloned().unwrap_or_default()
    }

    /// 그 탭이 쓰는 프로필 다섯 개.
    pub fn profiles(&self, id: &str) -> [Profile; 5] {
        if self.use_global {
            self.global
        } else {
            self.tab(id).profiles
        }
    }

    /// 상류 `Settings_stash2`의 반영. 바뀌었으면 `true`.
    /// `default_gap`은 간격을 처음 고칠 때 기준으로 삼는 지금 창 높이의 기본 간격이다.
    pub fn apply(&mut self, edit: &Edit, default_gap: impl Fn(&str) -> i32) -> bool {
        match edit {
            Edit::UseGlobal(on) => replace(&mut self.use_global, *on),
            Edit::Gap { tab, wider } => {
                let entry = self.tabs.entry(tab.clone()).or_default();
                let gap = entry.gap.unwrap_or_else(|| default_gap(tab));
                // 상류는 0에서 더 줄이지 않는다.
                if !wider && gap <= 0 {
                    return false;
                }
                entry.gap = Some(gap + if *wider { 1 } else { -1 });
                true
            }
            Edit::GapReset(tab) => self
                .tabs
                .get_mut(tab)
                .is_some_and(|t| t.gap.take().is_some()),
            Edit::Folder(tab) => {
                let next = !self.tab(tab).in_folder;
                for id in folder_group(tab) {
                    self.tabs.entry(id.into()).or_default().in_folder = next;
                }
                true
            }
            Edit::Profile { scope, index, text } => {
                let Some(next) = text.parse() else {
                    return false;
                };
                let profiles = match scope {
                    Scope::Global => &mut self.global,
                    Scope::Tab(tab) => &mut self.tabs.entry(tab.clone()).or_default().profiles,
                };
                profiles
                    .get_mut(*index)
                    .is_some_and(|profile| replace(profile, next))
            }
        }
    }
}

fn replace<T: PartialEq>(slot: &mut T, value: T) -> bool {
    if *slot == value {
        return false;
    }
    *slot = value;
    true
}

fn parse_limit(text: &str) -> Option<Option<f64>> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() {
        return Some(None);
    }
    if text.starts_with('.') || text.ends_with('.') || text.contains('+') {
        return None;
    }
    text.parse::<f64>().ok().filter(|v| v.is_finite()).map(Some)
}

fn parse_unit(text: &str) -> Option<Option<Unit>> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" => Some(None),
        "c" => Some(Some(Unit::Chaos)),
        "e" => Some(Some(Unit::Exalted)),
        "d" => Some(Some(Unit::Divine)),
        "%" => Some(Some(Unit::Trend)),
        _ => None,
    }
}

impl Unit {
    /// 상류 프로필 입력란의 글자.
    pub fn letter(self) -> &'static str {
        match self {
            Unit::Chaos => "c",
            Unit::Exalted => "e",
            Unit::Divine => "d",
            Unit::Trend => "%",
        }
    }
}

#[cfg(test)]
mod tests;
