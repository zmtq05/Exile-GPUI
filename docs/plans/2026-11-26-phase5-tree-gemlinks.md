# Exile-GPUI Phase 5: 트리 도식, 젬 링크 안내, 아이템 글 해석 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** omni-key 한 번으로 Ctrl+C 복사와 화면 캡처를 함께 시작해, 젬이면 PoB 링크 묶음을, 패시브 트리 창이면 PoB 트리 스펙 사이의 유지/추가/제거 도식을 띄우고, 데이터 팩에 GGG 트리 자료를 넣어 성공 기준 6(G6)을 판정할 수 있게 한다.

**Architecture:** `core`는 트리 자료 해석·버전 대응·노드 집합·위치 계산·단계 이동, 한국어 아이템 글 해석, 젬 링크 묶음 선택을 순수 함수로 둔다. `platform`은 트리 입력 모드(키·마우스 버튼 막기, 모드 종료)와 Ctrl+C 복사·조건부 복원을 맡는다. `app`은 복사·캡처·짧게/길게 결과를 한 요청으로 합쳐 분기를 정하고, 클릭 통과 창 두 개(젬 링크, 트리 도식)를 연다. `datapack-build tree`가 GGG 자료를 받아 팩에 넣는다.

**Tech Stack:** Rust 1.100.0(`rust-toolchain.toml`), edition 2024. GPUI·gpui_platform·http_client·reqwest_client는 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`. 기존 workspace 의존성(`serde_json`, `ureq` 3, `windows` 0.62, `async-channel`)만 쓴다. 새 의존성은 추가하지 않는다.

**Spec:** `docs/designs/exile-gpui.md` G6, §0("Phase 5 계획 관문 유예" 포함), §2.7, §6.4, §7.1·7.2·7.4, §8, §9.2~9.4, §10.1·10.2, 파일 항목 28·30(`tree`)·31·32(Phase 5 몫)·38·42·43·51·64·71. UI는 `docs/designs/2026-11-20-ui-redesign.md`의 테마를 그대로 쓴다. GPUI 작업은 `docs/gpui-guide.md` §1과 §2의 해당 행을 따른다.

## 선행 관문과 기준선

1. **관문 유예(소유자, 2026-11-25):** UI 개편 소유자 게임 점검, 소유자 게임과 같은 패치의 완성 데이터 팩, 새 UI로 하는 Phase 2B 필수 6단계·Phase 3 필수 4단계는 [미검증]인 채 Phase 5를 계획·착수한다(설계 §0). 이 계획의 어떤 작업도 그 점검을 통과로 적지 않는다.
2. **알려진 시험 실패(인계 사실, 재실행 아님):** Z: 작업 트리에서 `exile-core`의 `pob_fixture` 2개·`pob_import` 2개는 `fixed_build.xml` CRLF 체크아웃으로 실패하고, `datapack-build`의 `wiki_map`은 병렬 부하에서 소켓 오류 10054로 간헐 실패한다(`docs/ingame-checklist.md` "자동 검사" 참고 문단). 숨기거나 `ignore`로 바꾸지 않는다. 이 계획의 작업이 새로 깨뜨린 시험과 구분해 적는다.
3. **디스크:** 전체 빌드 전에 Z: 여유 공간을 확인한다(`target/`은 수십 GB).
4. **외부 사실(2026-11-25 조사, 출처는 각 작업에 인용):**
   - GGG `skilltree-export` 최신 태그는 `3.30.0`(`550fb34`), `3.29.1`(`8bd138b`). 저장소에 LICENSE가 없다(Q12는 [미검증]으로 남는다. 공개 전 확인).
   - `3.30.0/data.json`: `nodes`는 십진 문자열 키 + `"root"`, 노드 필드 `skill`·`group`·`orbit`·`orbitIndex`·`out`·`in`(문자열 배열)·`ascendancyName`·`isBloodline`·`isMultipleChoiceOption`·`isAscendancyStart`·`isMastery`·`isKeystone`·`isNotable`·`classStartIndex`·`expansionJewel{size,index,proxy,parent?}`·`masteryEffects`. **`isFreeAllocate`는 3.30.0·3.29.1 모두 0건.** `groups`는 `{x,y,orbits,nodes}`, `constants.skillsPerOrbit = [1,6,16,16,40,72,72]`, `constants.orbitRadii = [0,82,162,335,493,662,846]`.
   - PoB(`5606cc6`)는 할당한 클러스터 노드를 `nodes`에 저장하며 동적 클러스터 노드 번호는 `>= 65536`이다(`PassiveSpec.lua:2055-2082`). 중첩 소켓은 원래 트리 번호를 쓴다. 그래서 도식 제외는 `id >= 65536` **또는** `expansionJewel.parent` 있음이다(Q22 답).
   - 한국어 PoE1 복사 글: `아이템 종류: ` / `아이템 희귀도: ` 라벨(Awakened PoE Trade `38db3e1` `client_strings.js`, 추출 `ClientStrings` 대조). 카카오 실클라이언트 젬 복사 원문은 [미확인]이다.
   - 고정 PoB 픽스처의 9개 Spec은 모두 `treeVersion="3_29"`이고 7~9번에 `65536` 이상 번호가 있다.

## Global Constraints

- **보존:** 커밋·푸시는 실행 방식(subagent-driven-development)이 정한 작업 브랜치 커밋만 한다. 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`, `KakaoClient*.txt`, `docs/reviews/`, 루트의 추적되지 않는 측정 CSV·도구(`PresentMon-x64.exe` 등). 실제 로그 원문·캐릭터명·계정·채팅·클립보드 본문을 문서·픽스처·로그·커밋에 넣지 않는다.
- **검증 기록:** 실행하지 않은 빌드·시험·UI·게임 점검은 [미검증]이다. 자동 시험, 에이전트 대조, 소유자 게임 보고를 섞지 않는다.
- **계층:** `core`는 GPUI·Win32·네트워크에 의존하지 않는다. Win32는 `platform`, GPUI는 `app`. 트리 자료 HTTP는 `datapack-build`만 한다(앱은 네트워크를 쓰지 않는다).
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
- **가이드 갱신:** `docs/gpui-guide.md` §2의 파일·심볼이나 창·입력 경로를 바꾸는 작업은 같은 변경에서 가이드 §2(필요하면 §4 끝에 새 레시피)를 고친다. 절 번호를 다시 매기지 않는다.
- **입력 계약:** 우리 `SendInput`에는 `INPUT_MARK = 0x45475549`. 키 한 번에 동작 한 번(Q15): omni 한 번에 Ctrl+C 최대 한 번, 붙여넣기 최대 한 번. 막은 누름의 뗌은 모드·전경이 바뀌어도 막는다.
- **좌표:** 게임 관련 좌표는 물리 픽셀. 논리 변환은 `core::geometry`만.
- **문구:** 사용자에게 보이는 문구는 아래 작업에 적힌 한국어 그대로 쓴다.

## Review Focus

1. **클립보드 손실:** 사용자가 복사해 둔 글·그림이 omni 뒤에 사라지거나 아이템 글로 바뀐 채 남는 경우. 기대: 게임이 쓴 내용이 그대로일 때만 이전 내용을 돌려놓고, 그 사이 사용자가 새로 복사했으면 건드리지 않으며, 개인정보 표시가 있는 내용은 읽지 않는다. → Task 5 시험.
2. **막힌 채 남는 키·버튼:** 오른쪽 버튼을 누른 채 Esc·Alt+Tab으로 도식이 닫히거나, Q를 누른 채 모드가 끝난 경우. 기대: 뗌까지 짝을 맞춰 막고 그 뒤 마우스 훅을 떼며, 다음 누름부터 기본 대응표다. → Task 4 시험.
3. **젬 위 누름 길이와 다른 분기의 충돌:** 젬 위에 커서를 두고 omni를 짧게 또는 길게 누름(마을 포함). 기대: 한 누름에 결과 하나. `omni_long_press_ms`(기본 200ms) 이상 누르면 젬 링크만 뜨고 구매 붙여넣기는 일어나지 않는다. 그보다 짧으면 젬 링크 없이 화면 분기(트리 창 → 검색 목록)로 간다. 젬이 아니면 누름 길이를 기다리지 않는다(마을 길게 판정은 기존대로). → Task 7 `decide` 시험.
4. **쓸 수 없는 트리 상태:** PoB 없음, `tree_selection` 전부 false 또는 길이 불일치, 팩에 없는 트리 버전, `_ruthless` 변형, 클러스터 노드만 다른 두 스펙. 기대: 알림 하나와 함께 도식을 열지 않거나(앞 넷) 클러스터를 뺀 집합을 보이며 막는 모드에 들어가지 않는다. → Task 2·Task 8 시험.
5. **아이템이 아닌 클립보드:** 영어 클라이언트 글, CRLF 줄바꿈, 채팅에서 복사된 글, 빈 글, 팩에 없는 젬 이름. 기대: `None`(화면 분기로 넘어감) 또는 젬이지만 PoB에 없으면 `PoB 링크에 없는 젬입니다` 알림. → Task 3·Task 7 시험.

---

## 파일 구성

| 경로 | 책임 | 작업 |
| --- | --- | --- |
| `crates/core/src/tree/mod.rs`, `data.rs`, `version.rs`, `layout.rs` | GGG 자료 타입·읽기, `treeVersion` 대응, 위치·경계·맞춤 | 1 |
| `crates/core/src/datapack/load.rs`, `tree_index.rs` | 인덱스 파일 경로 검사 | 1 |
| `crates/core/src/tree/sets.rs`, `stage.rs` | 유지/추가/제거, 전직 화면, 선택한 스펙 사이 이동 | 2 |
| `crates/core/src/item_text.rs`, `gem_links.rs` | 한국어 클립보드 해석, 링크 묶음 선택 | 3 |
| `crates/core/src/input/{bindings,machine}.rs`, `crates/platform/src/hook/{dispatch,thread,wheel}.rs` | 트리 대응표, omni `Pending`, 트리 모드 마우스 | 4 |
| `crates/platform/src/{send,clipboard}.rs`, `crates/app/src/paste.rs` | Ctrl+C 복사와 조건부 복원 | 5 |
| `crates/datapack-build/src/{tree,main,pack,check}.rs`, `tools/datapack/build.toml` | 트리 자료 받기·포장·검사 | 6 |
| `crates/app/src/{omni,app,capture_worker,overlay}.rs`, `crates/app/src/ui/gem_links.rs` | omni 합류·분기, 젬 링크 창 | 7 |
| `crates/app/src/{tree_cache,session}.rs`, `crates/app/src/ui/{tree_view,theme}.rs`, `app.rs`·`overlay.rs`(트리 몫) | 트리 도식 창, 자료 캐시, 단계 저장 | 8 |
| `docs/designs/exile-gpui.md`, `docs/ingame-checklist.md`, `README.md`, `docs/gpui-guide.md` | 설계 갱신과 Phase 5 점검표 | 9 |

**의존:** 1·3·4·5는 서로 독립. 2·6은 1 뒤. 7은 3·4·5 뒤. 8은 1·2·4·7 뒤. 9는 마지막.

---

### Task 1: core 트리 자료, 버전 대응, 위치 계산

**Files:**
- Create: `crates/core/src/tree/mod.rs`, `data.rs`, `version.rs`, `layout.rs`
- Modify: `crates/core/src/lib.rs`(`pub mod tree;`), `crates/core/src/datapack/load.rs`
- Create: `crates/core/tests/fixtures/tree/data-3.29.1.json`, `crates/core/tests/fixtures/tree/NOTES.md`
- Test: `crates/core/tests/tree_data.rs`, `tree_version.rs`, `tree_layout.rs`

**Interfaces:**
- Consumes: `datapack::tree_index::{TreeIndex, TreeIndexEntry, Orbits}`(기존, `TreeIndex`는 `#[serde(transparent)]` 맵), `DataPack { dir, tree_index: Option<TreeIndex>, orbits: Option<Orbits>, .. }`.
- Produces:
  - `tree::data::TreeData { pub nodes: BTreeMap<u32, Node>, pub groups: BTreeMap<u32, Group>, pub orbit_radii: Vec<f32>, pub skills_per_orbit: Vec<u32> }`
  - `tree::data::Node { pub id: u32, pub group: Option<u32>, pub orbit: u32, pub orbit_index: u32, pub out: Vec<u32>, pub kind: NodeKind, pub ascendancy: Option<String>, pub is_bloodline: bool, pub is_multiple_choice_option: bool, pub is_free_allocate: bool, pub is_ascendancy_start: bool, pub cluster_child: bool }`
  - `tree::data::NodeKind { ClassStart, Mastery, Keystone, Notable, Normal }`, `NodeKind::radius(self) -> f32`(200, 100, 100, 60, 40), `tree::layout::LINE_WIDTH: f32 = 10.0`
  - `tree::data::Group { pub x: f32, pub y: f32 }`
  - `TreeData::from_json(bytes: &[u8]) -> Result<TreeData, TreeDataError>`, `TreeData::load(path: &Path) -> Result<TreeData, TreeDataError>`
  - `tree::data::is_cluster(id: u32, data: &TreeData) -> bool` (`id >= 65536` 또는 `cluster_child`)
  - `tree::version::{TreeRef { pub version: String /* "3_29" */, pub tag: String, pub path: PathBuf }, TreeVersionError { Malformed(String), UnsupportedVariant(String), Missing { version: String, available: Vec<String> } }}`, `resolve(tree_version: &str, pack: &DataPack) -> Result<TreeRef, TreeVersionError>`
  - `tree::layout::{position(node: &Node, data: &TreeData, orbits: &Orbits) -> Option<(f32, f32)>, Bounds { min_x, min_y, max_x, max_y: f32 }, bounds(points: impl IntoIterator<Item = (f32, f32)>) -> Option<Bounds>, Fit { pub scale: f32, pub offset_x: f32, pub offset_y: f32 }, fit(bounds: Bounds, width: f32, height: f32, margin: f32) -> Fit}`

- [ ] **Step 1: 픽스처 만들기**

`https://raw.githubusercontent.com/grindinggear/skilltree-export/3.29.1/data.json`을 `build/tree-fixture/`(커밋하지 않음)에 받는다. 고정 PoB(`fixtures/pob/fixed_build.xml`) 9개 Spec의 `nodes`와 `masteryEffects` 노드 전부, 그 노드들의 그룹, `expansionJewel`이 있는 노드 전부와 그 그룹, `root`, `constants`(`skillsPerOrbit`, `orbitRadii`)만 남겨 `data-3.29.1.json`으로 쓴다. `out`·`in`·`groups[].nodes`는 남긴 노드 번호로만 거른다. 그 밖의 필드는 원본 그대로다. `NOTES.md`에 출처 URL·태그 커밋 `8bd138b`·자르는 규칙·남긴 노드 수·라이선스 파일 없음(Q12 [미검증])을 적는다. 자르는 데 쓴 일회성 스크립트는 저장소에 두지 않는다.

- [ ] **Step 2: 실패하는 시험 쓰기**

```rust
// tree_data.rs
#[test] fn parses_fixture_nodes_groups_constants() {
    let d = TreeData::load(&fixture("tree/data-3.29.1.json")).unwrap();
    assert_eq!(d.skills_per_orbit, vec![1, 6, 16, 16, 40, 72, 72]);
    assert_eq!(d.orbit_radii, vec![0.0, 82.0, 162.0, 335.0, 493.0, 662.0, 846.0]);
    assert!(!d.nodes.contains_key(&0));            // "root"는 노드로 넣지 않는다
    assert!(d.nodes.values().all(|n| !n.is_free_allocate)); // 3.29.1에 필드 없음 → false
}
#[test] fn cluster_rule_covers_dynamic_ids_and_expansion_parent() {
    // 픽스처에서 expansionJewel.parent가 있는 노드 하나를 골라 쓴다(NOTES.md에 번호 기록)
    assert!(is_cluster(65536, &d)); assert!(is_cluster(PARENT_CHILD_ID, &d));
    assert!(!is_cluster(OUTER_SOCKET_ID /* parent 없음 */, &d));
}
#[test] fn rejects_missing_constants_and_bad_node_key() { /* TreeDataError, 패닉 없음 */ }

// tree_version.rs  (datapack-mini에 tree/index.json을 시험 안에서 임시 폴더로 만든다)
// index = {"3_30": {"tag":"3.30.0","file":"3.30.0/data.json"}, "3_29": {"tag":"3.29.1","file":"3.29.1/data.json"}}
#[test] fn resolves_league_version() { assert_eq!(resolve("3_29", &pack).unwrap().tag, "3.29.1"); }
#[test] fn rejects_variants() {
    for v in ["3_29_ruthless", "3_25_alternate", "3_25_ruthless_alternate"] {
        assert!(matches!(resolve(v, &pack), Err(TreeVersionError::UnsupportedVariant(_))));
    }
}
#[test] fn missing_version_lists_available_newest_first() {
    let e = resolve("3_27", &pack).unwrap_err();
    assert_eq!(e.to_string(), "트리 버전 3.27이 데이터 팩에 없음(있는 버전: 3.30, 3.29)");
}
#[test] fn malformed_and_escaping_paths_are_errors() {
    assert!(matches!(resolve("abc", &pack), Err(TreeVersionError::Malformed(_))));
    // file이 "../x.json" 또는 절대 경로인 인덱스 → Missing이 아니라 Malformed
}

// tree_layout.rs  (그룹 (100, -50), orbitRadii 위 값)
#[test] fn orbit16_uses_table() { /* orbit 2, index 4 → 90° → (100+162, -50) */ }
#[test] fn orbit40_uses_table() { /* orbit 4, index 5 → 45° → (100+493·sin45°, -50−493·cos45°) */ }
#[test] fn other_orbits_divide_evenly() { /* orbit 1(6칸), index 1 → 60° */ }
#[test] fn orbit0_is_group_center_and_no_group_is_none() {}
#[test] fn fit_preserves_aspect_and_centers() {
    let f = fit(Bounds { min_x: 0.0, min_y: 0.0, max_x: 200.0, max_y: 100.0 }, 400.0, 400.0, 0.0);
    assert_eq!(f.scale, 2.0); assert_eq!(f.offset_y, 100.0);
}
```

비교는 `1e-3` 허용으로 한다. 16칸·40칸 표는 `Orbits`(팩 `orbits.json`)에서 읽는다. 시험용 `Orbits`는 설계 §2.7의 값으로 만든다.

- [ ] **Step 3: 시험이 실패하는지 확인**

Run: `cargo test -p exile-core --test tree_data --test tree_version --test tree_layout`
Expected: 컴파일 실패(`tree` 모듈 없음)

- [ ] **Step 4: 구현**

`data.rs`는 `serde_json`으로 필요한 필드만 읽는다(모르는 필드 무시). `kind`는 `classStartIndex` 있음 → `ClassStart`, `isMastery` → `Mastery`, `isKeystone` → `Keystone`, `isNotable` → `Notable`, 그 밖 `Normal` 순으로 정한다. `cluster_child`는 `expansionJewel.parent` 존재 여부다. `version.rs`는 `^(\d+)_(\d+)(_ruthless)?(_alternate)?$`로 나누고 `pack.tree_index`가 없으면 `Missing { available: [] }`이다. 인덱스의 `file`은 `tree/` 기준 상대 경로이며 절대 경로·`..`·빈 값이면 `Malformed`다. `load.rs`는 같은 경로 검사를 팩을 읽을 때 해서 잘못된 인덱스를 `LoadError`로 거절한다. 각도는 위쪽에서 시계 방향, 위치는 `(gx + r·sin θ, gy − r·cos θ)`이다.

- [ ] **Step 5: 시험 통과 확인**

Run: `cargo test -p exile-core --test tree_data --test tree_version --test tree_layout --test datapack_load`
Expected: PASS

- [ ] **Step 6: 커밋** — `feat(core): GGG 트리 자료와 버전 대응, 위치 계산`

---

### Task 2: core 노드 집합과 트리 단계

**Files:**
- Create: `crates/core/src/tree/sets.rs`, `stage.rs`
- Create: `crates/core/tests/fixtures/tree/expected_sets.json`(NOTES.md에 계산 근거 추가)
- Test: `crates/core/tests/tree_sets.rs`, `tree_stage.rs`

**Interfaces:**
- Consumes: Task 1의 `TreeData`, `Node`, `is_cluster`. 기존 `pob::TreeSpec { title, tree_version, nodes: BTreeSet<u32>, mastery_effects: BTreeMap<u32, u32>, .. }`, `SlotState { tree_selection: Vec<bool>, tree_stage: u32, .. }`.
- Produces:
  - `tree::sets::TreeDiff { pub keep: BTreeSet<u32>, pub add: BTreeSet<u32>, pub remove: BTreeSet<u32>, pub missing: usize }`, `TreeDiff::all(&self) -> BTreeSet<u32>`(세 집합 합)
  - `tree::sets::diff(prev: Option<&TreeSpec>, cur: &TreeSpec, data: &TreeData) -> TreeDiff` — 본 화면
  - `tree::sets::ascendancy_views(specs: &[&TreeSpec], data: &TreeData) -> [Option<TreeDiff>; 4]` — 화면 1~4
  - `tree::sets::lab(spec: &TreeSpec, data: &TreeData) -> u32`
  - `tree::stage::{StagePair { pub prev: Option<usize>, pub cur: usize, pub position: usize, pub count: usize }, pair(tree_stage: u32, selection: &[bool]) -> Option<StagePair>, step(tree_stage: u32, selection: &[bool], forward: bool) -> Option<u32>}`

- [ ] **Step 1: 기대 집합 쓰기(에이전트 대조)**

고정 PoB의 Spec 7(문서 위치 6)과 Spec 8(위치 7)을 이전·현재로 한 본 화면 집합, 그리고 9개 Spec 전부를 넣은 전직 화면 1~4 집합을 `expected_sets.json`(`{keep, add, remove, missing, ascendancy_views: {"1": {keep, add, remove}, ...}}`, 오름차순)으로 쓴다. 대상 `diff`·`ascendancy_views` 함수로 만들지 않는다. `fixed_build.xml`과 `data-3.29.1.json`을 따로 읽는 일회성 스크립트(jq 또는 Python, 저장소에 두지 않음)로 아래 규칙을 계산하고, 사용한 규칙과 스크립트 요지·결과 개수를 `NOTES.md`에 적는다. 이 값은 **에이전트 대조**이며 소유자 확인은 Task 9 점검표 행으로 넘긴다.

규칙(설계 §9.3, 이 계획의 결정):
- 제외: `is_cluster`, `ascendancy`가 있는 노드(본 화면), 데이터에 없는 번호(`missing`으로 셈, 단 `>= 65536`은 세지 않음).
- 본 화면: keep = `P ∩ C` 중 특화 효과가 같은 것, add = `(C − P)` ∪ 양쪽에 있고 `mastery_effects` 값이 다른 특화 노드, remove = `P − C`.
- `lab(spec)` = 그 스펙의 전직 노드(`ascendancy` 있고 `!is_bloodline`, 시작 노드 포함) 수 − 시작 노드가 **아닌** 전직 노드 중 `is_multiple_choice_option || is_free_allocate`인 수, 그 값을 2로 나눈 몫. 시작 노드는 차감하지 않는다(`Exile-UI/modules/leveling tracker.ahk:2858-2864`).
- 화면 n(1~4): `lab == n`인 첫 스펙의 전직 노드 집합을 현재로, 화면 n−1의 현재(n = 1이거나 화면 n−1이 없으면 빈 집합)를 이전으로 같은 keep/add/remove 규칙. 해당 스펙이 없으면 `None`.

- [ ] **Step 2: 실패하는 시험 쓰기**

```rust
// tree_sets.rs
#[test] fn main_view_matches_expected() {   // G6 앞부분
    let d = diff(Some(&pob.specs[6]), &pob.specs[7], &data);
    assert_eq!((d.keep, d.add, d.remove, d.missing), expected.main());
}
#[test] fn ascendancy_views_match_expected() { /* 9개 스펙 전부, 1~4 */ }
#[test] fn clusters_never_drawn_or_counted_missing() {
    // 합성 Spec: nodes = {65536, 65600, PARENT_CHILD_ID, 실제 노드 하나}
    let d = diff(None, &spec, &data);
    assert_eq!(d.all(), BTreeSet::from([REAL_ID])); assert_eq!(d.missing, 0);
}
#[test] fn mastery_effect_change_is_add_not_keep() {}
#[test] fn first_spec_has_empty_prev() { /* diff(None, specs[0]) → keep·remove 비었고 add = 그려질 노드 전부 */ }
#[test] fn unknown_node_counts_missing() { /* 64000(데이터에 없음) → missing 1 */ }

// tree_stage.rs
#[test] fn pair_uses_previous_selected_spec() {
    let sel = [true, false, true, true];
    assert_eq!(pair(2, &sel), Some(StagePair { prev: Some(0), cur: 2, position: 1, count: 3 }));
}
#[test] fn unselected_stage_snaps_forward_then_back() {
    assert_eq!(pair(1, &[true, false, true]).unwrap().cur, 2);
    assert_eq!(pair(2, &[true, false, false]).unwrap().cur, 0);
}
#[test] fn none_selected_or_empty_is_none() { assert_eq!(pair(0, &[false, false]), None); assert_eq!(pair(0, &[]), None); }
#[test] fn step_skips_unselected_and_stops_at_ends() {
    let sel = [true, false, true];
    assert_eq!(step(0, &sel, true), Some(2)); assert_eq!(step(2, &sel, true), None);
    assert_eq!(step(0, &sel, false), None);
}
```

- [ ] **Step 3: 실패 확인** — Run: `cargo test -p exile-core --test tree_sets --test tree_stage` / Expected: 컴파일 실패

- [ ] **Step 4: 구현** — 위 규칙 그대로. `stage.rs`의 `tree_stage`는 PoB Spec 문서 위치이고, 선택되지 않은 위치를 가리키면 그 뒤의 첫 선택 위치, 없으면 앞의 마지막 선택 위치로 맞춘다. `position`은 선택한 스펙 중 0부터의 순번이다.

- [ ] **Step 5: 통과 확인** — Run: 위 명령 / Expected: PASS

- [ ] **Step 6: 커밋** — `feat(core): 트리 스펙 노드 집합과 단계 이동`

---

### Task 3: core 한국어 아이템 글과 젬 링크 묶음

**Files:**
- Create: `crates/core/src/item_text.rs`, `crates/core/src/gem_links.rs`
- Modify: `crates/core/src/lib.rs`, `crates/core/tests/fixtures/datapack-mini/game/names.json`(필요한 `ItemClasses`·`ClientStrings` 행과 시험 젬의 한국어 이름이 없으면 추가)
- Create: `crates/core/tests/fixtures/item_text/*.txt`(합성)
- Test: `crates/core/tests/item_text.rs`, `crates/core/tests/gem_links.rs`

**Interfaces:**
- Consumes: `DataPack.names`(`item_classes: BTreeMap<ItemClassId, NameEntry>`, `client_strings: BTreeMap<String, NameEntry>`, `gems: BTreeMap<GemId, NameEntry>`), `pack.gems`, `pob::{Pob, SkillSet, SkillGroup, PobGem}`. 실제 필드 이름은 `crates/core/src/datapack/names.rs`를 따른다.
- Produces:
  - `item_text::ItemText { pub class: ItemClassId, pub rarity: String, pub name: String, pub gem: Option<GemId> }`
  - `item_text::parse(clip: &str, pack: &DataPack) -> Option<ItemText>`
  - `item_text::GEM_CLASSES: [&str; 2] = ["Active Skill Gem", "Support Skill Gem"]`
  - `gem_links::{LinkGroup { pub set_title: String, pub label: String, pub gems: Vec<LinkGem> }, LinkGem { pub gem: Option<GemId>, pub name_spec: String, pub target: bool }, LinksError { SelectionMismatch { expected: usize, actual: usize }, NoneSelected }}`
  - `gem_links::links_for(pob: &Pob, skill_set_selection: &[bool], gem: &GemId) -> Result<Vec<LinkGroup>, LinksError>`

- [ ] **Step 1: 합성 픽스처 쓰기**

`item_text/`에 실제 게임 복사본이 아닌 합성 글을 둔다(카카오 원문은 [미확인]). `gem_active.txt`(`아이템 종류: 스킬 젬` / `아이템 희귀도: 젬` / 젬 이름 / `--------` / 이하 임의 줄), `gem_support.txt`, `gem_crlf.txt`(같은 내용 CRLF), `currency.txt`(종류 `화폐`), `english_gem.txt`(`Item Class: Skill Gems` / `Rarity: Gem`), `chat.txt`(구분선 없는 채팅 글). 이름은 `datapack-mini`에 있는 젬을 쓴다.

- [ ] **Step 2: 실패하는 시험 쓰기**

```rust
// item_text.rs
#[test] fn active_and_support_gems_resolve_to_id() {
    let t = parse(&fx("gem_active.txt"), &pack).unwrap();
    assert_eq!(t.class.as_str(), "Active Skill Gem"); assert_eq!(t.rarity, "젬");
    assert_eq!(t.gem, Some(GemId::new("<mini 젬 Id>")));
}
#[test] fn crlf_is_same_as_lf() {}
#[test] fn non_gem_item_has_no_gem() { let t = parse(&fx("currency.txt"), &pack).unwrap(); assert_eq!(t.gem, None); }
#[test] fn not_an_item_is_none() { for f in ["english_gem.txt", "chat.txt"] { assert!(parse(&fx(f), &pack).is_none()); } assert!(parse("", &pack).is_none()); }
#[test] fn unknown_gem_name_keeps_class_but_no_id() {}
#[test] fn duplicate_korean_name_prefers_obtainable_then_level_then_id() {}  // pob::gems::resolve와 같은 순서
#[test] fn missing_client_string_in_pack_is_none_not_panic() {}

// gem_links.rs  (고정 PoB 픽스처 사용)
#[test] fn returns_enabled_groups_containing_gem_in_document_order() {}
#[test] fn only_selected_sets_are_searched() {}
#[test] fn disabled_groups_and_disabled_gems_are_skipped() {}
#[test] fn identical_groups_across_sets_are_listed_once() { /* 같은 label·같은 젬 Id 순서면 첫 것만 */ }
#[test] fn target_flag_marks_queried_gem() {}
#[test] fn selection_errors() {
    assert_eq!(links_for(&pob, &[true; 3], &g), Err(LinksError::SelectionMismatch { expected: 9, actual: 3 }));
    assert_eq!(links_for(&pob, &[false; 9], &g), Err(LinksError::NoneSelected));
}
```

- [ ] **Step 3: 실패 확인** — Run: `cargo test -p exile-core --test item_text --test gem_links` / Expected: 컴파일 실패

- [ ] **Step 4: 구현**

`parse`: CRLF를 LF로 보고 첫 `--------` 앞 덩어리에서 `<ClientStrings.ItemDisplayStringClass.ko>: `로 시작하는 줄과 `<ItemDisplayStringRarity.ko>: ` 줄을 찾는다. 둘 중 하나라도 없으면 `None`. 종류 이름은 `ItemClasses`의 한국어 역색인으로 맞추고 못 맞추면 `None`. `name`은 희귀도 줄 다음 줄이다. `class`가 `GEM_CLASSES`이면 `name`을 `names.gems`의 한국어 역색인으로 `GemId`에 맞춘다. 역색인은 호출마다 만들어도 된다(젬 수백 개). `links_for`는 선택된 세트를 문서 순서로 돌며 `enabled` 묶음 중 `gem`을 가진 활성 젬이 든 것을 모으고 그 묶음의 활성 젬만 넣는다. 획득 계획 제외 젬(시작 젬, Empower·Enhance·Enlighten)은 링크 안내에서 빼지 않는다(획득 계획 전용 규칙이다).

- [ ] **Step 5: 통과 확인** — Run: 위 명령, 그리고 `cargo test -p exile-core --test datapack_load` / Expected: PASS

- [ ] **Step 6: 커밋** — `feat(core): 한국어 아이템 글 해석과 젬 링크 묶음`

---

### Task 4: 트리 입력 모드와 omni 즉시 알림

**Review:** per-task — concurrency(훅 스레드의 누름·뗌 짝과 모드 전환)

**Files:**
- Modify: `crates/core/src/input/bindings.rs`, `crates/core/src/input/machine.rs`
- Modify: `crates/platform/src/hook/dispatch.rs`, `thread.rs`, `wheel.rs`
- Test: `crates/core/tests/input_bindings.rs`, platform `hook` 모듈의 기존 단위 시험 위치(`dispatch.rs`/`thread.rs`의 `#[cfg(test)]`)

**Interfaces:**
- Consumes: 기존 `build_tables(settings, resolve) -> Result<[Bindings; 3], BindingError>`, `Mode { Default, Tree, Wheel }`, `ActionKey::{TreePrev, TreeNext, TreeOverview, TreeAscendancy(u8), TreeHide, TreeClose, Omni}`, `Hotkeys.game_passive_tree`, `HookHandle::set_mode`, `HookEvent`.
- Produces:
  - `ActionPhase::Pending` — `ShortLong`로 고정된 omni 누름의 **누름 순간**에 보낸다. 같은 누름의 `Short`/`Long`이 뒤따른다. F3/F4에는 보내지 않는다.
  - Tree 대응표(기본 복제 + 아래): 수정키 없는 `Q`(스캔 0x10) → `TreePrev`, `W`(0x11) → `TreeOverview`, `E`(0x12) → `TreeNext`, `1`~`4`(0x02~0x05) → `TreeAscendancy(1..=4)`. 모두 `PressRelease`, 막음. `Esc`(0x01)와 `game_passive_tree` → `TreeClose`, `Observe`(게임에 넘김). 왼쪽·오른쪽 `Alt` → `TreeHide`, `Observe`(누름·뗌 모두 보냄). omni는 Tree 표에서 `PressRelease`·막음.
  - 충돌: 위 트리 키와 같은 스캔·수정키의 기본 항목이 있으면 `BindingError::Conflict { first: <설정 이름>, second: "tree_q" | "tree_w" | "tree_e" | "tree_1".."tree_4" }`.
  - `MouseEvent::Button { button: MouseButton, down: bool }`, `MouseButton { Right, Middle }`(기존 `MouseEvent::Wheel` 유지).
  - 모드 종료(훅 스스로, UI 응답 없이): Tree 모드에서 `TreeClose` 누름, omni 누름, 게임 전경 상실 → 모드를 `Default`로 바꾸고 `HookEvent::ModeEnded(Mode::Tree)`. 이 omni 누름은 `Action`으로 보내지 않는다(닫기만).

- [ ] **Step 1: 실패하는 시험 쓰기**

```rust
// core input_bindings.rs
#[test] fn tree_table_adds_tree_keys_only_in_tree_mode() {
    let [def, tree, wheel] = build_tables(&default_settings(), resolve).unwrap();
    assert!(def.get(0x10, 0).is_none()); assert_eq!(tree.get(0x10, 0).unwrap().action, ActionKey::TreePrev);
    assert!(wheel.get(0x10, 0).is_none());
}
#[test] fn tree_close_keys_are_observed() { /* Esc, P: consume == false, kind == Observe */ }
#[test] fn alt_is_observed_tree_hide() {}
#[test] fn hotkey_on_tree_key_conflicts() {
    // toggle_debug = "Q"
    assert_eq!(build_tables(&s, resolve).unwrap_err(), BindingError::Conflict { first: "toggle_debug", second: "tree_q" });
}
#[test] fn modified_tree_keys_are_not_bound() { /* Ctrl+Q는 기본 대응표 결과와 같다 */ }

// platform dispatch/thread 시험 (Win32 없이 Dispatcher·모드 상태로)
#[test] fn shortlong_omni_emits_pending_then_short() {}
#[test] fn shortlong_omni_emits_pending_then_long() {}
#[test] fn immediate_omni_emits_press_and_release() {}   // 젬 판정용 누름 길이를 앱이 잰다
#[test] fn guide_keys_never_emit_pending() {}
#[test] fn tree_mode_ends_on_esc_passed_to_game() { /* Esc 누름 통과, ModeEnded(Tree), 다음 Q는 게임으로 */ }
#[test] fn tree_mode_omni_closes_without_action() {}
#[test] fn tree_key_release_stays_blocked_after_mode_end() { /* Q 누름(막음) → Esc → Q 뗌도 막음 */ }
#[test] fn right_button_blocked_regardless_of_cursor_and_paired() {
    // Tree 모드: 오른쪽 누름 막음+Button{Right,down:true} → 전경 상실(모드 종료) → 오른쪽 뗌도 막음+Button{Right,down:false}
    // → 그 뒤에야 마우스 훅 해제 요청
}
#[test] fn left_button_and_wheel_pass_in_tree_mode() {}
#[test] fn middle_button_emits_button_event() {}
```

시험 이름의 `get(scan, modifiers)`는 `Bindings`의 실제 조회 함수 이름으로 바꿔 쓴다. 마우스 판정은 Win32 호출 없는 순수 상태(예: `TreeMouse` 구조체, `wheel.rs`의 `WheelGate`와 같은 자리)로 빼서 시험한다.

- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test input_bindings` 와 `cargo test -p exile-platform hook` / Expected: FAIL

- [ ] **Step 3: 구현**

`build_tables`의 `tree = default.clone()` 뒤에 위 항목을 기존 충돌 검사 삽입 함수로 넣는다. `Hotkey::parse`는 Alt 단독을 거부하므로 Alt는 `ResolvedKey`를 직접 만든다(VK_LMENU/VK_RMENU, 스캔 0x38, 오른쪽은 extended). `thread.rs`는 Wheel 모드와 같은 방식으로 Tree 모드에도 마우스 훅을 설치하고, 오른쪽·가운데 버튼 누름/뗌을 게임 전경일 때 커서 위치와 무관하게 막는다. 막은 버튼이 남아 있으면 모드가 끝나도 뗌까지 막고, 모두 떼어진 뒤 마우스 훅을 뗀다. 트리 모드에는 시간 제한과 주기 재감지가 없다(§6.4). 전경 상실 처리는 기존 Wheel 종료 경로에 Tree를 더한다.

- [ ] **Step 4: 통과 확인** — Run: 위 두 명령 / Expected: PASS

- [ ] **Step 5: 가이드 갱신** — `docs/gpui-guide.md` §2 "게임 전경의 키·…" 행에 트리 모드 대응표·마우스 버튼 이벤트·`Pending`의 위치를 더한다.

- [ ] **Step 6: 커밋** — `feat(input): 트리 도식 입력 모드와 omni 누름 즉시 알림`

---

### Task 5: Ctrl+C 복사와 조건부 복원

**Review:** per-task — destructive operation(사용자 클립보드 내용)

**Files:**
- Modify: `crates/platform/src/send.rs`, `crates/platform/src/clipboard.rs`, `crates/app/src/paste.rs`
- Test: 각 파일의 기존 `#[cfg(test)]` 위치(`paste.rs`는 기존 가짜 `PasteBackend` 시험 옆)

**Interfaces:**
- Consumes: `send::{Step, run, wait_modifiers_released}`, `clipboard::{Saved, sequence, read_text, Restore}`, `PasteWorker`, `PasteBackend`, `PasteOutcome`.
- Produces:
  - `send::copy_steps() -> Vec<Step>`: Ctrl 누름 → C 누름 → C 뗌 → `Wait(10)` → Ctrl 뗌.
  - `clipboard::restore_if_sequence(saved: &Saved, seq: u32) -> Result<Restore, ClipboardError>`: `sequence() == seq`일 때만 `saved`를 되돌린다(개인정보 `Saved`는 기존 규칙대로 비우기만).
  - `clipboard::read_text_if_public() -> Option<String>`: 개인정보 표시(§7.2 세 형식)가 있으면 읽지 않고 `None`. 기존 `read_text`가 이미 그렇다면 새 함수 대신 그것을 쓰고 이 줄을 무시한다.
  - `PasteWorker::copy(&self, id: u64, copy_wait_ms: u32)`, `PasteOutcome::Copied { id: u64, text: Option<String> }`.
  - `PasteBackend`에 복사용 메서드(`send_copy`, `sequence`, `read_text_if_public`, `restore_if_sequence`)를 더한다.

- [ ] **Step 1: 실패하는 시험 쓰기**

```rust
#[test] fn copy_steps_are_ctrl_c_without_enter() {
    assert_eq!(copy_steps(), vec![Down(VK_CONTROL), Down(VK_C), Up(VK_C), Wait(10), Up(VK_CONTROL)]);
}
// paste.rs, 가짜 백엔드
#[test] fn copy_reads_new_text_and_restores_previous() {
    // 저장(이전 글) → 번호 5 → Ctrl+C → 번호 6 → 읽기 → restore_if_sequence(6) 호출 → Copied{text:Some}
}
#[test] fn copy_without_change_does_not_restore_and_returns_none() { /* copy_wait_ms 안에 번호 그대로 */ }
#[test] fn user_copy_during_read_is_not_overwritten() { /* 읽은 뒤 번호 7 → 복원 Skipped */ }
#[test] fn private_clipboard_is_not_read() { /* read_text_if_public None → text None, 복원은 기존 규칙 */ }
#[test] fn game_not_foreground_sends_nothing() { /* 키 송신 0회, Copied{text:None} */ }
#[test] fn copy_and_paste_requests_are_serialized() { /* 같은 작업자에서 차례로 처리 */ }
#[test] fn copied_text_is_never_logged() { /* 기존 붙여넣기 로그 시험과 같은 방식 */ }
```

- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform send clipboard` 와 `cargo test -p exile-app paste` / Expected: FAIL

- [ ] **Step 3: 구현**

순서(설계 42번 "복사 계획"): 수정키 해제 대기(최대 500ms) → `Saved::capture` → `seq0 = sequence()` → 게임 전경 확인 → `copy_steps` 송신(`INPUT_MARK`) → 5ms마다 `sequence() != seq0`을 최대 `copy_wait_ms` 기다림 → 바뀌었으면 `read_text_if_public` → `seq1 = sequence()` → `restore_if_sequence(&saved, seq1)` → `Copied`. 바뀌지 않았으면 복원하지 않는다. 기존 붙여넣기 요청과 같은 상주 스레드·대기열에서 처리한다. 취소 플래그는 기존과 같다.

- [ ] **Step 4: 통과 확인** — Run: 위 명령 / Expected: PASS

- [ ] **Step 5: 커밋** — `feat(clipboard): omni용 Ctrl+C 복사와 조건부 복원`

---

### Task 6: `datapack-build tree`와 포장·검사

**Files:**
- Create: `crates/datapack-build/src/tree.rs`, `crates/datapack-build/tests/tree.rs`
- Modify: `crates/datapack-build/src/main.rs`, `pack.rs`, `check.rs`, `tools/datapack/build.toml`, `crates/datapack-build/tests/pack.rs`

**Interfaces:**
- Consumes: Task 1의 `TreeData::from_json`, `tree::version::resolve`. 기존 `config::BuildConfig { patch, tree_tags, .. }`, `http_identity::user_agent`, `staging` 경로 규칙, 시험의 `with_server` 패턴(`tests/wiki_map.rs`처럼 `include!`).
- Produces:
  - CLI `datapack-build [--patch P] tree`
  - `tree::run(build_dir: &Path, cfg: &BuildConfig) -> anyhow::Result<TreeReport>`, 시험용 `run_with(base_url: &str, staging: &Path, tags: &[String]) -> anyhow::Result<TreeReport>`, `TreeReport { pub tags: Vec<String>, pub bytes: Vec<u64> }`
  - staging 산출물: `pack-staging/<patch>/tree/<tag>/data.json`(받은 바이트 그대로), `tree/index.json`(`{"3_30": {"tag": "3.30.0", "file": "3.30.0/data.json"}, ...}`, core `TreeIndex`로 직렬화), `tree/orbits.json`(core `Orbits`, 설계 §2.7 값)
  - `pack`: staging `tree/`를 배포 폴더로 복사, `meta.tree_tags = cfg.tree_tags`, `NOTICE-GGG.txt`의 `트리 태그: <태그들, 쉼표>`와 출처 줄 `패시브 트리 자료: https://github.com/grindinggear/skilltree-export (태그별 data.json 원본 바이트)`.
  - `check`: 인덱스의 모든 파일을 `TreeData::from_json`으로 읽는다.

- [ ] **Step 1: `build.toml` 갱신** — `tree_tags = ["3.30.0", "3.29.1"]`(설계 §2.7: 현재·직전 리그 버전마다 가장 새 태그).

- [ ] **Step 2: 실패하는 시험 쓰기**

```rust
// tests/tree.rs (로컬 서버, 네트워크 없음)
#[test] fn writes_bytes_index_and_orbits() {
    // 서버가 /3.30.0/data.json, /3.29.1/data.json에 작은 유효 JSON을 준다
    // → data.json 바이트가 응답과 같다, index.json == 위 모양, orbits.json의 "16" 16개, "40" 40개(오름차순, 45·135·225·315 포함)
}
#[test] fn sends_app_user_agent() { /* 요청 헤더 User-Agent == "Exile-GPUI/<버전>" */ }
#[test] fn http_error_is_not_retried_and_leaves_no_index() { /* 404 → 요청 1회, 실패, index.json 없음 */ }
#[test] fn invalid_json_fails_before_writing_index() {}
#[test] fn tag_must_be_x_y_z() { /* "3.30" → 오류 */ }
#[test] fn duplicate_league_version_is_rejected() { /* ["3.30.0","3.30.1"] → 같은 "3_30" */ }
// tests/pack.rs 갱신
#[test] fn pack_copies_tree_and_writes_tags_to_meta_and_notice() {}
#[test] fn pack_fails_without_tree_staging() {
    // 오류 문구: "트리 자료가 없습니다: 3.30.0. `datapack-build tree`를 먼저 실행하세요"
}
#[test] fn check_rejects_broken_tree_file() {}
```

기존 `pack` 시험의 staging 준비 도우미에 작은 트리 자료를 더해 기존 시험이 계속 통과하게 한다.

- [ ] **Step 3: 실패 확인** — Run: `cargo test -p datapack-build --test tree --test pack` / Expected: FAIL

- [ ] **Step 4: 구현**

주소는 `https://raw.githubusercontent.com/grindinggear/skilltree-export/<tag>/data.json`. `ureq` Agent(리디렉션 0, 전체 시간 제한 60초), 본문 상한 32MiB, 자동 재시도 없음, 태그 사이 대기 없음. 모든 태그를 받고 `TreeData::from_json`으로 확인한 뒤 임시 폴더에서 staging `tree/`를 한 번에 바꾼다(실패하면 기존 `tree/`를 건드리지 않는다).

- [ ] **Step 5: 통과 확인** — Run: `cargo test -p datapack-build` / Expected: PASS(인계된 `wiki_map` 간헐 실패가 나오면 이름을 그대로 적고, 단독 재실행 결과를 따로 적는다)

- [ ] **Step 6: 커밋** — `feat(datapack-build): tree 명령과 트리 자료 포장`

---

### Task 7: omni 합류, 아이템 분기, 젬 링크 창

**Review:** per-task — concurrency(복사·캡처·짧게/길게 비동기 결과의 합류와 세대 검사)

**Files:**
- Modify: `crates/app/src/omni.rs`, `crates/app/src/app.rs`, `crates/app/src/capture_worker.rs`, `crates/app/src/overlay.rs`
- Create: `crates/app/src/ui/gem_links.rs`(+ `ui/mod.rs`)
- Modify: `docs/gpui-guide.md` §2
- Test: `omni.rs`·`overlay.rs`의 `#[cfg(test)]`

**Interfaces:**
- Consumes: Task 3 `item_text::parse`, `gem_links::links_for`; Task 4 `ActionPhase::Pending`; Task 5 `PasteWorker::copy`, `PasteOutcome::Copied`; 기존 `CaptureJob::Detect`, `CaptureResult::{Detected { list_id }, NoMatch, Error, ..}`, `PASSIVE_TREE_ID`, `MenuEffect`, `foreground_epoch`, `theme::{span_color, px, panel}`, `open_hidden_overlay`, `request_place`.
- Produces:
  - `omni::OmniJoin { pub id: u64, pub generation: u64, pub profile: OmniProfile, pub copy: Option<Option<String>>, pub capture: Option<CaptureResult>, pub hold: Hold }`, `omni::Hold { Down, Short, Long }`, `omni::Fallback { Search, GuideSelect }`
  - `omni::Decision { Wait, GemLinks(GemId), NotInBuild(String /* 한국어 젬 이름 */), Tree, Purchase, Search(CaptureResult), GuideSelect }`
  - `omni::decide(join: &OmniJoin, item: impl Fn(&str) -> Option<ItemText>, fallback: Fallback) -> Decision` — 순수 함수
  - `omni::hold_after(pressed_at: u32, now: u32, released: bool, long_ms: u32) -> Hold` — `Immediate` 프로필에서 앱이 누름 길이를 정하는 순수 함수(`wrapping_sub`)
  - `MenuEffect::Tree`(Task 8이 처리), `MenuEffect::GemLinks(GemId)`
  - `overlay::gem_links_rect(client: PhysicalRect, content_height: u32) -> PhysicalRect`
  - `ui::gem_links::GemLinksView`(클릭 통과), 저장 키 없음

- [ ] **Step 1: 실패하는 시험 쓰기**

```rust
// decide 순서: 복사 결과 → (젬이면 누름 길이) → 트리 창 → (ShortLong이면 짧게/길게) → 검색/가이드 선택
#[test] fn waits_until_copy_result() { /* copy: None → Wait, capture가 먼저 와도 */ }
#[test] fn gem_waits_for_hold() { /* copy=젬, hold=Down → Wait (두 프로필 모두) */ }
#[test] fn gem_long_wins_over_tree_and_purchase() { /* copy=젬, capture=Detected(passive_tree), ShortLong, hold=Long → GemLinks */ }
#[test] fn gem_short_falls_to_screen() {
    // copy=젬, hold=Short: Detected(passive_tree) → Tree; Immediate+NoMatch → Search(NoMatch); ShortLong+NoMatch → Search(NoMatch)
}
#[test] fn gem_not_in_pob_is_notice_not_fallthrough() { /* hold=Long */ }
#[test] fn non_gem_item_falls_to_screen_without_waiting_hold() { /* 화폐 글 + Detected(passive_tree) + hold=Down → Tree */ }
#[test] fn immediate_non_item_decides_without_hold() { /* Immediate, copy=None글, NoMatch, hold=Down → Search(NoMatch) */ }
#[test] fn tree_detected_beats_long_purchase() {}
#[test] fn shortlong_waits_for_short_or_long_when_not_item_or_tree() {
    // ShortLong, copy=None글, capture=NoMatch, hold=Down → Wait; Long → Purchase; Short → Search(NoMatch)
}
#[test] fn coast_fallback_opens_guide_select() { /* Fallback::GuideSelect, 아이템·트리 아님 → GuideSelect */ }
#[test] fn capture_error_is_search_error() {}
#[test] fn hold_after_boundaries() {
    assert_eq!(hold_after(1000, 1199, false, 200), Hold::Down); assert_eq!(hold_after(1000, 1200, false, 200), Hold::Long);
    assert_eq!(hold_after(1000, 1150, true, 200), Hold::Short); assert_eq!(hold_after(u32::MAX - 50, 150, false, 200), Hold::Long);
}
// overlay
#[test] fn gem_links_rect_is_centered_and_clamped() { /* 400 폭, 높이 = 내용, 클라이언트 안 */ }
```

젬 링크 여부(`GemLinks` vs `NotInBuild`)는 `decide`가 아니라 호출부가 `links_for` 결과로 정해도 된다. 그 경우 `decide`는 `Gem(GemId)` 하나를 돌려주고 위 두 시험은 호출부 순수 함수 시험으로 옮긴다.

- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app omni overlay` / Expected: FAIL

- [ ] **Step 3: 구현(omni 흐름)**

- omni `Press`(Immediate) 또는 `Pending`(ShortLong)에서: 열린 검색 목록·젬 링크 창이 있으면 **닫기만** 한다(기존 검색 목록 규칙과 같음). 아니면 누름 시각(`tick_ms()`)을 기록하고 같은 요청 번호·전경 세대로 `PasteWorker::copy(id, settings.timing.copy_wait_ms)`와 캡처 `Detect`를 **동시에** 제출한다.
- 캡처 대상: `passive_tree` 보정이 `Ready`면 맨 앞에 넣고, 그 뒤 기존 검색 목록 순서. 유효한 대상이 없으면 캡처를 보내지 않고 `capture = Some(NoMatch)`로 둔다(복사는 그대로). 기존 `passive_tree` 제외를 없앤다.
- 해안(`1_1_1`): 가이드 선택 창이 열려 있으면 닫기만, 아니면 위 흐름을 `Fallback::GuideSelect`로 돌린다(기존 즉시 토글 대신, 이 계획의 결정).
- 누름 길이: `ShortLong`은 훅의 `Short`/`Long`으로 `hold`를 정한다. `Immediate`는 omni `Release`가 오면 그 시각으로, 아니면 누름 시각 + `omni_long_press_ms`에 거는 타이머로 `hold_after`를 불러 정한다(타이머는 `decide`가 젬 때문에 `Wait`일 때만 건다). `hold`가 바뀔 때마다 `decide`를 다시 부르고, `Wait`가 아니면 요청을 끝내고 결과 하나만 실행한다. 늦게 온 결과(번호·세대 불일치)는 버린다. 전경 상실·게임 종료·슬롯 전환은 요청을 버린다.
- 젬 링크는 원본(Exile-UI `omni-key.ahk:294-296`)처럼 omni를 `omni_long_press_ms` 이상 누르고 있을 때만 연다. 짧게 누르면 젬이어도 젬 링크 없이 화면 분기로 간다(원본은 이 경우 아무것도 하지 않는다. 소유자 결정 2026-11-26).
- 보정 화면이 열려 있으면 기존대로 omni를 막고 복사도 하지 않는다.

- [ ] **Step 4: 구현(젬 링크 창)**

`GemLinksView`는 `WindowMode::Passive` 창이며 획득함 팝업처럼 `open_hidden_overlay`로 만들어 소유자가 배치·표시·제거한다. 내용: 첫 줄 대상 젬 이름(젬 색), 묶음마다 `세트 제목 · 묶음 이름` 머리줄과 젬 이름 목록(젬 색, `target`은 굵게). 묶음이 6개를 넘으면 앞 6개와 `외 N개`. 기본 크기 폭 400, 높이는 내용, 클라이언트 가운데(설계 51번), 끌기 없음. omni를 놓아도 유지하고 다음 omni 누름·전경 상실·슬롯 전환 때 닫는다. 알림 문구: PoB 없음 `PoB가 없습니다`, 세트 선택 불일치 `스킬 세트 선택이 PoB와 맞지 않습니다`, 선택 없음 `선택한 스킬 세트가 없습니다`, 묶음 없음 `PoB 링크에 없는 젬입니다: <이름>`(짧은 안내 알림).

- [ ] **Step 5: 통과 확인** — Run: `cargo test -p exile-app` / Expected: PASS

- [ ] **Step 6: 가이드 갱신** — §2에 omni 합류(`OmniJoin`/`decide`)와 `gem_links.rs` 창 행을 더한다.

- [ ] **Step 7: 커밋** — `feat(app): omni 복사·캡처 합류와 젬 링크 안내`

---

### Task 8: 트리 도식 창

**Files:**
- Create: `crates/app/src/tree_cache.rs`, `crates/app/src/ui/tree_view.rs`
- Modify: `crates/app/src/app.rs`, `crates/app/src/session.rs`, `crates/app/src/overlay.rs`, `crates/app/src/ui/theme.rs`, `crates/app/src/ui/mod.rs`, `crates/app/src/lib.rs`
- Modify: `docs/gpui-guide.md` §2(필요하면 §4 끝에 "경로 그리기" 레시피)
- Test: `overlay.rs`·`session.rs`·`tree_view.rs`의 순수 함수 시험

**Interfaces:**
- Consumes: Task 1 `TreeData`, `resolve`, `position`, `bounds`, `fit`, `NodeKind::radius`, `LINE_WIDTH`; Task 2 `diff`, `ascendancy_views`, `pair`, `step`; Task 4 트리 `Action`들, `MouseEvent::Button`, `ModeEnded(Mode::Tree)`, `HookHandle::set_mode`; Task 7 `MenuEffect::Tree`; 기존 `platform::mouse_pos`, `SaveQueue`, `AppState.window_rects`, `clamp_into`.
- Produces:
  - `tree_cache::TreeCache::get_or_load(&mut self, tref: &TreeRef, cx) -> Option<Arc<TreeData>>`(없으면 백그라운드 읽기 시작, 끝나면 요청 토큰으로 확인 후 알림)
  - `session::Session::set_tree_stage(&mut self, stage: u32) -> Result<(), UiNotice>`(쓰기 가능 검사, dirty, 저장 요청)
  - `overlay::tree_rect(client: PhysicalRect, saved: Option<PhysicalRect>) -> PhysicalRect`(기본 `min(1024, W)×min(768, H)` 가운데, 저장값 우선, `clamp_into`)
  - `tree_view::TreeScreen { Main, Overview, Ascendancy(u8) }`, `tree_view::visible_sets(screen, main: &TreeDiff, asc: &[Option<TreeDiff>; 4], prev: Option<&TreeSpec>, cur: &TreeSpec) -> Option<TreeDiff>`
  - 저장 키 `"tree"`(물리 픽셀)

- [ ] **Step 1: 실패하는 시험 쓰기**

```rust
#[test] fn tree_rect_default_is_centered_and_capped() { /* 클라이언트 3840×2160 → 1024×768 가운데; 800×600 → 800×600 */ }
#[test] fn tree_rect_saved_wins_and_is_clamped() { /* 클라이언트 밖 저장값 → 안으로 */ }
#[test] fn overview_shows_union_of_prev_and_cur() {}
#[test] fn ascendancy_screen_without_view_is_none() { /* 키를 눌러도 본 화면 유지 */ }
#[test] fn set_tree_stage_saves_and_rejects_read_only() {}
#[test] fn drag_offset_keeps_window_in_client() { /* 순수 함수: 시작 커서·시작 사각형·현재 커서 → clamp된 사각형 */ }
```

- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app` / Expected: FAIL

- [ ] **Step 3: 구현(열기·닫기)**

`MenuEffect::Tree`에서 차례로 확인하고 막히면 알림 하나만 보이고 모드에 들어가지 않는다: PoB 없음 `PoB가 없습니다` → `validate_tree_selection` 실패 `트리 선택이 PoB와 맞지 않습니다` → `pair` 없음 `선택한 트리가 없습니다` → `resolve` 오류(그 `Display` 문구) → 팩에 `orbits.json` 없음 `데이터 팩에 트리 각도 자료가 없습니다`. 자료가 캐시에 없으면 백그라운드로 읽고, 늦게 온 결과는 요청 토큰·전경 세대로 검사한다. 창을 **보인 뒤에** `set_mode(Mode::Tree)`. 열 때 검색 목록·젬 링크 창·획득함 팝업을 닫는다. `ModeEnded(Mode::Tree)`, 전경 상실, 슬롯 전환, PoB 교체에서 닫고, 앱이 닫을 때는 `set_mode(Mode::Default)`를 부른다.

- [ ] **Step 4: 구현(그리기·조작)**

`WindowMode::Passive` 창, `canvas` + `PathBuilder` + `window.paint_path`(고정 GPUI 커밋의 API를 확인해 쓴다). 노드는 `position`·`fit`으로 창 안에 놓고 반지름 `NodeKind::radius() × scale`의 원, 연결선은 양 끝이 모두 그릴 노드인 `out` 쌍의 직선(두께 `LINE_WIDTH × scale`). 색은 `theme.rs`에 더하는 `TREE_KEEP`(흰색), `TREE_ADD`(초록), `TREE_REMOVE`(빨강). 머리줄: 스펙 제목, `position+1/count`, `missing > 0`이면 `데이터에 없는 노드 N개`. 키: `W` 누르는 동안 전체, `1`~`4` 누르는 동안 전직 화면(없으면 본 화면 유지), `Alt` 누르는 동안 창 숨김, `Q`/`E`는 `step`으로 다음 선택 스펙을 정해 `set_tree_stage` 후 바로 다시 그림(끝이면 그대로). 오른쪽 버튼 누름부터 뗌까지 16ms마다 `mouse_pos`로 창을 옮기고 뗄 때 `"tree"`를 저장, 가운데 버튼은 기본 사각형으로 되돌려 저장한다. 비교 집합과 `tree_stage`는 바꾸지 않는다.

- [ ] **Step 5: 통과 확인** — Run: `cargo test -p exile-app` 와 `cargo clippy -p exile-app --all-targets -- -D warnings` / Expected: PASS

- [ ] **Step 6: 가이드 갱신** — §2에 트리 도식 창·`tree_cache`·`"tree"` 저장 행. 경로 그리기를 처음 쓰므로 §4 끝에 짧은 레시피(고정 커밋의 `PathBuilder` 시그니처 인용)를 더한다.

- [ ] **Step 7: 커밋** — `feat(app): PoB 트리 도식 창`

---

### Task 9: 문서와 Phase 5 점검표

**Files:**
- Modify: `docs/designs/exile-gpui.md`, `docs/ingame-checklist.md`, `README.md`

- [ ] **Step 1: 설계 갱신**
  - Open Questions: Q22를 답으로 옮긴다(`>= 65536` 또는 `expansionJewel.parent`, PoB `5606cc6` 근거). Q12에 "3.30.0·3.29.1 트리 저장소에 LICENSE 없음(2026-11-25 확인), 재배포 권리 [미검증]"을 더한다.
  - §2.7: 태그 예시를 `3.30.0`, `3.29.1`로, 인덱스 `file`은 `tree/` 기준 상대 경로(`3.30.0/data.json`)로.
  - §9.3: `isFreeAllocate`는 두 태그에 없어 false로 읽는다, 데이터에 없는 번호 셈에서 클러스터 번호 제외, 이전 스펙은 "선택한 스펙 중 바로 앞".
  - §7.1: UI 개편 행의 "Phase 5의 해안 … 그때 정한다"를 이 계획의 결정(해안에서도 아이템·트리 먼저, 둘 다 아니면 가이드 선택)으로, Phase 5 행에 `Pending`, 젬 링크는 `omni_long_press_ms` 이상 누를 때만(짧게는 화면 분기), 결과 하나 규칙.
  - §9.3: 전직 `lab` 계산에서 시작 노드는 차감하지 않는다(원본 `leveling tracker.ahk:2858-2864`).
  - §13 Phase 6 행 아래에 "Exile-UI와 다르게 둔 v1 동작(Phase 6 후보)" 목록: 같은 궤도 곡선 연결, 주얼 소켓을 주요 노드 크기로, 최소 선 폭, 특화 노드의 효과 번호, 보기 범위 여백, Q/E 끝 알림, 젬 링크의 세트별 보기·휠 넘기기·커서 근처 배치·끌기, PoB 트리 순서 뒤집기와 빈 트리 건너뛰기.
  - §4: 창 키 `tree`만 쓰고 `gem_links`는 저장하지 않음.
  - 파일 항목 28·30·38·42·43·51·64·71에 "구현(Phase 5)" 줄로 실제 시그니처를 적고, 진행 순서 Phase 5 행 끝내는 조건 옆에 자동 검사 결과 위치를 적는다.
- [ ] **Step 2: 점검표** — `docs/ingame-checklist.md`에 `## Phase 5: 트리 도식·젬 링크` 절(준비·환경·자동 검사·에이전트 대조·소유자 게임 점검)을 만든다. 모든 결과 칸은 [미검증]. 필수 행: G6 각 항목(150% 배율에서 끌기 위치 = `app.json` 값, 클라이언트 밖으로 안 나감, 열린 동안만 Q/W/E/1~4 막힘·닫은 뒤 다음 키부터 게임으로, Esc·P로 게임 트리와 함께 닫힘, Alt 숨김), 젬 위 omni 길게(카카오 실제 복사 글 해석, 놓아도 유지·다음 omni에 닫힘), 젬 위 짧게(젬 링크 없이 화면 분기), 마을 젬 위 길게(젬 링크만, 구매 없음), 해안 순서, 클립보드 복원(글·그림, 복원 전 새 복사), Ctrl+C와 캡처 동시 실행이 감지에 영향 없는지(§7.1 [미검증]), 트리 도식 PresentMon 평균 프레임 시간 증가 0.5ms 기준(R8). 에이전트 대조 행: `expected_sets.json` 계산 방법(소유자 확인 대기).
- [ ] **Step 3: README** — 트리 도식 보정(`passive_tree`)·키·젬 링크 사용법과 `datapack-build tree` 순서(`tables` → `assets` → `wiki` → `tree` → `pack`).
- [ ] **Step 4: 전체 검사** — Z: 여유 공간 확인 뒤 `cargo build --workspace`, `cargo test --workspace --no-fail-fast`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`. 각 종료 코드와 실패 시험 이름을 점검표 Phase 5 "자동 검사" 표에 실행한 값만 적는다.
- [ ] **Step 5: 커밋** — `docs: Phase 5 설계 갱신과 점검표`
