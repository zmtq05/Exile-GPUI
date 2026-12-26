use std::{collections::BTreeMap, sync::OnceLock};

use crate::{
    game::Game,
    typed_text::{Reading, TypedField, TypedText},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetTab {
    Betrayal,
    Incursion,
    VendorRecipes,
    HeistExpedition,
    SocketAugments,
    AscendancyTrials,
    CampaignRewards,
    EndgameMechanics,
}

impl SheetTab {
    pub const ALL: [SheetTab; 4] = [
        Self::Betrayal,
        Self::Incursion,
        Self::VendorRecipes,
        Self::HeistExpedition,
    ];

    const POE2: [SheetTab; 4] = [
        Self::SocketAugments,
        Self::AscendancyTrials,
        Self::CampaignRewards,
        Self::EndgameMechanics,
    ];

    pub fn for_game(game: Game) -> &'static [SheetTab] {
        match game {
            Game::Poe1 => &Self::ALL,
            Game::Poe2 => &Self::POE2,
        }
    }

    pub fn token(self) -> &'static str {
        match self {
            Self::Betrayal => "betrayal",
            Self::Incursion => "incursion",
            Self::VendorRecipes => "vendor_recipes",
            Self::HeistExpedition => "heist_expedition",
            Self::SocketAugments => "socket_augments",
            Self::AscendancyTrials => "ascendancy_trials",
            Self::CampaignRewards => "campaign_rewards",
            Self::EndgameMechanics => "endgame_mechanics",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::for_game(Game::Poe1)
            .iter()
            .chain(Self::for_game(Game::Poe2))
            .copied()
            .find(|tab| tab.token() == token)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Betrayal => "배신",
            Self::Incursion => "침공",
            Self::VendorRecipes => "상인 레시피",
            Self::HeistExpedition => "강탈 / 탐험",
            Self::SocketAugments => "룬, 영혼 핵, 우상",
            Self::AscendancyTrials => "전직 시련",
            Self::CampaignRewards => "캠페인 선택 보상",
            Self::EndgameMechanics => "엔드게임 콘텐츠",
        }
    }

    /// 배신 부서와 소켓 부위는 행 전체가 아니라 선택한 열의 효과를 비교한다.
    pub fn focused_header(self, filter: Option<&str>) -> Option<&'static str> {
        if !matches!(self, Self::Betrayal | Self::SocketAugments) {
            return None;
        }
        let filter = filter?;
        let label = quick_filters(self)
            .iter()
            .copied()
            .find(|label| normalized_chars(label).eq(normalized_chars(filter)))?;
        Some(match label {
            "무기" => "무도 무기",
            header => header,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Highlight {
    High,
    Normal,
    Muted,
}

/// 사용자가 매기는 배신 보상 순위. 1순위가 가장 높고, 기피는 피할 보상이다.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "u8", into = "u8")]
pub enum RewardRank {
    First,
    Second,
    Third,
    Avoid,
}

impl RewardRank {
    pub const ALL: [Self; 4] = [Self::First, Self::Second, Self::Third, Self::Avoid];

    pub fn number(self) -> u8 {
        match self {
            Self::First => 1,
            Self::Second => 2,
            Self::Third => 3,
            Self::Avoid => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::First => "1순위",
            Self::Second => "2순위",
            Self::Third => "3순위",
            Self::Avoid => "기피",
        }
    }

    /// ‘추천만’ 필터에 포함되는 순위(1~3순위)인지. 기피는 제외한다.
    pub fn is_recommended(self) -> bool {
        match self {
            Self::First | Self::Second | Self::Third => true,
            Self::Avoid => false,
        }
    }
}

impl From<RewardRank> for u8 {
    fn from(rank: RewardRank) -> Self {
        rank.number()
    }
}

impl TryFrom<u8> for RewardRank {
    type Error = String;

    fn try_from(number: u8) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|rank| rank.number() == number)
            .ok_or_else(|| format!("배신 보상 순위는 1~4여야 합니다: {number}"))
    }
}

/// 프리셋별 배신 보상 순위. 키는 [`reward_key`]이며 없는 칸은 순위가 없다.
pub type RewardRanks = BTreeMap<String, RewardRank>;

/// 대원 영문 이름과 부서로 만든 저장 키. 한국어 번역이 바뀌어도 유지된다.
pub fn reward_key(row: &SheetRow, cell: &SheetColumn) -> String {
    let division = match cell.header {
        "수송" => "transportation",
        "방어" => "fortification",
        "연구" => "research",
        "개입" => "intervention",
        other => other,
    };
    format!("{}/{division}", row.subtitle)
}

/// 기본 추천(3.30 강조 칸)을 1순위, 고정 기피 칸을 기피로 옮긴 순위표. 사용자가 처음 순위를 바꿀 때 출발점이 된다.
pub fn default_reward_ranks() -> RewardRanks {
    BETRAYAL
        .rows
        .iter()
        .flat_map(|row| {
            row.cells.iter().filter_map(move |cell| {
                let rank = match cell.highlight {
                    Highlight::High => RewardRank::First,
                    Highlight::Muted => RewardRank::Avoid,
                    Highlight::Normal => return None,
                };
                Some((reward_key(row, cell), rank))
            })
        })
        .collect()
}

/// `ranks`가 없으면 데이터의 기본 추천을 1순위로 본다. 배신 탭에서만 기본 기피 칸을 기피 순위로 본다.
pub fn cell_rank(
    tab: SheetTab,
    ranks: Option<&RewardRanks>,
    row: &SheetRow,
    cell: &SheetColumn,
) -> Option<RewardRank> {
    match (tab, ranks) {
        (SheetTab::Betrayal, Some(ranks)) => ranks.get(&reward_key(row, cell)).copied(),
        (SheetTab::Betrayal, None) => match cell.highlight {
            Highlight::High => Some(RewardRank::First),
            Highlight::Muted => Some(RewardRank::Avoid),
            Highlight::Normal => None,
        },
        (_, _) => (cell.highlight == Highlight::High).then_some(RewardRank::First),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetColumn {
    pub header: &'static str,
    pub text: &'static str,
    pub highlight: Highlight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetRow {
    pub name: &'static str,
    pub subtitle: &'static str,
    pub cells: &'static [SheetColumn],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheatSheet {
    pub data_version: &'static str,
    pub tab: SheetTab,
    pub title: &'static str,
    pub summary: &'static str,
    pub rows: &'static [SheetRow],
}

impl CheatSheet {
    pub fn matrix_headers(&self) -> Option<Vec<&'static str>> {
        let (first, rest) = self.rows.split_first()?;
        if !(1..=5).contains(&first.cells.len()) {
            return None;
        }
        let headers = first
            .cells
            .iter()
            .map(|cell| cell.header)
            .collect::<Vec<_>>();
        rest.iter()
            .all(|row| {
                row.cells
                    .iter()
                    .map(|cell| cell.header)
                    .eq(headers.iter().copied())
            })
            .then_some(headers)
    }
}

pub fn sheet(tab: SheetTab) -> &'static CheatSheet {
    match tab {
        SheetTab::Betrayal => &BETRAYAL,
        SheetTab::Incursion => &INCURSION,
        SheetTab::VendorRecipes => &VENDOR_RECIPES,
        SheetTab::HeistExpedition => &HEIST_EXPEDITION,
        SheetTab::SocketAugments => &POE2_SOCKETS,
        SheetTab::AscendancyTrials => &POE2_TRIALS,
        SheetTab::CampaignRewards => &POE2_CAMPAIGN,
        SheetTab::EndgameMechanics => &POE2_ENDGAME,
    }
}

fn normalized_chars(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
}

/// 행마다 이름, 부제, 그리고 칸의 머리글과 글이 차례로 들어 있다.
fn row_fields(tab: SheetTab) -> &'static [Vec<TypedField>] {
    static FIELDS: [OnceLock<Vec<Vec<TypedField>>>; SheetTab::ALL.len() + SheetTab::POE2.len()] =
        [const { OnceLock::new() }; SheetTab::ALL.len() + SheetTab::POE2.len()];
    FIELDS[tab as usize].get_or_init(|| {
        sheet(tab)
            .rows
            .iter()
            .map(|row| {
                [row.name, row.subtitle]
                    .into_iter()
                    .chain(row.cells.iter().flat_map(|cell| [cell.header, cell.text]))
                    .map(TypedField::new)
                    .collect()
            })
            .collect()
    })
}

/// `ranks`는 배신 탭의 사용자 순위다. 다른 탭에서는 무시하고 데이터의 강조를 쓴다.
pub fn filter_tab_rows(
    tab: SheetTab,
    high_only: bool,
    category_query: Option<&str>,
    ranks: Option<&RewardRanks>,
) -> Vec<&'static SheetRow> {
    let ranks = ranks.filter(|_| tab == SheetTab::Betrayal);
    let ranked = |row: &SheetRow, cell: &SheetColumn| {
        cell_rank(tab, ranks, row, cell).is_some_and(RewardRank::is_recommended)
    };
    let focus = tab.focused_header(category_query);
    let row_name = (tab == SheetTab::EndgameMechanics)
        .then_some(category_query)
        .flatten()
        .filter(|filter| quick_filters(tab).contains(filter));
    let query = (row_name.is_none() && focus.is_none())
        .then(|| normalized_chars(category_query.unwrap_or_default()).collect::<String>());
    let text_filter = query
        .as_deref()
        .filter(|query| !query.is_empty())
        .map(|query| (query, row_fields(tab)));
    sheet(tab)
        .rows
        .iter()
        .enumerate()
        .filter(|(index, row)| {
            if let Some(name) = row_name {
                return row.name == name
                    && (!high_only || row.cells.iter().any(|cell| ranked(row, cell)));
            }
            if let Some(header) = focus {
                return row
                    .cells
                    .iter()
                    .any(|cell| cell.header == header && (!high_only || ranked(row, cell)));
            }
            if high_only && !row.cells.iter().any(|cell| ranked(row, cell)) {
                return false;
            }
            text_filter.is_none_or(|(query, fields)| {
                fields[*index]
                    .iter()
                    .any(|field| field.text().contains(query))
            })
        })
        .map(|(_, row)| row)
        .collect()
}

fn reading(tab: SheetTab, typed: &TypedText) -> Reading {
    Reading::of(row_fields(tab).iter().flatten(), typed)
}

/// 검색칸에 보일 글.
pub fn typed_label(tab: SheetTab, typed: &TypedText) -> String {
    reading(tab, typed).label(typed)
}

/// 칩으로 거른 `rows`에서 친 글이 든 행만 남긴다. 한 열만 보이는 중이면 그 열의 글만 본다.
pub fn retain_typed_rows(
    tab: SheetTab,
    rows: &mut Vec<&'static SheetRow>,
    category_query: Option<&str>,
    typed: &TypedText,
) {
    if typed.is_blank() {
        return;
    }
    let reading = reading(tab, typed);
    let focus = tab.focused_header(category_query);
    let all = sheet(tab).rows;
    rows.retain(|&row| {
        let Some(index) = all.iter().position(|candidate| candidate == row) else {
            return false;
        };
        row_fields(tab)[index]
            .iter()
            .enumerate()
            .any(|(field, text)| {
                let shown = field < 2
                    || focus.is_none_or(|header| row.cells[(field - 2) / 2].header == header);
                shown && reading.matches(text, typed)
            })
    });
}

pub fn quick_filters(tab: SheetTab) -> &'static [&'static str] {
    match tab {
        SheetTab::Betrayal => &["수송", "방어", "연구", "개입"],
        SheetTab::Incursion => &["타락", "화폐", "지도", "제작"],
        SheetTab::VendorRecipes => &["화폐", "장비", "젬", "지도"],
        SheetTab::HeistExpedition => &["탐험", "강탈"],
        SheetTab::SocketAugments => &[
            "무기",
            "방어구",
            "갑옷",
            "투구",
            "장갑",
            "장화",
            "방패",
            "마법봉, 지팡이",
            "셉터",
        ],
        SheetTab::AscendancyTrials => &["세케마", "혼돈"],
        SheetTab::CampaignRewards => &["1막", "2막", "3막", "4막", "5막"],
        SheetTab::EndgameMechanics => &["균열", "의식", "환영", "탐험", "심연"],
    }
}

use Highlight::{High, Muted, Normal};

const fn row(
    name: &'static str,
    subtitle: &'static str,
    cells: &'static [SheetColumn],
) -> SheetRow {
    SheetRow {
        name,
        subtitle,
        cells,
    }
}

const fn cell(header: &'static str, text: &'static str, highlight: Highlight) -> SheetColumn {
    SheetColumn {
        header,
        text,
        highlight,
    }
}

macro_rules! member {
    ($name:literal, $en:literal, $transport:literal, $fort:literal, $research:literal,
        $intervention:literal, $a:ident, $b:ident, $c:ident, $d:ident $(,)?) => {
        row(
            $name,
            $en,
            &[
                cell("수송", $transport, $a),
                cell("방어", $fort, $b),
                cell("연구", $research, $c),
                cell("개입", $intervention, $d),
            ],
        )
    };
}

static BETRAYAL: CheatSheet = CheatSheet {
    data_version: "3.30",
    tab: SheetTab::Betrayal,
    title: "불멸자 연합",
    summary: "3.30 안전가옥 보상은 대원 등급에 따라 달라집니다. 모양과 색으로 표시된 배치 순위는 칸 위에서 1~4 키로 바꿉니다. 순위는 현재 프리셋에 저장되며 같은 프리셋을 쓰는 모든 캐릭터가 공유합니다.",
    rows: &[
        member!(
            "그라비시우스",
            "Gravicius",
            "점술 카드 완성 세트",
            "점술 카드 상자(덫)",
            "점술 카드 교환",
            "고유 셉터, 마법봉",
            High,
            Normal,
            Normal,
            Muted
        ),
        member!(
            "아이슬링",
            "Aisling",
            "장막 속성 장비",
            "장막의 엑잘티드 오브 작업대",
            "장막의 카오스 오브 작업대",
            "고유 장갑",
            Normal,
            High,
            High,
            Muted
        ),
        member!(
            "토라",
            "Tora",
            "퀄리티 젬, 경험치 렌즈",
            "젬 상자(덫)",
            "젬 작업대",
            "고유 활, 화살통",
            High,
            Normal,
            High,
            Muted
        ),
        member!(
            "보리치",
            "Vorici",
            "화폐 묶음",
            "홈, 연결, 색상 작업대",
            "영혼 핵이 적용된 퀄리티 스킬 젬이 든 함정 보관함",
            "고유 단검, 클로",
            Normal,
            High,
            Normal,
            Muted
        ),
        member!(
            "힐록",
            "Hillock",
            "영향력 장비 상자(덫)",
            "영향력 장비 작업대",
            "섬뜩한 고정 속성 작업대",
            "고유 갑옷",
            Normal,
            Normal,
            High,
            Muted
        ),
        member!(
            "린",
            "Rin",
            "태초자 영향력 지도",
            "실낱 보상",
            "수수께끼의 실낱 상자(덫)",
            "고유 지도",
            High,
            Normal,
            High,
            Normal
        ),
        member!(
            "베이건",
            "Vagan",
            "도깨비불 올플레임 잉걸불",
            "휩싸인 고유 아이템 상자(덫)",
            "카오스 오브, 분열의 오브 작업대",
            "고유 검",
            Normal,
            Normal,
            High,
            Muted
        ),
        member!(
            "달아난 그것",
            "It That Fled",
            "오염된 고유 아이템 상자(덫)",
            "균열 반지에 오염된 화폐 사용",
            "더럽혀진 홈 화폐 작업대",
            "고유 목걸이",
            High,
            Normal,
            Normal,
            Muted
        ),
        member!(
            "카메리아",
            "Cameria",
            "두꺼비 올플레임 잉걸불",
            "주얼 상자(덫)",
            "주얼 작업대",
            "고유 도끼",
            High,
            Normal,
            Normal,
            Muted
        ),
        member!(
            "코렐",
            "Korell",
            "수도원 올플레임 잉걸불",
            "에센스 장비 상자(덫)",
            "에센스 작업대",
            "고유 장화",
            High,
            Normal,
            Normal,
            Muted
        ),
        member!(
            "야누스",
            "Janus",
            "골드 더미",
            "금빛 올플레임 잉걸불",
            "카디로의 고유 아이템 거래",
            "고유 반지",
            High,
            Normal,
            Normal,
            Muted
        ),
        member!(
            "하쿠",
            "Haku",
            "고유 금고",
            "살점 올플레임 잉걸불",
            "영향력 작업대",
            "고유 철퇴",
            Normal,
            Normal,
            High,
            Muted
        ),
        member!(
            "엘레온",
            "Elreon",
            "신성 올플레임 잉걸불",
            "타락 장비 상자(덫)",
            "더럽혀진 화폐 작업대",
            "고유 지팡이",
            High,
            Normal,
            Normal,
            Muted
        ),
        member!(
            "요르긴",
            "Jorgin",
            "찬란함 올플레임 잉걸불",
            "탐광 장비 상자(덫)",
            "목걸이를 부적으로 변환",
            "고유 허리띠",
            Normal,
            Normal,
            High,
            Muted
        ),
        member!(
            "거프",
            "Guff",
            "여러 종류의 화폐",
            "희귀 장비 상자(덫)",
            "연무 장신구 작업대",
            "고유 방패",
            High,
            Muted,
            Normal,
            Muted
        ),
        member!(
            "레오",
            "Leo",
            "군중 올플레임 잉걸불",
            "타락한 고유 아이템 상자(덫)",
            "진의 손길에 닿은 오브 작업대",
            "고유 투구",
            Normal,
            Normal,
            High,
            Muted
        ),
        member!(
            "라이커",
            "Riker",
            "고유 아이템 모음",
            "고대의 오브 보상",
            "고유 아이템 재련",
            "고유 아이템",
            Normal,
            Normal,
            High,
            Normal
        ),
    ],
};

macro_rules! room {
    ($name:literal, $subtitle:literal, $one:literal, $two:literal, $effect:literal, $highlight:ident) => {
        row(
            $name,
            $subtitle,
            &[
                cell("1티어", $one, Normal),
                cell("2티어", $two, Normal),
                cell("3티어", $name, $highlight),
                cell("효과", $effect, $highlight),
            ],
        )
    };
}

static INCURSION: CheatSheet = CheatSheet {
    data_version: "3.30",
    tab: SheetTab::Incursion,
    title: "앗조아틀의 사원",
    summary: "알바의 기습에서 방을 강화하고 통로를 이어 최종 사원에서 보상 장치에 접근합니다.",
    rows: &[
        room!(
            "타락의 현장",
            "Locus of Corruption",
            "타락의 방",
            "타락의 기폭제",
            "장비를 이중 타락시킬 수 있습니다. 장비가 파괴되거나 다른 결과가 나올 수 있습니다.",
            High
        ),
        room!(
            "도리아니의 학회",
            "Doryani’s Institute: 젬 이중 타락",
            "세공사의 작업장",
            "마법부",
            "이미 타락한 젬을 한 번 더 타락시킵니다. 젬이 파괴될 수 있습니다.",
            High
        ),
        room!(
            "승천의 정점",
            "Apex of Ascension: 고유 아이템 희생",
            "희생의 방",
            "공물의 전당",
            "고유 아이템을 희생해 같은 아이템 종류의 다른 고유 아이템을 받습니다.",
            Normal
        ),
        room!(
            "바알의 재물",
            "Wealth of the Vaal: 화폐",
            "금고실",
            "보물 창고",
            "화폐가 든 상자를 엽니다.",
            High
        ),
        room!(
            "아틀라스의 세계",
            "Atlas of Worlds: 지도 제작실",
            "측량사의 조사",
            "지도 제작소",
            "지도 보상 상자를 엽니다. 모든 티어의 이중 타락 장치로 이미 타락한 지도를 한 번 더 타락시킵니다. 상위 티어에서는 장치를 여러 번 쓸 수 있습니다.",
            Normal
        ),
        room!(
            "유물 박물관",
            "Museum of Artefacts: 상자",
            "저장고",
            "창고",
            "여러 품목이 든 상자를 엽니다.",
            Normal
        ),
        room!(
            "사원의 연결부",
            "Temple Nexus: 방 강화",
            "강화의 성소",
            "단결의 지성소",
            "연결 여부와 관계없이 인접한 모든 방을 1티어 올리고 사원 몬스터의 속도를 높입니다.",
            High
        ),
        room!(
            "봉인된 죽음의 법정",
            "Court of Sealed Death: 금고",
            "금고의 방",
            "자물쇠의 전당",
            "여러 금고가 등장하며 고유 금고가 나올 수 있습니다.",
            Normal
        ),
        room!(
            "번쩍이는 복도",
            "Glittering Halls: 장신구",
            "보석 상인의 작업장",
            "장신구 제련소",
            "장신구 상자가 나오고 사원에서 발견하는 아이템 희귀도가 36% 증가합니다.",
            Normal
        ),
        room!(
            "용사의 전당",
            "Hall of Champions: 치명타",
            "격투장",
            "용맹의 투기장",
            "사원 몬스터의 치명타 확률이 증가합니다. 사원의 아이템 희귀도와 무리 규모도 증가합니다.",
            Normal
        ),
    ],
};

macro_rules! recipe {
    ($name:literal, $subtitle:literal, $input:literal, $output:literal, $highlight:ident) => {
        row(
            $name,
            $subtitle,
            &[
                cell("판매 재료", $input, Normal),
                cell("결과", $output, $highlight),
            ],
        )
    };
}

static VENDOR_RECIPES: CheatSheet = CheatSheet {
    data_version: "3.30",
    tab: SheetTab::VendorRecipes,
    title: "상인 레시피",
    summary: "재료를 상점 판매 창에 한꺼번에 올리고, 거래를 확정하기 전에 미리보기에서 결과를 확인합니다.",
    rows: &[
        recipe!(
            "카오스 세트",
            "Chaos Orb: 화폐 | 세트 최저 아이템 레벨 60~74",
            "희귀 투구, 갑옷, 장갑, 장화, 허리띠, 목걸이, 반지 2개와 양손 무기 또는 양손을 채우는 한손 장비",
            "카오스 오브 1개. 전부 미확인이면 2개.",
            High
        ),
        recipe!(
            "리갈 세트",
            "Regal Orb: 화폐 | 세트 최저 아이템 레벨 75 이상",
            "카오스 세트와 같은 부위의 희귀 장비 전체",
            "제왕의 오브 1개. 전부 미확인이면 2개.",
            Normal
        ),
        recipe!(
            "퀄리티 40%: 장비와 플라스크",
            "Quality: 화폐",
            "무기끼리, 방어구끼리 또는 플라스크끼리 퀄리티 합계 40% 이상",
            "분류에 따라 대장장이의 숫돌, 방어구 장인의 고철, 유리직공의 방울 1개.",
            Normal
        ),
        recipe!(
            "퀄리티 40%: 세공사의 프리즘",
            "Gemcutter’s Prism: GCP | 화폐",
            "퀄리티 합계 40% 이상의 젬 여러 개 또는 퀄리티 20% 젬 1개",
            "세공사의 프리즘 1개.",
            High
        ),
        recipe!(
            "20% 보조 젬",
            "Support Gem: 레벨 초기화",
            "레벨 20 보조 젬 1개 + 세공사의 프리즘 1개",
            "같은 보조 젬의 레벨 1, 퀄리티 20% 버전.",
            High
        ),
        recipe!(
            "물리 피해 무기",
            "Physical Damage: 장비",
            "무기 1개 + 마법 이상 소박한 띠 1개 + 대장장이의 숫돌 1개",
            "물리 피해 증가가 붙은 마법 무기. 허리띠 희귀도에 따라 수치가 달라집니다.",
            High
        ),
        recipe!(
            "주문 피해 무기",
            "Spell Damage: 장비",
            "단검, 셉터, 지팡이, 마법봉 1개 + 마법 이상 사슬 허리띠 1개 + 대장장이의 숫돌 1개",
            "주문 피해 증가가 붙은 마법 무기.",
            Normal
        ),
        recipe!(
            "주문 스킬 젬 레벨 +1 무기",
            "Spell Skill Gems: 장비",
            "일반 룬 단검, 셉터, 지팡이, 마법봉 1개 + 같은 피해 유형 태그의 스킬 젬 2개 이상(퀄리티 합계 40% 이상)",
            "해당 피해 유형의 모든 주문 스킬 젬 레벨 +1 마법 무기.",
            High
        ),
        recipe!(
            "3색 연결",
            "RGB: Chromatic Orb | 화폐",
            "빨강, 초록, 파랑 홈이 같은 연결 그룹에 있는 장비 1개",
            "색채의 오브 1개.",
            High
        ),
        recipe!(
            "6홈",
            "6소켓: Jeweller’s Orb | 화폐",
            "홈이 6개인 장비 1개. 홈 연결 여부 무관.",
            "쥬얼러 오브 7개. 6개 모두 연결된 장비는 별도 판매 결과를 확인합니다.",
            High
        ),
        recipe!(
            "지도 3:1 승급",
            "Map: 3 대 1",
            "같은 종류, 등급의 지도 3장",
            "한 등급 높은 지도 1장.",
            Normal
        ),
        recipe!(
            "젬 레벨 내리기",
            "Gem Level Down: 타락하지 않은 젬",
            "젬 1개 + 정제의 오브 1개(한 레벨) 또는 후회의 오브 1개(레벨 1)",
            "퀄리티를 유지한 채 레벨을 낮춘 같은 젬.",
            Normal
        ),
    ],
};

macro_rules! heist_entry {
    ($name:literal, $subtitle:literal, $role:literal, $reward:literal, $highlight:ident) => {
        row(
            $name,
            $subtitle,
            &[
                cell("전문 분야", $role, Normal),
                cell("보상, 특전", $reward, $highlight),
            ],
        )
    };
}

static HEIST_EXPEDITION: CheatSheet = CheatSheet {
    data_version: "3.30",
    tab: SheetTab::HeistExpedition,
    title: "강탈 / 탐험",
    summary: "탐험 유물은 담당 상인에게 사용합니다. 강탈은 계약, 도면이 요구하는 직업 레벨을 보고 도둑을 고릅니다.",
    rows: &[
        heist_entry!(
            "투젠",
            "Tujen: 탐험",
            "검은 낫 용병단",
            "화폐와 기타 전리품의 가격을 흥정합니다. 매물 갱신에는 특이한 주화가 필요합니다.",
            High
        ),
        heist_entry!(
            "로그",
            "Rog: 탐험",
            "성배 기사단",
            "희귀 장비를 고른 뒤 제시된 제작을 수락하거나 건너뜁니다. 매물은 고철로 갱신합니다.",
            High
        ),
        heist_entry!(
            "그위넨",
            "Gwennen / 그웬: 탐험",
            "끊어진 원의 드루이드",
            "복사뼈 1개로 보유한 희귀 장비의 제작 후보 세 쌍을 봅니다. 끊어진 원 유물로 한 쌍을 고르면 둘 중 하나가 무작위로 적용됩니다.",
            Normal
        ),
        heist_entry!(
            "대닉",
            "Dannig: 탐험",
            "태양의 기사단",
            "다른 상인의 유물로 교환하거나 갱신 화폐와 탐험 일지를 삽니다. 매물은 매장용 메달리온으로 갱신합니다.",
            High
        ),
        heist_entry!(
            "카르스트",
            "Karst: 강탈",
            "자물쇠 따기 5, 통찰력 3, 민첩함 2",
            "보상 상자를 열 때 발생하는 경보를 줄입니다.",
            High
        ),
        heist_entry!(
            "티브스",
            "Tibbs: 강탈",
            "완력 5, 파괴 공작 4",
            "폐쇄 뒤에도 기계식 보상 상자를 구역당 최대 2개 엽니다.",
            Normal
        ),
        heist_entry!(
            "아이슬라",
            "Isla: 강탈",
            "공학 5, 덫 해제 4",
            "경보가 가득 찬 뒤 폐쇄까지 남은 시간을 늘립니다.",
            Normal
        ),
        heist_entry!(
            "툴리나",
            "Tullina: 강탈",
            "민첩함 5, 자물쇠 따기 3, 덫 해제 2",
            "경보를 줄이며 비밀 보상실에서 강탈 대상을 추가로 찾을 수 있습니다.",
            Normal
        ),
        heist_entry!(
            "네넷",
            "Nenet: 강탈",
            "통찰력 5, 반-마석학 4",
            "적의 순찰 경로를 정찰하고 경보를 줄입니다.",
            Normal
        ),
        heist_entry!(
            "나일스",
            "Niles: 강탈",
            "반-마석학 5, 기만 4",
            "폐쇄 뒤 마법 보상 상자를 최대 2개 열 수 있고 도면 공개 기회를 얻습니다.",
            High
        ),
        heist_entry!(
            "빈데리",
            "Vinderi: 강탈",
            "파괴 공작 5, 덫 해제 5, 공학 2",
            "보상 상자의 내용물을 복제할 수 있지만 경보가 더 빨리 오릅니다.",
            High
        ),
        heist_entry!(
            "지아나",
            "Gianna: 강탈",
            "기만 5, 반-마석학 3, 통찰력 2",
            "도면 공개 기회를 얻으며 공개에 필요한 도둑의 증표가 줄어듭니다.",
            High
        ),
        heist_entry!(
            "허크",
            "Huck: 강탈",
            "자물쇠 따기 3, 완력 3, 파괴 공작 3, 공학 3",
            "전투를 지원하며 획득 경험치를 늘립니다.",
            Normal
        ),
    ],
};

const POE2_SOCKETS: CheatSheet = CheatSheet {
    data_version: "1.0",
    tab: SheetTab::SocketAugments,
    title: "룬, 영혼 핵, 우상",
    summary: "장비 부위별 대표 소켓 효과 | 1.0 기준",
    rows: &[
        row(
            "철 룬",
            "룬: Iron Rune",
            &[
                cell("무도 무기", "물리 피해 16% 증가", High),
                cell("마법봉, 지팡이", "주문 피해 40% 증가", High),
                cell("방어구", "방어도, 회피, 에너지 보호막 16% 증가", Normal),
            ],
        ),
        row(
            "육신 룬",
            "룬: Body Rune",
            &[
                cell("무도 무기", "물리 공격 피해의 6%를 생명력으로 흡수", Normal),
                cell("마법봉, 지팡이", "에너지 보호막 최대치 +45", Normal),
                cell("방어구", "생명력 최대치 +60", High),
            ],
        ),
        row(
            "상위 폭풍 룬",
            "룬: Greater Storm Rune",
            &[
                cell("무도 무기", "번개 피해 1~30 추가", Normal),
                cell(
                    "마법봉, 지팡이",
                    "피해의 16%를 추가 번개 피해로 획득",
                    Normal,
                ),
                cell("방어구", "번개 저항 +18%", High),
            ],
        ),
        row(
            "지콰니의 영혼 핵",
            "영혼 핵: Soul Core of Jiquani",
            &[
                cell("무도 무기", "처치 시 최대 생명력의 5% 회복", Normal),
                cell("갑옷", "최대 생명력 5% 증가", High),
            ],
        ),
        row(
            "에스타준티의 요양의 영혼 핵",
            "영혼 핵: Estazunti’s Soul Core of Convalescence",
            &[
                cell("투구", "받은 피해의 10%를 생명력으로 회생", Normal),
                cell("장화", "회생 효과의 속도 15% 증가", Normal),
            ],
        ),
        row(
            "멧돼지 우상",
            "우상: Boar Idol",
            &[
                cell("장갑", "근접 명중 시 격노 1 획득", High),
                cell(
                    "셉터",
                    "접근해 있는 동료가 내 최대 생명력의 0.5%를 매초 재생",
                    Normal,
                ),
            ],
        ),
        row(
            "영장류 우상",
            "우상: Primate Idol",
            &[
                cell("투구", "소환수 최대 생명력 15% 증가", Normal),
                cell("셉터", "접근해 있는 동료가 주는 피해 40% 증가", High),
            ],
        ),
        row(
            "소 우상",
            "우상: Ox Idol",
            &[
                cell("방패", "막기 확률 15% 증가", High),
                cell("셉터", "접근해 있는 동료의 모든 원소 저항 +12%", Normal),
            ],
        ),
    ],
};

const POE2_TRIALS: CheatSheet = CheatSheet {
    data_version: "1.0",
    tab: SheetTab::AscendancyTrials,
    title: "전직 시련",
    summary: "전직이 목표라면 생존과 완료 조건을 보상보다 먼저 확인 | 1.0 기준",
    rows: &[
        row(
            "명예 회복 금지",
            "세케마: Branded Balbalakh",
            &[cell(
                "위험",
                "시련 도중 명예를 회복할 수 없다. 다음 층까지 갈 때 특히 위험하다.",
                High,
            )],
        ),
        row(
            "룬 수호 피해도 명예 손실",
            "세케마: 1.0 변경",
            &[cell(
                "위험",
                "룬 수호가 받은 피해도 명예를 깎는다. 룬 수호로 버티는 빌드도 명예 저항과 회복 수단을 챙긴다.",
                High,
            )],
        ),
        row(
            "방어 상실과 함정",
            "세케마: Corrosive Concoction / Deadly Snare",
            &[cell(
                "위험",
                "방어 상실은 방어 중심 빌드에 치명적이다. 함정 피해 3배는 함정 방을 지날수록 위험하다.",
                High,
            )],
        ),
        row(
            "유물 우선순위",
            "세케마: 입장 전",
            &[cell(
                "우선",
                "명예 저항부터 확보하고, 최대 명예를 늘리는 유물로 여유를 확보한다.",
                High,
            )],
        ),
        row(
            "방 우선순위",
            "세케마: 경로 선택",
            &[
                cell(
                    "명예 부족",
                    "회복 가능한 성소나 상인을 우선한다. 성수 잔량과 다음 방의 고통을 함께 확인한다.",
                    High,
                ),
                cell(
                    "명예 여유",
                    "익숙한 목표와 고통이 가벼운 경로를 택하고, 전직 전에 열쇠만을 위해 우회하지 않는다.",
                    Normal,
                ),
            ],
        ),
        row(
            "추적하는 그림자",
            "혼돈: Stalking Shade",
            &[cell(
                "위험",
                "그림자에게 맞으면 파멸이 쌓이며 7중첩에 시련이 끝난다. 이동 공간이 좁은 방에서 특히 주의한다.",
                High,
            )],
        ),
        row(
            "석화 석상과 누적 피해",
            "혼돈: Petrification Statues / Escalating Damage Taken",
            &[cell(
                "위험",
                "석상의 시선을 피한다. 방 처리가 느리면 시간이 지날수록 받는 피해가 커지는 모드를 피한다.",
                High,
            )],
        ),
        row(
            "방과 보상 선택",
            "혼돈: 라운드 진행",
            &[
                cell(
                    "우선",
                    "전직에 필요한 라운드 수를 입장 아이템에서 확인하고, 다음 보상보다 피하기 쉬운 누적 모드를 고른다.",
                    High,
                ),
                cell(
                    "보상",
                    "실패하면 쌓인 보상을 잃는다. 보상만 노린다면 안전하게 종료할 수 있는 라운드를 활용한다.",
                    Normal,
                ),
            ],
        ),
    ],
};

const POE2_ENDGAME: CheatSheet = CheatSheet {
    data_version: "1.0",
    tab: SheetTab::EndgameMechanics,
    title: "엔드게임 콘텐츠",
    summary: "서판은 지도에 해당 콘텐츠를 1개 추가하며 10회 사용 | 1.0 기준",
    rows: &[
        row(
            "균열",
            "서판: 균열 서판",
            &[
                cell(
                    "진행",
                    "불안정한 균열의 몬스터를 처치해 안정화한 뒤 중앙 포탈의 몬스터를 처치한다. 균열 벌레집은 아일리트가 중심부를 파괴할 때까지 지킨다.",
                    Normal,
                ),
                cell(
                    "모으는 것",
                    "균열 파편, 기폭제(반지, 목걸이 퀄리티로 해당 속성 강화), 균열 반지(최대 퀄리티 +20%)",
                    Normal,
                ),
                cell(
                    "정점",
                    "균열 파편을 모아 균열석으로 하나인 우리, 제쉬트에 도전",
                    High,
                ),
            ],
        ),
        row(
            "의식",
            "서판: 의식 서판",
            &[
                cell(
                    "진행",
                    "제단 원 안에서 몬스터를 처치하고 의식을 활성화하면 부활한 몬스터를 한 번 더 처치해 공물을 얻는다.",
                    Normal,
                ),
                cell(
                    "모으는 것",
                    "공물로 헌정품 교환(공물로 목록 변경, 비용 일부로 보류). 징조는 카오스, 엑잘티드, 제왕, 연금술, 소멸 오브의 결과를 접두어 또는 접미어 쪽으로 조절",
                    High,
                ),
                cell(
                    "정점",
                    "왕 알현으로 아틀라스에서 허무의 핵심을 드러내 연무 속의 왕에 도전",
                    Normal,
                ),
            ],
        ),
        row(
            "환영",
            "서판: 환영 서판",
            &[
                cell(
                    "진행",
                    "거울을 지나 안개를 퍼뜨리고 안개 안에 머문다. 깊이 갈수록 분열의 거울 파편 보상이 다양해지고, 지도 보스를 잡으면 주변 지도에 웅장한 거울이 생길 수 있다.",
                    Normal,
                ),
                cell(
                    "모으는 것",
                    "복제된 영토 파편, 액체 감정(희귀 기본 주얼의 속성 1개를 확정 속성으로 교체)",
                    High,
                ),
                cell(
                    "정점",
                    "복제된 영토를 지도에 추가. 큰까마귀의 투영은 시든 버드나무의 거울로 가져간다.",
                    Normal,
                ),
            ],
        ),
        row(
            "탐험",
            "서판: 탐험 서판 | NPC: 대닉, 그위넨, 로그, 투젠",
            &[
                cell(
                    "진행",
                    "폭발물로 매장지를 파낸다. 베리시움 유적을 터뜨린 폭발물로 나온 몬스터, 상자와 그 뒤에 나오는 것에는 그 유적의 속성이 붙는다.",
                    Normal,
                ),
                cell(
                    "모으는 것",
                    "액체 베리시움(룬 유적 인카운터 시작), 칼구르 장비 강화 아이템(속성 슬롯, 제작 속성 추가 등)",
                    Normal,
                ),
                cell(
                    "정점",
                    "탐험 일지로 아틀라스에 해양 환경의 대탐험을 드러낸다(특수 유적 등장).",
                    High,
                ),
            ],
        ),
        row(
            "심연",
            "서판: 심연 서판",
            &[
                cell(
                    "진행",
                    "심연 근처의 약해진 몬스터를 처치해 균열을 닫으면 구덩이에서 심연 몬스터가 나온다. 마지막 심연에서 심연 지하 던전이 열릴 수 있다.",
                    Normal,
                ),
                cell(
                    "모으는 것",
                    "보존된 뼈로 희귀 아이템 훼손(턱뼈: 무기 / 화살통, 갈비뼈: 방어구, 빗장뼈: 장신구, 두개골: 주얼, 등골: 경로석). 갉힌 뼈는 아이템 레벨 64 이하, 고대 뼈는 속성 레벨 40 이상",
                    High,
                ),
                cell("정점", "쿨레막의 초대로 쿨레막에 도전", Normal),
            ],
        ),
    ],
};

const POE2_CAMPAIGN: CheatSheet = CheatSheet {
    data_version: "1.0",
    tab: SheetTab::CampaignRewards,
    title: "캠페인 선택 보상 비교",
    summary: "1~5막 영구 보상과 변경 가능 여부 (6막은 패시브 포인트뿐). 독액 영약, 상어 지느러미, 4막 문신 3종의 보상은 패시브 스킬 화면에서 바꿀 수 있습니다. | 1.0 기준",
    rows: &[
        row(
            "초반 고정 보상",
            "1막: 클리어펠 / 프레이쏜 / 오검 저택",
            &[cell(
                "고정",
                "베이라 냉기 저항 +10%, 안개의 왕 정신력 +30, 칸들매스 최대 생명력 +20. 모두 획득할 수 있다.",
                Normal,
            )],
        ),
        row(
            "혈족 유물",
            "2막: 거신의 계곡 제단",
            &[
                cell("공통", "어느 쪽이든 호신부 슬롯 +1", Normal),
                cell(
                    "변경 가능",
                    "충전량 30% 증가로 더 자주 발동하거나, 지속시간 30% 증가로 발동 효과를 오래 유지한다. 제단에서 언제든 바꾼다.",
                    High,
                ),
            ],
        ),
        row(
            "가루칸의 자매들",
            "2막: 데샤르의 첨탑",
            &[cell("고정", "석상을 활성화하면 번개 저항 +10%", Normal)],
        ),
        row(
            "독액 영약",
            "3막: 독액 지하실",
            &[
                cell(
                    "변경 가능",
                    "기절 한계치 25%, 원소 상태 이상 한계치 30%, 마나 재생 속도 25% 증가 중 하나를 선택한다.",
                    High,
                ),
                cell(
                    "비교",
                    "기절이 잦으면 기절 한계치, 원소 상태 이상이 문제면 상태 이상 한계치, 마나 유지가 어렵다면 재생 속도를 본다.",
                    Normal,
                ),
            ],
        ),
        row(
            "화염 핵",
            "3막: 지콰니의 기계실",
            &[cell(
                "고정",
                "블랙조를 처치하고 떨어진 화염 핵을 우클릭해 사용하면 화염 저항 +10%",
                Normal,
            )],
        ),
        row(
            "마석부패 두개골",
            "3막: 아자크 습지대",
            &[cell(
                "고정",
                "이그나그둑을 처치하고 떨어진 마석부패 두개골을 우클릭해 사용하면 정신력 +30",
                Normal,
            )],
        ),
        row(
            "상어 지느러미",
            "4막: 와카파누 섬",
            &[
                cell(
                    "변경 가능",
                    "카옴의 가르침과 라키아타의 가르침 중 하나를 선택한다.",
                    High,
                ),
                cell("카옴", "방어도, 회피, 에너지 보호막 30% 증가", Normal),
                cell(
                    "라키아타",
                    "방어도의 15%가 원소 피해에도 적용된다. 회피의 12%만큼 튕겨내기 수치를 얻고, 에너지 보호막 재충전 시작이 12% 빨라진다.",
                    Normal,
                ),
            ],
        ),
        row(
            "히네코라의 눈",
            "4막: 히네코라의 눈",
            &[cell(
                "고정",
                "나발리의 휴식처에서 경의를 표하면 최대 마나 5% 증가",
                Normal,
            )],
        ),
        row(
            "정의의 여신",
            "4막: 버려진 감옥",
            &[cell(
                "변경 가능",
                "플라스크의 생명력 회복 30% 증가와 마나 회복 30% 증가 중 택일. 막히는 자원에 맞춰 석상에서 바꾼다.",
                High,
            )],
        ),
        row(
            "타호아의 문신",
            "4막: 죽음의 전당",
            &[cell(
                "변경 가능",
                "민첩 +5 또는 번개 저항 +5%. 장비, 젬을 착용할 민첩과 저항 부족분을 비교한다.",
                High,
            )],
        ),
        row(
            "타살리오의 문신",
            "4막: 죽음의 전당",
            &[cell("변경 가능", "지능 +5 또는 냉기 저항 +5%", High)],
        ),
        row(
            "나마후의 문신",
            "4막: 죽음의 전당",
            &[cell("변경 가능", "힘 +5 또는 화염 저항 +5%", High)],
        ),
        row(
            "수수께끼의 시약",
            "5막: 수로",
            &[cell(
                "고정",
                "수로 퀘스트를 마치고 사용하면 최대 생명력 5% 증가",
                Normal,
            )],
        ),
        row(
            "젬껍질 해골",
            "5막: 역병 걸린 지하실",
            &[cell(
                "고정",
                "역병의 심장을 파괴하고 사용하면 정신력 +40",
                Normal,
            )],
        ),
    ],
};
