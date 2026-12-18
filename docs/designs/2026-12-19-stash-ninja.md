# Stash-Ninja 설계 (2026-12-19)

Exile-UI `modules/stash-ninja.ahk`(커밋 `1562a81`) 이식 설계. 구현 전이며 표시 방식은 소유자 결정을 기다린다.

## 상류 기능

- 보관함 전용 탭(화폐·룬·영혼핵·우상·정수·균열·섬망·의식·탐험·심연·조각)의 쌓이는 아이템 위에서 Omni를 길게 누르면 칸마다 poe.ninja 가격 배지를 그린다. 칸 좌표는 `[stash-ninja] tabs 2.json`(1440p, `0`은 "앞 칸 + 칸 크기 + 간격")과 AHK 74행 탭 표(칸 크기·간격).
- 프로필 1~5(하한·상한·단위), 커서 위치 상세(세 단위·7일 변동), 룬 하위 탭 버튼, 북마크·정규식, 거래 API 가격 메모(`~price` 붙여넣기).

## 구조 (제안)

시세 소유자를 하나로 둔다. 지금은 캐시·요청 번호·색인이 `RuneNinjaController` 공개 필드이고 리그는 `RuneNinjaSettings.league`다.

```rust
// core/src/economy.rs (rune_ninja.rs에서 이동)
pub fn categories(game: Game) -> &'static [&'static str]; // PoE2에 Breach, Catalysts 추가
pub struct PriceSnapshot {
    pub league: String, pub fetched_unix_secs: u64,
    pub items: BTreeMap<String, f64>,                 // 영문 이름 → 엑잘 (그대로)
    #[serde(default)] pub divine_in_ex: Option<f64>,  // 4단계
    #[serde(default)] pub trends: BTreeMap<String, [f32; 7]>, // 4단계
}
// app/src/economy.rs
pub(crate) struct Economy { cache: EconomyCache, request: u64, loading: bool, index: PriceIndex }
// Coordinator { economy, rune_ninja, stash_ninja, .. }
```

- `MenuInput::RuneNinja*` 시세 메시지는 `Economy*`로 바꾸고, 갱신되면 두 컨트롤러가 다시 그린다.
- 리그는 `[economy] league`. 비어 있으면 `rune_ninja.league`를 한 번 가져온다(`deny_unknown_fields`라 옛 필드는 읽기 전용으로 남김).

배치 자료는 빌드 때 절대 좌표로 풀어 앱은 해석만 한다.

```rust
// datapack-build: tools/datapack/stash-ninja/poe2/(tabs.json, MIT NOTICE) → vendor/stash-ninja.json
// core/src/stash_ninja.rs
pub struct StashLayouts { tabs: Vec<TabLayout> }
pub struct TabLayout { pub id: String, pub slots: Vec<Slot>, pub buttons: Vec<TabButton> }
pub struct Slot { pub name_en: String, pub rect: RefRect }     // 1440p 절대
pub struct TabButton { pub target: String, pub rect: RefRect }
impl StashLayouts { pub fn parse(json: &str) -> Result<Self>; pub fn tab_of(&self, name_en: &str) -> Option<usize>; }
impl TabLayout {
    pub fn panel(client: PhysicalRect) -> PhysicalRect; // 높이 × 37/60
    pub fn place(&self, r: RefRect, client: PhysicalRect, in_folder: bool) -> PhysicalRect; // 폴더면 y+47
    pub fn hit(&self, p: PhysicalPoint, client: PhysicalRect, in_folder: bool) -> Option<Hit>;
}
pub struct Profile { pub min: Option<f64>, pub max: Option<f64>, pub unit: Unit } // Exalted|Divine|Trend
```

한국어 이름은 데이터 팩 `items`로 영문에 맞춘 뒤 `tab_of`로 탭을 찾는다.

## 표시 방식 (결정 필요)

- **A. 상시 패널 (추천):** Omni 길게로 열고, 커서가 패널 밖·Esc·포커스 잃음이면 닫는다. 숫자키 1~5로 프로필. 상류 사용법(보관함을 연 채 정리)에 맞고, 숫자키 가로채기(`set_acquire_digits`의 `region`)와 `cursor_physical`이 이미 있다.
- **B. 누르는 동안만:** 룬 닌자 경로 재사용으로 가장 작다. 정리하는 동안 키를 계속 눌러야 한다.
- **C. 목록 패널:** 좌표가 필요 없지만 칸 위 표시라는 핵심을 버린다.

A안 컨트롤러:

```rust
pub(crate) struct StashNinjaController { layouts: Option<Arc<StashLayouts>>, state: State }
enum State { Idle, Showing { tab: usize, target: Target, profile: u8, hover: Option<Hit>,
    window: OverlayWindow<StashBadges> /* Passive */, _poll: Task<()> /* 50ms 커서 */ } }
// open, cursor, digit, prices_changed, close, digits_region
pub struct StashNinjaSettings { enabled: bool, font_size: u32, profiles: Vec<Profile>, tabs_in_folder: Vec<String> }
```

- Omni: `Decision::StashNinja(usize)`. 배치 자료에 있는 아이템은 `Hold::Down` 동안 기다리고(그래서 짧은 누름도 판정 시간만큼 늦다), 길면 Stash-Ninja, 짧으면 지금 동작. 섬망 탭의 감정 액체는 짧게 = 성유 창으로 나눈다.
- 숫자키는 `DigitsOwner::StashNinja`, 영역은 패널 사각형. 패널 밖 숫자키는 게임이 받는다.

## 단계

1. 시세 분리(소): 동작 변화 없음.
2. 배치 자료(중): 반입·변환·좌표 표 테스트.
3. A안 배지(중): Omni, 프로필, 닫힘, 설정, `usage.md`, `owner-checks-todo.md`.
4. 커서 상세(중): 디바인 환산, 7일 변동, 룬 하위 탭.
5. 북마크·정규식(소~중).
6. PoE1(중): `poe1` 경로와 배치 자료.

가격 메모는 뺀다. 거래 API 속도 제한과 게임 입력란에 글을 써 넣는 동작은 따로 정한다.

## 미검증

- poe.ninja `Breach`, `Catalysts` 종류 이름(작성 환경에서 접속 불가).
- 상류 좌표가 현재 PoE2 패치와 카카오 클라이언트에 맞는지.
- 다 끝나면 이 문서를 지운다(AGENTS.md).
