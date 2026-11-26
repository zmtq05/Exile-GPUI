# Exile-GPUI Phase 6: 아이템 링크 메뉴 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 아이템 위에서 omni-key를 누르면 Exile-UI 16503판 PoE1과 같은 링크 메뉴(poedb·Wiki·Craft of Exile 등)를 한국어 클라이언트에서 띄우고, 항목을 누르면 브라우저로 연다.

**Architecture:** `datapack-build`가 게임 표에서 한국어·영어 베이스·고유 이름과 종류·방어 속성을 `game/items.json`(데이터 팩 형식 3)으로 만든다. `core`가 아이템 글 해석을 넓히고 메뉴 항목·주소를 순수 함수로 판정한다. `app`이 omni 분기를 아이템 우선으로 바꾸고 클릭을 받는 메뉴 오버레이를 띄우며, `platform`이 주소 열기와 메뉴 닫기용 입력 관찰을 맡는다.

**Tech Stack:** Rust 1.100.0(`rust-toolchain.toml`), edition 2024. GPUI는 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`. 추출기는 `tools/extract`(TypeScript, `pathofexile-dat@16.0.1`, 스키마 버전 7). 기존 workspace 의존성만 쓴다. 새 의존성은 추가하지 않는다.

**Spec:** `docs/designs/2026-11-26-phase6-context-menu.md`(이하 "설계"). 원본 기준은 `Z:/projects/Exile-UI-Korean/Exile-UI`(16503판, 읽기 전용).

## 기준선

- 2026-11-26 `main` `8bd3539`에서 `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` 모두 종료 0(에이전트 실행, Phase 6 통합 설정 점검표 기록과 같은 트리).
- 전체 빌드 전에 Z: 여유 공간을 확인한다(`target/`은 수십 GB).

## Global Constraints

- **보존:** 커밋은 실행 방식이 정한 작업 브랜치에만 하고 푸시하지 않는다. 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`, `Z:/projects/Exile-UI-Korean/`, `KakaoClient*.txt`, `docs/reviews/`, `docs/designs/2026-11-20-ui-redesign.md`, 루트의 추적되지 않는 파일(`PresentMon-x64.exe` 등). 실제 로그 원문·캐릭터명·계정·채팅을 문서·픽스처·커밋에 옮기지 않는다. 시험용 아이템 글은 직접 만든 견본이다.
- **검증 기록:** 실행하지 않은 빌드·시험·UI·IME·게임 점검은 [미검증]이다. 자동 시험, 에이전트 대조, 소유자 게임 보고를 섞지 않는다.
- **계층:** `core`는 GPUI·Win32에 의존하지 않는다. Win32는 `platform`, GPUI는 `app`.
- **GPUI 가이드 §1(그대로 옮김):**
  1. GPUI는 Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로 판단한다. crates.io의 같은 버전이나 최신 문서로 대체하지 않는다.
  2. 게임 중 오버레이는 게임 전경을 가져오지 않는다. `App::activate`·`Window::activate_window`는 `clippy.toml`이 막는다. 활성화 예외는 일반 설정 창 하나이며 `platform::window::show_settings_window`에서만 한다.
  3. 오버레이는 숨김·비포커스 `PopUp`으로 열고 처음 보이기 전에 `platform`이 `adopt`한다. 여러 창의 표시·숨김은 단일 전경 조정 작업에서 `await` 없이 차례로 적용한다.
  4. `SetWindowPos`·`ShowWindow`처럼 동기 창 메시지를 보낼 수 있는 Win32 호출은 App을 대여하지 않은 메인 스레드 구간에서만 한다. render·update·observer·`defer`·next-frame 콜백·`cx.update` 클로저 안에서는 부르지 않는다.
  5. 게임이 전경일 때의 키 입력은 OS 훅 경로로 받는다. GPUI 키맵·`track_focus`·`on_key_down`으로 옮기지 않는다.
  6. 무거운 동기 작업은 백그라운드나 작업자 스레드에서 하고, 늦게 온 결과는 요청 토큰으로 검사한 뒤 반영한다.
  7. 캡처 이미지를 바꾸거나 비울 때 `drop_image`를 부르고, 창 갱신 중이면 `Some(window)`를 넘긴다.
  8. Win32 스타일·입력·좌표는 `platform`, GPUI 창과 뷰는 `app`, UI와 무관한 데이터·판정은 `core`에 둔다.
  9. 실행하지 않은 빌드·시험·화면·IME·게임 점검은 [미검증]으로 적는다. 정적 소스 확인, 자동 시험, PoE 없는 단독 실측은 게임 증거가 아니다.
- **가이드 갱신:** `docs/gpui-guide.md` §2의 파일·심볼이나 창·입력 경로를 바꾸면 같은 변경에서 해당 행을 고친다.
- **한국어 라벨:** 아이템 글의 한국어 라벨·접두어는 데이터 팩 `ClientStrings`에서 얻는다. 소스에 한국어 라벨을 적지 않는다. 예외는 설계 §7.4의 군단 지도자 대응표(게임 표에서 못 얻을 때)뿐이다.
- **원본 충실도:** 메뉴 항목의 순서·조건·주소는 설계 §7.4 표와 그 아래 규칙을 그대로 따른다. 원본과 다르게 정한 점은 설계 §11에 적힌 것만이다.
- **문구:** 메뉴 항목 문구는 원본 영어 문구(설계 §7.4), poedb 두 항목만 `poe.db: 속성 부여`, `poe.db: 바알 속성 부여`. 실패 알림 `주소를 열지 못했습니다`.

## Review Focus

1. **품질 접두어가 붙은 일반 아이템:** 일반 희귀도 장비의 이름 줄이 `상급 <베이스>`처럼 접두어를 가진 경우. 기대: 원본(`item-checker.ahk:194,196`이 `superior`·`exceptional`·`synthesised`를 지움)처럼 접두어를 지우고 베이스를 찾는다. → Task 1이 `ClientStrings` ID를 찾고 Task 3 시험.
2. **마법 아이템에서 짧은 베이스가 긴 베이스의 부분 문자열:** 이름에 두 베이스 후보가 모두 들어 있음. 기대: 가장 긴 후보. → Task 3 시험.
3. **보관함 아이템 위의 짧은 omni:** 기대: 메뉴(또는 아무것도 안 함), Search-Strings 붙여넣기 없음. 빈 곳이면 지금처럼 Search-Strings. → Task 5 시험.
4. **아이템이 아닌 복사 글:** 게임 창이 소유한 클립보드지만 아이템 라벨이 없는 글. 기대: 화면 분기. → Task 5 시험.
5. **데이터 팩 형식 2:** `items.json`이 없는 팩. 기대: 앱이 시작하고, 종류만으로 되는 항목(종류 Wiki, 방어 접미사 없는 poedb)만 보인다. → Task 2·4 시험.

---

## 파일 구성

| 경로 | 책임 | 작업 |
| --- | --- | --- |
| `tools/extract/src/config.ts`, 설계 §8 | 추출 표 추가, 먼저 확인할 것의 결과 | 1 |
| `crates/datapack-build/src/tables.rs`, `tools/datapack/build.toml` | `items.json` 생성, `ClientStrings` ID 추가 | 2 |
| `crates/core/src/datapack/{meta.rs,load.rs,items.rs(새),mod.rs}` | 형식 3, `Items` 로드와 한국어 색인 | 2 |
| `crates/datapack-build/tests/…`, `crates/core/tests/datapack_load.rs` | 위 시험 | 2 |
| `crates/core/src/item_text.rs`, `crates/core/tests/item_text.rs` | 아이템 글 해석 확장 | 3 |
| `crates/core/src/item_menu.rs`(새), `crates/core/src/lib.rs`, `crates/core/tests/item_menu.rs`(새) | 메뉴 항목·주소·군단 판정 | 4 |
| `crates/app/src/omni.rs` 및 그 시험 | 아이템 우선 분기 | 5 |
| `crates/platform/src/instance.rs`, `crates/platform/tests/open_url.rs`(새), `crates/app/src/ui/item_menu.rs`(새), `crates/app/src/ui/mod.rs`, `crates/app/src/app.rs`, `crates/app/tests/item_menu.rs`(새), `docs/gpui-guide.md` | 주소 열기, 메뉴 창, 연결, 클립보드 | 6 |
| `crates/platform/src/hook/…`, `crates/app/src/app.rs` | 메뉴 밖 클릭·`Esc` 관찰로 닫기 | 7 |
| `docs/designs/exile-gpui.md`, `README.md`, `docs/ingame-checklist.md`, 설계 Status | 문서 반영 | 8 |

의존: 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8. 2·3·4는 `core`의 서로 다른 파일이지만 3은 2의 `DataPack` 색인을, 4는 3의 `ItemText`를 쓴다. 5~7은 `app.rs`·`omni.rs`를 나눠 쓴다.

---

### Task 1: 먼저 확인할 것과 추출 표

**Files:**
- Modify: `tools/extract/src/config.ts`(`TABLES`에 `ArmourTypes`와 고유 이름 원천 표), 필요하면 `tools/extract/src/tables.ts`
- Modify: `docs/designs/2026-11-26-phase6-context-menu.md`(§8 끝에 "확인 결과")

**Interfaces:**
- Produces: Task 2가 쓸 표와 열 이름, 한국어 고유 이름 원천(또는 없음), Task 2·3이 `build.toml`에 넣을 `ClientStrings` ID 목록과 한국어 값, 군단 지도자 대응의 원천(게임 표 또는 상수표), 한국어 이름 충돌 목록.

- [ ] **Step 1:** `build/raw/<patch>/`의 기존 추출 자료와 스키마(`tools/extract/schema/schema.min.json`)로 `ArmourTypes`(`BaseItemType`·`Armour`·`Evasion`·`EnergyShield` 등 실제 열 이름), `BaseItemTypes.ItemClassesKey`, `Words`·`UniqueStashLayout`의 열과 번역 여부를 확인한다.
- [ ] **Step 2:** 추출 목록에 표를 더하고 `tools/datapack/build.toml`의 `patch`로 추출을 돌린다. `Words`처럼 스키마상 번역 열이 없는 표의 한국어 파일을 추출기가 건너뛰면, 한국어 DAT에서 한국어 고유 이름이 실제로 나오는지 확인하고 추출기가 한국어 파일을 쓰도록 고친다. 나오지 않으면 그 사실을 기록한다(설계 §8: 이 경우 `uniques`는 비운다).
- [ ] **Step 3:** 한국어 `ClientStrings`에서 다음 라벨의 ID와 값을 찾는다: 희귀도 값(일반·마법·희귀·고유·화폐·젬), 아이템 레벨, 미확인, 품질 접두어(`Superior`·`Exceptional`·`Synthesised`에 해당), 지도 보상, 반짝이(`Foil`), 고유 속성, 최후통첩 희생·보상·희생된 화폐, 강탈 대포(`items_cannon`)에 해당하는 베이스. `Z:/projects/Exile-UI-Korean/Exile-UI/data/ko-KR/client.txt`와 대조한다.
- [ ] **Step 4:** 군단 지도자 15명의 한국어·영어 이름을 게임 표에서 얻을 수 있는지 확인한다. 없으면 상수표로 간다고 기록한다.
- [ ] **Step 5:** 설계 §7.3 규칙(한국어 이름 하나에 영어 이름이 둘 이상이면 버림, `Royale` 제외)으로 버려질 베이스·고유 이름 목록을 뽑는다.
- [ ] **Step 6:** 설계 §8 끝에 항목별 결과를 적는다(사실만, 근거 파일·열). 실제 게임 화면 확인은 [미검증].
- [ ] **Step 7:** 커밋. 추출 결과(`build/`)는 커밋하지 않는다.

```bash
git add tools/extract docs/designs/2026-11-26-phase6-context-menu.md
git commit -m "docs: 아이템 링크 메뉴의 게임 표 확인과 추출 표 추가"
```

### Task 2: 데이터 팩 형식 3과 `items.json`

**Review:** per-task — persisted format

**Files:**
- Modify: `crates/datapack-build/src/tables.rs`(행 선언, 변환, 쓰기), `tools/datapack/build.toml`(`client_strings`)
- Create: `crates/core/src/datapack/items.rs`
- Modify: `crates/core/src/datapack/{meta.rs,load.rs,mod.rs}`
- Test: `crates/datapack-build`의 기존 시험 위치, `crates/core/tests/datapack_load.rs`

**Interfaces:**
- Consumes: Task 1의 표·열·`ClientStrings` ID.
- Produces:
  - `pub const DATAPACK_FORMAT: u32 = 3;`
  - `core::datapack::items`: `#[serde(deny_unknown_fields)] pub struct Items { pub bases: BTreeMap<String, BaseEntry>, pub uniques: Vec<NameEntry> }`(키는 `BaseItemTypes.Id`), `pub struct BaseEntry { pub en: String, pub ko: String, pub class: ItemClassId, pub armour: bool, pub evasion: bool, pub energy_shield: bool }`. `Items: Default`.
  - `DataPack`에 `pub items: Items`와 다음 메서드(한국어 색인은 로드 때 한 번 만든다):
    - `pub fn base_by_ko(&self, ko: &str) -> Option<&BaseEntry>`
    - `pub fn longest_base_in(&self, name: &str) -> Option<&BaseEntry>` — `name`에 들어 있는 한국어 베이스 이름 중 가장 긴 것.
    - `pub fn unique_en(&self, ko: &str) -> Option<&str>`
  - 팩 파일 `game/items.json`(meta 파일 목록·해시 포함).

- [ ] **Step 1: 실패하는 시험을 쓴다.**
  - `datapack-build`: `items_join_class_and_defence`(견본 행: `ArmourTypes`의 방어도>0·회피>0 → `armour && evasion && !energy_shield`, `class`는 `ItemClasses.Id`), `items_skip_royale_and_empty_korean`, `items_drop_korean_name_with_two_english`(같은 한국어 이름, 다른 영어 이름 두 행 → 둘 다 없음, 경고 로그), `items_keep_same_pair_once`(한국어·영어 모두 같은 두 행 → 하나), `uniques_same_rules`.
  - `core`: `load_format3_reads_items`, `load_format2_without_items_is_empty`(형식 2 견본 팩 → `items == Items::default()`), `load_format3_missing_items_is_error`(`LoadError::Missing`), `load_rejects_format4`, `longest_base_in_prefers_longer`(베이스 `"링"`·`"가죽 링"` 견본, 이름 `"강인한 가죽 링"` → `"가죽 링"`).
- [ ] **Step 2:** `cargo test -p datapack-build` 해당 시험과 `cargo test -p exile-core --test datapack_load` → FAIL.
- [ ] **Step 3:** 구현. 방어 속성은 `ArmourTypes`의 해당 값(최솟값 열이 있으면 최솟값)이 0보다 크면 참. 고유 이름 원천이 없으면(Task 1 결과) `uniques`는 빈 배열로 쓴다. `ClientStrings` ID를 `build.toml`에 더한다. 형식 2 팩을 받는 분기는 형식 1→2 때(`gems.rs`의 색 기본값)와 같은 방식이다.
- [ ] **Step 4:** 같은 시험 PASS. `cargo build --workspace` 종료 0. 데이터 팩을 다시 만들 수 있으면 만들고 `items.json` 행 수를 보고서에 적는다(못 만들면 [미검증]).
- [ ] **Step 5:** 커밋.

```bash
git add crates/datapack-build crates/core/src/datapack crates/core/tests/datapack_load.rs tools/datapack/build.toml
git commit -m "feat(datapack): 베이스·고유 이름과 방어 속성을 담는 형식 3"
```

### Task 3: 아이템 글 해석 확장

**Files:**
- Modify: `crates/core/src/item_text.rs`
- Test: `crates/core/tests/item_text.rs`

**Interfaces:**
- Consumes: Task 2의 `DataPack::{base_by_ko, longest_base_in}`, `ClientStrings`의 새 ID.
- Produces:
  - `pub enum Rarity { Normal, Magic, Rare, Unique, Currency, Gem, Other(String) }`
  - `ItemText`에 필드 추가: `pub rarity: Rarity`(기존 `String` 대체), `pub base: Option<String>`(한국어 베이스, 설계 §7.2 규칙), `pub unidentified: bool`, `pub item_level: Option<u32>`, `pub sockets: u8`, `pub map_reward: Option<String>`(반짝이 제거), `pub unique_modifier: bool`. 기존 `class`, `name`, `gem`은 그대로. `name`에서 품질 접두어를 지운다.
  - `parse(clip, pack)` 시그니처는 그대로.

- [ ] **Step 1: 실패하는 시험을 쓴다**(견본 글은 CRLF·LF 둘 다).
  - `rare_reads_base_from_fourth_line`, `normal_uses_name_as_base`, `unidentified_uses_name_as_base`, `superior_prefix_removed_from_name`(Review Focus 1), `magic_base_longest_match`(Review Focus 2), `magic_without_known_base_has_none`.
  - `item_level_and_sockets`(`R-G-B G` 같은 소켓 줄 → 4, 반지는 0), `unidentified_flag`, `map_reward_strips_foil`, `unique_modifier_flag`.
  - `rarity_values_from_client_strings`(각 희귀도), 기존 젬 시험은 `Rarity` 타입으로 고쳐 계속 통과.
- [ ] **Step 2:** `cargo test -p exile-core --test item_text` → FAIL.
- [ ] **Step 3:** 구현. `rarity` 사용처는 `lsp` references로 모두 옮긴다.
- [ ] **Step 4:** 같은 명령 PASS, `cargo build --workspace` 종료 0.
- [ ] **Step 5:** 커밋.

```bash
git add crates/core/src/item_text.rs crates/core/tests/item_text.rs
git commit -m "feat(core): 링크 메뉴를 위한 아이템 글 해석 확장"
```

(사용처를 고쳤다면 그 파일도 경로로 더한다.)

### Task 4: 메뉴 항목과 주소

**Files:**
- Create: `crates/core/src/item_menu.rs`
- Modify: `crates/core/src/lib.rs`
- Test: `crates/core/tests/item_menu.rs`

**Interfaces:**
- Consumes: Task 3의 `ItemText`, `Rarity`; Task 2의 `DataPack` 메서드.
- Produces:
  - `pub const EQUIPMENT_CLASSES: [&str; 39]` — 설계 §7.4의 영어 종류 이름 39개, 그 순서.
  - `pub struct ItemMenu { pub entries: Vec<MenuEntry>, pub clipboard_on_open: Option<String> }`(`clipboard_on_open`은 1c의 정규식)
  - `pub struct MenuEntry { pub label: String, pub urls: Vec<String>, pub clipboard_after: Option<String> }`(`clipboard_after`는 poedb 항목의 아이템 레벨)
  - `pub fn build(item: &ItemText, clip: &str, pack: &DataPack) -> ItemMenu` — 설계 §7.4 순서. 항목이 없으면 `entries`가 빈 값.
  - `pub fn wiki_url(target: &str, base_en: Option<&str>, class_en: Option<&str>) -> String` — 설계 §7.4 Wiki 변환.
  - `pub fn poedb_url(...) -> String` — 인자는 구현자가 정하되 설계 §7.4 poedb 규칙 전부를 이 함수 하나가 맡는다.
  - `pub struct Legion { pub jewel: u8, pub conqueror: &'static str, pub seed: u32 }`, `pub fn parse_legion(clip: &str, pack: &DataPack) -> Option<Legion>` — 지도자 이름 바로 뒤 `(`가 있는 첫 줄, 그 줄의 첫 숫자열.

- [ ] **Step 1: 실패하는 시험을 쓴다.** 설계 §7.4 표의 행마다 하나 이상:
  - `rare_armour_evasion_gloves`(→ `wiki: gloves`, `poe.db: 속성 부여` 주소 `https://poedb.tw/kr/Gloves_str_dex#ModifiersCalc`, `craft of exile`, `clipboard_after == Some("84")`)
  - `body_armour_wiki_special_case`(→ `.../wiki/Body_armour`)
  - `unique_with_defence_vaal_poedb`(→ `#VaalOrbCorruptedImplicit`, 종류 Wiki 없음, 이름 Wiki는 `unique_en`이 있을 때만)
  - `unidentified_unique_no_name_wiki`
  - `runic_base_poedb_and_wiki`(장화 → `Runic_Sabatons`, Wiki `Runic_base_type#…`)
  - `special_base_uses_base_page`(`Unset Ring` → `/kr/Unset_Ring#ModifiersCalc`)
  - `jewel_class_uses_base_page`, `heist_rogue_equipment_wiki`
  - `large_cluster_entries_and_calc`(→ all·large 두 poedb, `#EnchantmentModifiers`, `cluster calc`), `medium_cluster_no_calc`
  - `oil_blight_helper`, `goddess_offering_poelab`, `sockets_chromatic`
  - `timeless_jewel_vilsol`(견본 지도자·시드 → `jewel=…&conqueror=…&seed=…&mode=seed`), `timeless_jewel_unparsable_no_entry`
  - `map_reward_wiki_only`, `ultimatum_entries_and_regex`(라벨이 팩에 없으면 일반 항목으로 간다는 시험 포함)
  - `currency_gets_no_poedb`(장비 종류 집합 밖), `format2_pack_class_only_entries`(Review Focus 5: `items` 비었을 때 종류 Wiki와 접미사 없는 poedb만)
  - `korean_name_unmapped_hides_entry`
- [ ] **Step 2:** `cargo test -p exile-core --test item_menu` → FAIL.
- [ ] **Step 3:** 구현. 원본의 대소문자 구분·무시 비교는 설계 §7.4 규칙을 따른다. 군단 지도자 대응은 Task 1 결과(게임 표 또는 상수표).
- [ ] **Step 4:** 같은 명령 PASS.
- [ ] **Step 5:** 커밋.

```bash
git add crates/core/src/item_menu.rs crates/core/src/lib.rs crates/core/tests/item_menu.rs
git commit -m "feat(core): 원본과 같은 아이템 링크 메뉴 항목과 주소"
```

### Task 5: 아이템 우선 omni 분기

**Files:**
- Modify: `crates/app/src/omni.rs`(`Decision`, `decide`/`decide_by`, `MenuEffect`, `resolve_omni`), 그 시험(기존 위치)

**Interfaces:**
- Consumes: Task 4의 `item_menu::build`, `ItemMenu`.
- Produces: `Decision::ItemMenu(ItemMenu)`, `MenuEffect::ItemMenu(ItemMenu)`. 판정 순서는 설계 §7.1.

- [ ] **Step 1: 실패하는 시험을 쓴다.**
  - `item_copy_opens_menu_without_waiting_for_capture`, `gem_long_press_still_gem_links`, `gem_short_press_opens_menu`, `item_with_no_entries_does_nothing`(화면 결과가 Search 감지여도 `Decision`은 메뉴 없음/아무것도 아님), `stash_item_short_press_never_searches`(Review Focus 3), `non_item_copy_goes_to_screen_branch`(Review Focus 4), `empty_copy_goes_to_screen_branch`, `item_long_press_in_town_no_purchase`.
  - 기존 "짧은 젬 → 화면 분기" 시험은 이 설계로 바뀐 동작이므로 지우고 위 시험으로 대신한다.
- [ ] **Step 2:** `cargo test -p exile-app` 해당 시험 → FAIL.
- [ ] **Step 3:** 구현. 젬이 아니면 누름 길이를 기다리지 않는다. 한 누름의 결과는 하나.
- [ ] **Step 4:** 같은 시험 PASS, `cargo clippy -p exile-app --all-targets -- -D warnings` 종료 0. `app.rs`의 `MenuEffect::ItemMenu` 처리는 이 작업에서 로그만 남긴다(Task 6이 창을 연다).
- [ ] **Step 5:** 커밋.

```bash
git add crates/app/src/omni.rs
git commit -m "feat(app): 아이템 위 omni는 아이템 처리만"
```

### Task 6: 메뉴 창, 주소 열기, 아이템 레벨

**Files:**
- Modify: `crates/platform/src/instance.rs`
- Create: `crates/platform/tests/open_url.rs`, `crates/app/src/ui/item_menu.rs`, `crates/app/tests/item_menu.rs`
- Modify: `crates/app/src/ui/mod.rs`, `crates/app/src/app.rs`, `docs/gpui-guide.md`

**Interfaces:**
- Consumes: Task 5의 `MenuEffect::ItemMenu`, Task 4의 `ItemMenu`/`MenuEntry`.
- Produces:
  - `platform::instance::open_url(url: &str) -> Result<(), String>` — `https://`로 시작하지 않으면 `Err`, 아니면 `ShellExecuteW("open", …, SW_SHOWNORMAL)`, 반환값 32 이하는 `Err`.
  - `app::ui::item_menu::ItemMenuWindow` — `Interactive` 오버레이, 항목 클릭 시 `ItemMenuEvent::Picked(usize)`.
  - `app.rs`: 메뉴 열기(커서 오른쪽 아래, 클라이언트 오른쪽·아래 경계 안), 항목 → `open_url`(URL마다), 성공 뒤 `clipboard_after`를 `set_private_text`로(복원 없음), 실패 → 짧은 알림 `주소를 열지 못했습니다`. `clipboard_on_open`은 메뉴를 열 때 같은 방식. 닫기: 항목 누름, 다음 omni(닫고 그 누름을 평소처럼 처리), 전경 상실, 연결 해제.

- [ ] **Step 1: 실패하는 시험을 쓴다.**
  - `platform/tests/open_url.rs`: `rejects_non_https`(`"http://x"`, `"file:///C:/"`, `""` → `Err`). 실제 브라우저를 여는 시험은 두지 않는다.
  - `app/tests/item_menu.rs`(기존 `TestAppContext` 도우미): `renders_entries_in_order`, `click_emits_picked_index`.
  - `app.rs` 단위 시험(기존 젬 창·`SettingsDoor` 시험 옆): `next_omni_closes_menu_and_processes_press`, `foreground_loss_closes_menu`, `menu_placement_clamped_to_client`(배치 계산 함수).
- [ ] **Step 2:** `cargo test -p exile-platform --test open_url`, `cargo test -p exile-app --test item_menu`, `cargo test -p exile-app --lib` → FAIL.
- [ ] **Step 3:** 구현. 창은 숨김·비포커스로 열고 `platform`이 채택한 뒤 전경 조정 작업에서 보인다(가이드 §1 규칙 3·4). `open_url`은 App을 대여하지 않은 구간에서 부른다. 클릭 처리는 검색 메뉴처럼 전경 세대를 확인한다.
- [ ] **Step 4:** 같은 시험 PASS, `cargo build --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` 종료 0.
- [ ] **Step 5:** `docs/gpui-guide.md` §2의 해당 행(창 생성·표시, 게임 전경의 검색·붙여넣기)에 `ui/item_menu.rs`: `ItemMenuWindow`, `platform/instance.rs`: `open_url`, `omni.rs`: `Decision::ItemMenu`를 더한다.
- [ ] **Step 6:** 커밋.

```bash
git add crates/platform/src/instance.rs crates/platform/tests/open_url.rs crates/app/src/ui/item_menu.rs crates/app/src/ui/mod.rs crates/app/src/app.rs crates/app/tests/item_menu.rs docs/gpui-guide.md
git commit -m "feat(app): 아이템 링크 메뉴 창과 브라우저 열기"
```

### Task 7: 메뉴 밖 클릭과 `Esc`로 닫기

**Review:** per-task — concurrency

**Files:**
- Modify: `crates/platform/src/hook/` 아래 해당 파일(마우스·키 훅, 이벤트 정의), `crates/app/src/app.rs`
- Test: `crates/platform`의 훅 시험 위치, `crates/app/src/app.rs` 단위 시험

**Interfaces:**
- Consumes: Task 6의 메뉴 열림 상태.
- Produces: 메뉴가 열려 있는 동안만 훅이 왼쪽 버튼 누름(메뉴 창 사각형 밖)과 수정키 없는 `Esc` 누름을 **가로채지 않고** 알리는 이벤트. 이름과 모양은 기존 `HookEvent`를 따라 구현자가 정한다. 앱은 이 이벤트로 메뉴를 닫는다.

- [ ] **Step 1:** 기존 훅이 왼쪽 클릭·`Esc`를 이미 알리는지 읽는다. 알리면 새 이벤트를 만들지 않고 그것을 쓴다.
- [ ] **Step 2: 실패하는 시험을 쓴다.** `outside_click_closes_menu`, `click_inside_menu_does_not_close`, `escape_closes_menu_and_passes_to_game`(훅 판정이 통과를 반환), `no_events_when_menu_closed`(관찰 켜기·끄기), 훅 쪽 판정 함수 단위 시험.
- [ ] **Step 3:** 구현. 훅 콜백 안에서는 판정만 하고 무거운 일은 하지 않는다. 관찰 켜기·끄기는 기존 원자 값 방식(`set_omni_profile`과 같은)으로 한다. 메뉴 사각형은 물리 좌표로 훅에 넘긴다.
- [ ] **Step 4:** 시험 PASS, `cargo clippy --workspace --all-targets -- -D warnings` 종료 0. 가이드 §2의 게임 입력 행을 고친다.
- [ ] **Step 5:** 커밋.

```bash
git add crates/platform/src/hook crates/app/src/app.rs docs/gpui-guide.md
git commit -m "feat: 메뉴 밖 클릭과 Esc로 아이템 메뉴 닫기"
```

### Task 8: 문서와 점검표

**Files:**
- Modify: `docs/designs/exile-gpui.md`, `README.md`, `docs/ingame-checklist.md`, `docs/designs/2026-11-26-phase6-context-menu.md`(Status 줄)

- [ ] **Step 1:** `exile-gpui.md`: 문제 정의 3의 원인을 설계 §1.1로 고치고, §7.1 Phase 5 행의 짧은 젬 누름 서술과 Phase 6 행, §7.4의 두 번째 Ctrl+C 서술, §13 Phase 6 행, 위험 R10, 진행 순서에 설계 링크를 단다. 데이터 팩 형식 3과 `items.json`을 데이터 팩 절에 적는다. 절 번호는 다시 매기지 않는다.
- [ ] **Step 2:** `README.md`: omni-key 설명에 아이템 위 링크 메뉴, Search-Strings는 빈 곳에서 누른다는 점, 데이터 팩 형식 3.
- [ ] **Step 3:** `docs/ingame-checklist.md`에 `## Phase 6: 아이템 링크 메뉴` 절을 Phase 6 통합 설정 절 뒤에 둔다. 준비·환경 표·자동 검사 표(명령 4개, 검사 커밋 SHA, 종료 코드, 실패 시험 — 모든 결과 칸 [미검증], 실행은 컨트롤러가 마지막에)·소유자 점검 표(설계 §9 항목, 결과 [미검증]).
- [ ] **Step 4:** 설계 Status를 `구현 반영, 소유자 점검 [미검증]`으로 바꾼다.
- [ ] **Step 5:** 커밋.

```bash
git add docs/designs/exile-gpui.md README.md docs/ingame-checklist.md docs/designs/2026-11-26-phase6-context-menu.md
git commit -m "docs: 아이템 링크 메뉴 반영과 점검표"
```
