# Stash-Ninja 설계 (2026-12-19)

Exile-UI `modules/stash-ninja.ahk`(커밋 `1562a81`) 이식. 소유자 결정(12/19): 상류와 최대한 같게 만들고 쓰면서 고친다. PoE2 먼저.

## 상류와 같게 할 것

- **열기:** 보관함 전용 탭(화폐·룬·영혼핵·우상·정수·균열·섬망·의식·탐험·심연·조각)의 베이스 없는 아이템 위에서 Omni를 150ms 누르면 그 탭 칸마다 가격 배지를 그린다. 칸 좌표는 `[stash-ninja] tabs 2.json`(1440p)과 AHK 74행 탭 표(칸 = 높이/분모, 간격). `x=0`이면 앞 x + 칸 + 간격, `y=0`이면 앞 y(118~135행). 폴더 탭은 y+47.
- **닫기:** Esc. 게임 창이 앞에 없으면 숨긴다. 커서나 클릭으로는 닫지 않는다.
- **프로필 1~5:** 하한·상한·단위(카오스·엑잘·디바인·7일 변동률). 탭마다 다섯 개, 설정하면 공통 다섯 개. PoE2 기본값 `[1,-,d] [10,-,c] [5,-,c] [10,-,e] [5,-,e]`. 오버레이가 있고 게임이 앞이면 숫자키 1~5를 가로챈다. 아래쪽에 프로필 막대와 리그.
- **커서 상세:** 칸 위면 다른 배지를 숨기고 카오스·엑잘(설정)·디바인 가격, 7일 막대와 최고·현재·최저.
- **하위 탭 버튼:** 룬1·룬2·영혼핵·우상 버튼을 누르면 그 탭 배지로 바뀐다.
- **시세:** 연 탭의 종류만 poe.ninja에서 받는다(상류 종류 표). 61분이 지났거나 리그가 바뀌면 다시 받고, 실패하면 11분 뒤에 다시 받는다.
- **설정:** 사용, 글자 크기, 엑잘 환산, 가격 기록, 공통 프로필, 배지 색(보통·북마크), 컨트롤러 좌표 보정. 열린 탭: 칸 간격 ±와 칸 번호 시험 표시, 폴더 안(묶음 단위), 북마크, 프로필 5줄.
- **북마크:** 탭마다 5묶음. Shift/Ctrl+숫자로 묶음, 칸 위 Space +1·LAlt -1, 목록과 합계, 정규식 칸을 누르면 `^(…)$` 복사.

## 상류와 다르게 할 것

- **열린 탭 확인:** 상류는 이름이 든 첫 탭을 연다. `Breach Splinter`는 균열 `(364,305)`와 조각 `(113,430)`에 다 있다. 커서가 그 이름 칸 위인 탭이 정확히 하나일 때만 열고, 아니면 기존 Omni로 간다.
- **Space·LAlt:** 북마크를 켠 탭에서만 가로챈다. 상류는 꺼져 있어도 막는다.
- **리그·캐시:** 앱에 공통 리그가 없어 `rune_ninja.league`와 리그 목록을 읽기만 한다. 시세 캐시는 `stash_ninja_prices.json`으로 따로 두어 룬 닌자의 요청 범위·완료 조건은 그대로다.
- **설정 중 오버레이:** 상류 설정 메뉴는 게임 창 묶음이라 오버레이가 남는다. 이 앱은 설정 창이 앞이면 오버레이를 접으므로, 설정의 "열린 탭"은 열렸거나 접힌 탭이고 고친 결과는 게임으로 돌아가면 보인다.
- **시험 번호:** 상류는 칸 이름순 반복 번호를 적는다. 칸이 맞는지 보기 쉽게 배치 순서로 센다.
- **탭 설정 파일:** `stash_ninja.json`(공통 프로필 사용 여부 포함)은 상류처럼 고치는 즉시 저장한다. 배지 색과 글자 크기는 앱 설정(`[stash_ninja]`)이라 적용해야 반영된다.
- **북마크 키:** Space는 상류처럼 막지만 왼쪽 Alt는 게임에도 넘긴다(수정키를 막으면 키 상태가 꼬일 수 있다). 정규식 칸 클릭은 창이 클릭을 통과시켜 게임도 받는다.
- **북마크 정규식:** 한국어 클라이언트 검색창에서 맞도록 데이터 팩의 한국어 이름을 쓰고, 없으면 영어 이름을 쓴다.
- **PoE1 시세 묶음:** 상류는 실 탭에 종류 표가 없어 조각 탭 시세가 메모리에 남을 때만 보이고, 조각 탭의 현실 조각 같은 칸은 화폐 묶음 캐시에서 읽는다. 여기서는 실 탭이 fragments 묶음을 쓰고, fragments 묶음이 Currency 종류도 함께 받는다.
- **PoE1 하위 탭 버튼:** 상류는 버튼을 그린 크기와 커서를 찾는 크기(높이/36 × 4.5)가 조각·실 탭에서 다르다. 여기서는 그린 크기로 찾는다.
- **뺀 것:** 가격 메모(`~price`)는 `1562a81`에서 `Stash_PricePicker()`를 여는 호출이 없어 상류에서도 못 쓴다. 대량 판매 프로필은 상류가 0으로 고정했다. GeForce Now용 탭 선택 단축키는 앱이 스트리밍 클라이언트를 지원하지 않는다.

## 구조

```rust
// core/data/stash-ninja/(tabs-poe2.json, MIT NOTICE)를 include_str!로 넣는다(갱신하려면 앱을 다시 배포해야 함)
// core/src/stash_ninja.rs
pub struct Layouts { tabs: Vec<Tab> }        // 원본 [x, y, name, id], 좌표 계산은 실행 때
pub struct TabSpec { pub denom: u32, pub gap_num: u32, pub gap_den: u32 } // AHK 74행, 섬망은 7/480
impl Layouts {
    pub fn place(&self, tab: usize, h: i32, gap: i32, in_folder: bool) -> Vec<Slot>;
    /// 커서가 이 이름 칸 위에 있는 탭이 하나일 때만 Some.
    pub fn pick(&self, name_en: &str, cursor: Point, h: i32, tabs: &TabSettings) -> Option<usize>;
}
pub struct Profile { pub bot: Option<f64>, pub top: Option<f64>, pub unit: Unit } // Chaos|Exalted|Divine|Trend
pub struct Price { pub units: [f64; 3], pub trend: [f64; 7] }
pub fn price_group(tab: &str) -> &str;       // breach→fragments처럼 상류 153~166행 변환
pub fn fetch_types(group: &str) -> &'static [&'static str]; // 변환한 키로 찾는다
pub fn parse_overview(json: &str) -> Result<BTreeMap<String, Price>>; // ninja id 기준
```

- 앱: `stash_ninja/`(컨트롤러, 탭별 시세 받기), `ui/stash_ninja.rs`(Passive 오버레이), Omni `Decision::StashNinja(tab)`, 숫자키는 `DigitsOwner::StashNinja`(영역 없음).
- 설정: `[stash_ninja]` 평면 키. 탭별 값(간격·폴더·북마크·프로필)은 상류 `stash-ninja.ini`처럼 상태 폴더 `stash_ninja.json`.

## 단계 (PR 하나씩)

1. 자료·core: 배치 반입, 좌표·탭 확인·프로필·시세 해석 테스트.
2. 오버레이: 열기·닫기, 배지, 숫자키, 아래 막대, 커서 상세, 하위 탭, 시세 받기, 기본 설정.
3. 열린 탭 설정: 간격·시험 표시·폴더·프로필·공통 프로필.
4. 북마크·정규식.
5. PoE1: 5a core(배치 자료, 이름 펼치기, 게임별 묶음과 칸 크기), 5b 앱 연결(옴니, 리그, 설정).

## 미검증

- poe.ninja `Breach`, `Catalysts` 종류 이름과 PoE1 종류(`Fragment`에 실이, `Currency`에 현실 조각과 촉매가 드는지). 작성 환경에서 접속 불가.
- 상류 좌표가 지금 PoE2 패치와 카카오 클라이언트에 맞는지.
- 다 끝나면 이 문서를 지운다(AGENTS.md).
