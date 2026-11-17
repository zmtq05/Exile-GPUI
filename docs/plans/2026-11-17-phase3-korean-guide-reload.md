# Exile-GPUI Phase 3: 한국어 가이드, 사용자 사본, 다시 읽기 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 가이드 문장을 한국어로 직접 쓰고 조사 규칙으로 이름을 붙여 표시하며, 사용자 사본(`guide copy/reset`)과 외부 편집 후 다시 읽기를 더해 G10과 바뀐 성공 기준 5를 게임에서 판정할 수 있게 한다.

**Architecture:** 번역 층을 두지 않는다. `guide/act-N.toml`의 `text`·`sub`가 곧 화면에 보이는 한국어 문장이고, `core::guide::particle`이 `{이름:조사}`의 조사를 고른다. `sources`가 사용자 사본 순서, 감시 폴더, 사본 복사·되돌리기, 원본 변경 판정을 맡는다. `app`의 감시 스레드(`watch.rs`)가 `notify` 이벤트를 300ms 모아 스레드 안에서 가이드를 읽고 검사한 뒤 결과만 전경에 보낸다. CLI(`cli.rs`)는 같은 실행 파일의 인자 경로이며 뮤텍스를 잡지 않는다.

**Tech Stack:** 2B와 같다. `exile-app`에 `notify`, `clap`(workspace)을 더한다.

**Spec:** `docs/designs/exile-gpui.md` G10, CUJ 7, §3.3, §3.7, §4(여러 프로세스 쓰기), §13 Phase 3 행, Detailed Implementation Plan 19, 21, 31(Phase 3 몫), 49(`cli.rs`), 56, 84. **소유자 결정(2026-11-17)이 설계보다 우선한다:** 가이드는 한 번 만들어 두고 리그 업데이트 때 고친다. 영어 원문을 계속 참조하지 않는다. 그래서 설계의 G5, §3.4, 22, 60(표시 부분), 73, 85는 구현하지 않고 Task 7에서 설계 문서를 고친다. 선행: `docs/plans/2026-11-09-phase2b-detect-calibrate.md`의 모든 태스크.

**선행 관문 상태(2026-11-17):** `docs/ingame-checklist.md` "Phase 2B: 성공 기준 4"의 결과 칸이 모두 비어 있고 `docs/phase2-results.md`가 없다. 이 계획의 구현은 소유자가 Phase 2 통과를 판정하거나, 판정 전 착수를 명시적으로 승인한 뒤 시작한다.

## Global Constraints

- 2A·2B의 Global Constraints를 모두 따른다. GPUI 기준은 Zed `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`, 작업 전 `docs/gpui-guide.md`를 읽는다.
- 오버레이 창은 게임 전경을 가져오지 않는다. 새 버튼(원본 변경 알림)은 기존 알림 닫기 버튼과 같은 클릭 경로를 쓰고 창 활성화·포커스 호출을 더하지 않는다.
- **이름:** 지역·퀘스트·NPC·젬·몬스터 이름은 문장에 글자로 적지 않고 자리표시로만 쓴다. 표시할 때 데이터 팩의 한국어 이름으로 채운다.
- **조사(§3.3):** `{이름:조사}`에만 붙인다. 조사가 없는 자리표시(`{이름}`)는 이름만 넣는다. 그래서 아직 영어인 문장도 지금과 똑같이 보인다.
- **읽는 순서(§3.7), 파일마다:** `guide_dir`가 있으면 그 폴더만 → `<home>\guide\act-N.toml`(사용자 사본) → 데이터 팩 `guide\act-N.toml`. N은 1~10.
- **다시 읽기:** 변경 후 300ms 동안 더 바뀌지 않으면 읽는다. 오류가 있으면 직전 정상 내용을 유지하고 줄 번호가 있는 오류 목록을 알린다. `settings.toml`은 감시하지 않는다.
- **`state\guide_copies.json`:** CLI와 앱 모두 `store::update_atomic`으로 자기 파일 항목만 바꾼다(§4). 파일 키는 `act-N.toml`이다.
- 실제 로그·캐릭터 이름을 픽스처나 문서에 넣지 않는다.
- 커밋은 각 태스크의 마지막 단계에서만 하고 푸시하지 않는다. 실행하지 않은 확인을 통과로 적지 않는다.

## 설계와 다르게 정한 것(승인 대상)

1. **번역 파일, 원문 해시, "미번역"·"갱신 필요" 표시, `translations status`를 만들지 않는다(소유자 결정).** `guide/act-N.toml`의 문장을 한국어로 바꿔 쓴다. `DiagnosticKind`의 `MissingTranslation`·`StaleTranslation`·`UnusedTranslation`은 쓰는 곳이 없어지므로 지운다.
2. **`convert-route`와 `tools/datapack/converted/`는 그대로 둔다.** 영어로 남고, 리그가 바뀔 때 `git diff`로 경로 변경을 보는 참고 자료일 뿐이다. 앱과 데이터 팩은 읽지 않는다. 단계 `Id`는 이미 정해졌으므로 문장을 한국어로 바꿔도 바꾸지 않는다.
3. **`render_names`를 `render(pieces, refs, names)`로 바꾸고 옛 함수는 지운다.** 설계 21번의 `lang` 인자는 번역 층이 없어 필요 없다.
4. **변경된 파일 하나가 아니라 가이드 전체를 다시 읽는다.** 결과는 설계 56번의 파일별 `resolve_file`과 같고 상태가 줄어든다. 읽기와 검사는 감시 스레드에서 한다.
5. **다시 읽기 알림은 오류와 경고를 최대 5줄 + `외 N건`으로 보이고 전부를 로그에 쓴다.**
6. **`guide copy`는 이미 있는 사용자 사본을 덮어쓰지 않는다.** 건너뛰고 `이미 사본이 있습니다: <경로>`를 출력하며 종료 코드는 1이다.
7. **감시 시작 때 없는 폴더는 건너뛴다.** 사용자 `guide\`는 `AppDirs::ensure`가 만든다.
8. **한국어화는 1막 초안을 먼저 쓰고 소유자가 용어와 말투를 확인한 뒤 2~10막을 한다(Task 6).** 그 사이 영어와 한국어 문장이 섞여도 앱은 정상으로 돈다. Exile-UI 힌트 옮기기(84번)는 설계대로 사람의 일이므로 넣지 않는다.

## Review Focus

1. **편집기가 임시 파일에 쓰고 이름을 바꿔 저장**(대상 파일의 수정 이벤트가 없음): 다시 읽어야 한다 → Task 4 `rename_into_place_triggers_reload`.
2. **다시 읽은 가이드에서 지금 표시 중인 단계 `Id`가 사라짐**: 패닉 없이 가까운 위치로 옮겨야 한다 → Task 4 `reload_with_removed_current_step_relocates`.
3. **`guide_copies.json`에 항목이 있는데 사용자 사본 파일을 손으로 지움**: 원본 변경 알림을 내지 않고 데이터 팩 파일을 읽어야 한다 → Task 2 `stale_ignores_missing_user_copy`.
4. **이름이 라틴 문자나 괄호로 끝남**(데이터 팩에 한국어 이름이 영어 그대로인 항목): 틀린 조사 대신 `을(를)` 꼴이 나와야 한다 → Task 1 `latin_gives_both_forms`, `trailing_closers_skipped`.
5. **데이터 팩에 없는 `Id`를 조사와 함께 씀**: `{name}`만 남고 조사가 떠돌지 않아야 한다 → Task 1 `missing_name_keeps_slot_without_particle`.

---

### Task 1: 조사 규칙과 `render`

**Files:**
- Create: `crates/core/src/guide/particle.rs`, `crates/core/tests/particle.rs`
- Modify: `crates/core/src/guide/mod.rs`, `crates/core/src/guide/placeholder.rs`, `crates/core/src/lib.rs`(`DiagnosticKind`), `crates/app/src/session.rs`(호출부만), `render_names`와 지운 `DiagnosticKind`를 쓰는 다른 호출부·시험 전부

**Interfaces:**
- Produces:
  - `particle.rs`: `pub fn choose(word: &str, p: Particle) -> &'static str`. 받침 있음 → `을 이 은 과 으로 아`, 받침 없음 → `를 가 는 와 로 야`, 판정 불가 → `을(를) 이(가) 은(는) 과(와) 으로(로) 아(야)`.
    - 기준 글자: `word` 끝에서 `)` `]` `}` `'` `"` `’` `”` `.`를 반복해 건너뛴 마지막 글자. 남는 글자가 없으면 판정 불가.
    - 한글 음절(U+AC00..=U+D7A3): 종성 = (코드 − 0xAC00) mod 28. `Euro`는 종성 0 또는 8(ㄹ)이면 `로`.
    - 숫자: 0·3·6 받침 있음, 1·7·8 ㄹ 받침(`Euro`는 `로`, 나머지는 받침 있음), 2·4·5·9 받침 없음.
    - 그 밖: 판정 불가.
  - `placeholder.rs`: `pub fn render(pieces: &[Piece], refs: &BTreeMap<String, String>, names: &Names) -> String`. 이름 뒤에 `particle`이 있으면 `choose(이름, particle)`을 붙인다. 이름을 못 찾으면 `{name}`만 남기고 조사는 붙이지 않는다. `render_names`는 지운다.
  - `DiagnosticKind`에서 `MissingTranslation`, `StaleTranslation`, `UnusedTranslation`을 지운다(먼저 LSP 참조로 쓰는 곳을 확인한다).

- [ ] **Step 1: 실패하는 시험 작성** — `crates/core/tests/particle.rs`:
  - `batchim_and_no_batchim`: `choose("힐록", Eul) == "을"`, `choose("네사", Eul) == "를"`, `I`·`Eun`·`Gwa`·`A`도 같은 두 낱말로.
  - `rieul_takes_ro`: `choose("동굴", Euro) == "로"`, `choose("해안", Euro) == "으로"`, `choose("네사", Euro) == "로"`.
  - `digits_read_in_korean`: 끝 글자 `0`~`9` 각각에 대해 `Eul`은 `을 을 를 을 를 를 을 을 을 를`, `Euro`는 `으로 로 로 으로 로 로 으로 로 로 로`.
  - `latin_gives_both_forms`: `choose("Hillock", Eul) == "을(를)"`, `choose("", I) == "이(가)"`, `choose(")", Euro) == "으로(로)"`.
  - `trailing_closers_skipped`: `choose("힐록(보스)", Eul) == "를"`, `choose("\"동굴\".", Euro) == "로"`, `choose("네사’", Gwa) == "와"`.
  - `render_applies_particle`(기존 자리표시 시험 파일): 픽스처 이름으로 `"{boss:을} 처치"` → `<이름><조사> 처치`, `"Kill {boss}"` → `Kill <이름>`.
  - `missing_name_keeps_slot_without_particle`: 이름이 없는 ref의 `"{boss:을} 처치"` → `{boss} 처치`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test particle` / Expected: FAIL(컴파일 오류).
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test --workspace` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(core): 조사 규칙으로 자리표시 채우기"`

### Task 2: 읽는 곳, 사용자 사본, 원본 변경 판정

**Review:** per-task — persisted format, destructive operation

**Files:**
- Modify: `crates/core/src/guide/sources.rs`, `crates/core/tests/guide_sources.rs`, `crates/app/src/dirs.rs`, `crates/app/src/app.rs`(시작 때 호출부만), `load_guide`·`resolve_*`의 다른 호출부

**Interfaces:**
- Consumes: 기존 `state::guide_copies::{GuideCopies, GuideCopy}`, `store::{update_atomic, save_atomic_bytes}`.
- Produces(`sources.rs`):
  - `pub enum Origin { GuideDir, UserCopy, Pack }`.
  - `pub struct SourceDirs<'a> { pub guide_dir: Option<&'a Path>, pub user_dir: &'a Path, pub pack_dir: &'a Path }`. `user_dir`은 `<home>\guide`, `pack_dir`은 데이터 팩 루트다.
  - `pub fn resolve_file(name: &str, dirs: &SourceDirs) -> Option<ResolvedFile>`, `pub fn resolve_all(dirs: &SourceDirs) -> Vec<ResolvedFile>`.
  - `pub fn watch_dirs(dirs: &SourceDirs) -> Vec<PathBuf>`: `guide_dir`가 있으면 `[d]`, 없으면 `[user, pack\guide]`. 있는지는 확인하지 않는다.
  - `pub fn load_guide(dirs: &SourceDirs, pack: &DataPack) -> Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>`(기존 규칙, 인자만 바뀜). 옛 시그니처는 지운다.
  - `pub fn file_hash(path: &Path) -> io::Result<String>`(파일 바이트의 SHA-256 소문자 16진 전체).
  - `#[derive(Debug, PartialEq, Eq)] pub enum CopyOutcome { Copied, SkippedExists }`.
  - `pub fn copy_act(act: u8, user_dir: &Path, pack_dir: &Path, copies_file: &Path, pack_patch: &str) -> Result<CopyOutcome, String>`: 팩 파일이 없으면 `Err`, 사본이 있으면 `SkippedExists`, 아니면 `save_atomic_bytes`로 복사한 뒤 `update_atomic`으로 `{ base_hash: file_hash(팩 파일), pack_patch }`를 적는다.
  - `pub fn reset_act(act: u8, user_dir: &Path, copies_file: &Path, stamp: &str) -> Result<bool, String>`: 사본이 있으면 `user_dir\backup\act-N.toml.<stamp>`로 옮기고(`rename`) `true`. 그 뒤 `update_atomic`으로 키를 지운다(사본이 없어도). `stamp`는 UTC `YYYYMMDDHHMMSS`.
  - `pub struct StaleCopy { pub act: u8, pub pack_hash: String }`.
  - `pub fn stale_copies(copies: &GuideCopies, user_dir: &Path, pack_dir: &Path) -> Vec<StaleCopy>`: 항목 중 사용자 사본과 팩 파일이 모두 있고 `file_hash(팩 파일) != base_hash`인 것. 막 번호 오름차순.
  - `pub fn keep_copy(act: u8, pack_dir: &Path, copies_file: &Path) -> Result<(), String>`: 그 막 항목의 `base_hash`를 지금 팩 해시로 바꾼다.
- Produces(`dirs.rs`): `AppDirs`에 `pub user_guide: PathBuf`(`home\guide`), `pub guide_copies_file: PathBuf`(`state\guide_copies.json`). `ensure`가 `user_guide`를 만든다.

- [ ] **Step 1: 실패하는 시험 작성** — `crates/core/tests/guide_sources.rs`(임시 폴더):
  - `guide_dir_wins_and_ignores_user_copy`, `user_copy_before_pack`, `guide_dir_missing_file_not_filled_from_pack`(기존 규칙 유지).
  - `copy_then_resolve_switches_to_user_copy`, `reset_then_resolve_switches_back_to_pack`.
  - `copy_writes_base_hash_and_patch`(키 `act-3.toml`), `copy_does_not_overwrite_existing_copy`(사본 내용 그대로, `SkippedExists`), `copy_preserves_other_entries`, `copy_without_pack_file_errors`.
  - `reset_moves_to_backup_with_stamp`(`backup\act-3.toml.20261117101500`), `reset_without_copy_clears_entry_and_returns_false`.
  - `stale_when_pack_changed`, `not_stale_when_same`, `stale_ignores_missing_user_copy`, `keep_copy_updates_base_hash_and_clears_stale`.
  - `watch_dirs_with_and_without_guide_dir`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test guide_sources` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-core && cargo build --workspace` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(core): 사용자 사본 읽는 순서와 복사·되돌리기"`

### Task 3: CLI(`id`, `guide copy`, `guide reset`)

**Files:**
- Create: `crates/app/src/cli.rs`, `crates/app/tests/cli.rs`
- Modify: `crates/app/src/main.rs`, `crates/app/src/lib.rs`, `crates/app/Cargo.toml`(`clap`, `derive`), `crates/core/src/datapack/names.rs`(전체 이름 순회가 없으면 추가)

**Interfaces:**
- Consumes: Task 2 `copy_act`, `reset_act`, `CopyOutcome`, `AppDirs`. 기존 `platform::console::attach_parent_console`, `suggest::suggest`, `paths::datapack_dir`, `DataPack::load`.
- Produces:
  - `main.rs`: `std::env::args_os().len() > 1`이면 `attach_parent_console()` 뒤 `std::process::exit(cli::main())`. 아니면 지금의 `app::run()`. CLI 경로는 `single_instance`를 부르지 않는다.
  - `cli.rs`: `pub struct CliEnv { pub user_guide: PathBuf, pub guide_copies_file: PathBuf, pub pack_dir: PathBuf, pub guide_dir_set: bool }`, `pub fn main() -> i32`(설정·경로를 `app::run`과 같은 규칙으로 구해 `CliEnv`를 만들고 `run` 호출), `pub fn run(args: Vec<OsString>, env: &CliEnv, stamp: &str, out: &mut dyn Write) -> i32`.
  - 명령: `exile-gpui id <이름>`, `exile-gpui guide copy <막|all>`, `exile-gpui guide reset <막|all>`. `<막>`은 1~10, `all`은 1~10막 차례로.
  - `id`: 지역·퀘스트·NPC·젬·몬스터의 한국어·영어 이름에서 대소문자 구분 없는 부분 일치를 찾아 `<종류>:<Id>\t<한국어>\t<영어>`를 종류, `Id` 순으로 최대 20줄 출력하고 더 있으면 `외 N건`. 하나도 없으면 `suggest` 후보(최대 3)를 같은 형식으로 출력하고 종료 코드 1. 종류 접두는 가이드 `refs`와 같다(`area`, `quest`, `npc`, `gem`, `monster`).
  - `guide copy`: `복사: act-N.toml` 또는 `이미 사본이 있습니다: <경로>`. `guide reset`: `백업으로 옮김: act-N.toml` 또는 `사본이 없습니다: <N>막`. `guide_dir_set`이면 끝에 `guide_dir가 설정되어 있어 사용자 사본은 읽지 않습니다`.
  - 종료 코드: 0 성공, 1 실패 또는 `SkippedExists`가 하나라도 있음, 2 인자 오류(clap 메시지를 `out`에 쓴다).

- [ ] **Step 1: 실패하는 시험 작성** — `crates/app/tests/cli.rs`(임시 폴더, `datapack-mini` 픽스처): `copy_one_act_then_reset`, `copy_all_reports_each_act`, `copy_existing_returns_1_and_keeps_file`, `reset_without_copy_says_none`, `act_out_of_range_is_usage_error`(`guide copy 11`·`0`·`x` → 2), `id_finds_korean_and_english_substring`, `id_no_match_suggests_and_returns_1`, `id_caps_at_20_lines`, `guide_dir_set_adds_note`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test cli` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-app && cargo build --workspace` / Expected: PASS. 그 뒤 `cargo run -p exile-app -- guide copy 11`을 터미널에서 돌려 사용법 오류가 그 콘솔에 보이는지 확인하고 결과를 커밋 메시지 본문에 적는다(보이지 않으면 통과로 적지 않고 보고한다).
- [ ] **Step 5: 커밋** — `git commit -m "feat(app): id와 guide copy/reset 명령"`

### Task 4: 폴더 감시와 다시 읽기

**Review:** per-task — concurrency

**Files:**
- Create: `crates/app/src/watch.rs`, `crates/app/tests/watch.rs`
- Modify: `crates/app/src/session.rs`, `crates/app/src/omni.rs`, `crates/app/src/app.rs`, `crates/app/src/lib.rs`, `crates/app/Cargo.toml`(`notify`), `crates/app/tests/session.rs`

**Interfaces:**
- Consumes: Task 2 `watch_dirs`, `load_guide`. 기존 `log_pump` 방식의 `async_channel` 전달, `diagnostics_text`, `reload_templates`.
- Produces(`watch.rs`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum Target { Guide, SearchStrings }`.
  - `pub fn classify(path: &Path, guide_dirs: &[PathBuf], home: &Path) -> Option<Target>`: 부모 폴더가 `guide_dirs` 중 하나이고 파일 이름이 `act-N.toml`(N은 1~10, 다른 글자 없음)이면 `Guide`. 부모가 `home`이고 이름이 `search_strings.toml`이면 `SearchStrings`. 그 밖은 `None`.
  - `pub const QUIET: Duration = Duration::from_millis(300);`
  - `#[derive(Default)] pub struct Debounce { .. }` — `pub fn touch(&mut self, t: Target, now: Instant)`(그 대상의 마감을 `now + QUIET`로 민다), `pub fn due(&mut self, now: Instant) -> Vec<Target>`, `pub fn next_deadline(&self) -> Option<Instant>`.
  - `pub enum WatchResult { Guide(Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>), SearchStrings(Result<SearchStrings, UiNotice>) }`.
  - `pub struct WatchConfig { pub guide_dir: Option<PathBuf>, pub user_guide: PathBuf, pub pack_dir: PathBuf, pub home: PathBuf, pub search_strings_file: PathBuf, pub pack: Arc<DataPack> }`.
  - `pub fn spawn(cfg: WatchConfig) -> Result<(Watcher, async_channel::Receiver<WatchResult>), String>`: `notify::RecommendedWatcher`로 `watch_dirs`와 `home`을 `NonRecursive`로 감시한다(없는 폴더는 경고 로그 뒤 건너뜀). 이벤트의 모든 경로(이름 바꾸기는 양쪽)를 `classify`해 `Debounce::touch`. 종류를 가리지 않는다. `notify` 콜백은 채널에 넣기만 하고, 작업 스레드가 `recv_timeout(next_deadline)`으로 돌며 `due`가 내놓은 대상마다 `load_guide` 또는 `omni::reload_search_strings`를 불러 `send_blocking`한다. `Watcher`를 버리면 스레드가 끝난다.
- Produces(`session.rs`): `pub fn reload_guide(&mut self, guide: Guide) -> Result<(), UiNotice>`. 지금 슬롯 조건으로 보이는 단계가 없으면 `Err`(`현재 조건에 보이는 가이드 단계가 없습니다`)이고 옛 내용을 유지한다. 성공하면 가이드를 바꾸고 `progress.relocate(&view)`와 `apply_change`로 위치를 다시 맞추며 바뀌었으면 저장 대상으로 표시한다.
- Produces(`omni.rs`): `pub fn reload_search_strings(path: &Path) -> Result<SearchStrings, UiNotice>`. 파일이 없거나 읽기·검사 실패면 `Err`(줄 번호 포함)이고 기본 파일을 만들지 않는다.
- Produces(`app.rs`): `watch_pump`(전경).
  - `Guide(Ok)` → `reload_guide`. 성공하면 알림 `가이드를 다시 읽었습니다`에 경고 줄을 붙이고, 원본 변경 판정(Task 5)을 다시 한다.
  - `Guide(Err)`나 `reload_guide`의 `Err` → 알림 `가이드를 다시 읽지 못해 이전 내용을 유지합니다` + 진단 줄. 전부를 로그에 쓴다.
  - `SearchStrings(Ok)` → 열린 검색 목록과 휠 넘기기 모드를 끝내고 목록을 바꾼 뒤 `reload_templates`, 알림 `검색 문자열을 다시 읽었습니다`. `Err` → 직전 값 유지와 그 알림.
  - 진단 줄 형식은 `<파일 이름>:<줄>: <메시지>`, 최대 5줄 + `외 N건`.
  - 감시 시작 실패는 시작을 막지 않고 알림 `파일 변경 감시를 시작하지 못했습니다. 고친 뒤에는 다시 켜야 합니다`.

- [ ] **Step 1: 실패하는 시험 작성** —
  - `crates/app/tests/watch.rs`: `classify_accepts_only_act_files_in_watched_dirs`(`act-3.toml` 허용, `act-11.toml`·`act-3.toml.tmp`·`backup\act-3.toml.2026…`·`settings.toml`·하위 폴더의 `act-3.toml` 거부, `home\search_strings.toml` 허용), `debounce_waits_for_quiet`(0ms와 200ms에 `touch` → 499ms에 `due` 빈 값, 500ms에 한 번), `debounce_targets_independent`, `rename_into_place_triggers_reload`(실제 `spawn`: `act-1.toml.tmp`를 쓰고 `act-1.toml`로 이름을 바꾸면 5초 안에 `WatchResult::Guide` 하나), `burst_of_writes_coalesces`(100ms 안의 쓰기 다섯 번 → 결과 하나), `broken_guide_reports_err_with_line`.
  - `crates/app/tests/session.rs`: `reload_replaces_text`, `reload_with_removed_current_step_relocates`(표시 중인 단계 `Id`를 뺀 가이드로 다시 읽어도 `displayed()`가 패닉하지 않고 남은 단계를 가리킨다), `reload_with_no_visible_steps_keeps_old`.
  - `omni` 시험: `reload_search_strings_error_has_line_and_creates_no_file`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test watch --test session` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-app` / Expected: PASS(세 번 연속 돌려 파일 시스템 시험이 흔들리지 않는지 확인).
- [ ] **Step 5: 커밋** — `git commit -m "feat(app): 가이드·검색 문자열 다시 읽기"`

### Task 5: 원본 변경 알림

**Files:**
- Modify: `crates/app/src/session.rs`(`UiNotice`), `crates/app/src/ui/toast.rs`, `crates/app/src/app.rs`, `UiNotice`를 만드는 곳 전부, `crates/app/tests/`(알림 시험이 있는 파일)

**Interfaces:**
- Consumes: Task 2 `stale_copies`, `reset_act`, `keep_copy`. Task 4 `watch_pump`.
- Produces:
  - `session.rs`: `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum NoticeAction { ResetCopy { act: u8 }, KeepCopy { act: u8 } }`, `impl NoticeAction { pub fn label(self) -> &'static str }`(`"기본으로 되돌리기"`, `"사본 유지"`), `UiNotice { pub key: String, pub text: String, pub actions: Vec<NoticeAction> }`, `impl UiNotice { pub fn new(key: impl Into<String>, text: impl Into<String>) -> Self }`(`actions` 빈 값). 기존 생성 지점은 `UiNotice::new`로 옮긴다.
  - `app.rs`: `fn stale_notices(copies: &GuideCopies, user_dir: &Path, pack_dir: &Path) -> Vec<UiNotice>`. 막마다 하나: 키 `stale-copy-<N>`, 글 `기본 가이드 <N>막이 바뀌었습니다. 사용자 사본은 이전 기준입니다`, `actions = [ResetCopy, KeepCopy]`. `guide_dir`가 설정돼 있으면 부르지 않는다. 시작 때와 가이드 다시 읽기 뒤에 부른다.
  - `toast.rs`: 알림에 `actions`가 있으면 닫기 버튼과 같은 방식의 버튼을 그리고, 누르면 `ToastEvent::Action(NoticeAction)`을 내고 그 알림을 닫는다.
  - `app.rs` 처리: `ResetCopy` → `reset_act(act, .., <지금 UTC stamp>)`, 성공 알림 `<N>막을 기본 가이드로 되돌렸습니다`(다시 읽기는 Task 4의 감시가 한다). `KeepCopy` → `keep_copy`. 실패하면 오류 글을 알림으로 낸다. 파일 작업은 `cx.background_spawn`에서 한다.

- [ ] **Step 1: 실패하는 시험 작성** — `stale_notice_per_act_with_two_actions`, `keep_then_no_notice`, `reset_then_no_notice_and_backup_exists`, `action_labels`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app` / Expected: 새 시험 FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-app` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(app): 원본 변경 알림과 되돌리기·사본 유지"`

### Task 6: 가이드 한국어화

**Files:**
- Modify: `guide/act-1.toml` … `guide/act-10.toml`(`text`, `sub`만)

**Interfaces:**
- Consumes: Task 1 `render`, 기존 `datapack-build check`.
- 규칙:
  - `text`와 `sub`의 문장만 한국어로 바꾼다. `id`, `target_area`, `when`, `refs`, `icons`, `quest`, `reward_offers`, 이름 주석, 파일 순서는 건드리지 않는다.
  - 원문에 있던 자리표시는 모두 남기고 새로 만들지 않는다. 이름을 글자로 옮겨 적지 않는다.
  - 조사가 필요하면 `{이름:조사}`를 쓴다(받침 있는 쪽 형태: `을`, `이`, `은`, `과`, `으로`, `아`).
  - 기호(`➞`, 화살표 글자)와 `{{`, `}}`는 그대로 둔다.
  - `tools/datapack/converted/`는 고치지 않는다.

- [ ] **Step 1: 1막 초안** — `guide/act-1.toml`을 위 규칙으로 바꾼다.
- [ ] **Step 2: 확인** — Run: 데이터 팩을 다시 묶고 `cargo run -p datapack-build -- check --pack <데이터 팩 폴더>`(README의 빌드 순서대로) / Expected: 오류 0. 1막 문장 중 한글이 없는 것을 `rg`로 찾아 의도한 것(기호뿐인 줄 등)만 남았는지 본다.
- [ ] **Step 3: 소유자 확인** — 용어·말투·조사 쓰임을 소유자가 본다. 고칠 점을 받아 반영한다. 확인 전에는 커밋하지 않는다.
- [ ] **Step 4: 커밋** — `git commit -m "docs(guide): 1막 문장을 한국어로"`
- [ ] **Step 5: 2~10막** — Step 3에서 정한 용어로 막마다 Step 1~2를 반복하고 막 단위로 커밋한다(`docs(guide): N막 문장을 한국어로`). 소유자가 막마다 볼지 한꺼번에 볼지는 Step 3에서 정한다.

### Task 7: 설계 문서, README, 게임 안 점검표, 코드 지도

**Files:**
- Modify: `docs/designs/exile-gpui.md`, `README.md`, `docs/ingame-checklist.md`, `docs/gpui-guide.md`

**Interfaces:**
- 설계 문서: §0 결정 기록에 "가이드 문장은 한국어로 직접 쓴다. 번역 파일·원문 해시·미번역/갱신 필요 표시 없음(소유자, 2026-11-17)" 한 줄을 더하고, 그 결정에 맞게 G5(문장은 한국어, 이름은 데이터 팩 이름과 조사), CUJ 7, §3.1 `text`/`sub` 설명, §3.3 마지막 항목, §3.4(삭제하고 결정만 남김), §3.6(변환 결과는 참고용), §3.7(번역 파일 언급 삭제), §13 Phase 3 행, "진행 순서" Phase 3 행, 19·21·22·31·56·60·73·84·85번, 대안 표의 해당 줄을 고친다. 기각한 번역 층은 대안 표에 "기각(소유자)"으로 남긴다. Phase 4의 `[templates] buy_gem` 문장은 코드의 한국어 문장으로 둔다고 §3.5에 적는다.
- README: `exile-gpui id`·`guide copy`·`guide reset` 사용법과 출력, 사용자 사본 위치와 백업 위치, 원본 변경 알림의 두 버튼, 다시 읽기 대상(가이드·`search_strings.toml`)과 대상이 아닌 것(`settings.toml`은 다시 켜야 함), 유지관리자가 리그 업데이트 때 가이드를 고치는 흐름(`convert-route` → `git diff tools/datapack/converted/` → `guide/` 수정). "설정·검색 목록 수정 후 재시작" 문장(`README.md:40`)을 새 동작에 맞게 고친다.
- 점검표 "Phase 3" 절. 모든 항목은 [미검증]으로 시작하고 날짜·결과·비고 표를 둔다.
  - 한국어 문장에서 조사가 이름에 맞게 보임(받침 있는 이름, 없는 이름, ㄹ 받침 + `으로`).
  - `guide copy 1` 뒤 사본을 외부 편집기로 고쳐 저장 → 게임을 전경에 둔 채 반영되고 전경이 바뀌지 않음.
  - 사본에 문법 오류와 알 수 없는 `Id`를 넣어 저장 → 줄 번호가 있는 알림, 화면은 이전 내용 유지. 고치면 다시 반영.
  - 소유자가 쓰는 편집기(이름 기록)의 저장 방식에서도 반영.
  - `search_strings.toml`을 고쳐 저장 → 다음 omni-key와 범용 키에 반영, 오류면 직전 값 유지.
  - 데이터 팩의 1막 파일을 바꾼 뒤 원본 변경 알림과 두 버튼 각각의 결과.
  - `guide reset 1` 뒤 데이터 팩 내용으로 돌아감. 앱이 도는 중에 CLI를 실행해도 "이미 실행 중" 상자가 뜨지 않음.
  - 표시 중인 단계가 지워진 가이드를 저장했을 때 화면과 진행.
- `docs/gpui-guide.md` 코드 지도: `watch.rs`, `cli.rs`, 알림 버튼 경로.

- [ ] **Step 1: 문서 작성** — 실행하지 않은 확인을 통과로 적지 않는다.
- [ ] **Step 2: 전체 확인** — Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` / Expected: 통과.
- [ ] **Step 3: 커밋** — `git commit -m "docs: Phase 3 설계 갱신, README, 게임 안 점검표"`

---

## 실행 순서

Task 1 → Task 2 → Task 3 → Task 4 → Task 5 → Task 7. Task 6은 Task 1 뒤 언제든 따로 진행하며 소유자 확인이 끼므로 다른 태스크를 막지 않는다. Phase 3 통과 판정은 Task 7의 점검표를 소유자가 게임에서 돌린 뒤 `docs/phase3-results.md`에 적는다.
