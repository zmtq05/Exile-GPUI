# Exile-GPUI Phase 2A: 캡처 비교 도구와 범용 목록 붙여넣기 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** P0-3 시험 도구(`capture_compare`, 캡처 네 방식)를 소유자에게 넘기고, 같은 기간에 캡처와 관계없는 Phase 2 부품(픽셀 비교, 검색 문자열, 클립보드, 키 보내기, 휠 넘기기 모드)과 범용 목록 키(`[hotkeys] universal`)를 끝까지 동작하게 만든다.

**Architecture:** `core`에 순수 로직(`detect`, `search_strings`, 입력 대응표 확장)을 더한다. `platform`에 캡처 네 방식, 클립보드, `SendInput`, 커서 위치, 훅의 모드 전환과 마우스 훅을 더한다. `app`은 직렬 붙여넣기 작업자와 검색 목록 창을 두고, 범용 목록 키를 "목록 → 붙여넣기 → 휠 넘기기" 흐름에 연결한다. 화면 감지 흐름(omni-key), 보정 화면, 고른 캡처 방식 연결은 P0-3 뒤 Phase 2B 계획이 맡는다.

**Tech Stack:** Rust 1.98.1, GPUI(Zed `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`), `windows` 0.62, `async-channel` 2.5, `image` 0.25(`png`, 예제 개발 의존만), `serde_json`.

**Spec:** `docs/designs/exile-gpui.md` §4(`settings.toml`, `search_strings.toml`), §6.1, §6.4, §7.1~§7.3, §8, §10, §11 P0-3, Detailed Implementation Plan 13, 15, 25, 27, 33, 38, 42~45, 47, 51, 55(범용 목록 몫), 59(목록 창 몫). GPUI 규칙은 `docs/gpui-guide.md`(작업 전 필독). 선행: Phase 0·1A·1B 계획의 모든 태스크(브랜치 `phase1-ingame-fixes`까지 포함).

## Global Constraints

- Phase 0·1A·1B의 Global Constraints를 모두 따른다. `crates/core`는 `windows`·`gpui` 의존이 없고, `windows`는 `platform`만, `gpui`는 `app`만 쓴다.
- **v1 전경 규칙:** GPUI 창 활성화 API(`activate_window`, `cx.activate`, 포커스 설정)와 `SetForegroundWindow`를 부르지 않는다. 검색 목록 창은 상호작용 모드(`WindowMode::Interactive`, 클릭을 받아도 게임이 전경)다.
- **창 재진입 규칙:** `platform::window`의 `adopt`·`set_mode`·`show`·`hide`·`flush_deferred`는 `cx.spawn`한 전경 작업에서만 부른다. 창은 `crates/app/src/overlay.rs`의 `open_overlay`/`request_place`로만 만들고 옮긴다. 창 표시/숨김은 `app.rs`의 조정 작업 한 곳에서 정한다(`panel_visibility`를 넓힌다).
- **우리 입력 표시:** 모든 `SendInput`의 `dwExtraInfo`는 `exile_platform::INPUT_MARK`(`0x45475549`)다. 훅은 이 표시가 있는 주입 입력을 판정하지 않는다(이미 구현됨, `crates/platform/src/hook/dispatch.rs:216-219`).
- **붙여넣기 순서(설계 43번):** Ctrl 누름, F 누름, F 뗌, 10ms 뒤 Ctrl 뗌 → `paste_delay_ms`(기본 100) 대기 → Delete 누름/뗌, Ctrl 누름, V 누름, V 뗌, 10ms 뒤 Ctrl 뗌 → Enter 누름/뗌. Enter는 §7.3 실기 관문 전 기준이다. Enter를 켜고 끄는 설정은 만들지 않는다.
- **클립보드(설계 42번, §7.2):** 수정키(Shift, Ctrl, Alt, Win)가 모두 떼어질 때까지 5ms 간격, 최대 500ms 기다리고 넘으면 그만두고 알린다. 저장은 `CF_UNICODETEXT`와 `CF_DIBV5`만. 개인정보 표시(`ExcludeClipboardContentFromMonitorProcessing` 존재, `CanIncludeInClipboardHistory`/`CanUploadToCloudClipboard`가 0) 내용은 저장·복원하지 않는다. 넣는 텍스트에는 `CanIncludeInClipboardHistory = 0`, `CanUploadToCloudClipboard = 0`을 붙인다. 마지막 키 송신 120ms 뒤, 클립보드 텍스트가 우리가 넣은 텍스트 그대로일 때만 복원한다. 기다리는 동안만 `timeBeginPeriod(1)`/`timeEndPeriod(1)`.
- **"키 한 번에 동작 한 번"(Q15):** 범용 목록 키 한 번에 붙여넣기는 최대 한 번, 휠 한 칸에 한 번.
- **휠 넘기기 모드(§6.4):** 막는 키는 기본 + `Esc`. 휠 위/아래를 막고 `wheel_throttle_ms`(기본 300) 간격보다 빠른 휠은 막기만 하고 보내지 않는다. 마우스 버튼 누름은 게임에 전달하고 모드를 끝낸다. 끝나는 조건: `Esc`, omni-key, 범용 목록 키, 게임 전경 상실, 마우스 버튼 누름, 진입 또는 마지막 휠 입력 뒤 10초 무입력. 종료 판정은 훅 스레드가 하고 대응표를 기본으로 되돌린 뒤 UI에 `ModeEnded`를 보낸다.
- **길이 제한:** 붙여넣는 문자열은 250자 이하. 넘으면 붙여넣지 않고 파일과 항목 이름을 알린다.
- **좌표:** 게임 관련 좌표는 물리 픽셀. 논리 픽셀 변환은 `core::geometry`만.
- **개인정보:** 클립보드 내용, 붙여넣은 문자열, 캡처 이미지를 프로그램 로그(`exile-gpui.log`)에 쓰지 않는다. 목록 `id`와 항목 이름만 쓴다.
- **사용자 폴더:** `AppDirs`(`crates/app/src/dirs.rs`). 검색 파일은 `<home>\search_strings.toml`.
- 이 계획은 커밋을 태스크마다 한다. 푸시는 하지 않는다. 게임 안에서 하지 않은 확인을 통과로 기록하지 않는다.

## 설계와 다르게 정한 것(승인 대상)

1. **P0-3 도구의 대상은 `platform/examples/capture_compare.rs`이고, 캡처 네 방식 모두 이 계획에서 제품 모듈(`crates/platform/src/capture/`)로 만든다.** 판정 뒤 셋을 지우는 일은 Phase 2B 첫 태스크다(설계 44번과 같은 결과, 시점만 나눔).
2. **붙여넣기 직렬 대기열은 요청마다 일회성 스레드가 아니라 상주 작업자 스레드 하나로 한다.** 받은 순서대로 한 번에 하나씩 끝까지 처리한다는 설계 55번의 성질은 같고, 스레드 생성과 순서 보장 코드가 줄어든다.
3. **검색 목록 창은 항목 클릭, 같은 키 다시 누름, 게임 전경 상실, 게임 연결 끊김, 그리고 커서가 창에 들어왔다가 나갈 때 닫는다.** 설계에 닫는 조건이 없다. 목록 창은 키를 막지 않으므로 `Esc`는 게임으로 간다.
4. **휠 넘기기 중 현재 위치(`이동 속도 2/3`, 숫자 항목은 `숫자 7`)는 알림 창에 키 `wheel` 알림 하나로 보이고, 모드가 끝나면 지운다.** 원본은 커서 옆 툴팁이다(`modules/search-strings.ahk:110-116`). 새 창을 만들지 않으려는 선택이다.
5. **omni-key와 범용 목록 키는 Phase 2에서 누르는 즉시 판정한다(`BindingKind::PressRelease`, 누름에서 동작).** 설계 38번의 `set_omni_profile(Immediate | ShortLong)`은 Phase 4에서 만든다. Phase 2~3은 항상 `Immediate`라는 설계와 같은 동작이다.
6. **이 계획의 omni-key는 화면 감지 없이 "직접 고르는 목록"을 연다.** 설계 §7.1의 감지 실패 때 목록과 같은 창이고(모든 목록을 목록 이름 머리줄 아래 항목으로, `universal` 포함), "감지 실패" 알림은 내지 않는다. 2B가 이 앞에 화면 감지를 붙인다. 그래서 2A만 설치해도 omni-key로 모든 목록을 쓸 수 있고, P0-3이 실패 분기로 가도(설계 §11) 직접 고르는 목록과 범용 목록은 남는다.
7. **P0-3의 지연 판정은 첫 호출을 뺀 호출의 평균과 최대가 모두 50ms 이하인 것으로 본다.** 첫 호출(세션 시작, 첫 프레임 포함)은 따로 기록한다. 세션형 방식은 게임 연결 동안 세션을 유지하므로 첫 호출 비용은 연결마다 한 번이다. 설계는 "지연 50ms 이하"만 적었다. 소유자가 다른 기준으로 채택하면 결과 문서에 그 기준을 적는다.
8. **빈 항목**: `strings = [""]`(빈 문자열 하나뿐)은 "빈 항목"으로 읽어 목록에 흐린 색으로 보이고 붙여넣지 않는다(설계 59번 "빈 항목은 회색"). 빈 문자열이 다른 문자열과 섞이거나 `template`이 비면 파일 오류다.
9. **목록 `id`는 파일 이름에 쓸 수 있어야 한다.** 2B의 기준 이미지 파일 이름(`state\calibration\<id>-…png`)에 그대로 쓰기 위해 Windows 금지 문자(`<>:"/\|?*`, 제어 문자), 끝의 점·공백, 예약 이름(`CON`, `PRN`, `AUX`, `NUL`, `COM1`~`COM9`, `LPT1`~`LPT9`, 대소문자 무시)을 파일 오류로 거부한다. 한글 `id`(`항해`, `해도`)는 그대로 쓴다.

## Review Focus

1. **붙여넣기 중 사용자가 클립보드를 바꿈**(복사가 120ms 안에 끼어듦): 사용자 내용을 덮어쓰지 않아야 한다 → Task 5 `restore_skipped_when_clipboard_changed`.
2. **개인정보 표시가 붙은 클립보드**(비밀번호 관리자에서 복사한 직후 범용 목록 사용): 그 내용을 읽거나 저장하지 않고, 붙여넣은 뒤에는 우리 텍스트를 남기지 않고 클립보드를 비워야 한다(일반 텍스트로 복원하지 않음, 설계 §7.2) → Task 5 `private_clipboard_not_saved`.
3. **휠을 빠르게 굴림**(300ms 안에 여러 칸): 붙여넣기가 한 번만 일어나고 나머지 휠은 게임에도 가지 않아야 한다 → Task 4 `wheel_throttled_events_blocked_not_sent`.
4. **휠 모드 중 게임 밖으로 전환**(Alt+Tab): 모드가 끝나고 대응표가 기본으로 돌아가 `Esc`가 다른 창에서 막히지 않아야 한다 → Task 4 `foreground_loss_ends_wheel_mode`.
5. **`search_strings.toml` 문법 오류나 예약 `id`**(사용자가 `id = "passive_tree"` 목록을 만듦): 원본을 보존하고 줄 번호와 함께 알리며 내장 기본값으로 시작해야 한다 → Task 2 `reserved_passive_tree_id_rejected_with_line`, Task 12 `invalid_search_strings_keeps_file_and_notifies`.

---

### Task 1: `core::detect` 이미지와 픽셀 비교

**Review:** per-task — persisted format(`CaptureContext`는 P0-3 `context.json`과 2B 보정 자료의 형식)

**Files:**
- Create: `crates/core/src/detect.rs`
- Modify: `crates/core/src/lib.rs`(`pub mod detect;`)
- Test: `crates/core/tests/detect.rs`

**Interfaces:**
- Consumes: `core::geometry::{PhysicalRect, PhysicalPoint}`.
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct Image { pub width: u32, pub height: u32, pub bgra: Vec<u8> }`, `Image::new(width, height, bgra) -> Result<Image, DetectError>`(길이 `width*height*4` 검사), `Image::crop(&self, rect: PhysicalRect) -> Result<Image, DetectError>`(이미지 좌표).
  - `pub fn search_region(rect: PhysicalRect, client_size: (u32, u32)) -> PhysicalRect`: 사방 8픽셀 넓히고 `(0, 0, client_size)` 안으로 자른다.
  - `pub fn find(template: &Image, haystack: &Image, tolerance: u8) -> Option<PhysicalPoint>`: 기준 이미지를 `haystack` 전체에서 왼쪽 위부터 행 우선으로 밀어 가며, B·G·R 세 채널의 차이가 모두 `tolerance` 이하인 첫 위치(haystack 좌표). 알파는 비교하지 않는다. 기준 이미지가 더 크면 `None`.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)] #[serde(rename_all = "snake_case")] pub enum CaptureMethod { PrintWindow, BitBlt, DxgiDuplication, GraphicsCapture }`.
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct CaptureContext { pub method: CaptureMethod, pub hdr: bool, pub client_size: (u32, u32), pub scale: f32 }`.
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub struct CalibrationEntry { pub id: String, pub rect: RectJson, pub context: CaptureContext, pub saved_at: String }`(`RectJson`은 `core::state::app_state`의 것), `CalibrationEntry::is_valid(&self, current: &CaptureContext) -> bool`(네 값이 모두 같을 때만 참, `scale`은 `==` 비교).
  - `#[derive(Debug, thiserror::Error)] pub enum DetectError { #[error("이미지 크기와 픽셀 수가 다릅니다")] Size, #[error("자를 영역이 이미지 밖입니다")] OutOfBounds }`.
- `settings.capture.tolerance`는 `u32`다. 호출하는 쪽이 `u8::try_from(t).unwrap_or(255)`로 넘긴다.

- [ ] **Step 1: 실패하는 시험 작성** (`crates/core/tests/detect.rs`)
  - `exact_match_found_at_offset`: 20×20 단색 haystack에 5×4 무늬를 (7, 9)에 그리고 그 무늬를 기준으로 `find(.., 0) == Some(PhysicalPoint { x: 7, y: 9 })`.
  - `tolerance_is_inclusive`: 한 픽셀의 G를 15만큼 바꾸면 `find(.., 15)`는 일치, `find(.., 14)`는 `None`.
  - `alpha_ignored`: 알파만 다른 haystack에서 일치.
  - `first_match_is_row_major`: 같은 무늬를 (10, 2)와 (3, 5)에 두면 `(10, 2)`.
  - `template_larger_than_haystack_is_none`.
  - `search_region_expands_and_clamps`: `search_region((4, 4, 10, 10), (100, 100)) == (0, 0, 22, 22)`, `search_region((90, 90, 10, 10), (100, 100)) == (82, 82, 18, 18)`.
  - `crop_out_of_bounds_errors`, `new_rejects_wrong_length`.
  - `calibration_invalid_when_any_context_field_differs`: 방식, HDR, 크기, 배율을 하나씩 바꾸면 각각 `false`, 같으면 `true`.
  - `capture_context_json_shape`: `serde_json::to_value(CaptureContext { method: GraphicsCapture, hdr: false, client_size: (3840, 2160), scale: 1.5 })`가 `{"method":"graphics_capture","hdr":false,"client_size":[3840,2160],"scale":1.5}`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test detect` / Expected: 컴파일 실패(`detect` 없음).
- [ ] **Step 3: 구현** — 위 Interfaces. `find`는 채널 차이를 `u8::abs_diff`로 재고 첫 불일치에서 그 위치를 버린다(조기 종료). 할당은 결과 외에 하지 않는다.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-core --test detect` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git add crates/core/src/detect.rs crates/core/src/lib.rs crates/core/tests/detect.rs && git commit -m "feat(core): 픽셀 비교와 캡처 맥락 타입"`

### Task 2: `core::search_strings` 검색 문자열 파일

**Files:**
- Create: `crates/core/src/search_strings.rs`
- Modify: `crates/core/src/lib.rs`
- Test: `crates/core/tests/search_strings.rs`

**Interfaces:**
- Consumes: `core::Diagnostic`, `DiagnosticKind::Parse`, `Severity::Error`(1A).
- Produces:
  - `pub const MAX_STRING_CHARS: usize = 250;` `pub const UNIVERSAL_ID: &str = "universal";` `pub const PASSIVE_TREE_ID: &str = "passive_tree";`
  - `pub const DEFAULT_SEARCH_STRINGS_TOML: &str`: 설계 §4의 기본 파일(목록 하나 `id = "vendor"`, `name = "상인"`, `entries` 없음)과 위쪽 주석 두 줄(문자열을 넣어야 붙여넣기를 쓸 수 있다는 안내, 범용 목록은 `id = "universal"` 목록과 `[hotkeys] universal`로 쓴다는 안내).
  - `#[derive(Debug, Clone, PartialEq)] pub struct SearchStrings { pub lists: Vec<List> }`, `pub struct List { pub id: String, pub name: String, pub entries: Vec<Entry> }`, `pub struct Entry { pub name: String, pub body: EntryBody }`, `pub enum EntryBody { Strings(Vec<String>), Template { template: String, n: NumberRange } }`, `pub struct NumberRange { pub start: i32, pub min: i32, pub max: i32 }`.
  - `SearchStrings::parse(file: &Path, text: &str) -> Result<SearchStrings, Diagnostic>`: TOML `[[list]]`/`[[list.entry]]`(`deny_unknown_fields`). 오류는 첫 오류 하나를 줄·열과 함께. 검사: `id`가 `passive_tree`면 오류, `id`가 파일 이름으로 쓸 수 없으면 오류(위 "설계와 다르게 정한 것" 9), 같은 `id` 중복 오류, `strings`와 `template`을 둘 다 또는 둘 다 안 쓰면 오류, `template`이 비거나 `{n}`이 정확히 한 번이 아니면 오류, `min <= start <= max`, `strings`가 비면 오류, `strings`에 빈 문자열이 있으면서 원소가 둘 이상이면 오류. 250자 검사는 여기서 하지 않는다(붙여넣을 때 한다, 설계 §4).
  - `Entry::enabled(&self) -> bool`: `strings = [""]`이면 `false`.
  - `SearchStrings::detect_lists(&self) -> impl Iterator<Item = &List>`(파일 순서, `universal` 제외), `SearchStrings::universal(&self) -> Option<&List>`.
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Cursor { pub index: usize, pub n: i32 }`. `Entry::first(&self) -> Cursor`(`index 0`, `n = start`), `Entry::render(&self, c: Cursor) -> Result<String, TooLong>`(`{n}`을 십진 숫자로 바꾼 최종 문자열, 문자 수(`chars().count()`) 250 초과면 `TooLong { chars }`), `Entry::wheel(&self, c: Cursor, up: bool) -> Option<Cursor>`(`Strings`: 위는 `index-1`, 아래는 `index+1`. `Template`: 위는 `n+1`, 아래는 `n-1`. 범위 끝이면 `None`, 순환 없음), `Entry::scrollable(&self) -> bool`(`strings`가 2개 이상이거나 `Template`), `Entry::position_label(&self, c: Cursor) -> String`(`"2/3"` 또는 `"숫자 7"`).
  - 원본은 휠 위가 이전 항목이다(`modules/search-strings.ahk:305-350`). 숫자는 설계 §4대로 위 +1.

- [ ] **Step 1: 실패하는 시험 작성**
  - `default_file_parses_to_one_empty_vendor_list`.
  - `entries_parse_in_file_order`: 목록 둘, 항목 셋(문자열 둘짜리, 하나짜리, 템플릿)의 순서와 값.
  - `reserved_passive_tree_id_rejected_with_line`: `id = "passive_tree"`가 있는 파일의 오류 줄이 그 `id` 줄.
  - `duplicate_id_rejected`, `strings_and_template_both_rejected`, `template_without_n_rejected`, `template_with_two_n_rejected`, `empty_template_rejected`, `start_outside_range_rejected`, `empty_strings_rejected`, `empty_string_mixed_with_others_rejected`, `single_empty_string_is_disabled_entry`.
  - `id_unusable_as_file_name_rejected`: `a/b`, `a?b`, `con`, `끝점.`이 각각 오류이고 `항해`는 통과.
  - `universal_excluded_from_detect_lists`: 목록 `vendor`, `universal`, `항해`면 `detect_lists`는 `vendor`, `항해`, `universal()`은 `Some`.
  - `wheel_stops_at_ends`: 문자열 셋에서 `first`는 0, 아래 두 번 뒤 `None`, 위는 처음부터 `None`.
  - `template_wheel_up_increments`: `n = { start = 1, min = 0, max = 2 }`에서 위 → 2, 위 → `None`, 아래 두 번 → 0.
  - `render_substitutes_n`: `"황.{n}\\d"`, `n = 7` → `"황.7\d"`.
  - `render_rejects_over_250_chars`: 251자 → `Err(TooLong { chars: 251 })`, 250자 → `Ok`. 한글도 글자 수로 센다.
  - `position_label_formats`: `"2/3"`, `"숫자 7"`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test search_strings` / Expected: 컴파일 실패.
- [ ] **Step 3: 구현** — 줄 번호는 1A `Settings::parse`와 같은 방식(`toml` 오류 span → 줄·열)으로, 의미 검사 오류는 `toml::Spanned`로 해당 키의 위치를 쓴다.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-core --test search_strings` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(core): 검색 문자열 파일과 휠 넘기기 위치"`(위 세 파일)

### Task 3: 범용 목록 키 설정과 입력 대응표

**Files:**
- Modify: `crates/core/src/settings.rs`(`Hotkeys`, `DEFAULT_SETTINGS_TOML`), `crates/core/src/input/machine.rs`(`ActionKey::Universal`), `crates/core/src/input/bindings.rs`(`build_tables`)
- Test: `crates/core/tests/settings.rs`, `crates/core/tests/input_bindings.rs`

**Interfaces:**
- Produces:
  - `Hotkeys.universal: Option<Hotkey>`. TOML의 빈 문자열과 키 없음은 `None`. 기본 `None`. `DEFAULT_SETTINGS_TOML`의 `[hotkeys]`에 `universal = ""           # 범용 목록 키. 비우면 끈다`를 `game_passive_tree` 다음 줄에 넣는다.
  - `ActionKey::Universal`.
  - `build_tables`가 만드는 표(설계 §6.4):
    - 기본: `guide_prev`, `guide_next`(`ShortLong`, 막음), `omni`(`Omni`, `PressRelease`, 막음), `universal`이 있으면 `Universal`(`PressRelease`, 막음).
    - 트리: 기본과 같다(트리 키는 Phase 5).
    - 휠: 기본 + `Esc`(`WheelExit`, `PressRelease`, 막음, 수정키 없음).
  - 충돌 검사는 같은 표 안의 모든 바인딩(위 다섯)에 적용하고 `BindingError::Conflict { first, second }`의 이름은 설정 키 이름(`"guide_prev"`, `"guide_next"`, `"omni"`, `"universal"`, 휠의 `Esc`는 `"wheel_exit"`)이다.

- [ ] **Step 1: 실패하는 시험 작성**
  - `settings.rs`: `universal_empty_string_is_none`, `universal_parses_f2`, `default_settings_has_no_universal`(기본 TOML 파싱 결과 `None`).
  - `input_bindings.rs`: `omni_bound_press_release_in_all_tables`, `universal_bound_only_when_set`, `wheel_table_adds_esc_exit`(`Esc` 스캔 0x01이 휠 표에만 있음), `universal_conflict_with_guide_next_reported`(`universal = "F4"` → `Conflict { first: "guide_next", second: "universal" }`), `esc_as_universal_conflicts_in_wheel_table`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test settings --test input_bindings` / Expected: FAIL.
- [ ] **Step 3: 구현** — `Option<Hotkey>`는 `deserialize_with`로 빈 문자열을 `None`으로 받는다. 휠 표의 `Esc`는 `Hotkey { modifiers: 0, key: KeyName::Esc }`를 `resolve`로 바꾼다.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-core` / Expected: PASS(기존 시험 포함).
- [ ] **Step 5: 커밋** — `git commit -m "feat(core): 범용 목록 키와 omni·휠 대응표"`

### Task 4: 훅 스레드의 입력 모드와 마우스 훅

**Review:** per-task — concurrency

**Files:**
- Modify: `crates/platform/src/hook/thread.rs`, `crates/platform/src/hook/dispatch.rs`, `crates/platform/src/hook/mod.rs`
- Create: `crates/platform/src/hook/wheel.rs`(휠 모드 판정, 순수)
- Test: `crates/platform/tests/hook_dispatch.rs`, `crates/platform/tests/hook_wheel.rs`

**Interfaces:**
- Consumes: Task 3의 표(`Mode::Wheel` 표에 `WheelExit`), `Timing.wheel_throttle_ms`.
- Produces:
  - `HookEvent`에 `Mouse(MouseEvent)`, `ModeEnded(Mode)`를 더한다. `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum MouseEvent { Wheel { up: bool } }`(Phase 5에서 끌기 좌표를 더한다).
  - `HookHandle::set_mode(&self, mode: Mode)`: `AtomicU8`에 저장. 키보드 콜백은 매 이벤트에서 이 값을 읽어 `Dispatcher`의 표를 고른다(`Dispatcher::set_mode` 대신 `on_key`에 `mode: Mode` 인자를 넘기는 형태로 바꾼다). `Mode::Wheel`로 바꾸면 훅 스레드에 스레드 메시지를 보내 `WH_MOUSE_LL`을 걸고 10초 무입력 타이머를 시작한다.
  - 훅 스레드가 휠 모드를 끝내는 경우(아래 판정): 모드 원자 값을 `Default`로 되돌리고, 마우스 훅을 뗀 뒤 `HookEvent::ModeEnded(Mode::Wheel)`를 보낸다. UI가 `set_mode(Mode::Default)`를 부를 때는 `ModeEnded`를 보내지 않는다.
  - `wheel.rs`: `pub struct WheelGate { throttle_ms: u32, last_sent: Option<u32>, last_input: u32 }`, `WheelGate::new(throttle_ms, now)`, `on_wheel(&mut self, up: bool, now: u32) -> Option<MouseEvent>`(간격 미만이면 `None`, 그래도 막는다), `idle_expired(&self, now: u32) -> bool`(진입 또는 마지막 휠 뒤 10_000ms 이상). 시각 비교는 `wrapping_sub`.
- 판정(훅 스레드):
  - 키보드: 휠 모드에서 `WheelExit`, `Omni`, `Universal` 누름이 나오면 그 동작은 UI로 보내지 않고 모드를 끝낸다(누름·뗌은 막는다).
  - 마우스 콜백(휠 모드에서만 걸림): 우리 표시(`dwExtraInfo == INPUT_MARK`)가 있는 주입 입력은 건드리지 않는다. 게임이 전경이 아니면 전달. `WM_MOUSEWHEEL`은 막고 `WheelGate`가 돌려준 것만 `try_send`. 버튼 누름(`WM_LBUTTONDOWN`, `WM_RBUTTONDOWN`, `WM_MBUTTONDOWN`, `WM_XBUTTONDOWN`)은 전달하고 모드를 끝낸다. 콜백은 할당하지 않는다.
  - 전경이 게임에서 다른 창으로 바뀌면 모드를 끝낸다.
  - 10초 무입력: 휠 모드 동안 1초 주기 `SetTimer`(창 없음)에서 `idle_expired`를 본다.
  - 마우스 훅은 휠 모드에서만 건다. 휠 모드에는 막은 버튼이 없으므로 끝낼 때 바로 뗀다.
  - 시험과 진단용으로 `HookHandle::simulate_foreground(&self, on: bool)`을 더한다(기존 `simulate_hook_loss`와 같은 스레드 메시지 방식). 훅 스레드는 이것을 실제 전경 WinEvent와 같은 경로로 처리한다. `HookHandle::mode(&self) -> Mode`(원자 값 읽기)도 더한다.

- [ ] **Step 1: 실패하는 시험 작성**
  - `hook_wheel.rs`: `wheel_throttled_events_blocked_not_sent`(0ms, 100ms, 299ms, 300ms 휠 → `Some`, `None`, `None`, `Some`), `idle_expires_after_10s_from_entry`, `idle_resets_on_wheel_even_when_throttled`, `wraps_across_u32`.
  - `hook_dispatch.rs`: `wheel_table_used_when_mode_wheel`(`on_key(.., Mode::Wheel)`에서 `Esc` 누름은 막고 `WheelExit Press`), `esc_passes_in_default_mode`, `omni_press_consumed_and_reported`.
  - `hook_thread.rs`(기존 `starts_and_stops_cleanly`와 같은 시험 스레드): `foreground_loss_ends_wheel_mode`(`set_mode(Wheel)` → `simulate_foreground(false)` → `ModeEnded(Wheel)` 하나, `mode() == Default`), `ui_set_mode_default_sends_no_mode_ended`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform --test hook_wheel --test hook_dispatch --test hook_thread` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 판정. 기존 무이벤트 재설치·패닉 처리 경로에 마우스 훅도 포함한다(재설치 때 휠 모드면 다시 건다).
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-platform` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(platform): 입력 모드 전환과 휠 넘기기 마우스 훅"`

### Task 5: `platform::clipboard`

**Review:** per-task — destructive operation(사용자 클립보드 덮어쓰기)

**Files:**
- Create: `crates/platform/src/clipboard.rs`
- Modify: `crates/platform/src/lib.rs`, `crates/platform/Cargo.toml`(features `Win32_System_DataExchange`, `Win32_System_Ole`, `Win32_System_Memory`, `Win32_Media`)
- Test: `crates/platform/tests/clipboard.rs`

**Interfaces:**
- Produces:
  - `pub struct Saved { text: Option<Vec<u16>>, dib: Option<Vec<u8>> }`. `Saved::capture() -> Result<Saved, ClipboardError>`: 개인정보 표시가 있으면 아무것도 읽지 않은 `Saved::private()`. 열기는 5ms 간격 최대 20번 재시도.
  - `Saved::is_private(&self) -> bool`.
  - `pub fn set_private_text(text: &str) -> Result<(), ClipboardError>`: `CF_UNICODETEXT`와 `CanIncludeInClipboardHistory = 0`, `CanUploadToCloudClipboard = 0`(DWORD, `RegisterClipboardFormatW`).
  - `pub fn sequence() -> u32`(`GetClipboardSequenceNumber`), `pub fn read_text() -> Option<String>`.
  - `pub fn restore_if_unchanged(saved: &Saved, ours: &str) -> Result<Restore, ClipboardError>`: 지금 텍스트가 `ours`와 같을 때만 비우고 `saved`를 되돌린다(개인정보 `Saved`면 비우기만). 반환 `Restore { Restored, Skipped }`.
  - `pub struct FineTimer;` `FineTimer::begin() -> FineTimer`(`timeBeginPeriod(1)`), `Drop`에서 `timeEndPeriod(1)`.
  - `#[derive(Debug, thiserror::Error)] pub enum ClipboardError { Open, Write, Read }`(메시지는 한국어, 내용 없음).
- 시험은 실제 Windows 클립보드를 쓴다. 다른 시험과 겹치지 않도록 이 파일의 시험은 한 `#[test]` 안에서 순서대로 실행하거나 파일 안 `static Mutex`로 직렬화한다. 시험 끝에 시작 때의 내용을 되돌린다.

- [ ] **Step 1: 실패하는 시험 작성** — `round_trip_restores_text`, `restore_skipped_when_clipboard_changed`(우리 텍스트를 넣은 뒤 다른 텍스트로 바꾸면 `Skipped`이고 바뀐 텍스트가 남음), `private_clipboard_not_saved`(`ExcludeClipboardContentFromMonitorProcessing` 형식을 함께 넣은 내용은 `is_private()`, 복원은 비우기), `set_private_text_marks_history_exclusion`(두 DWORD가 0).
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform --test clipboard` / Expected: 컴파일 실패.
- [ ] **Step 3: 구현** — poe2-oracle `platform/clipboard_poll.rs`(커밋 `25b75b5`, `:66-138` 개인정보 판정, `:160-175` 표시 쓰기, `:324-342` 복원 조건)의 순서를 Win32 API로 옮긴다. 가져온 판정 코드가 있으면 파일 머리에 원래 저작권 고지(MIT OR Apache-2.0)를 남긴다. `CF_DIBV5`는 `GlobalLock`으로 바이트를 복사해 보관한다.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-platform --test clipboard` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(platform): 클립보드 저장과 조건부 복원"`

### Task 6: `platform::send`와 `platform::mouse_pos`

**Files:**
- Create: `crates/platform/src/send.rs`, `crates/platform/src/mouse_pos.rs`
- Modify: `crates/platform/src/lib.rs`
- Test: `crates/platform/tests/send.rs`

**Interfaces:**
- Produces:
  - `send.rs`: `pub enum Step { Down(u16), Up(u16), Wait(u32) }`(가상 키, ms). `pub fn paste_steps(paste_delay_ms: u32) -> Vec<Step>`: Global Constraints의 붙여넣기 순서(`VK_CONTROL`, `'F'`, `VK_DELETE`, `'V'`, `VK_RETURN`). `pub fn wait_modifiers_released(timeout_ms: u32) -> bool`(`GetAsyncKeyState`로 Shift·Ctrl·Alt·Win 좌우, 5ms 간격). `pub fn run(steps: &[Step], cancel: &AtomicBool) -> bool`: 단계마다 `cancel`을 확인하고 켜져 있으면 눌린 키를 모두 떼고 `false`. 키 `INPUT`은 `wScan`을 `MapVirtualKeyW`로 채우고 Delete는 `KEYEVENTF_EXTENDEDKEY`, `dwExtraInfo = INPUT_MARK`.
  - `mouse_pos.rs`: `pub fn cursor_physical() -> Option<PhysicalPoint>`(`GetCursorPos`, 프로세스가 Per-Monitor V2이므로 물리 좌표).
- `diag.rs`의 진단용 클릭 `SendInput`은 그대로 둔다.

- [ ] **Step 1: 실패하는 시험 작성** — `paste_steps_match_design_order`(정확한 `Vec<Step>`: `Down(CTRL), Down(F), Up(F), Wait(10), Up(CTRL), Wait(100), Down(DELETE), Up(DELETE), Down(CTRL), Down(V), Up(V), Wait(10), Up(CTRL), Down(RETURN), Up(RETURN)`), `paste_delay_is_configurable`(`paste_steps(250)`의 6번째가 `Wait(250)`), `run_stops_and_releases_when_cancelled`(실제 송신 없이 검사하도록 `run`의 송신 함수를 `fn(&[INPUT]) -> u32` 인자로 받는 `run_with` 내부 함수를 시험).
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform --test send` / Expected: 컴파일 실패.
- [ ] **Step 3: 구현** — poe2-oracle `platform/synth_input.rs:134-161`의 `send_key` 형태를 따르되 `dwExtraInfo`만 `INPUT_MARK`로 바꾼다.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-platform --test send` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(platform): 붙여넣기 키 순서와 커서 위치"`

### Task 7: 캡처 모듈과 GDI 두 방식, HDR 판정

**Files:**
- Create: `crates/platform/src/capture/mod.rs`, `crates/platform/src/capture/print_window.rs`, `crates/platform/src/capture/bitblt.rs`, `crates/platform/src/capture/hdr.rs`
- Modify: `crates/platform/src/lib.rs`, `crates/platform/Cargo.toml`(features `Win32_Storage_Xps`, `Win32_Graphics_Dxgi`, `Win32_Graphics_Dxgi_Common`)
- Test: `crates/platform/tests/capture.rs`

**Interfaces:**
- Consumes: Task 1 `Image`, `CaptureMethod`.
- Produces:
  - `capture/mod.rs`: `#[derive(Debug, thiserror::Error)] pub enum CaptureError { Api(String), Unsupported(&'static str), Timeout, OutOfClient }`. `pub use print_window::PrintWindowCapturer; pub use bitblt::BitBltCapturer; pub use hdr::hdr_active;`(Task 8·9가 자기 줄을 더한다).
  - 각 방식은 같은 모양의 구체 타입이다: `new() -> Result<Self, CaptureError>`, `method(&self) -> CaptureMethod`, `capture(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError>`. `region`은 게임 클라이언트 기준 물리 픽셀이고 클라이언트 밖이면 `OutOfClient`. 결과는 위에서 아래로 BGRA8.
  - `PrintWindowCapturer`: 클라이언트 크기 DIB에 `PrintWindow(hwnd, hdc, PRINT_WINDOW_FLAGS(PW_CLIENTONLY | PW_RENDERFULLCONTENT))` 뒤 `region`만 복사.
  - `BitBltCapturer`: `GetDC(None)`(화면 DC)에서 `ClientToScreen`으로 옮긴 `region`을 `BitBlt`(`SRCCOPY`). 화면 단위라 위에 있는 오버레이도 찍힌다.
  - `hdr.rs`: `pub fn hdr_active(hwnd: Hwnd) -> Result<bool, CaptureError>`: `MonitorFromWindow` → DXGI 출력 중 같은 `HMONITOR` → `IDXGIOutput6::GetDesc1().ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`.
- 네 방식을 묶는 trait는 만들지 않는다(설계 44번). 비교는 Task 10 예제 안의 열거형이 한다.

- [ ] **Step 1: 실패하는 시험 작성** — 화면에 시험 창을 띄우는 시험은 모두 `#[ignore = "화면에 시험 창을 띄운다"]`를 붙인다: 시험이 직접 만든 64×64 창(단색 `(10, 200, 30)` 배경, `WM_PAINT`에서 칠함, 맨 위)을 대상으로 `print_window_reads_known_color`, `bitblt_reads_known_color`, `region_outside_client_rejected`. `hdr_active_returns_without_error`는 무시하지 않는다(창 생성은 `crates/platform/tests/window.rs`의 `test_window` 방식).
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform --test capture` / Expected: 컴파일 실패.
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-platform --test capture -- --include-ignored` / Expected: PASS(대화형 데스크톱에서).
- [ ] **Step 5: 커밋** — `git commit -m "feat(platform): PrintWindow·BitBlt 캡처와 HDR 판정"`

### Task 8: DXGI Desktop Duplication 캡처

**Files:**
- Create: `crates/platform/src/capture/dxgi_dup.rs`
- Modify: `crates/platform/src/capture/mod.rs`(`pub use dxgi_dup::DxgiDupCapturer;`), `crates/platform/Cargo.toml`(features `Win32_Graphics_Direct3D`, `Win32_Graphics_Direct3D11`)
- Test: `crates/platform/tests/capture.rs`(같은 파일에 시험 추가)

**Interfaces:**
- Consumes: Task 7 `CaptureError`, 같은 메서드 모양.
- Produces: `DxgiDupCapturer`. 세션형이다. `new()`는 장치만 만들고, 첫 `capture`에서 게임 창의 모니터 출력에 `DuplicateOutput`을 건다(첫 프레임 지연이 첫 호출에 들어감). `AcquireNextFrame(100)`으로 새 프레임을 받고, 새 프레임이 없으면(`DXGI_ERROR_WAIT_TIMEOUT`) 직전 프레임 사본을 쓴다(첫 호출이면 `Timeout`). `DXGI_ERROR_ACCESS_LOST`면 다시 건 뒤 한 번 재시도. 스테이징 텍스처에서 `region`(화면 좌표로 옮긴 것)만 복사한다. 출력 형식이 BGRA8이 아니면(HDR 출력의 `R16G16B16A16_FLOAT`) `Unsupported("hdr output format")`.

- [ ] **Step 1: 실패하는 시험 작성** — `dxgi_dup_reads_known_color`(Task 7과 같은 시험 창), `dxgi_dup_second_capture_without_change_succeeds`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform --test capture` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-platform --test capture -- --include-ignored` / Expected: PASS(시험 창 시험은 `#[ignore]`).
- [ ] **Step 5: 커밋** — `git commit -m "feat(platform): DXGI Desktop Duplication 캡처"`

### Task 9: Windows.Graphics.Capture 캡처

**Files:**
- Create: `crates/platform/src/capture/wgc.rs`
- Modify: `crates/platform/src/capture/mod.rs`(`pub use wgc::WgcCapturer;`), `crates/platform/Cargo.toml`(features `Graphics_Capture`, `Graphics_DirectX_Direct3D11`, `Win32_System_WinRT`, `Win32_System_WinRT_Graphics_Capture`, `Win32_System_WinRT_Direct3D11`)
- Test: `crates/platform/tests/capture.rs`

**Interfaces:**
- Produces: `WgcCapturer`. 세션형이다. 첫 `capture`에서 `IGraphicsCaptureItemInterop::CreateForWindow(hwnd)`로 항목을 만들고 `Direct3D11CaptureFramePool::CreateFreeThreaded`(BGRA8, 버퍼 2) 와 세션을 시작한다. `IsCursorCaptureEnabled = false`, `IsBorderRequired = false`(설정 실패는 무시하고 디버그 로그만). 매 호출은 `TryGetNextFrame`을 최대 100ms 동안 1ms 간격으로 부르고, 새 프레임이 없으면 직전 프레임 사본을 쓴다(첫 호출이면 `Timeout`). 프레임 텍스처의 클라이언트 오프셋은 `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)`와 `ClientToScreen`의 차이로 구한다. 창 크기가 바뀌면 풀을 `Recreate`한다. `Drop`에서 세션과 풀을 닫는다.

- [ ] **Step 1: 실패하는 시험 작성** — `wgc_reads_known_color`, `wgc_second_capture_without_change_succeeds`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform --test capture` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces. WinRT 초기화는 `RoInitialize(RO_INIT_MULTITHREADED)`를 호출하는 스레드에서 한다(이미 초기화됐으면 무시).
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-platform --test capture -- --include-ignored` / Expected: PASS(시험 창 시험은 `#[ignore]`).
- [ ] **Step 5: 커밋** — `git commit -m "feat(platform): Windows.Graphics.Capture 캡처"`

### Task 10: `capture_compare` 예제와 P0-3 기록 틀

**Files:**
- Create: `crates/platform/examples/capture_compare.rs`
- Modify: `crates/platform/Cargo.toml`(`[dev-dependencies]` `image`(workspace), `serde_json`), `docs/phase0-results.md`(P0-3 절 추가, "Phase 2 계획에 미치는 영향" 절 추가)

**Interfaces:**
- Consumes: Task 1, 7, 8, 9, `game::find_game`, `game::client_rect`, `game::dpi_scale`, `settings` 기본 `game_exe_names`.
- 명령: `cargo run -p exile-platform --example capture_compare --release -- --id <목록 id> --rect x,y,w,h --out <폴더> [--count 20] [--tolerance 15]`. 인자 해석은 기존 예제처럼 `std::env::args` 수동 해석이고 모르는 인자는 거부한다. `--id universal`은 거부한다.
- 동작:
  1. 게임을 찾고 클라이언트 크기·배율·`hdr_active`를 출력한다. 대상 창이 열린 상태에서 시작한다고 안내한다.
  2. 네 방식마다 `new()`와 첫 `capture(search_region(rect))`의 시간(첫 프레임 포함)을 재고, 결과에서 `rect` 부분을 잘라 `<out>/<method>/<id>/template.png`와 `context.json`(`CaptureContext`)을 저장한다. 실패한 방식은 표에 오류로 남기고 나머지를 계속한다.
  3. `--count`번 반복: "창을 닫고 Enter" → 네 방식 각각 `search_region` 캡처·`find`·시간 측정, "창을 열고 Enter" → 같은 측정. 표본은 `<out>/<method>/<id>/samples/<회차>-<open|closed>.png`.
  4. 방식별 요약 줄: `method=<..> first_ms=<..> avg_ms=<..> max_ms=<..> open_hits=<n>/<count> closed_false=<n>/<count> streak=<연속 성공 최대>`. `avg_ms`·`max_ms`는 첫 호출을 뺀 값이다("설계와 다르게 정한 것" 7). 판정 문구는 출력하지 않는다(판정은 사람).
  5. 끝에 세션형 방식의 대기 중 GPU 사용은 작업 관리자로 따로 보고, 오버레이 섞임은 `exile-gpui`를 켠 채 표본 PNG로 본다고 안내한다.
- `docs/phase0-results.md` P0-3 절: 기존 절과 같은 모양(날짜, 환경(HDR 켬/끔, 게임 패치), 절차(설계 §11), 통과 조건(브리프·설계), 측정값 표(방식 × 창(`vendor`, `passive_tree`, 선택 `항해`·`해도` 등) × HDR의 `first_ms`, `avg_ms`, `open_hits`, `closed_false`, `streak`), 상인 공통 영역이 다른 상인에서도 맞았는지, GPU 사용, 오버레이 섞임, 판정, 고른 분기(통과/실패 분기 체크), 채택 방식과 결정자(소유자 결정이면 그렇게 적음)). 빈 칸은 `[미검증]`. 기록 규칙에 "측정 범위와 채택은 소유자가 정하고, 하지 않은 측정은 미확인으로 남긴다"를 더한다.

- [ ] **Step 1: 빌드 확인** — Run: `cargo build -p exile-platform --example capture_compare --release` / Expected: 성공.
- [ ] **Step 2: 인자 오류 확인** — Run: `cargo run -p exile-platform --example capture_compare -- --id universal --rect 0,0,10,10 --out build/p03` / Expected: 0이 아닌 종료 코드와 `universal`을 받지 않는다는 메시지. `--rect 0,0,10` / Expected: 형식 오류.
- [ ] **Step 3: 게임 없이 실행 확인** — Run: `cargo run -p exile-platform --example capture_compare -- --id vendor --rect 0,0,10,10 --out build/p03` / Expected: 게임을 찾지 못했다는 메시지와 0이 아닌 종료 코드.
- [ ] **Step 4: 커밋** — `git commit -m "feat(platform): P0-3 캡처 비교 도구와 기록 틀"`(`build/`는 커밋하지 않는다)

### Task 11: 직렬 붙여넣기 작업자와 휠 넘기기 세션

**Review:** per-task — concurrency

**Files:**
- Create: `crates/app/src/paste.rs`
- Modify: `crates/app/src/lib.rs`
- Test: `crates/app/tests/paste.rs`

**Interfaces:**
- Consumes: Task 2(`Entry`, `Cursor`), Task 5, Task 6.
- Produces:
  - `pub struct PasteRequest { pub id: u64, pub text: String, pub label: String }`(`id`는 UI가 매기는 증가 번호, `label`은 로그용 `목록 id/항목 이름`).
  - `pub enum PasteOutcome { Done { id: u64, restored: bool }, ModifiersHeld { id: u64 }, Cancelled { id: u64 }, Failed { id: u64, error: String } }`.
  - `pub trait PasteBackend: Send + 'static { type Saved: Send; fn wait_modifiers_released(&mut self, timeout_ms: u32) -> bool; fn save(&mut self) -> Result<Self::Saved, String>; fn set_text(&mut self, text: &str) -> Result<(), String>; fn send(&mut self, steps: &[Step], cancel: &AtomicBool) -> bool; fn sleep_ms(&mut self, ms: u32); fn restore_if_unchanged(&mut self, saved: &Self::Saved, ours: &str) -> Result<bool, String>; }`. 실제 구현 `Win32Backend`는 `type Saved = exile_platform::clipboard::Saved`로 Task 5·6 함수를 부르고 송신 동안 `FineTimer`를 쥔다. 시험은 `type Saved = ()`인 기록용 가짜 구현을 쓴다.
  - `pub struct PasteWorker`. `PasteWorker::start(backend: impl PasteBackend, paste_delay_ms: u32) -> (PasteWorker, async_channel::Receiver<PasteOutcome>)`. `submit(&self, req: PasteRequest)`, `set_foreground(&self, on: bool)`, `stop(self)`. 작업자는 `AtomicU64` 세대 번호를 둔다. `submit`은 그때의 세대를 요청에 붙인다. `set_foreground(false)`는 세대를 하나 올린다. 작업자는 요청을 꺼낼 때와 각 단계 사이에 요청의 세대가 지금 세대와 다르면 취소로 본다(대기 중이면 실행하지 않고 `Cancelled`, 진행 중이면 송신을 멈추고 조건부 복원 뒤 `Cancelled`). `set_foreground(true)`는 세대를 바꾸지 않으므로 이전에 취소된 요청이 되살아나지 않는다. `send`에 넘기는 `AtomicBool`은 요청마다 새로 만들고 세대가 바뀌면 켠다.
  - 한 요청의 순서: 전경 확인 → `wait_modifiers_released(500)`(실패면 `ModifiersHeld`) → `save` → `set_text` → `send(paste_steps(paste_delay_ms))` → `sleep_ms(120)` → `restore_if_unchanged` → 결과. 취소되어도 `set_text`를 했으면 120ms 뒤 조건부 복원까지 한다.
  - `pub struct WheelSession { pub list_id: String, pub entry_index: usize, pub cursor: Cursor }`. `WheelSession::step(&mut self, entry: &Entry, up: bool) -> Option<Result<String, TooLong>>`(범위 끝이면 `None`, 커서는 바뀌지 않음).

- [ ] **Step 1: 실패하는 시험 작성**
  - `request_runs_in_design_order`: 가짜 백엔드 호출 기록이 `wait_modifiers(500), save, set_text("x"), send(paste_steps(100)), sleep(120), restore("x")`.
  - `requests_run_one_at_a_time_in_order`: 두 요청의 호출 기록이 겹치지 않고 제출 순서대로.
  - `foreground_loss_drops_queued_requests`: 첫 요청이 `send`에서 막힌 동안 둘째를 넣고 `set_foreground(false)` → 첫째 `Cancelled`(복원 호출 있음), 둘째 `Cancelled`(백엔드 호출 없음).
  - `foreground_return_does_not_revive_cancelled_request`: `set_foreground(false)` 직후 `set_foreground(true)`를 해도 앞의 두 요청은 실행되지 않고, 그 뒤 제출한 요청은 실행된다.
  - `modifiers_held_aborts_without_touching_clipboard`: `save` 호출 없음.
  - `set_text_failure_skips_send`.
  - `wheel_session_stops_at_end_and_keeps_cursor`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test paste` / Expected: 컴파일 실패.
- [ ] **Step 3: 구현** — 상주 스레드 하나와 `std::sync::mpsc` 대기열. 결과는 `async_channel::Sender::send_blocking`.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-app --test paste` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(app): 직렬 붙여넣기 작업자와 휠 넘기기 세션"`

### Task 12: 검색 목록 창과 범용 목록 키 연결

**Files:**
- Create: `crates/app/src/ui/search_menu.rs`, `crates/app/src/omni.rs`
- Modify: `crates/app/src/app.rs`, `crates/app/src/ui/mod.rs`, `crates/app/src/dirs.rs`(`search_strings_file`), `crates/app/src/lib.rs`
- Test: `crates/app/tests/search_menu.rs`, `crates/app/src/app.rs` 단위 시험

**Interfaces:**
- Consumes: Task 2, 3, 4(`HookHandle::set_mode`, `HookEvent::{Mouse, ModeEnded}`), 6(`cursor_physical`), 11.
- Produces:
  - 시작 순서(설계 50번)의 설정 읽기 뒤: `search_strings.toml`이 없으면 `DEFAULT_SEARCH_STRINGS_TOML`을 쓴다. 읽기 실패나 `SearchStrings::parse` 오류면 파일을 그대로 두고 `UiNotice { key: "search_strings", text: "<파일>:<줄>: <오류>\n내장 기본값을 씁니다" }`를 내고 기본값으로 시작한다.
  - `omni.rs`: `pub enum MenuRequest { Universal, All }`(2B가 `Detected(String)`을 더하고 감지 실패 때 `All`을 쓴다). `pub fn on_action(state: &mut MenuState, action: Action, search: &SearchStrings) -> MenuEffect`. `MenuState { open: Option<MenuRequest> }`, `MenuEffect { None, Open(MenuRequest), Close, PasteNow { list_id: String, entry_index: usize }, Notice(UiNotice) }`. 규칙: 같은 키(`Universal Press`는 `Universal`, `Omni Press`는 `All`/2B의 감지 결과)로 연 목록이 열려 있으면 `Close`. 다른 키로 연 목록이 열려 있으면 그것을 닫고 새로 연다. `Universal Press`: `universal` 목록이 없거나 쓸 수 있는(`enabled`) 항목이 없으면 `Notice`("범용 목록이 없습니다. search_strings.toml에 id = \"universal\" 목록을 만드세요"), 쓸 수 있는 항목이 정확히 하나이고 빈 항목이 없으면 `PasteNow`, 그 밖은 `Open(Universal)`. `Omni Press`: 모든 목록에 쓸 수 있는 항목이 하나도 없으면 `Notice`("search_strings.toml에 검색 문자열이 없습니다"), 아니면 `Open(All)`(2A는 바로 붙여넣기 없음).
  - `ui/search_menu.rs`: `SearchMenu { rows: Vec<MenuRow> }`, `pub enum MenuRow { Header(String), Item { list_id: String, entry_index: usize, name: String, enabled: bool } }`. `Universal`은 그 목록의 항목만(머리줄 없음), `All`은 파일 순서의 모든 목록(`universal` 포함)을 머리줄 아래 항목으로 만든다(`fn rows_for(request: &MenuRequest, search: &SearchStrings) -> Vec<MenuRow>`, 순수 함수). 항목 줄은 테마 글꼴·크기, 빈 항목(`enabled == false`)은 흐린 색이고 클릭해도 아무것도 하지 않는다. 머리줄은 강조색이고 클릭을 받지 않는다. 클릭은 `on_click`으로 받고 `SearchMenuEvent::Pick { list_id, entry_index }`를 내보낸다(`EventEmitter`). 내용이 창보다 길면 세로 스크롤. 루트에 `id`를 주고 `on_hover`로 들어왔다가 나가면 `SearchMenuEvent::Leave`.
  - 창: `app.rs`의 창 목록에 색인 3(검색 목록, `Interactive`)을 더한다. 기본 사각형은 연 순간의 `cursor_physical()`에서 오른쪽 아래 12픽셀, `360×480`(설계 51번)이고 `clamp_into`로 클라이언트 안에 맞춘다. 저장 위치는 쓰지 않는다. `panel_visibility`는 `[bool; 4]`를 돌려주고 넷째는 `attached && foreground && menu_open`이다.
  - 붙여넣기: 항목을 고르면 메뉴를 닫고 `entry.render(entry.first())`로 문자열을 만든다. `TooLong`이면 붙여넣지 않고 `"<목록 이름>/<항목 이름>: 250자를 넘습니다(<n>자)"` 알림. 아니면 새 `id`로 `PasteWorker::submit`하고 "기다리는 붙여넣기"(`id`, 목록, 항목, 커서)를 하나만 기억한다(새 요청이 앞 것을 대신한다). 결과의 `id`가 기다리는 것과 다르면 알림 없이 버린다.
  - 기다리는 붙여넣기의 `Done`이 왔고 항목이 `scrollable()`이면 `WheelSession`을 만들고 `hook.set_mode(Mode::Wheel)`, 알림 `wheel` 키로 `"<항목 이름> <position_label>"`을 띄운다. 이미 세션이 있으면(휠로 넘긴 붙여넣기) 모드는 그대로 두고 알림만 바꾼다.
  - `HookEvent::Mouse(MouseEvent::Wheel { up })`: 세션이 있으면 `step` → 새 문자열을 새 `id`로 `submit`하고 커서를 옮긴다. 끝이면 아무것도 하지 않는다.
  - `HookEvent::ModeEnded(Mode::Wheel)`, 전경 상실, 게임 연결 끊김: 세션, 기다리는 붙여넣기, `wheel` 알림을 지운다. 전경 변화는 `PasteWorker::set_foreground`에도 넘긴다.
  - 기다리는 붙여넣기의 `ModifiersHeld` → 알림 `"수정키가 눌려 있어 붙여넣지 않았습니다"`. `Failed` → 알림 `"붙여넣기 실패: <error>"`. `Cancelled` → 알림 없음. 프로그램 로그에는 `label`과 결과 종류만 쓴다.
  - 휠 모드 중 UI가 목록을 새로 열면 먼저 `hook.set_mode(Mode::Default)`로 세션을 끝낸다.

- [ ] **Step 1: 실패하는 시험 작성**
  - `crates/app/tests/search_menu.rs`(`omni::on_action`·`rows_for` 순수 시험): `universal_opens_list`, `universal_single_entry_pastes_now`, `universal_single_disabled_entry_notifies`, `universal_missing_list_notifies`, `universal_again_closes_open_menu`, `omni_opens_all_lists_with_headers`(머리줄 순서와 `universal` 포함), `omni_with_only_empty_lists_notifies`, `universal_while_all_open_switches_menu`, `stale_paste_outcome_ignored`(기다리는 `id`와 다른 `Done`은 휠 세션을 만들지 않음).
  - `app.rs` 단위 시험: `panel_visibility`의 기존 표에 네 번째 값(메뉴)을 더해 `menu_requires_attachment_and_foreground`.
  - `invalid_search_strings_keeps_file_and_notifies`: 시작 도우미 `load_search_strings(path) -> (SearchStrings, Option<UiNotice>)`가 깨진 파일을 바꾸지 않고 기본값과 알림을 돌려줌(임시 폴더).
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces. 창 표시/숨김은 기존 조정 작업 안에서만 바꾼다. 메뉴 내용을 바꿀 때는 `SearchMenu` 엔티티를 `update` 후 `cx.notify()`.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-app` / Expected: PASS.
- [ ] **Step 5: 데스크톱 점검(게임 없이 가능한 범위)** — `EXILE_GPUI_HOME`을 빈 시험 폴더로 두고 `cargo run -p exile-app --release`를 실행해 `search_strings.toml`이 생기는지, 깨진 파일을 넣고 다시 켜면 알림 규칙대로인지(게임 연결 전이므로 알림은 큐에만 남는다) 앱 로그로 확인한다. 게임 위 표시와 붙여넣기는 이 단계에서 판정하지 않는다.
- [ ] **Step 6: 커밋** — `git commit -m "feat(app): 검색 목록 창과 범용 목록 키"`

### Task 13: README, 게임 안 점검표, 가이드 갱신

**Files:**
- Modify: `README.md`, `docs/ingame-checklist.md`, `docs/gpui-guide.md`(§2 코드 지도의 구현됨/계획 목록)

**Interfaces:**
- README: `search_strings.toml` 위치와 형식(설계 §4 예시, 빈 항목 `strings = [""]`, `id`에 쓸 수 없는 글자), `[hotkeys] universal` 켜는 법(`universal = "F2"`), 범용 목록 쓰는 법, omni-key가 2A에서는 화면 감지 없이 모든 목록을 연다는 것(2B에서 감지가 붙음), 휠 넘기기와 끝내는 조건, 250자 제한, 클립보드 복원 조건(우리가 넣은 텍스트가 그대로일 때만, 개인정보 표시 내용은 복원하지 않고 비움), P0-3 도구 실행법과 결과를 `docs/phase0-results.md`에 적는다는 안내.
- 점검표 "Phase 2A: 소유자 점검" 절: (1) 범용 목록 붙여넣기 — 상인 검색칸에서 일반 상태, 채팅 입력이 열린 상태, Ctrl+F가 검색칸에 포커스를 주지 못한 상태 각각의 결과와 Enter 없이도 검색·강조가 적용되는지(설계 §7.3 관문, 채팅으로 전송되면 실패), (2) 붙여넣기 뒤 원래 클립보드 텍스트가 돌아오는지, 붙여넣기 직후 다른 것을 복사하면 덮어쓰지 않는지, (3) 휠 넘기기 — 300ms 제한, 게임에 휠이 들어가지 않음, `Esc`/omni-key/범용 키/클릭/Alt+Tab/10초 무입력으로 끝남과 끝난 뒤 `Esc`가 게임에 감, (4) 목록 창 클릭 후 게임 전경 유지, (5) P0-3은 `docs/phase0-results.md`에 기록한다는 안내. 각 항목에 날짜·결과·비고 표를 둔다.

- [ ] **Step 1: 문서 작성** — 위 내용. 실행하지 않은 확인을 통과로 적지 않는다.
- [ ] **Step 2: 전체 확인** — Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` / Expected: 모두 통과.
- [ ] **Step 3: 커밋** — `git commit -m "docs: Phase 2A README, 게임 안 점검표, 가이드 갱신"`

---

## 실행 순서와 병렬성

| 묶음 | 태스크 | 공유 파일 |
| --- | --- | --- |
| 1 | 1, 2, 3, 5, 6, 7 | `crates/core/src/lib.rs`(1·2), `crates/platform/src/lib.rs`·`Cargo.toml`(5·6·7). 같은 줄을 고치지 않으므로 병합 때 손으로 합친다 |
| 2 | 4(3 뒤), 8(7 뒤), 11(2·5·6 뒤) | |
| 3 | 9(8 뒤), 12(3·4·11 뒤) | |
| 4 | 10(1·7·8·9 뒤), 13(모두 뒤) | |

Task 10이 끝나면 소유자가 P0-3을 시작할 수 있다. Phase 2B 계획(`docs/plans/2026-11-09-phase2b-detect-calibrate.md`)은 P0-3 결과가 `docs/phase0-results.md`에 기록된 뒤 시작한다.
