# Exile-GPUI Phase 1A: 데이터 팩과 가이드 핵심 로직 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 게임 표와 exile-leveling 경로로 데이터 팩(`dist/exile-gpui-data-3.29.3.4/`)을 만들고, 그 팩의 가이드를 진행 모델에 재생해 성공 기준 1의 오프라인 판정(`datapack-build replay`)과 성공 기준 2(a)를 Windows 없이 돌릴 수 있게 한다.

**Architecture:** `crates/core`에 데이터 팩·가이드·진행·로그 해석·재생의 타입과 순수 함수를 둔다. 새 크레이트 `crates/datapack-build`가 같은 타입으로 표 조인, 경로 변환, 검사, 재생, 포장을 한다. Node `tools/extract`는 exile-leveling 해석기를 돌려 경로 중간 JSON만 만든다. GUI는 Phase 1B 계획(`docs/plans/2026-11-09-phase1b-app.md`)이 맡는다.

**Tech Stack:** Rust 1.98.1(edition 2024), `serde`, `serde_json`, `toml` 1.2(`DeTable` 위치 정보), `sha2`, `unicode-normalization`, `regex`, `thiserror`, `clap`(derive), `zip`; Node 22+, TypeScript, `tsx`, exile-leveling `b7b2dd0` 사본.

**Spec:** `docs/designs/exile-gpui.md` §2, §3.1~3.3, §3.6, §3.8, §5, Detailed Implementation Plan 9~11, 16~21(21은 `placeholder.rs`), 23, 24, 26(`parse.rs`), 31·32(Phase 1 몫), 66, 68, 69, 72, 74~76, 80~84. Phase 0 결과: `docs/phase0-results.md`(모든 분기 "통과": GPUI `app`, §6, §2 그대로, 정규식은 영어 이름).

## Global Constraints

- 툴체인 1.98.1, `resolver = "3"`, edition 2024. `crates/core`는 `windows`와 `gpui`에 의존하지 않는다. `crates/datapack-build`도 `windows`·`gpui`에 의존하지 않는다.
- 작업 공간 `members`에 `crates/datapack-build`를 더한다(패키지 이름 `datapack-build`).
- `exile-core`의 Phase 1A 의존: `serde`, `serde_json`, `toml`, `sha2`, `unicode-normalization`, `regex`, `thiserror`, `log`(모두 `workspace = true`). `quick-xml`, `base64`, `flate2`는 Phase 4다.
- `datapack-build` 의존: `exile-core`, `clap`(features `derive`), `serde`, `serde_json`, `toml`, `sha2`, `zip`, `log`, `env_logger`, `anyhow`. `ureq`는 Phase 4(`wiki`)에 더한다.
- 패치 `3.29.3.4`. exile-leveling 커밋 `b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba`(MIT). 트리 태그 `["3.29.1", "3.28.0"]`.
- 경로는 저장소 루트 기준: 원본 표 `build/raw/<patch>/tables/{English,Korean}/<표>.json`과 `build/raw/<patch>/extract-meta.json`(P0-4에서 이미 만듦, git 밖), 경로 중간 JSON `build/routes/act-N.json`, 가공 산출물 `build/pack-staging/<patch>/`, 변환 결과 `tools/datapack/converted/act-N.toml`(git에 넣음), 가이드 원본 `guide/act-N.toml`, 배포 폴더 `dist/exile-gpui-data-<patch>/`와 `dist/exile-gpui-data-<patch>.zip`(git 밖).
- 데이터 팩 JSON은 키 순서가 정해진 `BTreeMap`으로 쓰고 `serde_json::to_string_pretty` 뒤 줄바꿈 하나로 끝낸다. 같은 입력이면 바이트 단위로 같은 파일이 나온다.
- 저장은 `Id`로 한다. 행 번호(`_index`)는 한 추출 안의 조인에만 쓴다(설계 §2.2).
- 확인용 값: `화염구`, `아이템 종류`, `라이온아이 초소`.
- 시험 픽스처의 게임 이름·`Id`는 `build/raw/3.29.3.4/`의 실제 값에서 잘라 쓴다. 실제 카카오 로그 원문은 저장소에 넣지 않는다. 익명화한 로그만 넣는다(설계 §5).
- Node 명령은 이 PC의 `bash`에서 `npm.cmd`/`npx.cmd`로 부른다.

## 설계와 다르게 정한 것(승인 대상)

1. **앞으로 찾기의 `lookahead_steps`는 단계 수가 아니라 "지역 구간" 수로 센다.** 경로 원문 708줄 중 477줄이 앞 줄의 지역을 이어받으므로(설계 §3.6), 같은 지역 단계가 3개 넘게 이어지면 단계 수로 센 앞으로 찾기가 다음 지역을 놓치고, 가이드대로 가는 재생도 실패한다. 정의: `V`에서 `max` 뒤 단계들을 차례로 보며, 바로 앞 단계와 `target_area`가 다를 때마다 구간 번호를 1 올린다. `max`와 같은 구간(구간 0)은 찾지 않고, 구간 1부터 `lookahead_steps`까지 안에서 `target_area == X`인 첫 단계를 찾는다. 마을 규칙의 "`max` 바로 다음 한 단계"는 "구간 1의 첫 단계"로 읽는다. Task 6이 시험으로 고정한다.
2. **진행 알림에 `Relocated`를 더한다.** 설계 §3.8 마지막 줄(저장된 `Id`가 없으면 그 막의 첫 단계로 옮기고 알린다)을 표현할 알림 종류가 23번 목록에 없다.
3. **`game/gems.json`의 `required_level`은 `BaseItemTypes.DropLevel`에서 채운다.** 추출한 표에 젬 요구 레벨 열이 없다. 이 값은 Phase 4의 같은 이름 젬 고르기(§9.1)에서만 쓰며, Phase 4 계획 때 다시 확인한다. 3.29.3.4에서 `Fireball`의 `DropLevel`은 5다.
4. **익명화에서 `/whois` 응답의 이름은 수집하지 않는다.** 응답 형식이 확인되지 않았으며, 해당 줄은 출력 허용 목록에서 제외된다.

## Review Focus

1. **같은 지역에 단계가 여러 개 이어진 가이드**(마을에서 보상 받기, 상인, 다음 지역으로 가기): 다음 지역에 들어가면 자동으로 그 지역 첫 단계로 넘어가야 한다 → Task 6 `forward_skips_same_area_run`.
2. **한국어 추출이 조용히 영어로 바뀐 행**(한국어 이름이 비었거나 영어와 같은 확인용 값): `tables`가 실패해야 한다 → Task 9 `empty_korean_name_fails`.
3. **같은 원문 줄이 조건 조합마다 다르게 해석됨**(밴딧에 따라 지역이 달라지는 줄): 경로 추출이 실패해야 한다 → Task 8 `conflicting_line_fails`.
4. **같은 막에 내용이 똑같은 단계 두 개**: `Id`가 겹치지 않고 `.2`가 붙어야 한다 → Task 10 `identical_steps_get_suffix`.
5. **다섯 자리 카카오 패치 번호**(`3.29.3.1.4`): 핫픽스로만 판정해야 한다 → Task 1 `five_part_patch_is_hotfix`.

---

### Task 1: `core::ids`와 `core::patch`

**Files:**
- Create: `crates/core/src/ids.rs`, `crates/core/src/patch.rs`
- Modify: `crates/core/Cargo.toml`(Global Constraints의 Phase 1A 의존 전부), `crates/core/src/lib.rs`(`pub mod ids; pub mod patch;`)
- Test: `crates/core/tests/ids.rs`, `crates/core/tests/patch.rs`

**Interfaces:**
- Produces:
  - 문자열 새 타입 10개: `AreaId`, `QuestId`, `OfferId`, `NpcId`, `GemId`, `MonsterId`, `ClassId`, `AscendancyId`, `ItemClassId`, `StepId`. 각각 `pub struct X(pub String)`, `#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)] #[serde(transparent)]`, `impl X { pub fn as_str(&self) -> &str }`, `impl Display`, `impl From<&str>`. 한 `macro_rules!`로 만든다.
  - `#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)] pub enum TypedRef { Area(AreaId), Quest(QuestId), Npc(NpcId), Gem(GemId), Monster(MonsterId) }`, `impl TypedRef { pub fn parse(s: &str) -> Result<TypedRef, RefError>; pub fn kind(&self) -> &'static str /* "area" 등 */; pub fn id(&self) -> &str }`, `impl Display`(`"area:1_1_3"` 형태).
  - `#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)] pub enum RefError { MissingColon, UnknownKind(String), EmptyId }`. 첫 `:`에서만 나눈다(`npc:Metadata/NPC/Act1/Tarkleigh`).
  - `#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)] pub struct PatchVersion(pub Vec<u32>)`, `impl PatchVersion { pub fn parse(s: &str) -> Result<PatchVersion, PatchError>; pub fn league(&self) -> (u32, u32) }`, `impl Display`. 점으로 나눈 10진수 2개 이상, 자리 수 제한 없음.
  - `pub enum PatchError { TooFewParts, NotNumber(String) }`(`thiserror`), `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum PatchMatch { Same, HotfixOnly, DifferentMinor }`, `pub fn compare(pack: &PatchVersion, log: &PatchVersion) -> PatchMatch`.

- [ ] **Step 1: 실패하는 시험 작성**

```rust
// tests/ids.rs
#[test] fn parses_kinds() {
    assert_eq!(TypedRef::parse("area:1_1_3").unwrap(), TypedRef::Area(AreaId("1_1_3".into())));
    let n = TypedRef::parse("npc:Metadata/NPC/Act1/Tarkleigh").unwrap();
    assert_eq!((n.kind(), n.id()), ("npc", "Metadata/NPC/Act1/Tarkleigh"));
    assert_eq!(n.to_string(), "npc:Metadata/NPC/Act1/Tarkleigh");
}
#[test] fn ref_errors() {
    assert_eq!(TypedRef::parse("1_1_3"), Err(RefError::MissingColon));
    assert_eq!(TypedRef::parse("item:x"), Err(RefError::UnknownKind("item".into())));
    assert_eq!(TypedRef::parse("area:"), Err(RefError::EmptyId));
}
#[test] fn ids_serialize_as_plain_strings() {
    assert_eq!(serde_json::to_string(&AreaId("1_1_1".into())).unwrap(), "\"1_1_1\"");
}
// tests/patch.rs
fn p(s: &str) -> PatchVersion { PatchVersion::parse(s).unwrap() }
#[test] fn same_and_minor() {
    assert_eq!(compare(&p("3.29.3.4"), &p("3.29.3.4")), PatchMatch::Same);
    assert_eq!(compare(&p("3.29.3.4"), &p("3.28.0")), PatchMatch::DifferentMinor);
}
#[test] fn five_part_patch_is_hotfix() {
    assert_eq!(compare(&p("3.29.3.4"), &p("3.29.3.1.4")), PatchMatch::HotfixOnly);
    assert_eq!(p("3.25.3.9.2").league(), (3, 25));
}
#[test] fn patch_errors() {
    assert!(matches!(PatchVersion::parse("3"), Err(PatchError::TooFewParts)));
    assert!(matches!(PatchVersion::parse("3.x"), Err(PatchError::NotNumber(_))));
}
```

- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test ids --test patch` / Expected: 컴파일 실패
- [ ] **Step 3: 구현** — Interfaces 그대로.
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS
- [ ] **Step 5: Commit** — `git commit -m "feat(core): Id 타입과 패치 번호 비교"`

### Task 2: `core::datapack` 타입, 읽기, 역색인과 `datapack-mini` 픽스처

**Review:** per-task — persisted format

**Files:**
- Create: `crates/core/src/datapack/mod.rs`, `meta.rs`, `names.rs`, `gems.rs`, `rewards.rs`, `vendor.rs`, `tree_index.rs`, `load.rs`, `index.rs`
- Modify: `crates/core/src/lib.rs`(`pub mod datapack;`)
- Create: `crates/core/tests/fixtures/datapack-mini/meta.json`, `game/names.json`, `game/quest_rewards.json`, `game/gems.json`, `guide/.gitkeep`
- Test: `crates/core/tests/datapack_load.rs`

**Interfaces:**
- Consumes: Task 1 Id 타입.
- Produces(모든 구조체 `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)]`, 지도는 `BTreeMap`):
  - `meta.rs`: `pub const DATAPACK_FORMAT: u32 = 1;` `pub struct Meta { pub format_version: u32, pub patch: String, pub tool_version: String, pub extractor: String, pub schema_hash: String, pub index_hash: String, pub wiki_fetched_at: Option<String>, pub tree_tags: Vec<String>, pub guide_source: GuideSource, pub files: BTreeMap<String, String> }`, `pub struct GuideSource { pub exile_leveling: String, pub repo: String }`. 모양은 설계 §2.3 `meta.json`.
  - `names.rs`: `pub struct Names` 필드와 JSON 키: `areas`=`"WorldAreas"`: `BTreeMap<AreaId, AreaEntry>`, `quests`=`"Quest"`: `<QuestId, QuestEntry>`, `npcs`=`"NPCs"`: `<NpcId, NameEntry>`, `gems`=`"BaseItemTypes"`: `<GemId, NameEntry>`, `item_classes`=`"ItemClasses"`: `<ItemClassId, NameEntry>`, `characters`=`"Characters"`: `<ClassId, NameEntry>`, `ascendancies`=`"Ascendancy"`: `<AscendancyId, AscendancyEntry>`, `monsters`=`"MonsterVarieties"`: `<MonsterId, NameEntry>`, `client_strings`=`"ClientStrings"`: `<String, NameEntry>`. `AreaEntry { en, ko, act: u8, is_town: bool }`, `QuestEntry { en, ko, act: u8 }`, `AscendancyEntry { en, ko, character: ClassId }`, `NameEntry { en, ko }`. `impl Names { pub fn ko(&self, r: &TypedRef) -> Option<&str>; pub fn en(&self, r: &TypedRef) -> Option<&str>; pub fn contains(&self, r: &TypedRef) -> bool }`. `pub fn is_hideout(area: &AreaId) -> bool`(`Id`에 `Hideout`이 있으면 참).
  - `gems.rs`: `pub type Gems = BTreeMap<GemId, GemEntry>`, `pub struct GemEntry { pub support: bool, pub vaal: bool, pub required_level: u32 }`.
  - `rewards.rs`: `pub struct QuestRewards { pub offers: BTreeMap<OfferId, Offer> }`, `pub struct Offer { pub quest: QuestId, pub npcs: Vec<NpcId>, pub choices: Vec<Choice> }`, `pub struct Choice { pub gem: GemId, pub classes: Vec<ClassId> }`.
  - `vendor.rs`: `pub struct VendorRewards { pub source: String, pub license: String, pub fetched_at: String, pub rewards: Vec<VendorReward>, pub unresolved: Vec<Unresolved> }`, `pub struct VendorReward { pub gem: GemId, pub quest: QuestId, pub npc: NpcId, pub act: u8, pub classes: Classes }`, `pub struct Unresolved { pub wiki_page: String, pub reason: String }`, `pub enum Classes { All, List(Vec<ClassId>) }`(JSON `"all"` 또는 비지 않은 배열. 빈 배열과 다른 문자열은 역직렬화 오류. 직렬화도 같은 모양).
  - `tree_index.rs`: `pub struct TreeIndex { pub versions: BTreeMap<String, TreeIndexEntry> }`, `pub struct TreeIndexEntry { pub tag: String, pub file: String }`, `pub struct Orbits { #[serde(rename = "16")] pub o16: Vec<f32>, #[serde(rename = "40")] pub o40: Vec<f32> }`. 길이가 16·40이 아니면 `load`가 `LoadError::Invalid`.
  - `load.rs`: `pub struct DataPack { pub dir: PathBuf, pub meta: Meta, pub names: Names, pub quest_rewards: QuestRewards, pub gems: Gems, pub vendor: Option<VendorRewards>, pub tree_index: Option<TreeIndex>, pub orbits: Option<Orbits> }`, `impl DataPack { pub fn load(dir: &Path) -> Result<DataPack, LoadError>; pub fn patch(&self) -> Result<PatchVersion, PatchError> }`. 필수 파일: `meta.json`, `game/names.json`, `game/quest_rewards.json`, `game/gems.json`, 그리고 `guide/` 폴더(가이드 파일 읽기는 Task 3·Phase 1B가 한다). `vendor/`가 없으면 `vendor = None`, `tree/`가 없으면 둘 다 `None`. 폴더가 있는데 파일이 깨졌으면 오류다.
  - `pub enum LoadError { Missing { file: PathBuf }, Io { file: PathBuf, message: String }, Parse { file: PathBuf, line: u32, column: u32, message: String }, NewerFormat { found: u32, supported: u32 }, Invalid { file: PathBuf, message: String } }`(`thiserror`, 메시지는 한국어). JSON 위치는 `serde_json::Error::line()`/`column()`.
  - `index.rs`: `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum Table { Areas, Quests, Npcs, Gems, ItemClasses, Characters, Ascendancies, Monsters }`, `#[derive(Debug, Clone, PartialEq, Eq)] pub enum Lookup { One(String), Many(Vec<String>), None }`, `pub struct NameIndex`, `impl NameIndex { pub fn build(names: &Names) -> NameIndex; pub fn lookup_ko(&self, t: Table, name: &str) -> Lookup; pub fn lookup_en(&self, t: Table, name: &str) -> Lookup }`. `Many`의 `Id`는 사전순.
- 픽스처 `datapack-mini`(설계 32번): `build/raw/3.29.3.4/tables/`의 실제 값으로 손으로 쓴다. `WorldAreas`는 `Id`가 `1_1_`·`1_2_`로 시작하는 것 전부, `Quest`는 `a1q*`·`a2q*`, `NPCs`는 그 퀘스트 보상 NPC와 `Metadata/NPC/Act1/Tarkleigh`, `BaseItemTypes`는 `a1q1` 보상 젬과 `Phase Run` 두 행(같은 이름 시험용)을 포함해 30개 안팎, `Characters` 7행, `Ascendancy` 21행, `MonsterVarieties`는 `1_1_*` 지역의 보스 목록이 가리키는 것, `ClientStrings`는 `ItemDisplayStringClass`, `ItemDisplayStringRarity`. `quest_rewards.json`은 `a1q1`, `a1q2` 묶음. `meta.json`은 `patch = "3.29.3.4"`, 해시 값은 `extract-meta.json`의 것, `files = {}`.

- [ ] **Step 1: 실패하는 시험 작성** — `tests/datapack_load.rs`:
  - `loads_mini_pack`: `DataPack::load(fixtures/datapack-mini)`가 성공하고 `names.areas["1_1_town"]`이 `{ en: "Lioneye's Watch", ko: "라이온아이 초소", act: 1, is_town: true }`, `vendor`·`tree_index`가 `None`.
  - `lookup_by_name`: `lookup_ko(Areas, "라이온아이 초소") == One("1_1_town")`, `lookup_ko(Gems, "위상 질주")`가 `Many` 두 개, `lookup_en(Characters, "Witch") == One("Metadata/Characters/Int/Int")`, 없는 이름은 `None`.
  - `newer_format_refused`: 임시 폴더에 픽스처를 복사하고 `meta.json`의 `format_version`을 2로 바꾸면 `LoadError::NewerFormat { found: 2, supported: 1 }`.
  - `broken_json_reports_position`: `game/names.json` 3번째 줄을 깨면 `LoadError::Parse { line: 3, .. }`이고 `file`이 `game/names.json`으로 끝난다.
  - `vendor_classes_rules`: `{"classes": []}`인 `VendorReward`는 역직렬화 오류, `"all"`은 `Classes::All`, `["Metadata/Characters/Int/Int"]`는 `List`.
  - `orbits_length_checked`: `tree/orbits.json`에 15개짜리 `"16"` 배열을 두면 `LoadError::Invalid`.
  - `hideout_rule`: `is_hideout(&AreaId("HideoutVilla".into()))`는 참, `1_1_town`은 거짓.
  - 임시 폴더는 `std::env::temp_dir()` 아래 시험 이름과 프로세스 번호로 만들고 끝에 지운다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test datapack_load` / Expected: 컴파일 실패
- [ ] **Step 3: 구현과 픽스처 작성** — Interfaces 그대로.
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS
- [ ] **Step 5: Commit** — `git commit -m "feat(core): 데이터 팩 타입과 읽기, 이름 역색인"`

### Task 3: 가이드 스키마, 위치 정보 읽기, 조건

**Review:** per-task — persisted format

**Files:**
- Create: `crates/core/src/guide/mod.rs`, `schema.rs`, `conditions.rs`
- Modify: `crates/core/src/lib.rs`(`pub mod guide;`)
- Create: `crates/core/tests/fixtures/guide/valid/act-1.toml`, `act-2.toml`, `crates/core/tests/fixtures/guide/bad_icon.toml`, `unknown_field.toml`, `newer_format.toml`
- Test: `crates/core/tests/guide_parse.rs`

**Interfaces:**
- Consumes: Task 1 `StepId`, `AreaId`, `QuestId`, `OfferId`; Phase 0 `Diagnostic`, `DiagnosticKind`, `line_col`.
- Produces:
  - `conditions.rs`: `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)] #[serde(rename_all = "lowercase")] pub enum Bandit { None, Alira, Kraityn, Oak }`. `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)] pub struct Conditions { pub bandit: Bandit, pub league_start: bool, pub library: bool }`, `impl Default`(`None, true, false`). `#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)] pub struct When { pub bandit: Option<Vec<Bandit>>, pub league_start: Option<bool>, pub library: Option<bool> }`, `impl When { pub fn matches(&self, c: &Conditions) -> bool }`. `pub fn all_combinations() -> [Conditions; 16]` 순서: 밴딧 `None, Alira, Kraityn, Oak` 바깥, 그 안에 `league_start` `true, false`, 그 안에 `library` `false, true`.
  - `schema.rs`(`#[serde(deny_unknown_fields)]`): `pub const GUIDE_FORMAT: u32 = 1;` `pub struct GuideFile { pub meta: GuideMeta, #[serde(rename = "section")] pub sections: Vec<Section>, #[serde(skip)] pub path: PathBuf, #[serde(skip)] pub locations: SourceMap }`, `pub struct GuideMeta { pub format_version: u32, pub act: u8, pub datapack_min: String }`, `pub struct Section { pub id: String, #[serde(rename = "step", default)] pub steps: Vec<Step> }`, `pub struct Step { pub id: StepId, pub target_area: Option<AreaId>, #[serde(default)] pub passing: bool, #[serde(default)] pub when: When, pub text: String, #[serde(default)] pub refs: BTreeMap<String, String>, #[serde(default)] pub sub: Vec<String>, #[serde(default)] pub optional: bool, #[serde(default)] pub icons: Vec<Icon>, pub recommended_level: Option<u32>, pub quest: Option<QuestId>, #[serde(default)] pub reward_offers: Vec<OfferId>, pub source: Option<StepSource> }`, `pub struct StepSource { pub repo: String, pub commit: String, pub file: String, pub line: u32 }`. `pub enum Icon { Waypoint, Portal, Town, Quest, Logout, Trial, Crafting, Dir0, …, Dir7 }`(`#[serde(rename_all = "snake_case")]`, `Dir0` = `"dir_0"`). 모든 타입은 `Serialize`도 한다(Task 10이 쓴다).
  - `SourceMap`: `#[derive(Debug, Clone, Default, PartialEq)] pub struct SourceMap(BTreeMap<String, SourceLocation>)`, `pub struct SourceLocation { pub line: u32, pub column: u32 }`(1부터), `impl SourceMap { pub fn get(&self, path: &str) -> Option<SourceLocation> }`. 경로 문자열 규칙: `meta.format_version`, `meta.act`, `meta.datapack_min`, `section[S].id`, `section[S].step[T].<필드>`(`id`, `target_area`, `when`, `text`, `quest`, `reward_offers`), `section[S].step[T].sub[N]`, `section[S].step[T].refs.<이름>`. 위치는 값의 시작이고, 섹션·단계 자체는 `section[S]`, `section[S].step[T]`에 표의 시작 위치를 둔다.
  - `pub fn parse_file(path: &Path, text: &str) -> Result<GuideFile, Vec<Diagnostic>>`: 설계 16번 방식(`toml::de::DeTable::parse` 한 번, 같은 표로 `SourceMap`과 `Deserializer::from`). 역직렬화 오류는 `kind = Parse`, 위치는 `toml::de::Error::span()` 시작. `meta.format_version > GUIDE_FORMAT`이면 `Parse` 진단 하나("지원하지 않는 가이드 형식 N, 지원 1"), 위치는 `meta.format_version`.
- 픽스처 `valid/act-1.toml`·`act-2.toml`: Task 2 `datapack-mini`의 실제 `Id`만 쓰는 정상 가이드. 1막은 구간 2개, 단계 12개 이상이며 다음을 포함한다: 같은 `target_area`가 4단계 이어진 마을 구간, `when = { league_start = false }` 단계 하나, `when = { bandit = ["oak"] }` 단계 하나, `passing = true` 단계 하나, `{boss}`·`{area}`·`{npc}`·`{quest}` 자리표시, `quest`와 `reward_offers`가 있는 단계. 2막은 구간 1개, 단계 4개.

- [ ] **Step 1: 실패하는 시험 작성** — `tests/guide_parse.rs`:
  - `valid_file_parses`: `valid/act-1.toml`을 읽어 `meta.act == 1`, 구간 수·단계 수가 파일과 같고, `locations.get("section[0].step[1].target_area")`의 줄이 파일에서 그 키가 있는 줄 번호와 같다(시험 안에서 파일 텍스트를 줄 단위로 찾아 기대값을 만든다).
  - `refs_location`: 첫 `refs` 항목 위치가 `section[S].step[T].refs.<이름>`으로 있다.
  - `bad_icon_reports_line`: `icons = ["teleport"]`가 든 `bad_icon.toml`은 `Err`이고 진단 하나, `kind == Parse`, `line`이 그 줄.
  - `unknown_field_reports_line`: 단계에 `colour = 1`이 있으면 같은 방식.
  - `newer_format_refused`: `format_version = 2`면 `Parse` 진단, 줄 2.
  - `conditions_matching`: `When::default()`는 모든 조합에 참, `When { bandit: Some(vec![Oak]), .. }`는 `Oak`일 때만, `league_start: Some(false)`는 `league_start == false`일 때만. `all_combinations()`는 16개 모두 다르고 첫 값이 `Conditions::default()`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test guide_parse` / Expected: 컴파일 실패
- [ ] **Step 3: 구현과 픽스처 작성**
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS
- [ ] **Step 5: Commit** — `git commit -m "feat(core): 가이드 스키마와 위치 정보 읽기"`

### Task 4: 자리표시, 보이는 단계, 가이드 검사

**Files:**
- Create: `crates/core/src/guide/placeholder.rs`, `view.rs`, `check.rs`, `suggest.rs`
- Modify: `crates/core/src/guide/mod.rs`
- Create: `crates/core/tests/fixtures/guide/empty_section.toml`, `unknown_id.toml`, `duplicate_id/act-1.toml`, `duplicate_id/act-2.toml`, `missing_placeholder.toml`, `kind_mismatch.toml`, `datapack_too_old.toml`
- Test: `crates/core/tests/guide_check.rs`, `crates/core/tests/guide_view.rs`

**Interfaces:**
- Consumes: Task 2 `DataPack`, `Names`, `NameIndex`; Task 3 전부.
- Produces:
  - `placeholder.rs`: `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Particle { Eul, I, Eun, Gwa, Euro, A }`(`을/를`, `이/가`, `은/는`, `과/와`, `으로/로`, `아/야` 어느 쪽 형태로 써도 같은 값), `#[derive(Debug, Clone, PartialEq, Eq)] pub enum Piece { Text(String), Slot { name: String, particle: Option<Particle> } }`, `pub fn parse_template(s: &str) -> Result<Vec<Piece>, TemplateError>`(`{name}`, `{name:조사}`, `{{`→`{`, `}}`→`}`), `pub enum TemplateError { Unclosed { at: usize }, EmptyName { at: usize }, UnknownParticle { at: usize, text: String }, StrayClose { at: usize } }`(`at`은 바이트 위치). `pub fn render_names(pieces: &[Piece], refs: &BTreeMap<String, String>, names: &Names) -> String` — 자리표시를 `refs`의 대상 한국어 이름으로 바꾸고 조사는 버린다(Phase 1의 미번역 문장 규칙, 설계 §3.3 마지막 줄). 대상을 못 찾으면 `{name}`을 그대로 둔다.
  - `view.rs`: `pub struct Guide { pub files: Vec<GuideFile> }`, `impl Guide { pub fn new(files: Vec<GuideFile>) -> Guide /* meta.act 오름차순 정렬 */ }`. `pub fn guide_files_in(dir: &Path) -> Vec<PathBuf>`(이름이 `act-N.toml`인 파일만, N 오름차순. 폴더가 없으면 빈 목록), `pub fn read_guide_files(paths: &[PathBuf]) -> Result<Guide, Vec<Diagnostic>>`(파일마다 `parse_file`, 진단은 모두 모은다. 파일 읽기 실패는 그 파일의 `Parse` 진단, 줄 1). `#[derive(Debug, Clone, Copy)] pub struct VisibleStep<'a> { pub act: u8, pub section_id: &'a str, pub step: &'a Step, pub skipped: bool }`, `pub fn visible_steps<'a>(guide: &'a Guide, c: &Conditions) -> Vec<VisibleStep<'a>>`(파일·구간·단계 순서, `when.matches(c)`인 것만, `skipped`는 Phase 1에서 항상 `false`).
  - `suggest.rs`: `pub fn suggest<'a>(query: &str, candidates: impl Iterator<Item = (&'a str, &'a str, &'a str)>) -> Vec<String>` — 후보는 `(Id, en, ko)`. 점수는 세 문자열과의 문자 단위 편집 거리 중 최소. 점수가 `max(3, query 글자 수 / 3)` 이하인 것만, 점수·`Id` 순으로 최대 3개의 `Id`.
  - `check.rs`: `pub fn check(guide: &Guide, pack: &DataPack) -> Vec<Diagnostic>`. 진단은 `(file, line, column, kind, message)` 순 정렬, 같은 것은 하나로. 규칙(설계 §3.1, §3.2):
    1. 파일마다 `meta.datapack_min`(`x.y`)이 팩 `meta.patch`의 `league()`보다 크면 `Parse`, 위치 `meta.datapack_min`, 메시지에 요구 버전과 현재 버전. 이 파일의 나머지 검사는 건너뛴다.
    2. 같은 `meta.act` 파일이 둘이면 두 번째에 `DuplicateId`, 위치 `meta.act`.
    3. 16개 조합마다: 보이는 단계가 없는 구간 → `EmptySection`, 위치 `section[S].id`.
    4. 보이는 단계 중 `passing == false`인데 `target_area`가 없으면 `UnknownId`, 위치 `section[S].step[T]`, 메시지 "target_area가 없습니다".
    5. 단계 `Id`가 모든 파일에서 유일하지 않으면 두 번째부터 `DuplicateId`, 메시지에 첫 위치(`파일:줄`).
    6. `target_area`가 `names.areas`에 없으면 `UnknownId` + `suggest`(areas). `quest`는 `names.quests`, `reward_offers`의 각 값은 `quest_rewards.offers`에 없으면 `UnknownId`.
    7. `refs` 값: `TypedRef::parse` 실패 → `KindMismatch`, 위치 `…refs.<이름>`. 파싱됐지만 팩에 없으면 `UnknownId` + 같은 종류 표의 후보.
    8. `text`와 각 `sub`: `parse_template` 실패 → `Parse`, 위치 그 필드. 자리표시 이름이 `refs`에 없으면 `MissingPlaceholder`, 메시지에 이름.
- 오류 픽스처: 각 파일은 `valid/act-1.toml`을 복사해 한 곳만 깨뜨린다. `unknown_id.toml`은 `target_area = "1_1_31"`, `kind_mismatch.toml`은 `refs = { boss = "item:x" }`, `datapack_too_old.toml`은 `datapack_min = "3.30"`.

- [ ] **Step 1: 실패하는 시험 작성**
  - `guide_view.rs`: `hidden_steps_not_listed`(조건 `league_start = true`면 `when = { league_start = false }` 단계가 없고, `false`면 있다), `order_across_acts`(`Guide::new(vec![act2, act1])`의 첫 보이는 단계가 1막), `render_uses_korean_names`(`render_names(parse_template("Go to {area:으로}").unwrap(), {"area":"area:1_1_town"}, names) == "Go to 라이온아이 초소"`), `template_errors`(`"{a"` → `Unclosed`, `"{}"` → `EmptyName`, `"{a:의}"` → `UnknownParticle`, `"}"` → `StrayClose`, `"{{x}}"` → `[Text("{x}")]`).
  - `guide_check.rs`: `valid_guide_has_no_diagnostics`; 오류 픽스처마다 진단 종류와 줄(파일 텍스트에서 찾은 줄): `empty_section`, `unknown_id_with_suggestion`(`suggestions`에 `"1_1_3"` 포함), `duplicate_id_across_files`(메시지에 `act-1.toml:` 포함), `missing_placeholder`, `kind_mismatch`, `datapack_too_old`(메시지에 `3.30`과 `3.29`).
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test guide_check --test guide_view` / Expected: 컴파일 실패
- [ ] **Step 3: 구현과 픽스처 작성**
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS
- [ ] **Step 5: Commit** — `git commit -m "feat(core): 가이드 검사, 보이는 단계, 자리표시"`

### Task 5: `core::log` 줄 해석

**Files:**
- Create: `crates/core/src/log/mod.rs`, `crates/core/src/log/parse.rs`
- Modify: `crates/core/src/lib.rs`(`pub mod log;`)
- Test: `crates/core/tests/log_parse.rs`

**Interfaces:**
- Consumes: Task 1 `AreaId`.
- Produces: `#[derive(Debug, Clone, PartialEq, Eq)] pub enum LogEvent { AreaGenerated { level: u32, area: AreaId }, LevelUp { character: String, level: u32 }, WebRoot { patch: String } }`, `pub fn parse_line(line: &str) -> Option<LogEvent>`. 첫 `"] "` 뒤의 문장만 본다. 패턴은 설계 §5 표 그대로이고 `std::sync::LazyLock<Regex>`로 한 번 만든다. 줄 끝 `\r`은 무시한다. `LogEvent`의 `Debug`에 캐릭터명이 나오므로 Phase 1B가 로그 기록에 쓰지 않는다(설계 54번).

- [ ] **Step 1: 실패하는 시험 작성** — 실제 로그 줄 모양(이름은 가짜):

```rust
const AREA: &str = "2026/10/03 19:11:46 14544687 1186a8a3 [DEBUG Client 6768] Generating level 45 area \"2_6_2\" with seed 1839173563";
const WEB: &str = "2026/10/03 19:10:46 14484312 587ddd6f [INFO Client 6768] Web root: https://poe.gdn.gamecdn.net/live/patch/3.29.3.3/";
const BACKUP: &str = "2026/10/03 19:10:46 14484312 587ddd6e [INFO Client 6768] Backup Web root: https://poe.gdn.gamecdn.net/live/patch/3.29.3.3";
const LEVEL: &str = "2026/10/30 05:03:00 216697953 cffb065b [INFO Client 7616] : 가짜이름(레인저) 님이 2레벨이 되었습니다.";
#[test] fn three_events() {
    assert_eq!(parse_line(AREA), Some(LogEvent::AreaGenerated { level: 45, area: AreaId("2_6_2".into()) }));
    assert_eq!(parse_line(WEB), Some(LogEvent::WebRoot { patch: "3.29.3.3".into() }));
    assert_eq!(parse_line(LEVEL), Some(LogEvent::LevelUp { character: "가짜이름".into(), level: 2 }));
}
#[test] fn ignores_others() {
    assert_eq!(parse_line(BACKUP), None);
    assert_eq!(parse_line("2026/10/30 05:03:00 1 a [INFO Client 1] #가짜: Generating level 1 area \"1_1_1\" with seed 1"), None);
    assert_eq!(parse_line("2026/10/30 05:03:00 1 a [INFO Client 1] : 가짜이름 님이 지역에 들어왔습니다."), None);
    assert_eq!(parse_line("2026/10/30 05:03:00 1 a [INFO Client 1] @From 가짜: 안녕"), None);
}
#[test] fn hex_id_and_date_do_not_matter() {
    let swapped = AREA.replace("2026/10/03 19:11:46 14544687 1186a8a3", "2025/01/01 00:00:00 1 ffffffff");
    assert_eq!(parse_line(&swapped), parse_line(AREA));
    assert_eq!(parse_line(&format!("{AREA}\r")), parse_line(AREA));
}
```

  채팅 줄(`#가짜: Generating …`)은 지역 생성 패턴을 문장 맨 앞(`^Generating level`)에 고정해서 `None`이어야 한다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test log_parse` / Expected: 컴파일 실패
- [ ] **Step 3: 구현**
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS
- [ ] **Step 5: Commit** — `git commit -m "feat(core): 로그 줄 해석"`

### Task 6: `core::progress` 진행 모델

**Files:**
- Create: `crates/core/src/progress.rs`
- Modify: `crates/core/src/lib.rs`(`pub mod progress;`)
- Create: `crates/core/tests/fixtures/guide/progress/act-1.toml`(진행 시험 전용 작은 가이드)
- Test: `crates/core/tests/progress.rs`

**Interfaces:**
- Consumes: Task 4 `VisibleStep`, `visible_steps`, `Guide`; Task 2 `AreaEntry`; Task 1 `AreaId`, `StepId`.
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)] pub struct StepPos { pub step: StepId, pub act: u8 }`.
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct Progress { pub max: StepPos, pub display: StepPos, pub last_area: Option<AreaId>, pub last_manual_at: Option<u32> }`.
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum ProgressNotice { OffRoute(AreaId), StartReached, EndReached, NoTarget, Relocated }`, `#[derive(Debug, Clone, Default, PartialEq, Eq)] pub struct ProgressChange { pub max_changed: bool, pub display_changed: bool, pub notice: Option<ProgressNotice> }`.
  - `pub const MANUAL_HOLD_MS: u32 = 2000;`
  - `impl Progress { pub fn start(view: &[VisibleStep]) -> Progress; pub fn relocate(&mut self, view: &[VisibleStep]) -> ProgressChange; pub fn on_area(&mut self, area: &AreaId, now: u32, view: &[VisibleStep], areas: &BTreeMap<AreaId, AreaEntry>, lookahead_steps: usize) -> ProgressChange; pub fn next(&mut self, view: &[VisibleStep], now: u32) -> ProgressChange; pub fn prev(&mut self, view: &[VisibleStep], now: u32) -> ProgressChange; pub fn fast_forward(&mut self, view: &[VisibleStep]) -> ProgressChange; pub fn reset(&mut self, view: &[VisibleStep]) -> ProgressChange }`. `view`가 비어 있으면 `start`는 패닉하지 않고 호출자가 막는다(빈 `V`는 검사 오류, 설계 23번). 모든 함수는 `view`가 비어 있지 않다고 가정해도 된다고 문서 주석에 적는다.
- 규칙(설계 §3.8 + 이 계획 "설계와 다르게 정한 것" 1):
  - `relocate`: `max`·`display`의 `step`이 `view`에 없으면 같은 `act`의 첫 보이는 단계로(그 막이 없으면 `view[0]`) 옮기고 `Relocated`. 둘 다 있으면 변화 없음.
  - `on_area(X)`: (1) `Some(X) == last_area`면 아무것도 안 한다. (2) `last_area = Some(X)`. `last_manual_at`이 있고 `now.wrapping_sub(t) < MANUAL_HOLD_MS`면 여기서 끝. (3) 앞으로 찾기: `max` 색인 `m`, `a0 = view[m]`의 `target_area`. `i = m+1..`을 보며 `view[i].target_area != view[i-1].target_area`일 때 구간 번호를 1 올린다(처음 0). 구간 번호가 `lookahead_steps`보다 커지면 멈춘다. 구간 0은 맞춰 보지 않는다. `X`가 마을(`areas[X].is_town`)이면 구간 1의 첫 단계 하나만 보고, 그 단계가 `passing == false`이고 `target_area == X`일 때만 받는다. 아니면 구간 1..=`lookahead_steps`에서 `target_area == Some(X)`인 첫 단계. 찾으면 `max`, `display`를 그 단계로. (4) 없으면 뒤로 찾기: `0..=m`에서 `target_area == Some(X)`인 마지막 단계로 `display`만. (5) 그래도 없으면 `OffRoute(X)`, 변화 없음.
  - `next`/`prev`: `display` 색인 ±1. 범위 밖이면 변화 없이 `EndReached`/`StartReached`. 이동하면 `max = display = 그 단계`, `last_manual_at = Some(now)`.
  - `fast_forward`: `display` 뒤 전체에서 `target_area == last_area`인 첫 단계로 두 위치를 옮기고 `last_manual_at = None`. 없거나 `last_area`가 `None`이면 `NoTarget`, 변화 없음.
  - `reset`: 두 위치를 `view[0]`으로, `last_manual_at = None`.
- 픽스처 `progress/act-1.toml`(`datapack-mini`의 실제 `Id`): 단계 순서 `s1:1_1_1`, `s2:1_1_town`, `s3:1_1_town`, `s4:1_1_town`, `s5:1_1_town`, `s6:1_1_2`, `s7:1_1_2(passing)`, `s8:1_1_3`, `s9:1_1_town`, `s10:1_1_4_1`, 그리고 `when = { league_start = false }`인 `s4b:1_1_town`을 `s4` 뒤에 둔다. 단계 `id`는 `s1`…처럼 짧게 쓴다.

- [ ] **Step 1: 실패하는 시험 작성** — `tests/progress.rs`(도우미: 픽스처를 읽어 `visible_steps(&guide, &Conditions::default())`, `areas`는 `datapack-mini`의 `names.areas`, `lookahead = 3`):
  - `reentry_ignored`: `s1`에서 `on_area(1_1_1)` 두 번째 호출은 변화 없음.
  - `forward_skips_same_area_run`: `max = s2`(마을 구간 첫 단계)에서 `on_area(1_1_2, …)` → `display = max = s6`.
  - `manual_hold_two_seconds`: `s1`에서 `now = 0`에 `next`(→ `s2`). `now = 1999`에 `on_area(1_1_2)`는 `last_area`만 바꾸고 위치 그대로. `now = 2000`에 `on_area(1_1_3)`은 `max = display = s8`.
  - `town_rule_only_next_segment`: `max = s6`에서 `on_area(1_1_town)` → 구간 0은 `s6`·`s7`(둘 다 `1_1_2`), 구간 1의 첫 단계 `s8`이 마을이 아니므로 앞으로 찾기는 받지 않고, 뒤로 찾기로 `display = s5`, `max = s6` 그대로. `max = s8`에서 `on_area(1_1_town)` → 구간 1의 첫 단계 `s9`가 마을이고 `passing`이 아니므로 `max = display = s9`.
  - `backward_moves_display_only`: `max = s8`에서 `on_area(1_1_1)` → `display = s1`, `max = s8`.
  - `off_route_beyond_lookahead`: `max = s1`에서 `on_area(1_1_4_1)`(구간 5) → `OffRoute`, 위치 그대로.
  - `n_shorts_move_n_visible_steps`: `start`에서 `next` 5번 → `display`가 보이는 단계 6번째. 조건 기본값에서는 `s4b`가 세어지지 않는다(성공 기준 2(a)).
  - `edges_notify`: 처음에서 `prev` → `StartReached`, 끝에서 `next` → `EndReached`, 둘 다 위치 그대로.
  - `fast_forward_rules`: `last_area = 1_1_3`이고 `display = s1`이면 `s8`로 두 위치, `last_manual_at = None`. `last_area = 1_1_1`이고 `display = s8`이면 `NoTarget`.
  - `reset_and_relocate`: `reset` 뒤 두 위치가 `s1`. 없는 `Id`로 만든 `Progress`에 `relocate` → `Relocated`, 1막 첫 단계.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test progress` / Expected: 컴파일 실패
- [ ] **Step 3: 구현과 픽스처 작성**
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS
- [ ] **Step 5: Commit** — `git commit -m "feat(core): 가이드 진행 모델"`

### Task 7: `core::replay` 가이드 경로 재생

**Files:**
- Create: `crates/core/src/replay.rs`
- Modify: `crates/core/src/lib.rs`(`pub mod replay;`)
- Test: `crates/core/tests/log_replay.rs`

**Interfaces:**
- Consumes: Task 4 `Guide`, `visible_steps`, `VisibleStep`; Task 5 `LogEvent`; Task 6 `Progress`; Task 2 `DataPack`, `AreaEntry`; Task 3 `Conditions`, `all_combinations`.
- Produces:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Variant { Plain, TownRoundTrip, Reentry }`.
  - `pub fn guide_walk(view: &[VisibleStep], areas: &BTreeMap<AreaId, AreaEntry>, variant: Variant) -> Vec<LogEvent>` — 보이는 단계를 차례로 보며 `target_area`가 있고 바로 앞에 낸 지역과 다르면 `AreaGenerated { level: 1, area }`를 낸다. `TownRoundTrip`은 그런 이벤트마다 뒤에 "그 단계 막의 `is_town` 지역"과 같은 지역을 다시 낸다(그 막의 마을이 `areas`에 없으면 끼우지 않는다). `Reentry`는 같은 지역을 한 번 더 낸다.
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct ReplayFailure { pub variant: Variant, pub step: StepId, pub area: AreaId }`.
  - `pub fn replay(events: &[LogEvent], view: &[VisibleStep], areas: &BTreeMap<AreaId, AreaEntry>, lookahead_steps: usize, variant: Variant) -> Vec<ReplayFailure>` — `Progress::start(view)`에서 시작하고, 이벤트마다 `now`를 10000ms씩 늘려 `on_area`를 부른다(수동 대기와 무관하게). 부른 뒤 `display` 단계의 `target_area`가 그 지역이 아니면 실패를 모은다(`step`은 그때의 `display`).
  - `pub fn replay_all(guide: &Guide, pack: &DataPack, lookahead_steps: usize) -> Vec<(Conditions, ReplayFailure)>` — 16개 조합 × 세 변형.

- [ ] **Step 1: 실패하는 시험 작성** — `tests/log_replay.rs`:
  - `fixture_guide_replays_clean`: Task 3의 `valid/` 가이드와 `datapack-mini`로 `replay_all(…, 3)`이 빈 목록.
  - `progress_fixture_replays_clean`: Task 6 픽스처도 `Plain`·`TownRoundTrip`·`Reentry` 모두 실패 0(기본 조건).
  - `far_jump_is_off_route_and_max_stays`: Task 6 픽스처에서 `[1_1_1, 1_1_4_1]` 이벤트를 `replay`하면 실패 1개(`area == 1_1_4_1`), 그리고 같은 이벤트를 `Progress`에 직접 넣으면 `max`가 `s1` 그대로.
  - `walk_shapes`: Task 6 픽스처의 `Plain` 걸음은 `[1_1_1, 1_1_town, 1_1_2, 1_1_3, 1_1_town, 1_1_4_1]`, `Reentry`는 각 지역이 두 번씩.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test log_replay` / Expected: 컴파일 실패
- [ ] **Step 3: 구현**
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS. `valid/` 가이드가 재생에 실패하면 가이드 픽스처가 아니라 진행 규칙의 결함인지 먼저 보고한다(픽스처를 재생에 맞춰 고치지 않는다).
- [ ] **Step 5: Commit** — `git commit -m "feat(core): 가이드 경로 재생"`

### Task 8: exile-leveling 사본과 `tools/extract routes`

**Review:** per-task — persisted format

**Files:**
- Create: `tools/extract/vendor/exile-leveling/`(아래 목록), `tools/extract/vendor/exile-leveling/LICENSE`, `NOTICE.md`
- Create: `tools/extract/src/routes.ts`, `tools/extract/src/route_lines.ts`
- Modify: `tools/extract/package.json`(스크립트 `routes`: `tsx src/routes.ts`), `tools/extract/tsconfig.json`(사본 폴더 포함 필요 시)
- Test: `tools/extract/src/route_lines.test.ts`

**Interfaces:**
- 사본(커밋 `b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba`, `https://raw.githubusercontent.com/HeartofPhos/exile-leveling/<커밋>/<경로>`): `common/src/route-processing/` 7개(`index.ts`, `fragment/index.ts`, `fragment/language.ts`, `gems.ts`, `patterns.ts`, `scoped-logger.ts`, `types.d.ts`), `common/src/data.ts`, `common/src/types.d.ts`, `common/data/json/` 8개(`areas.json`, `awakened-gem-lookup.json`, `characters.json`, `gem-colours.json`, `gems.json`, `kill-waypoints.json`, `quests.json`, `vaal-gem-lookup.json`), `common/data/routes/act-1.txt`…`act-10.txt`, 루트 `LICENSE`(MIT). 폴더 구조는 원본 `common/` 아래 구조를 그대로 둔다(`vendor/exile-leveling/common/...`). 원본의 `types.d.ts`가 가리키는 `../src/types`, `./fragment/types`처럼 트리에 없는 경로는 실제 파일로 고친다. 고친 곳은 모두 `NOTICE.md`에 파일·줄과 함께 적는다.
- 해석기 사용(원본 `index.ts`): `getRouteFiles(sources: string[]) -> RouteFile[]`(`#section`마다 하나), `parseRoute(files, state) -> Route`(state를 바꾼다), `initializeRouteState()`. 조건은 `state.preprocessorDefinitions: Set<string>`에 `LEAGUE_START`, `LIBRARY`, `BANDIT_KILL`/`BANDIT_ALIRA`/`BANDIT_KRAITYN`/`BANDIT_OAK` 중 해당하는 것을 넣는다(원본 `web/src/state/route.ts:11-41`). 출력에는 원문 줄 번호와 줄별 현재 지역이 없으므로, `index.ts`의 `push`에 **원문 줄 번호와 그때의 `state.currentAreaId`를 함께 기록하는 최소 수정**을 하고 `FragmentStep`과 하위 단계 기록에 `sourceLine: number`, `areaAfter: string`을 더한다(설계 §2.1의 2 `[추정]` 확인 결과). 각 막 파일은 첫 줄이 `#section`이므로 섹션 안 줄 번호가 곧 파일 줄 번호다.
- `route_lines.ts`(순수 함수, 해석기 의존 없음): `export type Cond = { symbol: string; negate: boolean } | null;` `export function lineConditions(text: string): Cond[]` — 원문 각 줄(0부터)의 맨 위 `#ifdef/#ifndef` 조건. 중첩이 나오면 `Error("nested condition at line N")`. `export type Line = { line: number; kind: "step" | "sub"; cond: Cond; parts: unknown[]; area_after: string };` `export function mergeCombos(act: number, perCombo: Line[][], conds: Cond[], stepLines: number[]): Line[]` — 조합별 결과를 원문 줄 번호로 모아 줄 번호 순으로 돌려준다. 같은 줄의 `parts`(JSON 비교)나 `area_after`가 조합마다 다르면 `Error("act A line L differs between combinations")`, `stepLines`(원문에서 `#`로 시작하지 않는 빈 아닌 줄과 `#sub` 줄)에 있는데 어느 조합에서도 나오지 않은 줄이 있으면 `Error("act A line L never evaluated")`.
- `routes.ts`: 10개 막 원문을 모두 읽어 `getRouteFiles` 한 번, 조합 16개마다 새 state로 `parseRoute`(막을 넘어 지역이 이어지므로 10개 막을 한 번에), 섹션 순서 = 막 번호. 결과를 `mergeCombos`로 모아 `build/routes/act-N.json`(`{ act, commit, lines }`, `commit`은 위 커밋 전체 문자열)을 쓴다. 지원하지 않는 조각(`reward_quest`, `reward_vendor`, `copy`)이 나오면 실패. 실패는 종료 코드 1과 한 줄 메시지. 경로는 저장소 루트 기준(`tables.ts`와 같은 방식).

- [ ] **Step 1: 실패하는 시험 작성** — `route_lines.test.ts`:
  - `"top condition per line"`: `"a\n#ifdef LEAGUE_START\nb\n#endif\n#ifndef LIBRARY\nc\n#endif"` → 줄 2는 `{symbol:"LEAGUE_START",negate:false}`, 줄 5는 `{symbol:"LIBRARY",negate:true}`, 줄 0은 `null`.
  - `"nested condition rejected"`: `#ifdef A` 안의 `#ifdef B` → 오류 메시지에 `nested`.
  - `"conflicting_line_fails"`: 같은 줄 번호의 `area_after`가 조합 둘에서 다르면 `differs`.
  - `"unevaluated line fails"`: `stepLines`의 줄이 어느 조합에도 없으면 `never evaluated`.
  - `"merge keeps line order"`: 조합 둘의 합집합이 줄 번호 순.
- [ ] **Step 2: 실패 확인** — Run: `npm.cmd test --prefix tools/extract` / Expected: FAIL(모듈 없음)
- [ ] **Step 3: 사본 받기, 최소 수정, 구현**
- [ ] **Step 4: 통과와 실제 실행 확인**

Run: `npm.cmd test --prefix tools/extract` / Expected: PASS
Run: `npx.cmd --prefix tools/extract tsc --noEmit -p tools/extract` / Expected: 오류 없음
Run: `npm.cmd run --prefix tools/extract routes` / Expected: 종료 코드 0, `build/routes/act-1.json`…`act-10.json`. 막마다 `lines`의 `step` 수와 `sub` 수를 출력하고 보고서에 적는다(설계 §3.6은 합계 540, 168로 적었다. 다르면 숫자만 보고한다).

- [ ] **Step 5: Commit** — `git commit -m "feat(tools): exile-leveling 경로 추출"`(`build/`는 넣지 않는다)

### Task 9: `datapack-build` 골격, 빌드 설정, 예외 파일, `tables`

**Review:** per-task — persisted format

**Files:**
- Modify: `Cargo.toml`(`members`에 `crates/datapack-build`)
- Create: `crates/datapack-build/Cargo.toml`, `src/lib.rs`(모듈 공개), `src/main.rs`(CLI만), `src/config.rs`, `src/exceptions.rs`, `src/tables.rs`
- Create: `tools/datapack/build.toml`, `tools/datapack/exceptions.toml`
- Test: `crates/datapack-build/tests/tables.rs`, `crates/datapack-build/tests/fixtures/raw-mini/`(아래)

**Interfaces:**
- Consumes: Task 2 `Names`, `QuestRewards`, `Gems` 타입(같은 타입으로 쓴다), Task 1 Id 타입.
- Produces:
  - CLI(`clap` derive): `datapack-build [--patch <P>] [--build-dir build] [--repo .] <명령>`. Phase 1A 명령: `tables`, `convert-route`, `check --pack <폴더>`, `replay --pack <폴더>`, `anonymize-log <입력> <출력> [--from-line N --to-line M]`, `pack`. 이 태스크는 `tables`만 연결하고 나머지는 Task 10·11이 더한다. `--patch`가 없으면 `build.toml`의 `patch`.
  - `config.rs`: `pub struct BuildConfig { pub patch: String, pub tree_tags: Vec<String>, pub exile_leveling_commit: String, pub client_strings: Vec<String> }`(`deny_unknown_fields`), `pub fn load(repo: &Path) -> anyhow::Result<BuildConfig>`. `tools/datapack/build.toml` 값은 설계 82번 그대로(`patch = "3.29.3.4"`, `tree_tags = ["3.29.1", "3.28.0"]`, `exile_leveling_commit = "b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba"`, `client_strings = ["ItemDisplayStringClass", "ItemDisplayStringRarity"]`).
  - `exceptions.rs`: 설계 83번 스키마. `pub struct Exceptions { pub quest_rule: Vec<QuestRule>, pub allow_empty_ko: Vec<AllowEmptyKo>, pub npc_alias: Vec<NpcAlias>, pub extra_monster: Vec<ExtraMonster>, pub monster_name: Vec<MonsterName>, pub korean_search_gem: Vec<KoreanSearchGem> }`. 모든 항목에 `reason: String`, `checked_on: String`(`YYYY-MM-DD`). `QuestRule { quest: QuestId, gems: Vec<GemId>, target_offer: Option<OfferId>, skip: Option<bool> }`(`target_offer`와 `skip = true` 중 정확히 하나), `AllowEmptyKo { table: String, id: String }`, `NpcAlias { name: String, npc: NpcId }`, `ExtraMonster { monster: MonsterId }`, `MonsterName { name: String, area: AreaId, monster: MonsterId }`, `KoreanSearchGem { gem: GemId }`. `pub fn load(repo: &Path) -> anyhow::Result<Exceptions>`, `pub fn validate(&self, names: &Names) -> Vec<String>`(없는 `Id`, 같은 조건 중복, `checked_on` 형식). `tools/datapack/exceptions.toml` 시작 내용: 설계 §2.6의 exile-leveling 분할 세 가지(`a1q2`의 보조 젬 → `a1q2b`, `a1q4`의 Steelskin·Frostblink·Dash → `a1q4b`, `a2q9` 건너뜀). 젬 `Id`는 `build/raw`에서 찾고, 보조 젬 목록은 `a1q2` 보상 중 `SkillGems.IsSupport == true`인 것.
  - `tables.rs`: `pub fn run(raw_dir: &Path, cfg: &BuildConfig, ex: &Exceptions, out_dir: &Path) -> anyhow::Result<TablesReport>`. 입력 `build/raw/<patch>/tables/{English,Korean}/<표>.json`과 `extract-meta.json`(존재와 `patch` 일치만 검사). 출력은 `out_dir = build/pack-staging/<patch>/` 아래 `game/{names,quest_rewards,gems}.json`과, 데이터 팩에 넣지 않는 `build-cache/area_bosses.json`(`{ AreaId: [MonsterId] }`, 캠페인 지역의 `Bosses_MonsterVarietiesKeys`를 `Id`로 푼 것. Task 10이 `{kill|이름}`을 고를 때 읽는다). `TablesReport { pub rows: BTreeMap<String, usize>, pub duplicate_gem_names: Vec<(String, Vec<GemId>)> }`를 표준 출력에 사람이 읽게 찍는다.
  - 열 이름(3.29.3.4 추출에서 확인): `QuestRewards { RewardOffer, Characters[], Reward }`, `QuestRewardOffers { Id, QuestKey }`, `Quest { Id, Act, Name }`, `NPCTalk { NPCKey, QuestRewardOffersKey }`, `NPCs { Id, Name }`, `Characters { Id, Name }`, `Ascendancy { Id, Name, Character }`, `SkillGems { BaseItemTypesKey, IsSupport, IsVaalVariant }`, `BaseItemTypes { Id, Name, DropLevel, ItemClassesKey }`, `ItemClasses { Id, Name }`, `ClientStrings { Id, Text }`, `MonsterVarieties { Id, Name }`, `WorldAreas { Id, Name, Act, IsTown, Bosses_MonsterVarietiesKeys }`. 참조 값은 대상 표의 `_index`.
  - 규칙(설계 §2.2, §2.3 표): 행 고르기·추가 열은 §2.3 표 그대로. `gems.json`: `support = IsSupport`, `vaal = IsVaalVariant`, `required_level = DropLevel`(이 계획 "설계와 다르게 정한 것" 3). 보상은 `SkillGems`가 가리키는 젬만, NPC는 그 묶음을 가리키는 `NPCTalk` 행 전부의 `NPCKey`(중복 없이 `Id` 순). `quest_rule`은 조인 뒤 적용한다. 언어 사이는 같은 `_index` 행을 같은 행으로 본다(두 언어의 행 수가 다르면 실패).
  - 검사(실패하면 모두 모아 출력하고 종료 코드 1): 넣은 행의 한국어 이름이 비었고 `allow_empty_ko`에 없음; `Characters`·`Ascendancy` 영어 이름 중복; `ItemClasses` 젬 종류(`Active Skill Gem`, `Support Skill Gem`)의 한국어 이름 중복; 확인용 값 세 개가 한국어 결과에 없음; `exceptions.validate` 오류. 젬 이름 중복은 목록만 출력하고 실패하지 않는다.
- 픽스처 `raw-mini/`: `build/raw/3.29.3.4/`에서 위 열만 남기고 행을 줄인 13개 표 × 2언어와 `extract-meta.json`. `_index`는 줄인 뒤 0부터 다시 매기고 참조도 그에 맞춘다(작은 Node·Python 같은 일회용 스크립트로 만들고 스크립트는 커밋하지 않는다). 확인용 값 세 개와 `a1q1` 묶음(Witch 보상 포함), `Phase Run` 두 행을 남긴다.

- [ ] **Step 1: 실패하는 시험 작성** — `tests/tables.rs`는 `datapack_build::tables::run`을 직접 부른다:
  - `builds_mini_tables`: `raw-mini`로 `run` → 임시 폴더의 `names.json`을 `exile_core::datapack::Names`로 읽을 수 있고 `areas["1_1_town"].ko == "라이온아이 초소"`, `quest_rewards.json`의 `a1q1` 묶음에 `npcs`가 있고 Witch(`Metadata/Characters/Int/Int`) 보상 젬이 있다.
  - `deterministic_output`: 두 번 실행한 출력 파일 바이트가 같다.
  - `empty_korean_name_fails`: 임시 사본에서 한국어 `WorldAreas`의 한 행 `Name`을 `""`로 바꾸면 `Err`이고 메시지에 그 `Id`.
  - `duplicate_gem_names_reported_not_fatal`: 보고서의 `duplicate_gem_names`에 `위상 질주`가 두 `Id`와 함께 있다.
  - `exceptions_validate`: 없는 `GemId`를 쓴 `quest_rule`은 `validate`가 오류를 낸다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p datapack-build --test tables` / Expected: 컴파일 실패
- [ ] **Step 3: 구현과 픽스처 작성**
- [ ] **Step 4: 통과와 실제 실행 확인**

Run: `cargo test -p datapack-build --test tables` / Expected: PASS
Run: `cargo run -p datapack-build -- --patch 3.29.3.4 tables` / Expected: 종료 코드 0. 출력된 표별 행 수를 보고서에 적는다(설계 §2.3 기준값: `WorldAreas` 164, `BaseItemTypes` 693, `MonsterVarieties` 157. 다르면 숫자만 보고한다).

- [ ] **Step 5: Commit** — `git commit -m "feat(datapack-build): 표 조인과 이름 사전"`

### Task 10: `convert-route`

**Review:** per-task — persisted format

**Files:**
- Create: `crates/datapack-build/src/convert_route.rs`
- Modify: `crates/datapack-build/src/lib.rs`, `src/main.rs`
- Test: `crates/datapack-build/tests/convert_route.rs`, `crates/datapack-build/tests/fixtures/routes_act1.json`, `crates/datapack-build/tests/fixtures/converted_act1.toml`, `crates/datapack-build/tests/fixtures/names_act1.json`

**Interfaces:**
- Consumes: Task 8의 `build/routes/act-N.json` 형식; Task 9 staging `names.json`, `quest_rewards.json`, `Exceptions`; Task 3 `GuideFile`, `Section`, `Step`, `Icon`, `When`, `Bandit`.
- Produces: `pub fn convert_act(route: &RouteJson, names: &Names, rewards: &QuestRewards, ex: &Exceptions) -> Result<(String /* TOML 본문 */, Vec<String> /* 경고 */), ConvertError>`, `pub struct RouteJson { pub act: u8, pub commit: String, pub lines: Vec<RouteLine> }`, `pub struct RouteLine { pub line: u32, pub kind: LineKind /* step | sub */, pub cond: Option<RouteCond>, pub parts: Vec<serde_json::Value>, pub area_after: AreaId }`, `pub struct RouteCond { pub symbol: String, pub negate: bool }`. 명령 `convert-route`는 1~10막을 변환해 `tools/datapack/converted/act-N.toml`을 덮어쓴다. `guide/`는 읽지도 쓰지도 않는다.
- 규칙: 설계 §3.6 전부(줄과 구간, `target_area`, `passing` 기본값, 조각 대응표, 일반 글자, 조건 대응, `Id`, 결정적 출력, 이름 주석). 추가로 정하는 것:
  - 출력 TOML은 직접 문자열로 만든다(라이브러리 직렬화 순서에 기대지 않는다). 형식: 맨 위 `[meta]`(`format_version = 1`, `act = N`, `datapack_min = "3.29"`), 빈 줄, `[[section]]` + `id = "aN"`, 단계마다 빈 줄 + 두 칸 들여쓴 `[[section.step]]`과 필드. 필드 순서: `id`, `target_area`(줄 끝 주석 `# <한국어> / <English>`), `when`, `text`, `refs`, `sub`, `icons`, `quest`, `reward_offers`. 기본값인 필드는 쓰지 않는다. 문자열은 TOML 기본 문자열(`"…"`)로, `"`·`\`·제어 문자만 이스케이프한다.
  - `Id` 해시 입력은 설계 §3.6의 정규 JSON이다. 예: `text = "Kill {monster}"`, `sub = []`, `refs = {"monster":"monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal"}`, `when`의 세 축이 모두 `null`이면 해시 입력은 `{"refs":{"monster":"monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal"},"sub":[],"text":"Kill {monster}","when":{"bandit":null,"league_start":null,"library":null}}`이고 앞 6자리는 `1b6700`이다. `text = "{area} ➞ Waypoint"`, `sub = ["Talk to {npc}"]`, `refs = {"area":"area:1_1_town"}`, `when = { bandit = ["none","alira"], league_start = true }`이면 `487bbd`다.
  - `{kill|이름}`: `monsters` 영어 이름이 하나면 그것, 여럿이면 그 단계 `target_area`의 보스 목록에 든 것(보스 목록은 staging에 없으므로 `tables`가 `build/pack-staging/<patch>/build-cache/area_bosses.json`(`{ AreaId: [MonsterId] }`)을 함께 쓰고 이 태스크가 읽는다. 이 파일은 데이터 팩에 넣지 않는다), 그래도 여럿이면 `monster_name` 예외, 못 찾으면 원문 글자 그대로 두고 경고.
  - `{quest|Q}`: `reward_offers`는 `quest_rewards.json`에서 `quest == Q`인 묶음 전부(`Id` 순), `{quest|Q|O…}`는 적힌 것만. 모르는 묶음이면 실패.
- 픽스처: `routes_act1.json`은 Task 8 실제 출력 `build/routes/act-1.json`에서 앞 20줄 안팎을 잘라 만들고, `names_act1.json`은 필요한 이름만 든 `Names`, `converted_act1.toml`은 이 태스크의 결과를 사람이 설계 §3.6 표와 한 줄씩 대조해 확인한 뒤 고정한다(대조 결과를 보고서에 적는다).

- [ ] **Step 1: 실패하는 시험 작성** — `tests/convert_route.rs`:
  - `id_hash_examples`: 위 두 예의 해시가 `1b6700`, `487bbd`(공개 함수 `step_id_hash(text, sub, refs, when) -> String`).
  - `matches_fixture`: `routes_act1.json` 변환 결과가 `converted_act1.toml`과 바이트 단위로 같다.
  - `deterministic`: 두 번 변환 결과가 같다.
  - `identical_steps_get_suffix`: 같은 내용의 단계 줄 두 개를 넣으면 두 번째 `Id`가 첫 번째 + `.2`.
  - `fragment_table`: 조각마다 작은 입력으로 `text`·`refs`·`icons`(설계 §3.6 표의 각 행: `enter`, `waypoint|ID`, `waypoint`, `logout`, `portal|set`, `portal|use`, `kill` 찾음/못 찾음, `quest`, `arena`, `trial`, `ascend`, `crafting`, `dir`).
  - `unsupported_fragment_fails`: `{"type":"copy"}` 조각은 오류.
  - `condition_mapping`: `#ifndef LEAGUE_START` 줄은 `when = { league_start = false }`, `BANDIT_OAK` 부정은 `bandit = ["none", "alira", "kraityn"]`.
  - `converted_toml_parses`: 결과를 Task 3 `parse_file`로 읽을 수 있다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p datapack-build --test convert_route` / Expected: 컴파일 실패
- [ ] **Step 3: 구현과 픽스처 작성**
- [ ] **Step 4: 통과와 실제 실행 확인**

Run: `cargo test -p datapack-build --test convert_route` / Expected: PASS
Run: `cargo run -p datapack-build -- convert-route` / Expected: 종료 코드 0, `tools/datapack/converted/act-1.toml`…`act-10.toml`. 경고 수를 보고서에 적는다.

- [ ] **Step 5: Commit** — `git commit -m "feat(datapack-build): exile-leveling 경로를 가이드 TOML로 변환"`(`converted/`도 함께)

### Task 11: `check`, `replay`, `anonymize-log`, `pack`

**Files:**
- Create: `crates/datapack-build/src/check.rs`, `replay.rs`, `anonymize.rs`, `pack.rs`
- Modify: `crates/datapack-build/src/lib.rs`, `src/main.rs`
- Test: `crates/datapack-build/tests/anonymize.rs`, `crates/datapack-build/tests/pack.rs`, `crates/datapack-build/tests/fixtures/log_sample.txt`

**Interfaces:**
- Consumes: Task 2 `DataPack`, `Meta`; Task 3 `parse_file`; Task 4 `check`, `Guide`; Task 5 `parse_line`; Task 7 `replay_all`; Task 9 `BuildConfig`.
- Produces:
  - 가이드 읽기는 Task 4의 `guide_files_in` + `read_guide_files`를 쓴다(이 크레이트에 같은 함수를 다시 만들지 않는다).
  - `check --pack <폴더>`: `DataPack::load` 뒤 `<폴더>/guide/`를 읽고 `check`. 진단을 `파일:줄:열: 오류|경고 종류: 메시지` 형식으로 한 줄씩 찍고, 오류가 하나라도 있으면 종료 코드 1.
  - `replay --pack <폴더> [--lookahead 3]`: `replay_all` 결과를 `조합 변형 단계Id 지역Id` 한 줄씩 찍고 실패 수를 마지막 줄에 쓴다. 실패가 있으면 종료 코드 1.
  - `anonymize-log <입력> <출력> [--from-line N --to-line M]`: 설계 §5와 74번 규칙. `pub fn anonymize(input: &str) -> Result<String, AnonymizeError>`. 남기는 줄은 `parse_line`이 `Some`인 줄뿐. 이름 수집 대상 문장(`] ` 뒤): 레벨업, `: <이름> 님이 사망했습니다.`, `: <이름> 님이 지역에 들어왔습니다.`, `: <이름> 님이 지역에서 나갔습니다.`, `/whois` 응답(`: <이름>` 으로 시작하는 줄 중 레벨·직업이 든 줄, 형식은 구현자가 실제 로그에서 확인하고 패턴을 보고서에 적는다). 출력에 모은 이름이 하나라도 있으면 `AnonymizeError::NameLeft(이름 수)`(이름 자체는 오류 메시지에 넣지 않는다).
  - `pack`: `dist/exile-gpui-data-<patch>/`(있으면 지우고 다시)에 `game/`(staging 복사, `build-cache/`는 넣지 않는다), `guide/act-*.toml`(저장소 `guide/` 복사), `NOTICE-GGG.txt`(설계 §2.4 문장 + 추출 도구 `pathofexile-dat@16.0.1`, 패치, 트리 태그 "없음"), `meta.json`(`format_version = 1`, `tool_version = "datapack-build <CARGO_PKG_VERSION> (<git rev-parse --short HEAD 결과, 실패하면 unknown>)"`, `extractor`, `schema_hash`/`index_hash`는 `extract-meta.json`의 값에 `sha256:` 접두, `wiki_fetched_at = null`, `tree_tags = []`, `guide_source = { exile_leveling: build.toml 값, repo: 같은 git 결과 }`, `files`는 `meta.json`을 뺀 모든 파일의 `sha256:<hex>`(경로는 `/` 구분, 사전순))를 쓴다. 그다음 그 폴더를 `DataPack::load`로 읽고 가이드를 `check`한다. 오류가 하나라도 있으면 진단을 찍고 폴더를 지운 뒤 종료 코드 1. 통과하면 `dist/exile-gpui-data-<patch>.zip`(안의 최상위 폴더 `datapack/`, 항목 사전순, 수정 시각 고정 `1980-01-01 00:00:00`)을 만든다.
- `log_sample.txt`: 손으로 쓴 가짜 로그(가짜 이름 `가짜하나`, `가짜둘`). 지역 생성 3줄, `Web root` 1줄, `Backup Web root` 1줄, 레벨업 2줄(두 이름), 들어옴/나감 2줄(`가짜셋`), 사망 1줄, 채팅 1줄.

- [ ] **Step 1: 실패하는 시험 작성**
  - `anonymize.rs`: `keeps_only_allowlisted`(출력 줄 수 6, 모두 `parse_line`이 `Some`), `names_replaced_in_order`(`가짜하나` → `캐릭터1`, `가짜둘` → `캐릭터2`), `no_collected_name_left`(출력에 `가짜하나`, `가짜둘`, `가짜셋`이 없음), `range_option`(`--from-line 2 --to-line 4` 상당 인자에서 범위 밖 줄 없음).
  - `pack.rs`: `datapack-mini`(`exile-core` 픽스처 경로)를 staging처럼, Task 3 `valid/`를 `guide/`처럼 쓰는 임시 저장소 구조를 만들어 `pack` 함수를 부르면 폴더와 zip이 생기고, 폴더를 `DataPack::load`로 읽을 수 있고, `meta.files`의 해시가 실제 파일 해시와 같고, zip 안 모든 항목이 `datapack/`으로 시작한다. 같은 입력으로 두 번 만든 zip 바이트가 같다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p datapack-build --test anonymize --test pack` / Expected: 컴파일 실패
- [ ] **Step 3: 구현**
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS
- [ ] **Step 5: Commit** — `git commit -m "feat(datapack-build): 검사, 재생, 로그 익명화, 포장"`

### Task 12: 첫 데이터 팩 만들기와 재생 결과 기록

**Files:**
- Create: `guide/act-1.toml` … `guide/act-10.toml`(converted 복사), `crates/core/tests/fixtures/logs/act1_scene.txt`, `docs/phase1-replay.md`
- Modify: `THIRD_PARTY_NOTICES.md`(exile-leveling 절: 커밋, MIT 전문, `tools/extract/vendor/exile-leveling/` 파일 목록과 고친 곳 요약), `.github/workflows/ci.yml`(Windows·Ubuntu 모두 `cargo test -p datapack-build` 추가, Node 단계에 경로 시험은 기존 `npm test`가 포함), `crates/core/tests/log_parse.rs`(아래 시험 하나)

**Interfaces:**
- Consumes: Task 8~11의 명령 전부.

- [ ] **Step 1: 설계 §2.1의 유지관리자 순서를 그대로 실행**

```bash
npm.cmd ci --prefix tools/extract
npm.cmd run --prefix tools/extract routes
cargo run -p datapack-build -- --patch 3.29.3.4 tables
cargo run -p datapack-build -- --patch 3.29.3.4 convert-route
```
`tables` 단계는 P0-4에서 이미 받은 `build/raw/3.29.3.4/`를 쓴다(CDN을 다시 받지 않는다).

- [ ] **Step 2: 가이드 시작점 복사** — `tools/datapack/converted/act-N.toml`을 `guide/act-N.toml`로 복사한다(설계 84번 "처음 한 번만"). 내용은 고치지 않는다.
- [ ] **Step 3: 포장과 판정**

Run: `cargo run -p datapack-build -- --patch 3.29.3.4 pack` / Expected: 종료 코드 0. 실패하면 `check` 진단 전체를 `docs/phase1-replay.md`에 적고 멈춘다(가이드 내용을 고쳐 맞추지 않는다).
Run: `cargo run -p datapack-build -- check --pack dist/exile-gpui-data-3.29.3.4` / Expected: 종료 코드 0
Run: `cargo run -p datapack-build -- replay --pack dist/exile-gpui-data-3.29.3.4` / Expected: 결과를 그대로 `docs/phase1-replay.md`에 적는다. 실패 0이면 성공 기준 1 오프라인 판정 통과로, 아니면 실패 수와 조합·변형·단계·지역 목록(막별 합계 포함)을 적는다. 이 태스크는 실패를 고치지 않는다. 가이드 수정(`passing` 표시 등)은 소유자 검토 뒤 별도 작업이다.

- [ ] **Step 4: 익명화 장면 픽스처** — 저장소 루트의 `KakaoClient*.txt` 중 1막 시작(`1_1_1`)부터 2막 첫 지역까지가 든 구간을 `anonymize-log --from-line --to-line`으로 `crates/core/tests/fixtures/logs/act1_scene.txt`에 만든다. 원본 줄 번호 범위는 보고서에만 적는다. `log_parse.rs`에 `anonymized_scene_parses`(빈 줄이 아닌 모든 줄이 `Some`이고 첫 지역 이벤트가 `1_1_1`)를 더한다.
- [ ] **Step 5: 확인** — Run: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`, `npm.cmd test --prefix tools/extract` / Expected: 모두 통과
- [ ] **Step 6: Commit** — `git commit -m "feat: 첫 가이드와 데이터 팩, 재생 결과"`(`dist/`, `build/`는 넣지 않는다)
