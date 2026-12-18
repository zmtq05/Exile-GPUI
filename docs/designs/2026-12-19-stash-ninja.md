# Stash-Ninja 설계 (2026-12-19)

Exile-UI `modules/stash-ninja.ahk`(커밋 `1562a81`) 이식 설계. 구현 전이다. 좌표와 사용성을 게임에서 먼저 확인한 뒤 표시 방식을 정한다.

## 상류 기능

- 보관함 전용 탭(화폐·룬·영혼핵·우상·정수·균열·섬망·의식·탐험·심연·조각)의 쌓이는 아이템 위에서 Omni를 길게 누르면 칸마다 poe.ninja 가격 배지를 그린다. 칸 좌표는 `[stash-ninja] tabs 2.json`(1440p)과 AHK 74행 탭 표(칸 크기 = 높이/분모, 간격). `x=0`이면 앞 x + 칸 크기 + 간격, `y=0`이면 앞 y 그대로다(118~135행).
- 프로필 1~5(하한·상한·단위), 커서 위치 상세(세 단위·7일 변동), 룬 하위 탭 버튼, 북마크·정규식, 거래 API 가격 메모(`~price` 붙여넣기).

## 구조 (제안)

시세 소유자를 하나로 둔다. 지금은 캐시·요청 번호·색인이 `RuneNinjaController` 공개 필드이고 리그는 `RuneNinjaSettings.league`다.

```rust
// core/src/economy.rs (rune_ninja.rs에서 이동)
pub fn categories(game: Game) -> &'static [&'static str]; // PoE2에 Breach, Catalysts 추가
pub struct PriceSnapshot {
    pub league: String, pub fetched_unix_secs: u64,
    pub items: BTreeMap<String, f64>,                 // 영문 이름 → 엑잘 (그대로)
    #[serde(default)] pub divine_in_ex: Option<f64>,  // 5단계
    #[serde(default)] pub trends: BTreeMap<String, [f32; 7]>, // 5단계
}
// app/src/economy.rs
pub(crate) struct Economy { cache: EconomyCache, request: u64, loading: bool, index: PriceIndex }
// Coordinator { economy, rune_ninja, stash_ninja, .. }
```

- `MenuInput::RuneNinja*` 시세 메시지는 `Economy*`로 바꾼다.
- 리그는 `[economy] league`. 비어 있으면 `rune_ninja.league`를 한 번 가져온다(`deny_unknown_fields`라 옛 필드는 읽기 전용으로 남김).

배치 자료는 빌드 때 절대 좌표로 풀어 앱은 해석만 한다. 변환 테스트: 균열 탭 `breachstone`은 1440p에서 `(454,305)`. 같은 탭 안 중복 이름(룬2 `rune of vitality`)은 두 칸 모두 남긴다.

```rust
// datapack-build: tools/datapack/stash-ninja/poe2/(tabs.json, MIT NOTICE) → vendor/stash-ninja.json
// core/src/stash_ninja.rs
pub struct StashLayouts { tabs: Vec<TabLayout> }   // 이름 하나가 여러 탭에 있다(균열 조각 등)
pub struct TabLayout { pub id: String, pub slots: Vec<Slot>, pub buttons: Vec<TabButton> }
pub struct Slot { pub name_en: String, pub rect: RefRect }     // 1440p 절대
pub struct TabButton { pub target: String, pub rect: RefRect }
impl StashLayouts {
    pub fn parse(json: &str) -> Result<Self>;
    /// 커서가 이 이름의 칸 위에 있는 탭이 정확히 하나일 때만 Some.
    pub fn confirm(&self, name_en: &str, cursor: PhysicalPoint, client: PhysicalRect, folders: &[String]) -> Option<usize>;
}
impl TabLayout {
    pub fn panel(client: PhysicalRect) -> PhysicalRect; // 높이 × 37/60
    pub fn place(&self, r: RefRect, client: PhysicalRect, in_folder: bool) -> PhysicalRect; // 폴더면 y+47
    pub fn hit(&self, p: PhysicalPoint, client: PhysicalRect, in_folder: bool) -> Option<Hit>;
}
pub struct Profile { pub min: Option<f64>, pub max: Option<f64>, pub unit: Unit } // Exalted|Divine|Trend
```

## 열린 탭 확인

복사 글에는 탭 ID가 없고, 같은 이름이 여러 탭에 있다(`Breach Splinter`: 균열 `(364,305)`, 조각 `(113,430)`). 그래서 한국어 이름을 `items`로 영문에 맞춘 뒤, Omni를 누른 순간의 커서가 그 이름의 칸 위에 있는 탭만 고른다(`confirm`). 후보가 없거나 둘 이상이면 Stash-Ninja를 열지 않고 지금 Omni 동작으로 간다. 연 뒤에는 칸 밖 클릭·휠(탭 전환 가능), 패널 밖 커서, Esc, 포커스 잃음에 닫고 숫자키도 돌려준다. 탭 표시줄 영역 판정은 [미검증]이라 칸 밖이면 모두 닫는 보수적 규칙으로 시작한다.

## 표시 방식

- **A. 상시 패널:** Omni 길게로 열고 위 조건에 닫는다. 숫자키 1~5로 프로필(`set_acquire_digits`의 `region` = 패널). 상류 사용법에 가장 가깝다.
- **B. 누르는 동안만:** 룬 닌자 경로 재사용. 정리하는 동안 키를 계속 눌러야 한다.
- **C. 목록 패널:** 좌표가 필요 없지만 칸 위 표시를 버린다.

1단계 시험판은 B로 만든다. 좌표가 맞는지와 실제로 쓸 만한지를 먼저 보고, A로 넓힐지 정한다.

A안 컨트롤러:

```rust
pub(crate) struct StashNinjaController { layouts: Option<Arc<StashLayouts>>, state: State }
enum State { Idle, Showing { tab: usize, target: Target, profile: u8, hover: Option<Hit>,
    window: OverlayWindow<StashBadges> /* Passive */, _poll: Task<()> /* 50ms 커서 */ } }
// open, cursor, digit, prices_changed, close, digits_region
pub struct StashNinjaSettings { enabled: bool, font_size: u32, profiles: Vec<Profile>, tabs_in_folder: Vec<String> }
```

- Omni: `Decision::StashNinja(usize)`. 배치 자료의 아이템은 `Hold::Down` 동안 기다려 짧은 누름도 그만큼 늦다. 섬망 탭 감정 액체는 짧게 = 성유 창.
- 숫자키는 `DigitsOwner::StashNinja`, 영역은 패널.

## 단계

1. 시험판(중): 배치 자료 반입·변환·좌표 테스트, PoE2 화폐 탭 하나만 켜고 B 방식 배지. 시세는 기존 룬 닌자 캐시·리그를 그대로 읽는다. `owner-checks-todo.md`에 위치 확인 항목.
2. 게임 확인 뒤 A/B 결정.
3. 시세 분리(소): `Economy`, `[economy] league`, `Breach`·`Catalysts`. 동작 변화 없음.
4. 모든 탭 + 정한 방식(중): 프로필, 설정, `usage.md`.
5. 커서 상세(중): 디바인 환산, 7일 변동, 룬 하위 탭.
6. 북마크·정규식(소~중), PoE1(중).

가격 메모는 뺀다. 거래 API 속도 제한과 게임 입력란에 글을 써 넣는 동작은 따로 정한다.

## 미검증

- poe.ninja `Breach`, `Catalysts` 종류 이름(작성 환경에서 접속 불가).
- 상류 좌표가 현재 PoE2 패치와 카카오 클라이언트에 맞는지.
- 다 끝나면 이 문서를 지운다(AGENTS.md).
