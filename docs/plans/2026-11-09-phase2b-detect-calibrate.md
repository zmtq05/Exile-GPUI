# Exile-GPUI Phase 2B: 화면 감지와 보정 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** P0-3에서 채택한 캡처 방식 하나만 남기고, omni-key를 누르면 보정된 창을 감지해 그 목록을 띄우며(맞는 창이 없으면 "감지 실패" 알림과 전체 목록), 보정 화면으로 기준 이미지를 저장하게 해 성공 기준 4를 게임에서 판정할 수 있게 한다.

**Architecture:** `platform::capture`에는 채택한 방식의 구체 타입을 `Capturer`라는 이름으로 남긴다. `core::state::calibration`이 `state\calibration.json`을 맡고, `app`의 캡처 작업자 스레드가 `Capturer`를 소유해 감지 요청과 보정용 전체 화면 요청을 처리한다. 2A의 `omni.rs`·검색 목록 창·붙여넣기 작업자를 그대로 쓰고, 보정 화면 창 하나를 더한다.

**Tech Stack:** 2A와 같다. `exile-app`에 `image`(workspace, `png`)를 더한다.

**Spec:** `docs/designs/exile-gpui.md` §7.1(Phase 2 행), §7.3, §8, §10, §11 P0-3 분기, Detailed Implementation Plan 14(`calibration.rs`), 31·32(Phase 2 몫), 43, 44, 51, 53(화면 보정 메뉴), 55, 59. 선행: `docs/plans/2026-11-09-phase2a-capture-universal.md`의 모든 태스크, **`docs/phase0-results.md` P0-3 절의 "채택 방식"**, **`docs/ingame-checklist.md` "Phase 2A: 소유자 점검"의 Enter 관문 결과**. 채택 방식이 없거나 P0-3이 실패 분기면 이 계획을 시작하지 않고 소유자 결정(설계 §11 P0-3 실패 분기)을 기다린다. 그동안에도 2A의 직접 고르는 목록과 범용 목록은 쓸 수 있다.

## Global Constraints

- 2A의 Global Constraints를 모두 따른다.
- **채택 방식 입력:** 이 계획에서 `<M>`은 `docs/phase0-results.md` P0-3 절의 채택 방식이다. 대응은 `PrintWindow` → `print_window.rs`/`PrintWindowCapturer`, `BitBlt` → `bitblt.rs`/`BitBltCapturer`, DXGI → `dxgi_dup.rs`/`DxgiDupCapturer`, WGC → `wgc.rs`/`WgcCapturer`.
- **화면 단위 방식(`BitBlt`, DXGI)을 채택했을 때만:** 모든 오버레이 창에 `platform::window::exclude_from_capture(hwnd, true)`를 `adopt` 직후 같은 전경 작업에서 부르고, README에 "OBS와 Discord 화면 공유에서 오버레이가 보이지 않는다"를 적는다(설계 §11 P0-3, 4번).
- **비교(설계 §8):** `search_region(rect, client_size)`을 캡처하고 `find(template, haystack, tolerance)`. 처음 일치한 목록을 쓴다. 검사 순서는 `SearchStrings::detect_lists()` 순서이고 보정이 없거나 무효인 목록은 건너뛴다. `passive_tree`는 Phase 5 전까지 감지하지 않는다(보정은 저장할 수 있다).
- **보정 무효(설계 §8):** 저장된 `CaptureContext`와 지금 값(채택 방식, `hdr_active`, 클라이언트 물리 크기, 배율)이 하나라도 다르면 무효. omni-key를 눌렀을 때 무효 목록이 있으면 `"다시 보정 필요: <목록 이름들>"` 알림을 낸다(감지는 나머지 목록으로 계속).
- **감지 실패 저장:** `settings.debug.save_failed_captures`가 켜져 있을 때만 감지에 쓴 `search_region` 이미지를 `logs\failed-captures\<YYYYMMDD-HHMMSS>-<목록 id>.png`로 저장한다. 전체 게임 화면은 저장하지 않는다. README에 잘라 낸 부분에도 개인정보가 남을 수 있다고 적는다.
- **보정 화면(설계 §8):** 게임 클라이언트 전체를 찍은 멈춘 화면을 클라이언트 전체 크기 상호작용 창에 띄운다. 왼쪽 버튼 끌기로 사각형, 목록(`universal` 제외)과 `passive_tree` 중 하나를 클릭으로 고르고 "저장". 글자 입력 칸은 없다. 보정 화면 창 자신은 캡처에 찍히면 안 되므로 전체 화면 캡처는 창을 띄우기 **전에** 한다.
- 개인정보: 캡처 이미지와 기준 이미지 파일 내용을 프로그램 로그에 쓰지 않는다. 경로와 목록 `id`만 쓴다.

## 설계와 다르게 정한 것(승인 대상)

1. **P0-3 도구의 기준 이미지를 보정 자료로 옮기는 명령을 만들지 않는다.** 설계 47번은 "선택한 방식의 자료만 Phase 2 보정 형식으로 옮긴다"고 하지만, 보정 화면으로 다시 보정하는 것이 한 번의 끌기로 끝나고 옮기기 명령은 한 번만 쓰고 버리는 코드다.
2. **감지 실패 때의 "직접 고르는 목록"은 2A의 `MenuRequest::All` 창을 그대로 쓰고, 맨 아래에 "화면 보정" 버튼을 더한다.**
3. **omni-key 한 번에 목록마다 따로 캡처한다(전체 화면 한 번이 아님).** 목록 수가 적고 `search_region`만 찍는 편이 `PrintWindow`를 뺀 방식에서 복사량이 작다. P0-3에서 첫 호출 지연이 큰 방식을 골랐으면 세션을 앱 연결 동안 유지해 첫 호출 비용을 한 번만 낸다.
4. **HDR 상태를 읽지 못하면 감지와 보정 저장을 하지 않는다.** 옛 보정을 HDR 상태가 다른 화면에 쓰거나 잘못된 맥락으로 저장하지 않기 위해서다. 알림 `"HDR 상태를 확인하지 못해 화면 감지를 건너뜁니다"`를 내고 직접 고르는 목록을 연다.
5. **기준 이미지 파일 이름에 저장 시각을 붙이고(`<id>-<YYYYMMDDHHMMSS>.png`), JSON 항목에 그 파일 이름을 적는다.** 새 PNG를 먼저 쓰고, JSON을 바꾸고, 그다음 옛 PNG를 지운다. 중간에 실패해도 JSON은 늘 완전한 PNG를 가리킨다. 설계 §4의 `state\calibration\<id>.png`에서 이름만 바뀐다.

## Review Focus

1. **배율이나 해상도를 바꾼 뒤 omni-key**: 옛 보정으로 잘못 감지하지 않고 "다시 보정 필요"를 알려야 한다 → Task 3 `invalid_calibration_skipped_and_reported`.
2. **보정 파일과 PNG가 어긋남**(PNG를 지웠거나 다른 크기로 바꿈): 그 목록만 무효로 보고 앱은 계속 돌아야 한다 → Task 2 `missing_png_marks_entry_invalid`, `png_size_mismatch_marks_entry_invalid`.
3. **감지 도중 게임이 꺼짐**(캡처 작업자가 `Api` 오류를 받음): 알림 하나로 끝나고 다음 연결에서 작업자를 새로 만들어야 한다 → Task 3 `capture_error_reports_once_and_menu_stays_closed`.
4. **휠 넘기기 중 omni-key**: 휠 모드만 끝나고 감지는 하지 않아야 한다(2A Task 4의 훅 판정) → Task 3 `omni_in_wheel_mode_does_not_detect`.
5. **보정 화면에서 아주 작은 사각형**(실수로 클릭만 함): 저장하지 않아야 한다 → Task 4 `tiny_rect_not_saveable`(가로·세로 8픽셀 미만 거부).

---

### Task 1: 채택한 캡처 방식만 남기기

**Files:**
- Delete: `crates/platform/src/capture/`의 `<M>`이 아닌 방식 파일 셋, `crates/platform/examples/capture_compare.rs`
- Modify: `crates/platform/src/capture/mod.rs`(`pub use <M 파일>::<M 타입> as Capturer;`, `hdr_active` 유지), `crates/platform/Cargo.toml`(고르지 않은 방식에만 쓰던 `windows` 기능과 예제 개발 의존 `image`·`serde_json` 제거), `crates/platform/tests/capture.rs`(남은 방식 시험만), `crates/app/src/overlay.rs`(화면 단위 방식일 때만 `exclude_from_capture`), `crates/platform/src/send.rs`·`crates/platform/tests/send.rs`(Enter 관문 결과 반영, 아래), `README.md`, `docs/designs/exile-gpui.md` Open Questions의 Q10(답을 적고 목록에서 지움), `docs/gpui-guide.md` 코드 지도

**Interfaces:**
- Produces: `exile_platform::capture::Capturer`(채택 방식 타입), `Capturer::new() -> Result<Capturer, CaptureError>`, `capture(&mut self, hwnd, region) -> Result<Image, CaptureError>`, `method(&self) -> CaptureMethod`. `pub const SCREEN_LEVEL: bool`(채택 방식이 `BitBlt`나 DXGI면 `true`).
- `overlay.rs`: `adopt` 직후 `if capture::SCREEN_LEVEL { window::exclude_from_capture(hwnd, true) }`. 실패는 경고 로그만.
- **Enter 관문(설계 §7.3):** 2A 점검표의 Search-Strings Enter 관문 결과가 "Enter 없이 검색·강조가 적용됨"이면 `paste_steps`에서 마지막 Enter 누름/뗌을 빼고 `paste_steps_match_design_order` 기대값을 고친다. "Enter가 필요함"이고 채팅 입력이 열린 상태에서 채팅으로 전송되지 않았으면 그대로 둔다. "Enter가 필요하고 채팅으로 전송됨"이면 이 계획을 멈추고 소유자에게 범위 결정을 요청한다(설계 §7.3). 관문 기록이 없으면 이 계획을 시작하지 않는다.

- [ ] **Step 1: 지우기와 이름 붙이기** — 위 Files.
- [ ] **Step 2: 확인** — Run: `cargo build --workspace && cargo test -p exile-platform --test capture` / Expected: 성공, 남은 방식 시험 PASS.
- [ ] **Step 3: 쓰이지 않는 기능 확인** — 지운 기능 목록을 커밋 메시지 본문에 적고, `cargo clippy --workspace --all-targets -- -D warnings` / Expected: 통과.
- [ ] **Step 4: 커밋** — `git commit -m "refactor(platform): P0-3 채택 캡처 방식만 남김"`

### Task 2: 보정 자료 저장

**Review:** per-task — persisted format

**Files:**
- Create: `crates/core/src/state/calibration.rs`, `crates/app/src/calibration_store.rs`
- Modify: `crates/core/src/state/mod.rs`, `crates/app/Cargo.toml`(`image`), `crates/app/src/dirs.rs`(`calibration_file`, `calibration_dir`), `crates/app/src/lib.rs`
- Test: `crates/core/tests/state_store.rs`(형식), `crates/app/tests/calibration_store.rs`

**Interfaces:**
- Consumes: 2A Task 1(`CalibrationEntry`, `CaptureContext`, `Image`), 1B `store`.
- Produces:
  - `core::state::calibration`: `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)] pub struct Calibration { pub format_version: u32, pub entries: BTreeMap<String, StoredCalibration> }`(`Versioned`, 기본 `format_version = STATE_FORMAT`), `pub struct StoredCalibration { #[serde(flatten)] pub entry: CalibrationEntry, pub png: String }`. 경로 `state\calibration.json`, 이미지 `state\calibration\<png>`(설계와 다르게 정한 것 5). 목록 `id`는 2A Task 2가 파일 이름에 쓸 수 있는 것만 받는다.
  - `calibration_store.rs`: `pub struct Template { pub entry: CalibrationEntry, pub image: Image }`. `pub fn load_templates(state_dir: &Path) -> (BTreeMap<String, Result<Template, String>>, Vec<UiNotice>)`: 항목마다 `png`를 읽어 BGRA로 바꾸고, PNG가 없거나 읽기 실패하거나 크기가 `entry.rect`와 다르면 그 항목만 `Err(이유)`. `pub fn save_template(state_dir: &Path, entry: CalibrationEntry, image: &Image) -> Result<(), String>`: (1) `<id>-<저장 시각>.png`를 `.tmp`에 쓰고 rename, (2) `update_atomic`으로 JSON 항목을 새 파일 이름으로 바꿈, (3) 옛 PNG 지우기(실패는 경고 로그만). (1)이나 (2)가 실패하면 새 PNG를 지우고 오류. `pub fn png_bytes(image: &Image) -> Vec<u8>`(실패 저장에도 쓴다).

- [ ] **Step 1: 실패하는 시험 작성** — `calibration_json_shape`(설계 §4 모양 + `png`, `format_version`), `newer_calibration_format_untouched`(1B 규칙), `save_then_load_round_trip`, `resave_replaces_png_and_removes_old`, `json_failure_keeps_old_png_referenced`(JSON을 읽기 전용 파일로 만들어 (2)를 실패시키면 옛 항목과 옛 PNG가 그대로이고 새 PNG가 없음), `missing_png_marks_entry_invalid`, `png_size_mismatch_marks_entry_invalid`, `korean_id_file_name_kept`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test state_store && cargo test -p exile-app --test calibration_store` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces. PNG 변환은 `image::RgbaImage`와 BGRA↔RGBA 채널 교환.
- [ ] **Step 4: 통과 확인** — 같은 명령 / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat: 보정 자료 저장과 읽기"`

### Task 3: omni-key 화면 감지 흐름

**Review:** per-task — concurrency

**Files:**
- Create: `crates/app/src/capture_worker.rs`
- Modify: `crates/app/src/omni.rs`, `crates/app/src/ui/search_menu.rs`, `crates/app/src/app.rs`
- Test: `crates/app/tests/search_menu.rs`, `crates/app/tests/capture_worker.rs`

**Interfaces:**
- Consumes: Task 1 `Capturer`, `hdr_active`, Task 2 `load_templates`, 2A `omni.rs`·`SearchMenu`·`PasteWorker`.
- Produces:
  - `capture_worker.rs`: `pub enum CaptureJob { Detect { targets: Vec<DetectTarget>, client_size: (u32, u32), tolerance: u8, save_failed: Option<PathBuf> }, FullClient }`, `pub struct DetectTarget { pub list_id: String, pub rect: PhysicalRect, pub template: Arc<Image> }`, `pub enum CaptureResult { Detected { list_id: String }, NoMatch, FullClient(Image), Error(String) }`. `pub trait CaptureSource: Send + 'static { fn capture(&mut self, region: PhysicalRect) -> Result<Image, String>; }`(실제는 `Capturer` + `hwnd`). `CaptureWorker::start(source) -> (CaptureWorker, Receiver<(u64, CaptureResult)>)`, `submit(&self, id: u64, job: CaptureJob)`, `stop(self)`. 작업자는 받은 순서대로 한 번에 한 작업만 하고 결과에 요청 `id`를 붙인다. 게임 연결 때 만들고 끊길 때 멈춘다(끊긴 뒤 온 결과는 수신자가 없어 버려진다).
  - `pub fn current_context(method, hwnd, client_size, scale) -> Result<CaptureContext, String>`(`hdr_active` 실패는 `Err`, 설계와 다르게 정한 것 4).
  - UI의 "기다리는 캡처 요청"은 하나뿐이다(`id`, 종류). 새 omni-key 누름, 보정 시작, 전경 상실, 연결 끊김은 기다리는 요청을 지운다. 결과의 `id`가 기다리는 것과 다르면 알림 없이 버린다. 그래서 늦게 온 결과가 목록을 열거나 붙여넣기를 시작하지 않는다.
  - `omni::on_action`: `Omni Press`(기본 모드에서만 도착) → 열린 목록이 있으면 `Close`. 아니면 `current_context`(실패면 알림과 `Open(All)`) → `MenuEffect::Detect { targets, invalid: Vec<String> }`(유효한 보정이 있는 `detect_lists`만, 무효 목록 이름은 `invalid`). 대상이 하나도 없으면 캡처 없이 `NoMatch`와 같은 처리. 2A의 "omni-key는 바로 `Open(All)`" 규칙은 이것으로 바뀐다.
  - 결과 처리: `Detected` → 그 목록을 범용 목록과 같은 규칙으로(쓸 수 있는 항목이 하나뿐이면 바로 붙여넣기, 쓸 수 있는 항목이 없으면 알림 `"<목록 이름>에 항목이 없습니다"`, 그 밖은 `Open(Detected(id))`). `NoMatch` → 알림 `"감지 실패"`와 `Open(All)`. `Error(e)` → 알림 `"화면 캡처 실패: <e>"` 하나, 목록은 열지 않는다. `invalid`가 비어 있지 않으면 `"다시 보정 필요: …"` 알림을 함께.
  - `MenuRequest`에 `Detected(String)`을 더한다(그 목록의 항목만, 머리줄 없음). `All` 창 맨 아래에 "화면 보정" 버튼 행(`MenuRow::Calibrate`, `SearchMenuEvent::Calibrate`)을 더한다.

- [ ] **Step 1: 실패하는 시험 작성**
  - `capture_worker.rs`(가짜 `CaptureSource`): `first_matching_list_wins`(두 목록 모두 맞으면 파일 순서 앞), `no_match_returns_no_match`, `capture_error_reports_once_and_menu_stays_closed`, `failed_capture_saved_only_when_enabled`(임시 폴더에 PNG 하나), `results_carry_request_id_in_order`.
  - `search_menu.rs`: `omni_with_no_valid_calibration_opens_failure_menu`, `invalid_calibration_skipped_and_reported`, `hdr_unknown_skips_detection_and_opens_all`, `omni_again_closes_open_menu`, `detected_single_entry_pastes_now`, `stale_capture_result_ignored`(두 번째 omni 누름 뒤 첫 요청의 `Detected`는 목록을 열지 않음), `omni_in_wheel_mode_does_not_detect`(2A 훅 판정을 거친 이벤트 열에서 `Detect`가 나오지 않음: 휠 모드의 omni는 `ModeEnded`만 만든다).
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app` / Expected: FAIL.
- [ ] **Step 3: 구현** — `app.rs`는 결과 수신을 기존 조정 작업의 `select`에 더한다. 캡처 작업은 전경 작업에서 `await`하지 않는다.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-app` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(app): omni-key 화면 감지와 감지 실패 목록"`

### Task 4: 보정 화면

**Files:**
- Create: `crates/app/src/ui/calibrate.rs`
- Modify: `crates/app/src/tray.rs`(`TrayCommand::Calibrate`, 메뉴 "화면 보정"), `crates/app/src/app.rs`(창 색인 4, `panel_visibility` 다섯째 값), `crates/app/src/ui/mod.rs`
- Test: `crates/app/tests/calibrate.rs`, `app.rs` 단위 시험

**Interfaces:**
- Consumes: Task 2 `save_template`, Task 3 `CaptureJob::FullClient`, `core::geometry::{to_physical, clamp_into}`.
- Produces:
  - `calibrate.rs`의 순수 상태: `pub struct CalibrateState { pub image: Arc<Image>, pub drag: Option<(PhysicalPoint, PhysicalPoint)>, pub rect: Option<PhysicalRect>, pub target: Option<String> }`. `begin_drag(p)`, `drag_to(p)`, `end_drag() -> Option<PhysicalRect>`(두 점의 정규화 사각형, 이미지 안으로 자름), `can_save(&self) -> bool`(`rect`의 가로·세로가 8 이상이고 `target`이 있음), `template(&self) -> Option<Image>`(이미지에서 `rect`를 자른 것).
  - 창: 클라이언트 전체 사각형, `Interactive`. 배경은 멈춘 화면(`img(ImageSource::Render(Arc<RenderImage>))`, GPUI `crates/gpui/src/assets.rs:43`의 BGRA `RenderImage`와 `crates/gpui/src/elements/img.rs:46,201`), 그 위에 끌고 있는 사각형 테두리(강조색 2픽셀). 오른쪽 위에 목록 버튼들(`detect_lists`의 이름 + "패시브 트리"), "저장", "취소". 마우스 좌표는 GPUI 논리 픽셀을 `core::geometry`로 물리 픽셀로 바꿔 쓴다.
  - 여는 경로: 트레이 "화면 보정" 또는 실패 목록의 "화면 보정" → (게임 연결 중일 때만) 열린 검색 목록 닫기 → `CaptureJob::FullClient` → 결과 이미지로 창 열기. 연결 전이면 알림 `"게임에 연결된 뒤 보정할 수 있습니다"`.
  - 저장: `CalibrationEntry { id: target, rect, context: current_context(..), saved_at: <로컬 시각 RFC 3339> }`와 `template()`을 `save_template`. 성공하면 창을 닫고 알림 `"<목록 이름> 보정을 저장했습니다"`, 템플릿 캐시를 다시 읽는다. 실패하면 알림, 창 유지.
  - 표시 규칙: `panel_visibility`가 `[bool; 5]`를 돌려주고 다섯째는 `attached && foreground && calibrating`. 보정 중 전경을 잃으면 창은 숨고 상태는 유지된다.

- [ ] **Step 1: 실패하는 시험 작성** — `drag_normalizes_reversed_points`, `drag_clamped_to_image`, `tiny_rect_not_saveable`(7×20 거부, 8×8 허용), `save_requires_target`, `template_crops_selected_rect`, `calibrate_requires_attachment_and_foreground`(app 단위).
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test calibrate` / Expected: FAIL.
- [ ] **Step 3: 구현** — 위 Interfaces.
- [ ] **Step 4: 통과 확인** — Run: `cargo test -p exile-app` / Expected: PASS.
- [ ] **Step 5: 커밋** — `git commit -m "feat(app): 보정 화면"`

### Task 5: 저장 화면 비교 시험(R11 시험 7)

**Files:**
- Create: `crates/core/tests/fixtures/capture/`(`<id>-template.png`, `<id>-open.png`, `<id>-closed.png`, 감지 대상이 아닌 화면 `other.png`, `README.md`(출처: P0-3 회차·방식·HDR, 각 파일이 잘라 낸 영역))
- Modify: `crates/core/Cargo.toml`(`[dev-dependencies] image`), `crates/core/tests/detect.rs`

**Interfaces:**
- 입력: 소유자가 P0-3 출력 폴더에서 채택 방식의 `vendor`(상인 공통 영역) 기준 이미지와 열림·닫힘 표본을 고른다. 파일은 `search_region` 크기의 작은 조각뿐이어야 하고, 캐릭터명·채팅·인벤토리가 보이면 넣지 않는다. 고른 뒤 소유자가 커밋 전에 이미지를 확인한다.

- [ ] **Step 1: 시험 작성** — `saved_open_screen_matches_template`, `saved_closed_screen_does_not_match`, `other_screen_does_not_match`(허용 오차 15).
- [ ] **Step 2: 통과 확인** — Run: `cargo test -p exile-core --test detect` / Expected: PASS. 실패하면 허용 오차를 바꾸지 말고 기준 영역을 다시 고르거나 소유자에게 알린다.
- [ ] **Step 3: 커밋** — `git commit -m "test(core): 저장 화면 비교 시험"`(소유자 이미지 확인 뒤)

### Task 6: README, 게임 안 점검표, 결과 문서

**Files:**
- Modify: `README.md`, `docs/ingame-checklist.md`, `docs/gpui-guide.md`

**Interfaces:**
- README: 보정 방법(트레이 "화면 보정", 상인 창은 상인 이름이 아닌 공통 영역을 고를 것), 보정이 무효가 되는 조건, omni-key 동작과 감지 실패 목록, `save_failed_captures`와 개인정보 경고, 화면 단위 방식이면 화면 공유 경고(Task 1과 같은 문장).
- 점검표 "Phase 2B: 성공 기준 4" 절(설계 87번): 보정된 상인 창·리그 창(`항해`, `해도` 등)에서 omni-key 20번 감지와 붙여넣기, 다른 상인에서도 같은 목록이 뜨는지, 맞는 창이 없을 때 아무것도 붙여넣지 않고 "감지 실패"와 전체 목록, 이전 클립보드 복원, 배율·해상도·HDR을 바꾼 뒤 "다시 보정 필요", 휠 넘기기 중 omni-key, §7.3 Enter 관문(2A 기록을 이어받음). 각 항목에 날짜·결과·비고 표.

- [ ] **Step 1: 문서 작성** — 실행하지 않은 확인을 통과로 적지 않는다.
- [ ] **Step 2: 전체 확인** — Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` / Expected: 통과.
- [ ] **Step 3: 커밋** — `git commit -m "docs: Phase 2B README, 게임 안 점검표"`

---

## 실행 순서

Task 1 → (Task 2, Task 5 병렬) → Task 3 → Task 4 → Task 6. Task 5는 소유자가 표본 이미지를 고른 뒤에만 시작한다. Phase 2 통과 판정(성공 기준 4)은 Task 6의 점검표를 소유자가 게임에서 돌린 뒤 `docs/phase1-results.md`와 같은 형식의 `docs/phase2-results.md`에 적는다.
