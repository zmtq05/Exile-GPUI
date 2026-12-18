# Stash-Ninja 설계 (2026-12-19)

Exile-UI `modules/stash-ninja.ahk`(커밋 `1562a81`)를 옮기는 설계다. 구현 전이며, 표시 방식(아래 "표시 방식 비교")은 소유자 결정을 기다린다.

## 상류 기능 요약

- **칸별 시세:** 보관함 전용 탭(화폐, 룬, 영혼핵, 우상, 정수, 균열, 섬망, 의식, 탐험, 심연, 조각)을 열고 그 탭의 쌓이는 아이템 위에서 Omni 키를 150ms 누르면, 탭 화면 위에 칸마다 poe.ninja 가격 배지를 그린다. 칸 좌표는 `data/global/[stash-ninja] tabs 2.json`(1440p 기준, `0`은 "앞 칸 + 칸 크기 + 간격")과 `vars.stash.tabs`에 하드코딩한 탭별 칸 크기·간격으로 정한다.
- **프로필 1~5:** 가격 하한·상한·단위(카오스·엑잘·디바인·7일 변동률) 조합 5개. 숫자키 1~5로 바꾸고, 범위 밖 칸은 숨긴다.
- **마우스 위치:** 커서가 칸 위에 있으면 세 단위 가격과 7일 변동 막대를 띄운다. 룬 탭은 하위 탭 버튼(룬1·룬2·영혼핵·우상)을 클릭하면 배지를 바꾼다. 커서가 보관함 패널 오른쪽(클라이언트 높이 × 37/60)을 벗어나면 닫는다.
- **북마크:** Space/LAlt로 칸에 수량을 더하고 빼서 합계를 내고, 북마크 이름으로 보관함 검색 정규식을 만든다.
- **가격 메모:** 칸을 클릭하면 공식 거래소 교환 API로 매물 분포를 받아 묶음 가격을 고르고, `~price` 메모를 클립보드로 게임에 붙여넣는다. 속도 제한을 직접 관리한다.

## 앱에서 닿는 곳

- **시세:** `crates/app/src/rune_ninja/economy.rs`가 poe.ninja PoE2 교환 개요 12종을 받아 `PriceSnapshot`(영문 이름 → 엑잘 가격)으로 저장하고(60분 캐시, 실패 후 10분 대기), `core::rune_ninja::PriceIndex`가 한국어 이름도 찾는다. 다만 캐시·요청 번호·로딩 표시·색인이 `RuneNinjaController`의 공개 필드이고, 리그 설정도 `RuneNinjaSettings.league`에 있다. 상류 균열 탭이 쓰는 `Breach`, `Catalysts` 종류는 목록에 없다.
- **Omni:** `omni/press.rs::decide_by`가 복사 글을 해석해 젬 → 성유·감정 → 지도 → 아이템 메뉴 순으로 고른다. 길게 누르기는 `Hold::Long`(설정 `omni_long_press_ms`)과 `WaitForGemHold`로 이미 구분한다.
- **숫자키:** 훅의 `set_acquire_digits(count, generation, region)`이 커서가 `region` 안에 있을 때만 숫자키를 가로챈다. 소유권은 `coordinator/overlays.rs::digits_owner`가 정한다.
- **창:** `WindowMode::Passive`(클릭 통과) 오버레이와 `mouse_pos::cursor_physical()`이 있다.
- **상류 자료 반입:** 성유·힌트처럼 고정 커밋 + MIT 고지(`tools/datapack/<기능>/`)로 데이터 팩 `vendor/`에 싣는다.

## 구조: 시세를 한 곳으로 빼기 (확정 제안)

두 기능이 같은 시세를 쓰므로 소유자를 하나로 둔다. 다른 안(룬 닌자 컨트롤러 안에 칸 오버레이를 같이 넣기, 두 오버레이를 감싸는 공용 "시세 오버레이" 추상)은 각각 결합이 커지거나 룬 행과 격자 칸의 모양이 달라 버린다.

```rust
// crates/core/src/economy.rs  (rune_ninja.rs에서 이동)
pub fn categories(game: Game) -> &'static [&'static str]; // PoE2에 "Breach", "Catalysts" 추가 [미검증: 실제 API 응답]
pub struct PriceSnapshot {
    pub league: String,
    pub fetched_unix_secs: u64,
    pub items: BTreeMap<String, f64>,               // 영문 이름 → 엑잘. 룬 닌자 코드 그대로
    #[serde(default)] pub divine_in_ex: Option<f64>, // 2단계
    #[serde(default)] pub trends: BTreeMap<String, [f32; 7]>, // 2단계
}
pub struct PriceIndex; // 그대로. lookup(name) -> Option<f64>

// crates/app/src/economy.rs  (rune_ninja/economy.rs에서 이동)
pub(crate) struct Economy {
    cache: EconomyCache, // 디스크 캐시·대기 규칙 그대로
    request: u64,
    loading: bool,
    index: PriceIndex,
}
impl Economy {
    pub fn index(&self) -> &PriceIndex;
    pub fn refresh(&mut self, league: &str, tx: &Sender<MenuInput>, cx: &AsyncApp, notify: bool) -> bool;
    pub fn accept(&mut self, id: u64, result: Result<PriceSnapshot, String>, pack: &DataPack) -> bool;
}
// Coordinator { economy: Economy, rune_ninja: RuneNinjaController, stash_ninja: StashNinjaController, .. }
```

- `MenuInput::RuneNinja{Disk,LeaguesLoaded,PricesLoaded}`은 `Economy*`로 이름을 바꾸고, 갱신이 끝나면 두 컨트롤러에 다시 그리라고 알린다.
- 리그 설정은 `[economy] league`로 옮기고, 비어 있으면 예전 `rune_ninja.league` 값을 한 번 가져온다. `deny_unknown_fields` 때문에 `rune_ninja.league`는 읽기 전용 호환 필드로 남긴다.
- 이 단계는 동작 변화가 없는 이동이라 첫 PR로 따로 낸다.

## 칸 배치 자료

상류 JSON의 상대 좌표와 AHK 하드코딩 표를 빌드 때 한 번 풀어서, 앱은 절대 좌표만 읽는다.

```rust
// crates/datapack-build/src/stash_layouts.rs
// 입력: tools/datapack/stash-ninja/poe2/tabs.json + NOTICE(MIT, 커밋 고정)
// 탭별 칸 크기 분모·간격은 stash-ninja.ahk 74행(PoE2 `vars.stash.tabs`) 표를 상수로 옮기고 행 번호를 주석으로 남긴다.
// 출력: vendor/stash-ninja.json

// crates/core/src/stash_ninja.rs
pub const VENDOR_PATH: &str = "vendor/stash-ninja.json";
pub struct StashLayouts { tabs: Vec<TabLayout> }
pub struct TabLayout {
    pub id: String,             // "currency1", "runes1" …
    pub slots: Vec<Slot>,
    pub buttons: Vec<TabButton>, // 룬 하위 탭만
}
pub struct Slot { pub name_en: String, pub rect: RefRect }     // 1440p 기준 절대 좌표
pub struct TabButton { pub target: String, pub rect: RefRect }
pub struct RefRect { pub x: u16, pub y: u16, pub w: u16, pub h: u16 }

impl StashLayouts {
    pub fn parse(json: &str) -> Result<Self, Error>; // 빌드·로드 양쪽에서 같은 검증
    pub fn tab_of(&self, name_en: &str) -> Option<usize>;
}
impl TabLayout {
    pub fn panel(client: PhysicalRect) -> PhysicalRect;   // 높이 × 37/60
    pub fn place(&self, r: RefRect, client: PhysicalRect, in_folder: bool) -> PhysicalRect; // 폴더면 y + 47
    pub fn hit(&self, p: PhysicalPoint, client: PhysicalRect, in_folder: bool) -> Option<Hit>;
}
pub enum Hit { Slot(usize), Button(usize) }

pub struct Profile { pub min: Option<f64>, pub max: Option<f64>, pub unit: Unit }
pub enum Unit { Exalted, Divine, Trend }
pub fn shown(profile: &Profile, ex: Option<f64>, divine_in_ex: Option<f64>, trend: Option<f32>) -> bool;
```

- 한국어 클라이언트는 복사 글의 한국어 이름을 데이터 팩 `items`로 영문 이름에 맞춘 뒤 `tab_of`로 탭을 찾는다(`PriceIndex`가 쓰는 대응과 같은 자료).
- 좌표·크기 계산은 `core`의 순수 함수라 해상도별 표 테스트로 묶는다. 상류 좌표가 현재 PoE2 패치와 카카오 클라이언트에 맞는지는 [미검증]이며 게임 안 확인이 필요하다.

## 표시 방식 비교 (결정 필요)

| | A. 상시 패널 (추천) | B. 누르는 동안만 | C. 목록 패널 |
|---|---|---|---|
| 여는 법 | 탭 아이템 위에서 Omni 길게 | 같음 | 같음 |
| 닫는 법 | 커서가 패널 밖, Esc, 게임 포커스 잃음 | Omni를 놓으면 | 닫기 버튼, Esc |
| 칸 좌표 | 필요 | 필요 | 필요 없음 |
| 프로필 1~5 | 숫자키(패널 안에서만) | 설정에서 하나만 | 정렬·필터 칸 |
| 마우스 위치 상세 | 2단계에 추가 가능 | 불가 | 행 선택으로 대체 |
| 새 플랫폼 작업 | 커서 폴링, 숫자키 소유자 하나 | 없음(룬 닌자 경로 재사용) | 상호작용 창 |
| 약점 | 닫힘 조건 설계 | 아이템을 옮기며 보기 어렵다 | 보관함과 눈이 따로 논다 |

추천은 A다. 상류 사용 방식(보관함을 열어 둔 채 정리)에 맞고, 숫자키 가로채기와 커서 좌표가 이미 있어 새로 만들 플랫폼 코드가 적다. B는 가장 작지만 정리하는 동안 키를 계속 눌러야 한다. C는 좌표 위험이 없지만 상류 기능의 핵심(칸 위 표시)을 버린다.

### A안 컨트롤러

```rust
// crates/app/src/stash_ninja/mod.rs
pub(crate) struct StashNinjaController {
    layouts: Option<Arc<StashLayouts>>,   // 데이터 팩을 바꿀 때 다시 읽는다
    state: State,
}
enum State {
    Idle,
    Showing {
        tab: usize,
        target: Target,                    // 세대·클라이언트 사각형·배율·pid (룬 닌자 Target 재사용)
        profile: u8,
        hover: Option<Hit>,
        window: OverlayWindow<StashBadges>, // Passive, 패널 사각형 크기
        _poll: Task<()>,                   // 50ms 커서 폴링, 포그라운드 executor
    },
}
impl StashNinjaController {
    pub fn open(&mut self, tab: usize, target: Target, economy: &Economy, settings: &StashNinjaSettings, cx: &mut AsyncApp);
    pub fn cursor(&mut self, p: Option<PhysicalPoint>, cx: &mut AsyncApp); // 패널 밖이면 close
    pub fn digit(&mut self, n: u8, cx: &mut AsyncApp);
    pub fn prices_changed(&mut self, economy: &Economy, cx: &mut AsyncApp);
    pub fn close(&mut self, cx: &mut AsyncApp);
    pub fn digits_region(&self) -> Option<(u8, PhysicalRect)>; // digits_owner가 읽는다
}

// crates/core/src/settings/mod.rs
pub struct StashNinjaSettings {
    pub enabled: bool,
    pub font_size: u32,
    pub profiles: Vec<Profile>,     // 최대 5, 기본값은 상류 PoE2 dLimits
    pub tabs_in_folder: Vec<String>,
}
```

- **Omni:** `Decision::StashNinja(usize)`를 더한다. 이름이 배치 자료에 있는 쌓이는 아이템이면 `Hold::Down` 동안 `WaitForGemHold`처럼 기다리고, `Hold::Long`이면 Stash-Ninja, 짧으면 지금처럼 아이템 메뉴로 간다. 그래서 이런 아이템은 짧은 누름도 길게 누르기 판정 시간만큼 늦게 열린다. 섬망 탭의 감정 액체(Liquid …)는 지금 짧게 눌러도 성유 창이 열리므로, 짧게 = 성유, 길게 = Stash-Ninja로 나눈다.
- **숫자키:** `DigitsOwner::StashNinja`를 더하고 `region`을 패널 사각형으로 준다. 패널 밖에서는 게임이 숫자키를 그대로 받는다.
- **AGENTS 규칙:** 폴링은 `GetCursorPos`만 부르고 막히는 호출을 하지 않는다. 창·task 콜백은 `WeakEntity`를 잡는다. 문구는 `copy.rs`, 색은 `theme.rs`에 둔다.

## 단계

1. **시세 분리 (소):** `Economy`로 이동, `[economy] league`, `Breach`·`Catalysts` 추가. 동작 변화 없음.
2. **칸 배치 자료 (중):** 상류 JSON 반입, 빌드 변환, `StashLayouts`와 좌표 테스트.
3. **A안 배지 오버레이 (중):** Omni 길게, 배지, 프로필 1~5, 닫힘 조건, 설정 화면, `docs/usage.md`, `docs/owner-checks-todo.md`에 게임 안 확인 항목.
4. **마우스 위치 상세 (중):** 디바인 환산, 7일 변동(`trends`), 룬 하위 탭 버튼. 버튼 클릭은 게임으로 통과시키고 커서 위치로 탭을 바꾼다.
5. **북마크·정규식 (소~중):** Space/LAlt 가로채기가 필요해 4단계 뒤에 둔다.
6. **PoE1 (중):** poe.ninja `poe1` 경로와 PoE1 배치 자료. 큰 칸(prime 등) 예외 처리가 붙는다.

가격 메모(거래소 API + `~price` 붙여넣기)는 이 설계에서 뺀다. 공식 거래 API의 속도 제한을 지켜야 하고, 앱이 게임 입력란에 글을 써 넣는 동작이라 따로 결정이 필요하다.

## 열린 질문

- 표시 방식 A/B/C.
- 가격 메모를 언젠가 넣을지.
- poe.ninja `Breach`, `Catalysts` 종류 이름은 이 설계를 쓴 환경에서 poe.ninja에 접속할 수 없어 확인하지 못했다 [미검증].
- 다 끝나면 이 문서를 지운다(AGENTS.md).
