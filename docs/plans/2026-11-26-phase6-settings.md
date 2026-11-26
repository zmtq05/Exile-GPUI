# Exile-GPUI Phase 6: 통합 설정의 나머지 항목 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 설정 창에 `입력`(단축키 눌러서 기록 + 키 입력 타이밍)과 `고급`(`[paths]`·`[progress]`·`[capture]`·`[debug]`) 항목을 더하고, `다시 시작해서 적용` 한 번으로 바뀐 값만 `settings.toml`에 쓴 뒤 앱을 다시 띄워 같은 항목을 연다.

**Architecture:** `core::settings`가 범위 검사, 기준·대기 설정의 차이 계산, 주석을 보존하는 일반 저장, 칸별 검사(충돌 포함)를 순수 함수로 맡는다. `app`은 키 기록 변환과 대기 설정 모델(GPUI 무관 순수 코드), 설정 창의 두 항목과 적용 띠, 재시작 흐름을 맡는다. `platform`은 옛 프로세스 종료 대기 하나를 더한다.

**Tech Stack:** Rust 1.100.0(`rust-toolchain.toml`), edition 2024. GPUI는 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`. 기존 workspace 의존성(`toml`, `toml_edit`, `serde`, `windows` 0.62)만 쓴다. 새 의존성은 추가하지 않는다.

**Spec:** `docs/designs/2026-11-26-phase6-settings.md`(이하 "설계"). 기준 문서는 `docs/designs/exile-gpui.md` §4, `docs/gpui-guide.md` §1·§2 "일반 설정 창" 행.

## 기준선

- 2026-11-26 `main` `51e14ce`에서 `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` 모두 종료 0(에이전트 실행).
- 전체 빌드 전에 Z: 여유 공간을 확인한다(`target/`은 수십 GB).

## Global Constraints

- **보존:** 커밋은 실행 방식이 정한 작업 브랜치에만 하고 푸시하지 않는다. 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`, `KakaoClient*.txt`, `docs/reviews/`, `docs/designs/2026-11-20-ui-redesign.md`, 루트의 추적되지 않는 파일(`PresentMon-x64.exe` 등). 실제 로그 원문·캐릭터명·계정·채팅을 문서·픽스처·커밋에 옮기지 않는다.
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
- **가이드 갱신:** `docs/gpui-guide.md` §2의 파일·심볼이나 창·입력 경로를 바꾸면 같은 변경에서 §2 "일반 설정 창" 행을 고친다.
- **문구:** 사용자에게 보이는 문구는 설계와 아래 작업에 적힌 한국어 그대로 쓴다.
- **멈춤 조건:** Task 1에서 Alt 조합이 GPUI `KeyDownEvent`로 오지 않으면 계획 실행을 멈추고 소유자에게 묻는다(설계 §8). 다른 입력 경로로 바꾸지 않는다.

## Review Focus

1. **손으로 고친 `settings.toml`:** CRLF, 인라인 표(`hotkeys = { omni = "F2" }`), 점 표기(`timing.copy_wait_ms = 50`), 값 뒤 주석, 절이 아예 없는 파일. 기대: 바꾼 키의 값만 바뀌고 나머지 바이트는 그대로. → Task 2 시험.
2. **Shift가 섞인 키와 비 US 배열:** `Shift+1`이 `!`로, `Shift+``가 `~`로 들어오는 경우. 기대: `Shift+1`, ``Shift+` ``로 기록. → Task 3 시험.
3. **옛 프로세스가 늦게 끝남·이미 없음:** 저장이 오래 걸려 옛 프로세스가 몇 초 남거나, PID가 이미 없는 경우. 기대: 새 프로세스는 기다린 뒤 시작하고, 15초 넘으면 "이미 실행 중입니다"로 끝나며 두 훅이 겹치지 않는다. → Task 5 시험.
4. **선택 단축키끼리·게임 키와의 충돌:** `universal`과 `toggle_guide`를 같은 키로, `game_passive_tree = "Esc"`. 기대: 앞은 충돌 오류, 뒤는 허용. → Task 2 시험.
5. **범위 밖 값이 든 기존 파일:** `copy_wait_ms = 5000`. 기대: 시작 때 줄 번호가 있는 파싱 오류 알림과 기본값 실행(기존 동작과 같은 경로). → Task 2 시험.

---

## 파일 구성

| 경로 | 책임 | 작업 |
| --- | --- | --- |
| `docs/designs/2026-11-26-phase6-settings.md` §8 | GPUI 키 입력 확인 결과 | 1 |
| `crates/core/src/settings.rs` | 범위 상수·파싱 검사, `SettingEdit`, `changed_edits`, `save_edits`, `save_settings`, `validate`, `save_ui` 이전 | 2 |
| `crates/core/tests/settings.rs` | 위 시험 | 2 |
| `crates/app/src/ui/hotkey_record.rs` (새) | GPUI 키 입력 → `Hotkey` 기록 결과 | 3 |
| `crates/app/src/ui/pending_settings.rs` (새) | 대기 설정, 변경 수, 되돌리기, 칸별 오류 | 3 |
| `crates/app/tests/hotkey_record.rs`, `pending_settings.rs` (새) | 위 시험 | 3 |
| `crates/app/src/ui/settings_window.rs`, `ui/mod.rs` | `입력`·`고급` 항목, 기록 상태, 적용 띠, `SettingsEvent::ApplyRestart` | 4 |
| `crates/app/tests/settings_window.rs` | 위 시험 | 4 |
| `crates/app/src/app.rs`, `crates/app/src/restart.rs` (새), `crates/app/src/lib.rs` | 정상 종료 함수 추출, 재시작, 시작 때 항목 열기 | 5 |
| `crates/platform/src/process.rs` (새), `crates/platform/src/lib.rs` | `wait_process_exit` | 5 |
| `crates/app/tests/restart.rs`, `crates/platform/tests/process.rs` (새) | 위 시험 | 5 |
| `docs/designs/exile-gpui.md`, `docs/gpui-guide.md`, `README.md`, `docs/ingame-checklist.md` | 문서 반영(설계 §7.7) | 6 |

의존: 1 → 2 → 3 → 4 → 5 → 6. 2와 3은 파일을 나누지 않지만 3이 2의 `validate`를 쓰므로 순서대로 한다.

---

### Task 1: GPUI 키 입력 확인

**Files:**
- Modify: `docs/designs/2026-11-26-phase6-settings.md` (§8 끝에 "확인 결과" 소절)

**Interfaces:**
- Produces: Task 3·4가 기대하는 입력 사실(Alt·Win·Tab·Enter·Space·F10의 `KeyDownEvent` 도달 여부)

- [ ] **Step 1:** Cargo git 체크아웃(`~/.cargo/git/checkouts/zed-*/05c9390*/crates/gpui*`)에서 Windows 플랫폼의 `WM_SYSKEYDOWN`·`WM_KEYDOWN` 처리와 `Modifiers::platform` 채우는 곳, 그리고 `Tab`·`Enter`·`Space`를 뷰 전에 소비하는 기본 키맵·포커스 처리가 있는지 읽는다. 다른 버전의 소스나 웹 문서로 대신하지 않는다.
- [ ] **Step 2:** 설계 §8 끝에 항목별 결과를 `파일:줄` 근거와 함께 적는다. 정적 소스 확인이므로 실제 키 입력은 [미검증]으로 둔다.
- [ ] **Step 3:** Alt 조합이 `KeyDownEvent`로 오지 않으면 여기서 멈추고 결과를 보고한다. 오면 커밋한다.

```bash
git add docs/designs/2026-11-26-phase6-settings.md
git commit -m "docs: Phase 6 설정 키 기록의 GPUI 입력 경로 확인"
```

### Task 2: core 설정 범위, 일반 저장, 검사

**Review:** per-task — persisted format

**Files:**
- Modify: `crates/core/src/settings.rs`
- Test: `crates/core/tests/settings.rs`

**Interfaces:**
- Consumes: `exile_core::input::bindings::{build_tables, BindingError}`, `ResolvedKey`, `core::state::store::save_atomic_bytes`
- Produces:
  - 범위 상수 `pub const COPY_WAIT_MS_RANGE: RangeInclusive<u32> = 0..=2000;` `PASTE_DELAY_MS_RANGE = 0..=2000;` `WHEEL_THROTTLE_MS_RANGE = 0..=5000;` `LOOKAHEAD_STEPS_RANGE = 0..=20;` `TOLERANCE_RANGE = 0..=255;` 기존 `LONG_PRESS_MS_RANGE`는 `pub`으로.
  - `pub enum SettingKey { /* [paths] 5, [hotkeys] 9, [timing] 5, lookahead_steps, tolerance, [debug] 3 */ }` — `fn section(self) -> &'static str`, `fn name(self) -> &'static str`(TOML 키 이름), `pub const ALL: [SettingKey; 24]`. `[ui]`는 포함하지 않는다.
  - `pub struct SettingEdit { pub section: &'static str, pub key: &'static str, pub value: toml_edit::Value }`
  - `pub fn changed_edits(base: &Settings, pending: &Settings) -> Vec<SettingEdit>` — `SettingKey::ALL` 순서, 다른 키만. 단축키는 `Hotkey::label()`, `None`은 `""`, `game_exe_names`는 문자열 배열.
  - `pub fn save_edits(path: &Path, edits: &[SettingEdit]) -> Result<Settings, SettingsSaveError>` — 지금 `save_ui`의 span 교체·빠진 키 삽입·인라인 표·점 표기·줄 끝 보존을 절 이름 일반화로 옮긴다. 파일이 없으면 `DEFAULT_SETTINGS_TOML`에서 시작. 쓰기 전 원문 전체 `Settings::parse` 실패면 `InvalidSettings(Diagnostic)`. 편집 결과를 다시 파싱해 돌려준다.
  - `pub fn save_settings(path: &Path, base: &Settings, pending: &Settings, resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>) -> Result<(), SettingsSaveError>` — `changed_edits` → 편집 → 재파싱 결과의 바꾼 키가 `pending`과 같은지 확인(`Mismatch`) → 재파싱 결과로 `build_tables`(`Binding(BindingError)`) → 둘 다 통과해야 `save_atomic_bytes`.
  - `pub enum SettingsSaveError` — 기존 `UiSaveError`의 변형을 옮기고 `Mismatch`, `Binding(BindingError)`를 더한다. `UiSaveError`는 지운다(`save_ui`도 이 오류를 쓴다).
  - `pub fn save_ui(path: &Path, ui: &Ui) -> Result<(), SettingsSaveError>` — 네 값 범위 검사 후 `save_edits`로 `[ui]` 네 값을 쓴다(동작 유지).
  - `pub struct FieldError { pub key: SettingKey, pub message: String, pub warning: bool }`
  - `pub fn validate(pending: &Settings, last_edited: Option<SettingKey>, path_exists: impl Fn(&str, bool) -> bool, resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>) -> Vec<FieldError>` — 범위 밖 숫자, 빈 `game_exe_names`, `build_tables` 오류, 존재하지 않는 경로 경고(`path_exists(path, is_file)`, `log_file`만 파일). `Conflict{first, second}`는 `last_edited`가 둘 중 하나면 그 칸에만, 아니면 두 칸 모두에 `"{상대 이름}과(와) 같은 키입니다"`. 상대 이름은 `pub fn binding_label(name: &'static str) -> &'static str`(예: `"tree_q"` → `"트리 도식의 Q"`, `"wheel_esc"` → `"휠 넘기기의 Esc"`, `"omni"` → `"omni 키"`; 실제 이름은 `bindings.rs`의 문자열을 따른다). `Resolve`는 `"이 키를 이 키보드에서 찾을 수 없습니다"`. 경로 경고 `"경로가 없습니다"`(warning=true). 빈 실행 파일 이름 `"실행 파일 이름이 하나 이상 있어야 합니다"`. 범위 `"{min}~{max} 사이여야 합니다"`.

- [ ] **Step 1: 실패하는 시험을 쓴다** (`crates/core/tests/settings.rs`). 시험용 `resolve`는 `Hotkey`를 스캔 코드로 바꾸는 결정적 가짜 함수다(같은 키 → 같은 값).
  - `copy_wait_ms_out_of_range_is_parse_error_with_line`: `"[timing]\ncopy_wait_ms = 5000\n"` → `Err`, `line == 2`. 같은 방식으로 `paste_delay_ms = 2001`, `wheel_throttle_ms = 5001`, `lookahead_steps = 21`, `tolerance = 256`.
  - `changed_edits_lists_only_differences_in_order`: 기본 `Settings`에서 `omni`를 `Ctrl+Q`, `toggle_debug`를 `Some(F9)`, `universal`을 그대로 → 두 편집, `("hotkeys","omni","Ctrl+Q")`, `("hotkeys","toggle_debug","F9")` 순서.
  - `save_edits_preserves_comments_crlf_and_other_values`: CRLF 원문(`DEFAULT_SETTINGS_TOML`의 `\n`을 `\r\n`으로)에서 `copy_wait_ms`만 50 → 결과 바이트가 원문에서 그 값 `100`→`50`만 다르다.
  - `save_edits_inline_and_dotted_tables`: `hotkeys = { omni = "F2" }`에서 `omni` 교체와 빠진 `universal` 삽입, `timing.copy_wait_ms = 50` 교체.
  - `save_edits_creates_missing_section`: `[debug]`가 없는 파일에 `panel = true` → `[debug]` 절이 끝에 생기고 기존 줄은 그대로.
  - `save_edits_refuses_unparsable_file`: `"[timing]\ncopy_wait_ms = \"x\"\n"` → `InvalidSettings`, 파일 바뀌지 않음.
  - `save_settings_rejects_conflict_from_external_edit`: 파일의 `guide_next = "F5"`(외부 편집), base는 기본, pending은 `guide_prev = F5` → `Err(Binding(Conflict{..}))`, 파일 그대로.
  - `validate_conflict_marks_last_edited_only`: pending `omni = Q`, `last_edited = Some(Omni)` → `Omni` 칸 하나에 `"트리 도식의 Q과(와) 같은 키입니다"`.
  - `validate_optional_hotkeys_conflict_both_fields`: `universal`과 `toggle_guide` 둘 다 `F6`, `last_edited = None` → 두 칸 모두 오류.
  - `validate_allows_game_passive_tree_esc`: `game_passive_tree = Esc` → 오류 없음.
  - `validate_empty_exe_names_and_missing_path_warning`: `game_exe_names = []`, `datapack_dir = "Z:/없음"`(`path_exists`가 false) → 오류 하나, 경고 하나(`warning == true`).
  - 기존 `save_ui` 시험은 `SettingsSaveError` 이름으로 고쳐 계속 통과해야 한다.
- [ ] **Step 2:** `cargo test -p exile-core --test settings` → 새 시험이 컴파일 실패 또는 FAIL.
- [ ] **Step 3:** 위 Interfaces를 `crates/core/src/settings.rs`에 구현한다. 새 범위는 기존 `long_press_ms`처럼 `deserialize_with`로 검사한다. `UiSaveError` 사용처(`crates/app`)를 `SettingsSaveError`로 옮긴다(`lsp` references로 전부 찾는다).
- [ ] **Step 4:** `cargo test -p exile-core --test settings` PASS, `cargo build --workspace` 종료 0.
- [ ] **Step 5:** 커밋.

```bash
git add crates/core/src/settings.rs crates/core/tests/settings.rs crates/app
git commit -m "feat(core): 설정 범위 검사와 바꾼 키만 쓰는 일반 저장"
```

### Task 3: app 키 기록 변환과 대기 설정 모델

**Files:**
- Create: `crates/app/src/ui/hotkey_record.rs`, `crates/app/src/ui/pending_settings.rs`
- Modify: `crates/app/src/ui/mod.rs`
- Test: `crates/app/tests/hotkey_record.rs`, `crates/app/tests/pending_settings.rs`

**Interfaces:**
- Consumes: `LocalKey<'_>`(`ui::settings_window`), `exile_core::settings::{Hotkey, KeyName, Modifiers as HotkeyModifiers, Settings, SettingKey, FieldError, validate}`
- Produces:
  - `pub enum RecordOutcome { Recorded(Hotkey), Cancel, Unsupported, Pending }`
  - `pub fn record_key(key: LocalKey<'_>, shifted: &dyn Fn(Keystroke) -> Keystroke, allow_esc: bool) -> RecordOutcome` — 수정키만이면 `Pending`, `is_held`면 `Pending`, 수정키 없는 `Esc`는 `allow_esc`면 `Recorded(Esc)` 아니면 `Cancel`, 지원하지 않는 키는 `Unsupported`, `LocalKey::Capslock`에서 켜짐 상태가 바뀌었으면 `Recorded(CapsLock + 그때 수정키)`. 키 이름 대응은 `closes_settings`의 대응을 거꾸로 쓴다(`"f1"`~`"f24"`, `"a"`~`"z"`, `"0"`~`"9"`, `` "`" ``, `"tab"`, `"space"`, `"escape"`, `"enter"`). Shift+숫자·백틱은 `shifted`로 바뀐 글자를 되돌려 맞춘다. `Modifiers::platform` → `Win`, `function` 무시.
  - `pub struct PendingSettings` — `fn new(base: Settings) -> Self`, `fn base(&self) -> &Settings`, `fn pending(&self) -> &Settings`, `fn set(&mut self, key: SettingKey, value: PendingValue)`, `fn revert(&mut self)`, `fn changed_count(&self) -> usize`(= `changed_edits(base, pending).len()`), `fn errors(&self) -> &[FieldError]`, `fn has_errors(&self) -> bool`(warning 제외). `set` 뒤에 `validate(pending, Some(key), path_exists, resolve)`로 오류를 다시 계산한다. `path_exists`·`resolve`는 `new_with(base, path_exists, resolve)`로 주입하고, 앱 기본값은 `std::path::Path` 확인과 `exile_platform::keys::resolve`다.
  - `pub enum PendingValue { Hotkey(Option<Hotkey>), Number(u32), Text(String), Bool(bool) }` — `Text`는 경로와 `game_exe_names`(쉼표 분리·공백 제거·빈 조각 버림). 숫자 칸의 글자 해석 실패는 호출자가 `FieldError`로 따로 들고 있지 않도록 `fn set_number_text(&mut self, key: SettingKey, text: &str)`가 처리하고 오류 `"숫자를 입력해 주세요"`를 남긴다.

- [ ] **Step 1: 실패하는 시험을 쓴다.**
  - `hotkey_record.rs`: `letter_with_modifiers_records_normalized`(Ctrl+Shift+`f5` → `Ctrl+Shift+F5`의 `label()`), `modifier_only_is_pending`, `held_repeat_is_pending`, `shifted_digit_records_shift_digit`(`shifted`가 `"!"`를 주는 경우 `Shift+1`), `shifted_backtick_records_shift_backtick`, `escape_cancels_unless_allowed`(`allow_esc=false` → `Cancel`, `true` → `Recorded(Esc)`), `ctrl_escape_records_even_when_not_allowed`, `capslock_change_records_capslock`, `unsupported_key_is_unsupported`(`"home"`, `"f25"`), `win_modifier_maps_to_win`.
  - `pending_settings.rs`: `changed_count_counts_and_uncounts`(같은 값으로 되돌리면 0), `revert_clears_changes_and_errors`, `conflict_error_follows_last_edit`, `exe_names_text_is_split_and_trimmed`(`" a.exe, ,b.exe "` → `["a.exe","b.exe"]`), `number_text_not_a_number_is_error`, `warning_does_not_block`(`has_errors()==false`).
- [ ] **Step 2:** `cargo test -p exile-app --test hotkey_record --test pending_settings` → FAIL.
- [ ] **Step 3:** 두 모듈을 구현하고 `ui/mod.rs`에 등록한다.
- [ ] **Step 4:** 같은 명령 PASS.
- [ ] **Step 5:** 커밋.

```bash
git add crates/app/src/ui/hotkey_record.rs crates/app/src/ui/pending_settings.rs crates/app/src/ui/mod.rs crates/app/tests/hotkey_record.rs crates/app/tests/pending_settings.rs
git commit -m "feat(app): 설정 단축키 기록 변환과 대기 설정 모델"
```

### Task 4: 설정 창 `입력`·`고급` 항목과 적용 띠

**Files:**
- Modify: `crates/app/src/ui/settings_window.rs`, `crates/app/src/app.rs`(`SettingsWiring`과 `SettingsWindow::new` 호출부만)
- Test: `crates/app/tests/settings_window.rs`

**Interfaces:**
- Consumes: Task 3의 `record_key`, `RecordOutcome`, `PendingSettings`, `PendingValue`
- Produces:
  - `SettingsSection`에 `Input`(`"입력"`), `Advanced`(`"고급"`)를 `Display` 뒤에 더한다. `pub fn token(self) -> &'static str`(`character`|`display`|`input`|`advanced`)와 `pub fn from_token(&str) -> Option<Self>`.
  - `SettingsWindow::new(settings: Entity<UiSettings>, model: Entity<SessionModel>, fonts: Vec<String>, base: Settings, section: SettingsSection, window, cx)` — `hotkey` 인자는 `base.hotkeys.toggle_settings`에서 읽는다. 처음 항목은 `section`.
  - `SettingsEvent::ApplyRestart { section: SettingsSection }` — 적용 버튼을 눌렀고 `save_settings`가 성공한 뒤에만 낸다.
  - `SettingsWiring`에 `settings_file: PathBuf`, `base: Settings`(시작 때 읽은 전체 설정)를 더한다.

- [ ] **Step 1: 실패하는 시험을 쓴다** (`crates/app/tests/settings_window.rs`, 기존 `TestAppContext` 도우미 사용).
  - `sections_are_character_display_input_advanced`.
  - `clicking_a_key_field_records_next_key_and_shows_apply_band`: `입력`에서 `다음 단계` 칸 클릭 → `F6` 키 입력 → 칸 `F6`, 띠 `변경 1개`.
  - `escape_cancels_recording_keeps_value`, `game_passive_tree_records_escape`, `clicking_outside_or_deactivating_cancels_recording`.
  - `recording_suppresses_settings_close_hotkey`: `toggle_settings = F10`일 때 기록 중 `F10` → 창 닫힘 없음, 칸 `F10`(그 뒤 충돌 오류 표시).
  - `conflict_disables_apply`: omni 칸에 `q` → `트리 도식의 Q과(와) 같은 키입니다` 표시, 적용 버튼 비활성.
  - `clear_sets_optional_hotkey_to_none`.
  - `timing_steps_by_ten_and_stops_at_range_end`: `omni 길게 누름` `+` → 210, `copy_wait_ms` 0에서 `−` 비활성.
  - `revert_restores_base`.
  - `apply_writes_only_changed_keys_and_emits_restart`: 임시 `settings.toml`(주석 포함)에서 `copy_wait_ms` +10 → 적용 → 파일이 그 값만 다르고 `ApplyRestart { section: Input }` 한 번.
  - `apply_failure_shows_error_in_band_and_no_event`: 적용 전에 파일을 해석 불가로 바꿈 → 띠에 `설정 파일을 해석하지 못했습니다 (`로 시작하는 문구, 이벤트 없음.
  - `closing_discards_pending`: 변경 후 `Close` → 다시 열면 기준 값.
  - `advanced_path_input_accepts_composition`: 경로 칸에서 IME 조합 중에는 적용 비활성(`TextInput::is_composing`).
- [ ] **Step 2:** `cargo test -p exile-app --test settings_window` → FAIL.
- [ ] **Step 3:** 구현. 배치·문구는 설계 §7.1, 대기·띠는 §7.2, 기록은 §7.3. 키 칸 클릭으로 그 칸이 기록 중이 되고, 창 `on_key_down`·`on_modifiers_changed`가 기록 중이면 `record_key`로 보내고 `closes_settings`를 건너뛴다. 적용은 `save_settings`를 백그라운드에서 돌리고(가이드 §1 규칙 6) 결과를 받은 뒤 이벤트를 낸다. 오른쪽 내용 영역은 넘치면 세로 스크롤. `app.rs`는 `SettingsWiring`과 `NativeSettings::open`의 생성자 호출만 바꾸고 `ApplyRestart`는 일단 로그만 남긴다(Task 5가 처리).
- [ ] **Step 4:** `cargo test -p exile-app --test settings_window` PASS, `cargo clippy -p exile-app --all-targets -- -D warnings` 종료 0.
- [ ] **Step 5:** `docs/gpui-guide.md` §2 "일반 설정 창" 행에 `ui/hotkey_record.rs`: `record_key`, `ui/pending_settings.rs`: `PendingSettings`, `SettingsSection::Input`·`Advanced`, `SettingsEvent::ApplyRestart`를 더한다.
- [ ] **Step 6:** 커밋.

```bash
git add crates/app/src/ui/settings_window.rs crates/app/src/app.rs crates/app/tests/settings_window.rs docs/gpui-guide.md
git commit -m "feat(app): 설정 창 입력·고급 항목과 다시 시작해서 적용 띠"
```

### Task 5: 재시작

**Review:** per-task — concurrency

**Files:**
- Create: `crates/app/src/restart.rs`, `crates/platform/src/process.rs`
- Modify: `crates/app/src/app.rs`, `crates/app/src/lib.rs`, `crates/platform/src/lib.rs`
- Test: `crates/app/tests/restart.rs`, `crates/platform/tests/process.rs`

**Interfaces:**
- Consumes: `SettingsEvent::ApplyRestart { section }`, `SettingsSection::{token, from_token}`, `platform::instance::single_instance`
- Produces:
  - `platform::process::wait_process_exit(pid: u32, timeout: Duration) -> Result<bool>` — `OpenProcess(PROCESS_SYNCHRONIZE)` 실패(없는 PID)는 `Ok(true)`, `WaitForSingleObject` 신호 `Ok(true)`, 시간 초과 `Ok(false)`.
  - `restart::RESTART_ENV: &str = "EXILE_GPUI_RESTART"`, `pub struct RestartRequest { pub pid: u32, pub section: SettingsSection }`, `pub fn parse(value: &str) -> Option<RestartRequest>`(`"<pid>:<token>"`), `pub fn take_from_env() -> Option<RestartRequest>`(읽고 `remove_var`), `pub fn spawn(section: SettingsSection) -> std::io::Result<()>`(`current_exe()`, 인자 없음, `RESTART_ENV = "{std::process::id()}:{token}"`).
  - `app.rs`: 트레이 `TrayCommand::Quit`의 정리 순서를 `async fn graceful_quit(...)`로 꺼내 트레이 종료와 재시작이 같이 부른다. `app::run`은 `single_instance` 전에 `restart::take_from_env()`를 읽고, 있으면 `wait_process_exit(pid, 15s)`를 기다린다. 시작을 마친 뒤 그 `section`으로 `SettingsDoor::open`을 부른다(`SettingsDoor::open`에 `section` 인자를 더하고 트레이 `설정`·`toggle_settings`는 `SettingsSection::Character`).

- [ ] **Step 1: 실패하는 시험을 쓴다.**
  - `platform/tests/process.rs`: `missing_pid_counts_as_exited`(사용되지 않는 큰 PID → `Ok(true)`), `running_child_times_out_then_exits`(`cmd /c ping -n 3 127.0.0.1 >nul` 자식: 100ms → `Ok(false)`, 5s → `Ok(true)`).
  - `app/tests/restart.rs`: `parse_accepts_pid_and_token`, `parse_rejects_bad_values`(`""`, `"12"`, `"x:input"`, `"12:unknown"`), `take_from_env_removes_variable`.
- [ ] **Step 2:** `cargo test -p exile-platform --test process` 와 `cargo test -p exile-app --test restart` → FAIL.
- [ ] **Step 3:** 구현. `ApplyRestart` 처리 순서(설계 §7.6): `restart::spawn(section)` 실패면 설정 창 띠에 `저장했지만 다시 시작하지 못했습니다. 앱을 직접 다시 켜 주세요`를 보이고 앱은 그대로 둔다. 성공하면 `graceful_quit`. 새 프로세스의 대기 시간 초과는 기존 단일 실행 실패와 같은 `이미 실행 중입니다` 메시지 상자로 끝난다. 다시 연 설정 창의 활성화는 `show_settings_window` 한 곳이며 거부되면 경고 로그만 남긴다.
- [ ] **Step 4:** 두 시험 PASS. `cargo build --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` 종료 0.
- [ ] **Step 5:** 커밋.

```bash
git add crates/app/src/restart.rs crates/app/src/app.rs crates/app/src/lib.rs crates/app/tests/restart.rs crates/platform/src/process.rs crates/platform/src/lib.rs crates/platform/tests/process.rs
git commit -m "feat(app): 설정 적용 뒤 앱 재시작과 같은 항목 다시 열기"
```

### Task 6: 문서와 Phase 6 점검표

**Files:**
- Modify: `docs/designs/exile-gpui.md`, `README.md`, `docs/ingame-checklist.md`, `docs/designs/2026-11-26-phase6-settings.md`(Status 줄)

- [ ] **Step 1:** `exile-gpui.md`: Overview·문제 정의 4번·Non-Goals의 "단축키·경로·`[timing]` 편집은 Phase 6" 서술을 이 설계로 구현했다는 서술로 바꾸고, §4에 설정 창 `입력`·`고급`의 재시작 적용과 새 범위(설계 §7.4 표)를 적고, §13 Phase 6 행·진행 순서에 설계 링크를 단다. 절 번호는 다시 매기지 않는다.
- [ ] **Step 2:** `README.md` 설정 절: 설정 창 `입력`·`고급`, 키 기록·`Esc` 취소, `다시 시작해서 적용`, 새 범위, 외부 편집은 여전히 재시작.
- [ ] **Step 3:** `docs/ingame-checklist.md`에 `## Phase 6: 통합 설정` 절을 Phase 5 절 뒤에 둔다. 준비·환경 표·자동 검사 표(명령 4개, 검사 커밋 SHA, 종료 코드, 실패 시험)·소유자 점검 표(설계 §9의 여섯 항목, 결과 [미검증]).
- [ ] **Step 4:** 전체 검사 네 명령을 실행하고 종료 코드와 실패 시험을 점검표 자동 검사 표에 적는다. 설계 Status를 `구현 반영, 소유자 점검 [미검증]`으로 바꾼다.
- [ ] **Step 5:** 커밋.

```bash
git add docs/designs/exile-gpui.md README.md docs/ingame-checklist.md docs/designs/2026-11-26-phase6-settings.md
git commit -m "docs: Phase 6 통합 설정 반영과 점검표"
```
