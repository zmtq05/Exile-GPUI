#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetTab {
    Betrayal,
    Incursion,
    VendorRecipes,
    HeistExpedition,
}

impl SheetTab {
    pub const ALL: [SheetTab; 4] = [
        Self::Betrayal,
        Self::Incursion,
        Self::VendorRecipes,
        Self::HeistExpedition,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Betrayal => "배신",
            Self::Incursion => "침공",
            Self::VendorRecipes => "상인 레시피",
            Self::HeistExpedition => "강탈 · 탐험",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Highlight {
    High,
    Normal,
    Muted,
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
    pub tab: SheetTab,
    pub title: &'static str,
    pub summary: &'static str,
    pub rows: &'static [SheetRow],
}

pub fn sheet(tab: SheetTab) -> &'static CheatSheet {
    match tab {
        SheetTab::Betrayal => &BETRAYAL,
        SheetTab::Incursion => &INCURSION,
        SheetTab::VendorRecipes => &VENDOR_RECIPES,
        SheetTab::HeistExpedition => &HEIST_EXPEDITION,
    }
}

pub fn filter_rows(tab: SheetTab, query: &str) -> Vec<&'static SheetRow> {
    filter_tab_rows(tab, false, Some(query))
}

pub fn filter_tab_rows(
    tab: SheetTab,
    high_only: bool,
    category_query: Option<&str>,
) -> Vec<&'static SheetRow> {
    fn normalize(text: &str) -> String {
        text.chars()
            .filter(|ch| !ch.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect()
    }

    let query = normalize(category_query.unwrap_or_default());
    let matches = |text| normalize(text).contains(&query);
    let recommended_division =
        high_only && tab == SheetTab::Betrayal && quick_filters(tab).contains(&query.as_str());
    sheet(tab)
        .rows
        .iter()
        .filter(|row| {
            if recommended_division {
                return row
                    .cells
                    .iter()
                    .any(|cell| cell.header == query && cell.highlight == Highlight::High);
            }
            if high_only
                && !row
                    .cells
                    .iter()
                    .any(|cell| cell.highlight == Highlight::High)
            {
                return false;
            }
            query.is_empty()
                || matches(row.name)
                || matches(row.subtitle)
                || row
                    .cells
                    .iter()
                    .any(|cell| matches(cell.header) || matches(cell.text))
        })
        .collect()
}

pub fn quick_filters(tab: SheetTab) -> &'static [&'static str] {
    match tab {
        SheetTab::Betrayal => &["수송", "방어", "연구", "개입"],
        SheetTab::Incursion => &["타락", "화폐", "지도", "제작"],
        SheetTab::VendorRecipes => &["화폐", "장비", "젬", "지도"],
        SheetTab::HeistExpedition => &["탐험", "강탈"],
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

// 3.30 안전가옥 보상 기준. 강조는 해당 대원에서 노릴 만한 보상이다.
static BETRAYAL: CheatSheet = CheatSheet {
    tab: SheetTab::Betrayal,
    title: "불멸자 연합",
    summary: "3.30 안전가옥 보상. 강조된 부서는 대원별 추천 배치이며, 보상은 대원 등급에 따라 달라집니다.",
    rows: &[
        member!(
            "그라비시우스",
            "Gravicius",
            "점술 카드 완성 세트",
            "점술 카드 상자(덫)",
            "점술 카드 교환",
            "고유 셉터·마법봉",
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
            "퀄리티 젬·경험치 렌즈",
            "젬 상자(덫)",
            "젬 작업대",
            "고유 활·화살통",
            High,
            Normal,
            High,
            Muted
        ),
        member!(
            "보리치",
            "Vorici",
            "화폐 묶음",
            "홈·연결·색상 작업대",
            "영혼 핵이 적용된 퀄리티 스킬 젬이 든 함정 보관함",
            "고유 단검·클로",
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
            "분열 속성이 있는 장비 재련",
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
            "Doryani’s Institute · 젬 이중 타락",
            "세공사의 작업장",
            "마법부",
            "이미 타락한 젬을 한 번 더 타락시킵니다. 젬이 파괴될 수 있습니다.",
            High
        ),
        room!(
            "승천의 정점",
            "Apex of Ascension · 고유 아이템 희생",
            "희생의 방",
            "공물의 전당",
            "고유 아이템을 희생해 같은 아이템 종류의 다른 고유 아이템을 받습니다.",
            Normal
        ),
        room!(
            "바알의 재물",
            "Wealth of the Vaal · 화폐",
            "금고실",
            "보물 창고",
            "화폐가 든 상자를 엽니다.",
            High
        ),
        room!(
            "아틀라스의 세계",
            "Atlas of Worlds · 지도 제작실",
            "측량사의 조사",
            "지도 제작소",
            "지도 보상 상자를 엽니다.",
            Normal
        ),
        room!(
            "유물 박물관",
            "Museum of Artefacts · 상자",
            "저장고",
            "창고",
            "여러 품목이 든 상자를 엽니다.",
            Normal
        ),
        room!(
            "사원의 연결부",
            "Temple Nexus · 방 강화",
            "강화의 성소",
            "단결의 지성소",
            "연결 여부와 관계없이 인접한 모든 방을 1티어 올리고 사원 몬스터의 속도를 높입니다.",
            High
        ),
        room!(
            "봉인된 죽음의 법정",
            "Court of Sealed Death · 금고",
            "금고의 방",
            "자물쇠의 전당",
            "여러 금고가 등장하며 고유 금고가 나올 수 있습니다.",
            Normal
        ),
        room!(
            "번쩍이는 복도",
            "Glittering Halls · 장신구",
            "보석 상인의 작업장",
            "장신구 제련소",
            "장신구 상자가 나오고 사원에서 발견하는 아이템 희귀도가 36% 증가합니다.",
            Normal
        ),
        room!(
            "용사의 전당",
            "Hall of Champions · 치명타",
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
    tab: SheetTab::VendorRecipes,
    title: "상인 레시피",
    summary: "재료를 상점 판매 창에 한꺼번에 올리고, 거래를 확정하기 전에 미리보기에서 결과를 확인합니다.",
    rows: &[
        recipe!(
            "카오스 세트",
            "Chaos Orb · 화폐 · 세트 최저 아이템 레벨 60~74",
            "희귀 투구·갑옷·장갑·장화·허리띠·목걸이·반지 2개와 양손 무기 또는 양손을 채우는 한손 장비",
            "카오스 오브 1개. 전부 미확인이면 2개.",
            High
        ),
        recipe!(
            "리갈 세트",
            "Regal Orb · 화폐 · 세트 최저 아이템 레벨 75 이상",
            "카오스 세트와 같은 부위의 희귀 장비 전체",
            "제왕의 오브 1개. 전부 미확인이면 2개.",
            Normal
        ),
        recipe!(
            "퀄리티 40% · 장비와 플라스크",
            "Quality",
            "무기끼리, 방어구끼리 또는 플라스크끼리 퀄리티 합계 40% 이상",
            "분류에 따라 대장장이의 숫돌·방어구 장인의 고철·유리직공의 방울 1개.",
            Normal
        ),
        recipe!(
            "퀄리티 40% · 세공사의 프리즘",
            "Gemcutter’s Prism · GCP",
            "퀄리티 합계 40% 이상의 젬 여러 개 또는 퀄리티 20% 젬 1개",
            "세공사의 프리즘 1개.",
            High
        ),
        recipe!(
            "20% 보조 젬",
            "Support Gem · 레벨 초기화",
            "레벨 20 보조 젬 1개 + 세공사의 프리즘 1개",
            "같은 보조 젬의 레벨 1, 퀄리티 20% 버전.",
            High
        ),
        recipe!(
            "물리 피해 무기",
            "Physical Damage",
            "무기 1개 + 마법 이상 소박한 띠 1개 + 대장장이의 숫돌 1개",
            "물리 피해 증가가 붙은 마법 무기. 허리띠 희귀도에 따라 수치가 달라집니다.",
            High
        ),
        recipe!(
            "주문 피해 무기",
            "Spell Damage",
            "단검·셉터·지팡이·마법봉 1개 + 마법 이상 사슬 허리띠 1개 + 대장장이의 숫돌 1개",
            "주문 피해 증가가 붙은 마법 무기.",
            Normal
        ),
        recipe!(
            "주문 스킬 젬 레벨 +1 무기",
            "Spell Skill Gems",
            "일반 룬 단검·셉터·지팡이·마법봉 1개 + 같은 피해 유형 태그의 스킬 젬 2개 이상(퀄리티 합계 40% 이상)",
            "해당 피해 유형의 모든 주문 스킬 젬 레벨 +1 마법 무기.",
            High
        ),
        recipe!(
            "3색 연결",
            "RGB · Chromatic Orb",
            "빨강·초록·파랑 홈이 같은 연결 그룹에 있는 장비 1개",
            "색채의 오브 1개.",
            High
        ),
        recipe!(
            "6홈",
            "6소켓 · Jeweller’s Orb",
            "홈이 6개인 장비 1개. 홈 연결 여부 무관.",
            "쥬얼러 오브 7개. 6개 모두 연결된 장비는 별도 판매 결과를 확인합니다.",
            High
        ),
        recipe!(
            "지도 3:1 승급",
            "Map · 3 대 1",
            "같은 종류·등급의 지도 3장",
            "한 등급 높은 지도 1장.",
            Normal
        ),
        recipe!(
            "젬 레벨 내리기",
            "Gem Level Down · 타락하지 않은 젬",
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
                cell("보상·특전", $reward, $highlight),
            ],
        )
    };
}

static HEIST_EXPEDITION: CheatSheet = CheatSheet {
    tab: SheetTab::HeistExpedition,
    title: "강탈 · 탐험",
    summary: "탐험 유물은 담당 상인에게 사용합니다. 강탈은 계약·도면이 요구하는 직업 레벨을 보고 도둑을 고릅니다.",
    rows: &[
        heist_entry!(
            "투젠",
            "Tujen · 탐험",
            "검은 낫 용병단",
            "화폐와 기타 전리품의 가격을 흥정합니다. 매물 갱신에는 특이한 주화가 필요합니다.",
            High
        ),
        heist_entry!(
            "로그",
            "Rog · 탐험",
            "성배 기사단",
            "희귀 장비를 고른 뒤 제시된 제작을 수락하거나 건너뜁니다. 매물은 고철로 갱신합니다.",
            High
        ),
        heist_entry!(
            "그위넨",
            "Gwennen · 그웬 · 탐험",
            "끊어진 원의 드루이드",
            "복사뼈 1개로 보유한 희귀 장비의 제작 후보 세 쌍을 봅니다. 끊어진 원 유물로 한 쌍을 고르면 둘 중 하나가 무작위로 적용됩니다.",
            Normal
        ),
        heist_entry!(
            "대닉",
            "Dannig · 탐험",
            "태양의 기사단",
            "다른 상인의 유물로 교환하거나 갱신 화폐와 탐험 일지를 삽니다. 매물은 매장용 메달리온으로 갱신합니다.",
            High
        ),
        heist_entry!(
            "카르스트",
            "Karst · 강탈",
            "자물쇠 따기 5 · 통찰력 3 · 민첩함 2",
            "보상 상자를 열 때 발생하는 경보를 줄입니다.",
            High
        ),
        heist_entry!(
            "티브스",
            "Tibbs · 강탈",
            "완력 5 · 파괴 공작 4",
            "폐쇄 뒤에도 기계식 보상 상자를 구역당 최대 2개 엽니다.",
            Normal
        ),
        heist_entry!(
            "아이슬라",
            "Isla · 강탈",
            "공학 5 · 덫 해제 4",
            "경보가 가득 찬 뒤 폐쇄까지 남은 시간을 늘립니다.",
            Normal
        ),
        heist_entry!(
            "툴리나",
            "Tullina · 강탈",
            "민첩함 5 · 자물쇠 따기 3 · 덫 해제 2",
            "경보를 줄이며 비밀 보상실에서 강탈 대상을 추가로 찾을 수 있습니다.",
            Normal
        ),
        heist_entry!(
            "네넷",
            "Nenet · 강탈",
            "통찰력 5 · 반-마석학 4",
            "적의 순찰 경로를 정찰하고 경보를 줄입니다.",
            Normal
        ),
        heist_entry!(
            "나일스",
            "Niles · 강탈",
            "반-마석학 5 · 기만 4",
            "폐쇄 뒤 마법 보상 상자를 최대 2개 열 수 있고 도면 공개 기회를 얻습니다.",
            High
        ),
        heist_entry!(
            "빈데리",
            "Vinderi · 강탈",
            "파괴 공작 5 · 덫 해제 5 · 공학 2",
            "보상 상자의 내용물을 복제할 수 있지만 경보가 더 빨리 오릅니다.",
            High
        ),
        heist_entry!(
            "지아나",
            "Gianna · 강탈",
            "기만 5 · 반-마석학 3 · 통찰력 2",
            "도면 공개 기회를 얻으며 공개에 필요한 도둑의 증표가 줄어듭니다.",
            High
        ),
        heist_entry!(
            "허크",
            "Huck · 강탈",
            "자물쇠 따기 3 · 완력 3 · 파괴 공작 3 · 공학 3",
            "전투를 지원하며 획득 경험치를 늘립니다.",
            Normal
        ),
    ],
};
