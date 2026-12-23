//! 상류 `stash-ninja.ini`의 탭별 값(간격, 폴더, 프로필)과 공통 프로필. 상태 폴더에 둔다.
//! 상류 설정 메뉴처럼 고치는 즉시 반영하고 저장한다.

use super::*;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Config {
    /// 상태 폴더가 게임별이므로 파일에는 적지 않고 읽을 때 지정한다.
    /// 새 탭의 기본 프로필, 폴더 묶음, 받을 수 있는 단위가 게임마다 다르다.
    #[serde(skip)]
    pub game: Game,
    /// 상류 `use global profiles`: 모든 탭이 공통 프로필 다섯 개를 쓴다.
    pub use_global: bool,
    pub global: [Profile; 5],
    pub tabs: BTreeMap<String, TabConfig>,
}

impl Config {
    pub fn from_json(bytes: &[u8], game: Game) -> serde_json::Result<Self> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct SavedConfig {
            use_global: bool,
            #[serde(deserialize_with = "profiles")]
            global: Option<[Profile; 5]>,
            tabs: BTreeMap<String, SavedTab>,
        }

        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct SavedTab {
            gap: Option<i32>,
            in_folder: bool,
            #[serde(deserialize_with = "profiles")]
            profiles: Option<[Profile; 5]>,
            bookmarking: bool,
            bookmarks: [BTreeMap<String, u32>; 5],
        }

        // 누락만 기본값으로 채운다. 명시한 null은 잘못된 설정이다.
        fn profiles<'de, D: serde::Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<[Profile; 5]>, D::Error> {
            <[Profile; 5]>::deserialize(deserializer).map(Some)
        }

        let saved: SavedConfig = serde_json::from_slice(bytes)?;
        let tabs = saved
            .tabs
            .into_iter()
            .map(|(id, tab)| {
                (
                    id,
                    TabConfig {
                        gap: tab.gap,
                        in_folder: tab.in_folder,
                        profiles: tab.profiles.unwrap_or_else(|| default_profiles(game)),
                        bookmarking: tab.bookmarking,
                        bookmarks: tab.bookmarks,
                    },
                )
            })
            .collect();
        Ok(Self {
            game,
            use_global: saved.use_global,
            global: saved.global.unwrap_or_else(|| default_profiles(game)),
            tabs,
        })
    }

    pub fn new(game: Game) -> Self {
        Self {
            game,
            use_global: false,
            global: default_profiles(game),
            tabs: BTreeMap::new(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::new(Game::Poe2)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TabConfig {
    /// 칸 간격(물리 픽셀). `None`이면 상류 기본값(창 높이에 비례)이다.
    pub gap: Option<i32>,
    /// 상류 `tab is in folder`: 폴더 안 탭은 칸이 47/1440만큼 아래에 있다.
    pub in_folder: bool,
    pub profiles: [Profile; 5],
    /// 상류 `bookmarking`: 북마크를 쓰는 탭.
    pub bookmarking: bool,
    /// 북마크 묶음 다섯 개. 아이템(배치 자료의 영어 이름)마다 개수.
    pub bookmarks: [BTreeMap<String, u32>; 5],
}

impl TabConfig {
    pub fn new(game: Game) -> Self {
        Self {
            gap: None,
            in_folder: false,
            profiles: default_profiles(game),
            bookmarking: false,
            bookmarks: Default::default(),
        }
    }
}

impl Default for TabConfig {
    fn default() -> Self {
        Self::new(Game::Poe2)
    }
}

/// 프로필을 고치거나 고르는 곳.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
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
    /// 그 탭의 북마크를 켜거나 끈다.
    Bookmarking(String),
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
    /// 하한은 상한보다 클 수 없다. PoE1은 엑잘 단위가 없다. 하나라도 받을 수 없으면 `None`이다.
    pub fn parse(&self, game: Game) -> Option<Profile> {
        let profile = Profile {
            unit: parse_unit(&self.unit, game)?,
            top: parse_limit(&self.top)?,
            bot: parse_limit(&self.bot)?,
        };
        match (profile.bot, profile.top) {
            (Some(bot), Some(top)) if bot > top => None,
            _ => Some(profile),
        }
    }

    /// 빨간 테두리로 보일 칸. 하한이 상한보다 크면 둘 다다.
    pub fn invalid(&self, field: Field, game: Game) -> bool {
        match field {
            Field::Unit => parse_unit(&self.unit, game).is_none(),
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
        self.tabs
            .get(id)
            .cloned()
            .unwrap_or_else(|| TabConfig::new(self.game))
    }

    fn tab_mut(&mut self, id: &str) -> &mut TabConfig {
        let game = self.game;
        self.tabs
            .entry(id.into())
            .or_insert_with(|| TabConfig::new(game))
    }

    /// 그 탭이 프로필을 가져오는 곳.
    pub fn scope(&self, id: &str) -> Scope {
        if self.use_global {
            Scope::Global
        } else {
            Scope::Tab(id.into())
        }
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
                let entry = self.tab_mut(tab);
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
            Edit::Bookmarking(tab) => {
                let entry = self.tab_mut(tab);
                entry.bookmarking = !entry.bookmarking;
                true
            }
            Edit::Folder(tab) => {
                let next = !self.tab(tab).in_folder;
                for id in folder_group(self.game, tab) {
                    self.tab_mut(id).in_folder = next;
                }
                true
            }
            Edit::Profile { scope, index, text } => {
                let Some(next) = text.parse(self.game) else {
                    return false;
                };
                let profiles = match scope {
                    Scope::Global => &mut self.global,
                    Scope::Tab(tab) => &mut self.tab_mut(tab).profiles,
                };
                profiles
                    .get_mut(*index)
                    .is_some_and(|profile| replace(profile, next))
            }
        }
    }
}

impl Config {
    /// 상류 `Stash_Hotkeys`의 Space(+1)와 LAlt(-1). 1개에서 빼면 지운다. 없는 아이템은 빼지 않는다.
    /// 북마크를 켜지 않은 탭이거나 바뀌지 않았으면 `false`.
    pub fn bookmark(&mut self, tab: &str, set: usize, item: &str, add: bool) -> bool {
        let Some(marks) = self
            .tabs
            .get_mut(tab)
            .filter(|t| t.bookmarking)
            .and_then(|t| t.bookmarks.get_mut(set))
        else {
            return false;
        };
        match (add, marks.get_mut(item)) {
            (true, Some(count)) => *count += 1,
            (true, None) => {
                marks.insert(item.into(), 1);
            }
            (false, Some(count)) if *count > 1 => *count -= 1,
            (false, Some(_)) => {
                marks.remove(item);
            }
            (false, None) => return false,
        }
        true
    }

    /// 북마크를 켠 탭이 하나라도 있으면 설정에 북마크 색을 보인다(상류 `bookmarks_enabled`).
    pub fn any_bookmarking(&self) -> bool {
        self.tabs.values().any(|t| t.bookmarking)
    }
}

/// 상류 북마크 정규식: `^(…)$`. 이름 사이의 공백은 `.`, `of`가 든 이름은 그 뒤만 남긴다.
/// 이름은 게임 화면의 글(한국어 클라이언트면 한국어 이름)이어야 검색창에서 맞는다.
pub fn bookmark_regex<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let parts: Vec<_> = names
        .into_iter()
        .map(|name| match name.split_once(" of ") {
            Some((_, rest)) => format!(".*{}", rest.replace(' ', ".")),
            None => name.replace(' ', "."),
        })
        .collect();
    format!("^({})$", parts.join("|"))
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

fn parse_unit(text: &str, game: Game) -> Option<Option<Unit>> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" => Some(None),
        "c" => Some(Some(Unit::Chaos)),
        "e" if game == Game::Poe2 => Some(Some(Unit::Exalted)),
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
