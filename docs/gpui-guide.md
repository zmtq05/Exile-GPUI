# Exile-GPUI 실전 가이드

## 1. 적용 범위와 근거

이 문서는 **설계에서 제안한 GPUI 커밋을 기준으로 하는 구현 가이드**다. 이 저장소에는 Rust workspace(`Cargo.toml`, `Cargo.lock`, `crates/core`·`platform`·`app`·`datapack-build`), Phase 1 캠페인 가이드·진행, Phase 2 검색 문자열 감지·보정, Phase 3 조사·사용자 사본·CLI·다시 읽기, Phase 4 PoB 가져오기·젬 획득 안내·상인 정규식·슬롯 구현이 있다. 아래 코드 지도는 실제 심볼을 가리키며, 구현의 존재와 게임 안 실행 검증 통과는 구분한다.

- **API 확인:** 공식 Zed 소스 `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`. [gpui manifest][gpui-manifest]는 `0.2.2`, [gpui_platform manifest][platform-manifest]는 `0.1.0`. **crates.io의 같은 버전 번호와 동일시하지 않는다.**
- **툴체인 확인:** 해당 [rust-toolchain.toml][toolchain]은 Rust `1.98.1`. 최신 안정판을 권하는 일반 README보다 이 커밋의 재현 조건을 우선한다.
- **외부 사용례:** PoE2 Oracle `25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4`. [앱 manifest][oracle-manifest]가 같은 Zed SHA를 사용한다. PoE1/카카오 동작 보증이나 프로젝트 내부 관례가 아니다.
- **프로젝트 설계:** [exile-gpui.md](designs/exile-gpui.md), 상태 `Proposed`. `gpui`, `gpui_platform`, `reqwest_client`, `http_client`는 같은 Zed SHA `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`에 고정한다. workspace의 manifest와 `Cargo.lock`이 이를 선언하며, 의존성을 바꿀 때마다 source/revision을 다시 확인한다. pobb.in 받기는 `app`의 `pobbin.rs`가 이 고정 소스의 GPUI `http_client`로 한다(구현됨, §4.11). 게임 안 동작은 [미검증]이다.

이하 **확인**은 고정 소스 정적 확인, **설계**는 프로젝트 요구, **권고**는 그 둘에 근거한 적용 방법이다. 모든 레시피는 **소스 확인 완료·프로젝트 실행 미검증** 상태다. 새로운 실행 가능 Rust 예제를 만들지 않고 실제 소스를 연결한다.

공식 [개요][overview]와 [소유권 문서][ownership]도 참고하되 구현을 우선한다. 예를 들어 소유권 설명의 `insert_entity`/`new_entity` 표현과 달리 현재 예제는 `cx.new(...)`를 쓴다. 최신 웹 문서의 문법을 고정 소스에 섞지 않는다.

## 2. 먼저 찾을 코드

### 실제로 존재하는 로컬 자료

- [프로젝트 설계](designs/exile-gpui.md): §1 계층과 스레드, §6 입력, §10 창 경계, §10.4 갱신 점검표, §11 Phase 0, `Target Files to Create/Modify`의 파일별 계획.
- [Oracle 선행 조사](../research/oracle_research.md): 외부 오버레이 구조·한계. 아래 고정 소스 링크로 다시 대조한다. 실행 검증 보고서가 아니다.
- `Exile-UI/`: AHK 원본 동작 참고용 별도 저장소. GPUI 코드나 빌드 루트가 아니다.

### 프로젝트 코드 지도: Phase 0~4 구현 + 이후 계획

아래에서 **구현됨**은 이 브랜치에 있는 경로·심볼이고, **계획**은 아직 구현하지 않은 후속 Phase(5·6) 항목이다. 사용자 조작은 [README](../README.md), 실제 게임 판정은 [게임 안 점검표](ingame-checklist.md)를 따른다. Phase 4 구현 사실은 자동 시험·소스 확인 범위이며 게임 안 판정이 아니다.

- **구현됨** `crates/app/src/app.rs`: `run`이 단일 실행·DPI·폴더·설정·팩·상태·세션·GPUI를 시작하고 게임 연결, 훅·로그 이벤트 펌프, 트레이, 종료 저장을 연결한다. `Windows::show_panel`은 전경 작업에서 재배치 후 표시하며, 알림은 연결 중 표시 전이 때만 보인다. `force_redraw`는 이벤트별 update 사이 실행기를 양보하고, 기본 경로는 배치한다. `main.rs`는 `run` 호출과 시작 오류 표시, `lib.rs`는 모듈 진입점이다.
- **구현됨(Phase 3)** `crates/app/src/cli.rs`: `main`·`run`, `CliEnv`가 `id`·`guide copy/reset`을 처리한다. `main.rs`는 인자가 있으면 `platform::console::attach_parent_console` 후 CLI로 분기하므로 GUI 단일 실행 잠금을 잡지 않는다. `id`는 최대 20행·나머지 수, 불일치 시 후보와 종료 코드 1을 출력한다. 기존 사본은 덮어쓰지 않고 1, 같은 초 백업 충돌도 이동 없이 실패한다. 실제 터미널 출력은 [미검증]이다.
- **구현됨(Phase 3)** `crates/app/src/watch.rs`: `spawn`·`WatchConfig`, `classify`·`Debounce`, `WatchResult`, `apply_guide_reload`·`diagnostics_text`. 폴더를 비재귀 감시해 변경이 300ms 멎으면 작업 스레드에서 가이드 전체·검색 목록을 읽고 검사한다. 시작 때 없는 폴더는 재시작까지 감시하지 않고 `settings.toml`도 제외한다. `app.rs::watch_pump`가 세션 가이드를 바꾸거나 `MenuInput::SearchReloaded`로 검색 상태를 정리·교체한다. 오류는 직전 정상 내용을 유지하고 가이드 진단은 최대 5개 + `외 N건`, 전체는 로그로 남긴다.
- **구현됨(Phase 3 알림 버튼)** `session.rs::NoticeAction::{ResetCopy, KeepCopy}` → `ui/toast.rs::ToastView::render`의 기존 `on_click` → `ToastEvent::Action` → `app.rs` 구독 → `copy_notice_pump` → `apply_notice_action` → `core::guide::sources::{reset_act, keep_copy}`. 파일 작업·재판정은 백그라운드에서 직렬 처리하고 `MenuInput::CopyNotices`로 알림을 갱신한다. `stale_notices`·`CopyNoticeFiles::notices`는 시작 때와 가이드 다시 읽기 뒤 원본 변경을 판정한다. 활성화·포커스 호출을 더하지 않는 경로지만 실제 알림 UI·두 버튼·게임 전경은 [Phase 3 점검표](ingame-checklist.md#phase-3-소유자-점검)의 [미검증] 항목이다.
- **구현됨** `crates/app/src/overlay.rs`: `open_overlay`가 창을 만들고 `cx.spawn` 전경 작업에서 `adopt` → `place` → `flush_deferred`를 적용한다. 표시 인자에 따라 숨김을 유지하거나 `show`하며, `adopt` 실패 시 창을 닫는다. `request_place`는 배치와 `flush_deferred` 작업을 예약한다.
- **구현됨** `crates/app/src/session.rs`: GPUI 없는 `Session::new(pack, guide, bank, settings)`와 `apply_action`, `apply_log`, `apply_start_patch`, `reload_guide`, `displayed`, `max_and_display`, `take_notices`. 슬롯 API는 `active_slot`, `select_slot`, `set_conditions`, `set_skill_selected`, `set_gem_choice`, `set_acquired`, `delete_slot`, `slot_summaries`, `active_state`·`active_pob`·`active_plan`이다. 가져오기 API는 `begin_import`, `finish_import`, `cancel_import`, `cancel_imports`이고 `view_generation`이 전환·확정 편집·가이드 다시 읽기마다 올라 옛 메뉴·붙여넣기를 무효화한다. 저장은 `take_slot_saves`·`final_slot_saves`(스냅샷에 슬롯 번호와 epoch)와 `take_slot_removals`로 내보낸다. 다시 읽기 때 빈 표시 목록을 거부하고 사라진 단계만 `Progress::relocate`로 재배치한다.
- **구현됨** `crates/app/src/save_queue.rs`: `SaveQueue::start`, `request`, `remove`, `shutdown`, `SaveDone`, `SaveTracker`. 한 worker가 같은 경로의 쓰기와 삭제를 직렬화하고 경로별 최신 작업으로 합친다. 완료는 `SaveTracker::accepts`가 경로·세대·슬롯 epoch를 모두 대조해 오래된 완료로 새 슬롯 표시를 바꾸지 않는다.
- **구현됨** `crates/app/src/ui/mod.rs`: `SessionModel`, `DebugState`. `ui/guide_panel.rs`의 `GuidePanel::new`, `ui/debug_panel.rs`의 `DebugPanel::new`, `ui/toast.rs`의 `ToastView::new`·`push_notice`·`is_empty`가 모델 관찰과 표시 상태를 맡는다. `ui/theme.rs`의 `FONT_FAMILY`·`FONT_SIZE`·`px` 등은 공통 테마와 배율 변환, `ui/icons.rs`의 `icon`·`tray_rgba`는 벡터 아이콘과 트레이 아이콘이다.
- **구현됨** `crates/app/src/tray.rs`: `Tray::create`·`poll`, `TrayCommand`. `logging.rs`: `RotatingWriter::open`, `init`. `dirs.rs`: `AppDirs::resolve`·`ensure`가 `EXILE_GPUI_HOME` 또는 `%APPDATA%\Exile-GPUI` 기준 폴더를 준비한다.
- **구현됨** `crates/platform/src/log_reader.rs`: `LogReader::spawn`, `LogReaderHandle::set_paused`·`request_stop`·`join`, `LogMessage`. Win32 파일을 따라 읽으며, 멈춘 동안 읽은 줄은 버린다.
- **구현됨** `crates/core/src/state/`: `AppState`, `SlotState`, `GuideCopies`, `slot_path`, `load_or_default`, `save_atomic`, `save_atomic_bytes`, `store::update_atomic`. `paths.rs`: `app_home`, `datapack_dir`, `log_file`. `guide/sources.rs`: `SourceDirs`, `resolve_file`, `resolve_all`, `watch_dirs`, `load_guide`, `copy_act`, `reset_act`, `keep_copy`, `stale_copies`, `file_hash`. `guide/placeholder.rs::render(pieces, refs, names)`·`particle.rs::choose`가 한국어 이름과 명시한 조사를 채운다. 별도 언어 인자·번역 층은 없다. `guide_copies.json`은 다시 읽어 자기 항목만 원자 저장하지만 프로세스 간 잠금이 없어 동시 쓰기 때 알림 기록이 유실될 수 있다([설계 §4](designs/exile-gpui.md#4-슬롯-설정-상태q6)). `log/tail.rs`: `TailState::at_end`·`next_offset`·`on_bytes`, `find_last_web_root`.
- **구현됨** `crates/core/src/search_strings.rs`: `SearchStrings::parse`, `DEFAULT_SEARCH_STRINGS_TOML`, `Entry::enabled`·`render`·`wheel`·`position_label`이 사용자 목록 검사, 비활성 항목, 250자 제한과 휠 위치를 맡는다. `settings.rs`의 `[hotkeys] universal`은 기본 비활성이다.
- **구현됨** `crates/app/src/omni.rs`: `load_search_strings`, `MenuState`, `CaptureState`, `ForegroundEpoch`, `on_action`, `complete_capture`가 캐시된 보정의 유효성·파일 순서 감지·오래된 결과 폐기·목록/붙여넣기를 판정한다. `ui/search_menu.rs`의 `rows_for`·`SearchMenu`는 전체/범용/감지 목록과 전체 목록의 “화면 보정” 행을 만든다. `app.rs`가 연결별 작업자, 결과 수신, 맥락 재검사, 일곱 창의 표시·닫기를 연결한다.
- **구현됨** `crates/app/src/capture_worker.rs`: `CaptureWorker::start_with`·`submit`·`stop`, `WgcSource`, `CaptureJob`, `CaptureResult`, `current_context`. 같은 스레드에서 WGC 소스를 생성·사용·해제하고 영역 감지와 전체 클라이언트 캡처를 직렬 처리한다. 전체 불일치 때만 선택적으로 비교 영역 PNG를 저장한다.
- **구현됨** `crates/app/src/calibration_store.rs`: `Template`, `load_templates`, `save_template`, `png_bytes`. BGRA↔PNG 변환, 목록별 읽기 실패 격리, 새 PNG→JSON 교체→이전 PNG 삭제를 맡는다. `crates/core/src/state/calibration.rs`의 `Calibration`·`StoredCalibration`은 `state\calibration.json` 스키마다.
- **구현됨** `crates/app/src/ui/calibrate.rs`: `CalibrateState`, `validate_context`, `CalibrateView`, `CalibrateEvent`. 물리 픽셀 끌기·자르기·8픽셀 저장 조건과 멈춘 이미지 표시를 맡는다. `app.rs`의 `start_calibration`이 트레이/전체 목록의 단일 진입점이며, 캡처 요청·수신과 저장 전의 맥락 검사, 요청 수명·백그라운드 저장·캐시 교체를 연결한다. 실제 게임의 픽셀 대응·색·전경은 [미검증]이다.
- **구현됨** `crates/app/src/paste.rs`: `PasteWorker`, `Win32Backend`, `PasteSelection`, `WheelSession`. 직렬 붙여넣기, 전경 상실 취소, 최신 요청 결과와 휠 위치 알림을 연결한다. 사용자 목록 선택과 생성 정규식은 선택 당시의 `Entry`를 `Arc<PasteSelection>` 하나로 공유하므로 휠이 `search_strings.toml` 목록이나 가짜 list id를 다시 찾지 않는다. 작업자는 게임 연결 때 정한 대상 프로세스가 클립보드 쓰기 직전과 키 누름 직전마다 실제 전경인지 확인한다. `crates/platform/src/send.rs`는 Ctrl+F, Delete, Ctrl+V 순서를 보내며 키 누름마다 호출자의 대상 확인을 거친다. 게임 안 점검 관문에서 Enter 없이 검색·강조가 적용되고 Enter가 열린 채팅 입력을 전송함을 확인하여 Enter는 보내지 않는다. `clipboard.rs`는 개인정보 표시 내용의 원문을 저장하지 않고 우리 쓰기가 남아 있을 때만 조건부 복원한다. 우리 텍스트를 쓰다가 비운 뒤 실패하면 같은 열기 구간에서 저장 내용을 되돌린다.
- **구현됨** `crates/platform/src/capture/`: `mod.rs`가 창 단위 WGC(`wgc.rs`)를 `Capturer`로 내보내며 `SCREEN_LEVEL = false`다. `hdr.rs`의 `hdr_active`는 HDR을 조회한다. P0-3 소유자 결정으로 다른 세 방식과 `capture_compare` 예제는 제거했다. `crates/core/src/detect.rs`의 `search_region`·`find`·`CalibrationEntry::is_valid`는 비교 영역·이미지 비교·맥락 유효성을 맡는다. `hook/thread.rs`·`hook/wheel.rs`는 휠 제한, 게임 휠 차단, 종료 조건을 맡는다.
- WGC는 스레드별 WinRT 초기화와 별도로 프로세스 수명의 MTA 사용 참조를 한 번 유지한다. 캡처 스레드 종료가 비동기 캡처 작업과 전역 팩터리 캐시보다 먼저 런타임을 내리지 않도록 한다. 화면 시험은 비대칭 무늬의 비영점 영역과 대기 뒤 변경 내용을 검사하며, 실제 클립보드 시험과 구분해 명시적으로 실행한다.
- **구현됨(Phase 4)** `crates/core/src/pob/`: `link::parse_pobbin`·`raw_url`, `decode::decode`(입력 2MiB, zlib 해제 64MiB, URL-safe·표준 base64, 원시 XML), `xml::parse_xml`(DTD·사용자 정의 엔티티 거부, SkillSet을 파일 등장 순서로 보존), `gems::resolve`, `parse`, `Pob`, `PobError`. `skill_set_selection[i]`는 SkillSet id가 아니라 문서 위치다. `http_identity::user_agent(version)`은 `Exile-GPUI/<버전>`만 만든다.
- **구현됨(Phase 4)** `crates/core/src/acquire.rs`: `plan(slot, pob, pack) -> BuildPlan`, `GemPlan`, `Candidate`, `AcquireLine`, `Availability`, `Source`, `BuildPlan::vendor_targets(act)`. 선택 세트·묶음·개별 Gem의 enabled가 모두 켜진 젬만 대상이며 한 보상 offer는 한 젬만 받는다. `guide/view.rs`의 `visible_steps(guide, conditions, build)`, `VisibleStep::acquisition_lines`, `validate_acquire_anchors`가 구매·보상 하위 줄을 독립 단계 없이 붙인다. `regex.rs::vendor_regex`와 `DataPack::regex_ko`(선택 파일 `game/regex_ko.json`)가 정규식을 만든다. `state/slot.rs`는 `SLOT_FORMAT = 2`, `GemChoice::{Act(u8), Skip}`, `initial_skill_selection`, `validate_skill_selection`을 가진다.
- **구현됨(Phase 4)** `crates/app/src/slots.rs`: `SlotBank`가 `RuntimeSlot`(저장 상태, 파생 `Pob`·`BuildPlan`, 진행)의 단일 소유자이고 번호별 epoch·최신 import request·예약을 가진다. `ImportToken { slot, epoch, request, is_new }`는 같은 epoch·최신 request일 때만 적용되며 `New`는 성공 전 파일을 만들지 않고 빈 번호 중 최저를 예약한다. `SlotSnapshot`은 스냅샷의 슬롯 번호로 저장 경로를 정하고 삭제는 같은 `SaveQueue`로 간다. `ImportJob { token, Task }`는 `app.rs`가 화면 수명에 보관한다.
- **구현됨(Phase 4)** `crates/app/src/pobbin.rs`: `fetch_raw`(요청 전송과 본문 2MiB+1 읽기를 한 future로 묶어 10초 타이머와 경주), `import_text`(링크면 받기, 아니면 직접 해석하고 해석은 background executor). 저장 raw 재해석은 이 함수를 쓰지 않아 네트워크를 요청하지 않는다. 자세한 고정 소스 근거는 §4.11이다.
- **구현됨(Phase 4)** `crates/app/src/ui/slot_screen.rs`: `SlotScreen`, `SlotScreenEvent`, `SlotScreenState`(오른쪽 버튼 500ms 삭제와 취소), `skill_rows`, `availability_label`. `ui/regex_menu.rs`: `RegexMenuState::for_plan`(표시 페이지의 act), `RegexMenuEvent`, `RegexMenu`. `tray.rs`는 `TrayCommand::OpenSlots`를 더했고 `app.rs::panel_visibility`는 가이드·디버그·알림·검색·보정·슬롯·정규식 일곱 창의 표시를 계산한다. 새 창도 `open_overlay`와 `cx.spawn` 전경 작업 경로를 쓰며 활성화·포커스 호출을 더하지 않는다.
- **구현됨(Phase 4)** `crates/core/src/input/bindings.rs::OmniProfile { Immediate, ShortLong }`, `platform/src/hook/`의 `HookHandle::set_omni_profile`과 `Dispatcher::on_key(.., profile)`, `app/src/omni.rs`의 `omni_profile(area, names)`, `MenuEffect::OpenRegex`, `MenuState::open_regex`·`on_regex_event`, `PasteState::{pick, pick_generated, step, outcome}`. 프로필 입력은 표시 페이지가 아니라 마지막 로그 지역이며 누를 때 고정한다. 휠 중 omni와 범용 키는 즉시 동작한다.
- **구현됨(Phase 4)** `crates/datapack-build`: `wiki.rs`(`CargoRow`, `parse_page`, `map_rows`, `WikiReport::passes_p05`, `run`)가 COUNT 선요청·`_ID` 고정 정렬 페이지·1초 간격·재시도 없음으로 받는다. `tables.rs`는 `game/regex_ko.json`을 쓰고 `pack.rs`는 `vendor/vendor_rewards.ko.json`과 `vendor/LICENSE-vendor-data`를 함께 검사·복사한다.
- **구현됨** 가이드 `guide/act-1.toml`~`act-10.toml`은 1~10막 모두 한국어 문장이다(커밋 `2a2a299`, `bf93be9`, `5d29683`). 소유자의 용어·말투 확인과 게임 판정은 이 구현과 별개이며 확인 기록이 없으므로 대기다. 패시브 트리 보정은 저장할 수 있지만 Phase 5 전까지 감지에 사용하지 않는다. **계획** `tree_view.rs`, `gem_links.rs`: Phase 5. 번역 상태 파일·UI 계획은 소유자 결정(2026-11-17)으로 삭제했다. 저장 화면 비교 시험(계획 Task 5)은 소유자 표본 선정 전이라 아직 없다.
- **구현됨** `crates/platform/src/window.rs`: Win32 창 스타일·표시·배치. `WindowMode`(`Passive`/`Interactive`), `adopt`, `set_mode`, `place`(미루기 대기열), `has_deferred`, `flush_deferred`, `forget`, `show`, `hide`, `exclude_from_capture`. `adopt`의 DWM 테두리·모서리 속성은 Windows 11 전용이라 실패해도 로그만 남기고 이어간다. 같은 크레이트의 `hook/`(저수준 키 훅과 판정 전달), `game.rs`(`find_game`, `client_rect`, `dpi_scale`, `is_alive`, `foreground_pid`), `dpi.rs`(`enable_per_monitor_v2`, `is_per_monitor_v2`), `instance.rs`, `elevation.rs`, `diag.rs`, `keys.rs`. `core`는 GPUI/Win32에 의존하지 않고, `app`만 GPUI, `platform`만 `windows`를 사용한다.
- **구현됨** `crates/core/src/geometry.rs`: `PhysicalRect`, `LogicalRect`, `to_logical`, `to_physical`, `clamp_into`. `settings.rs`(`Settings::parse`, `Hotkey`, `DEFAULT_SETTINGS_TOML`), `input/`(`KeyMachine`, 대응표)도 `core`에 있다.
- **구현됨** `crates/app/examples/overlay_check.rs`: Phase 0 점검 도구. 점검 3·4·6·7과 DPI 인식 확인을 자동 출력하며, 한국어 글자 표시 점검 8은 눈으로 본다. `crates/platform/examples/hook_check.rs`: 키 훅 진단 도구(P0-2). 두 도구를 통합한 구현은 없고, 자동 검사 범위를 넘어 통과를 주장하지 않는다.

### 근거를 찾는 업스트림 지도

[hello_world.rs][hello]의 `HelloWorld::render`와 `run_example`은 생성·레이아웃의 최소 출발점이다. [context.rs][context], [entity_map.rs][entity-map]는 상태·콜백, [element.rs][element]는 렌더 계약, [div.rs][div]는 스타일·입력·스크롤, [window.rs][window]는 포커스·창 핸들 계약이다. 복잡한 앱 패턴은 [Zed Workspace][workspace]와 Oracle 예제를 비교하되 전체 앱 구조를 복사하지 않는다.

## 3. 작업에 필요한 핵심 계약

### 앱, 창, 뷰

**확인:** `gpui_platform::application().run(...)`이 플랫폼 앱을 시작한다. `cx.open_window(options, |window, cx| cx.new(...))`의 루트는 `Entity<V>`, `V: Render`다. 반환형은 `Result<WindowHandle<V>>`이며 핸들이 창을 살려 두지는 않는다. 닫힌 창을 갱신하거나 루트 타입이 맞지 않으면 오류를 처리해야 한다. 타입을 지울 필요가 있으면 `AnyWindowHandle`을 검토한다. 근거: [플랫폼 진입점][platform-entry], [App::open_window][app], [WindowHandle][window].

`Render::render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement`는 뷰에서 요소 트리를 만든다. `RenderOnce::render(self, window: &mut Window, cx: &mut App) -> impl IntoElement`는 값으로 받은 컴포넌트를 소비한다. `IntoElement`는 요소 변환 계약이다. 프레임마다 생성하는 표시 객체에 영속 상태가 저절로 남는다고 가정하지 않는다. 근거: [element.rs][element].

### 상태와 다시 그리기

**확인:** `App`이 데이터를 소유하고 `Entity<T>`는 강한 참조 핸들이다. `Context<T>`는 해당 엔티티의 서비스와 `App` 접근을 제공한다. `entity.read(cx)`로 읽고 `entity.update(cx, |state, cx| ...)`로 변경한다. **`update` 자체는 자동으로 `notify`하지 않는다.** 화면/관찰자 갱신이 필요한 변경에 `cx.notify()`를 호출한다. `write`나 `as_mut`의 자동 통지와 혼동하지 않는다. 근거: [entity_map.rs][entity-map], [context.rs][context].

**주의:** update 중인 엔티티를 자기 핸들로 다시 read/update하면 대여 충돌로 panic할 수 있다. 콜백이 받은 `&mut T`를 사용한다. 현재 갱신이 끝난 뒤 실행해야 하는 작업은 [App::defer][app] 같은 경계를 검토하되, 동기 결과를 얻는 대체물로 쓰지 않는다. **`App::defer`는 `App` 대여 밖이 아니다.** `Effect::Defer`는 `flush_effects` 안에서 실행되어(`app.rs:1781-1810`; `App::update` → `finish_update` → `flush_effects`는 `app.rs:1158-1175`, `Effect::Defer` 실행은 `app.rs:1931`, `AsyncApp::update`는 `app/async_context.rs:170-173`) 대여를 쥔 채 돈다. `SetWindowPos`·`ShowWindow`처럼 창 프로시저로 메시지를 동기로 보내는 Win32 호출을 `defer` 안에서 하면 GPUI의 `on_resize`/`on_moved`가 `RefCell already borrowed`로 버려진다(`overlay_check` 실행으로 확인). 그런 호출은 `cx.spawn`한 전경 실행기 작업에서 한다.

`notify`는 상태 변경 알림과 관련 창의 무효화를 예약하며, 호출 횟수만큼 프레임이나 observer 호출을 보장하지 않는다. **설계:** 입력을 모두 순서대로 적용한 뒤 알림을 합친다. 알림 합치기와 F3/F4 입력 버리기는 다르다.

### 이벤트, 포커스, 작업의 수명

- **확인:** `observe`/`notify`는 변경 관찰, `subscribe`/`emit`은 `EventEmitter<Evt>`를 통한 형식 있는 이벤트다. `emit`을 `notify` 대용으로 쓰지 않는다. 반환된 `Subscription`을 버리면 해제된다. `on_release`도 구독 핸들 수명에 주의한다. 근거: [context.rs][context], [subscription.rs][subscription].
- **권고:** 화면 수명에 묶인 구독과 작업은 소유 필드에 보관한다. `Subscription::detach`는 핸들로 조기 해제할 수 없게 하고, `Task::detach`는 작업을 계속 실행시킨다. 의미가 다르며 어느 쪽도 정리 정책을 대신하지 않는다. GPUI 내부 weak 참조가 사용자 클로저의 strong 캡처까지 약하게 바꾸지는 않는다.
- **확인:** `Context::spawn`은 `WeakEntity<T>`와 `&mut AsyncApp`을 받는 async 클로저를 메인 스레드에 예약한다. `App::spawn`은 엔티티 인자 없이 `&mut AsyncApp`을 받는다. 백그라운드는 별도 `background_executor().spawn(...)`이며 future와 결과에 `Send + 'static`이 필요하다. `Task`는 drop 시 취소된다. 근거: [context.rs][context], [App][app], [executor.rs][executor], [scheduler Task][task].
- **주의:** weak update는 엔티티 해제 시 실패할 수 있다. `AsyncApp`도 App에 대한 약한 참조를 가지며 일부 접근은 앱 해제 시 panic할 수 있다. weak만 쓰면 모든 종료 경로가 안전하다고 가정하지 않는다. 근거: [entity_map.rs][entity-map], [async_context.rs][async-context].
- **확인:** GPUI 키맵은 창의 포커스 경로에 대한 입력 처리다. 앱 전역 `on_action`도 Windows 전역 단축키 등록이 아니다. 내부 `FocusHandle`과 OS 전경 창은 별개다. 게임 전경 입력은 설계의 OS 훅 경로로 받는다.

## 4. 작업별 레시피

### 4.1 창과 루트 뷰 추가

- **언제:** 첫 앱 창이나 새 패널을 만들 때.
- **실제 코드:** [hello_world.rs][hello]의 `run_example` → `open_window` → `cx.new` → `HelloWorld::render`. 닫기 정책은 [on_window_close_quit.rs][close-example]의 `on_window_closed`와 `remove_window`.
- **변경 주의:** 예제의 `cx.activate(true)` 및 포커스 설정은 비활성 오버레이에 복사하지 않는다. 트레이가 남아야 하는 앱에서 “마지막 창 닫힘 = 앱 종료”도 자동 채택하지 않는다. `open_window`는 반환 전에 첫 draw를 수행하므로, 반환 후 HWND 처리를 “첫 렌더 이전”이라고 설명하면 틀린다. 첫 **표시** 전 처리가 설계 목표다.
- **검증 방법:** 창 생성 오류·닫힌 핸들 갱신·트레이 종료를 확인한다. 오버레이는 4.2의 전경 검증까지 필요하다. `overlay_check`는 메모장 대상으로 실행했고 점검 3·4·6·7과 DPI(`PASS dpi per-monitor-v2`)가 통과했다. 게임(4K/150%) 위 P0-1은 아직 대기 중이며, Windows 10에서는 실행해 보지 않았다.

### 4.2 게임을 활성 상태로 유지하는 오버레이

- **언제:** `overlay.rs`와 `platform::window`를 구현하거나 창 옵션을 변경할 때.
- **실제 코드:** [WindowOptions][platform-api], [Windows 생성·활성화][windows-window], [Windows 메시지 처리][windows-events]. 외부 비교는 Oracle [build_window_options / ensure_overlay / sync_window][oracle-app]와 [Win32Overlay][oracle-win32].
- **변경 주의:** 설계 옵션은 `PopUp`, `focus: false`, `show: false`, `titlebar: None`, 이동/크기 조절 끔, 투명 배경이다. 그러나 `PopUp`은 Windows에서 topmost/toolwindow 스타일을 고를 뿐 **클릭 통과나 비활성화를 완성하지 않는다**. 투명 배경도 입력 투과와 다르다. `focus/show`는 생성 옵션이고 업스트림 `WM_MOUSEACTIVATE` 처리는 `MA_ACTIVATE`다. 별도의 Win32 정책이 필요하다.
- **변경 주의:** `Window::activate_window`가 도달하는 Windows `activate`에는 합성 `VK_MENU` 누름/뗌이 있다. v1에서 활성화 API를 호출하지 않는다. 게임이 이를 실제 수신하는지는 실행 검증 대상이다. HWND는 `HasWindowHandle`의 Win32 variant에서 얻고, 파괴 뒤 지연 작업이 오래된 핸들을 쓰지 않도록 수명 경계를 둔다. 동기 Win32 메시지를 유발하는 배치·표시를 render/update 안에서 바로 수행하지 않는 Oracle 패턴은 참고이지 안전성 보증이 아니다.
- **검증 방법:** 설계 §10.4/§11에 따라 클릭 20회 후에도 게임 전경 유지, 식별 표시 없는 주입 Alt 0개, 표시/숨김을 1초 간격으로 10분 반복해 재진입 panic 없음, 150%에서 물리 `GetWindowRect`와 계획 좌표 일치를 확인한다. 클릭 통과·상호작용 모드를 각각 확인한다. 자세한 성능 조건은 §6.

### 4.3 상태 변경을 화면에 반영

- **언제:** 진행 단계, 슬롯, 로그 결과를 표시할 때.
- **실제 코드:** [ownership_post.rs][ownership-example]의 Counter update/notify, [소유권 설명][ownership]. 계획 연결점은 `session.rs`와 `guide_panel.rs`다.
- **변경 주의:** 하나의 입력을 하나의 상태 전이로 적용하고 그 뒤 그리기 알림을 합친다. `notify`가 상태를 바꾸거나 입력을 저장해 주지 않는다. 다른 화면에서 참조할 상태는 Entity 수명과 구독을 명확히 한다. render마다 새 Entity를 만들어 기존 상태를 잃지 않는다.
- **검증 방법:** 게임이 전경이고 충분한 이동 대상이 남은 상태에서 로그 입력을 멈춘다. F4를 빠르게 50번 누르고 이벤트 로그의 실제 누름 수와 진행 이동 수가 같은지, 강제 다시 그리기 켬/끔 모두에서 확인한다. `notify` 50회가 실제 50프레임을 뜻한다고 검사하지 않는다. 화면 숨김/다시 표시 때도 최신 상태인지 확인한다.

### 4.4 한국어 패널 배치와 스크롤

- **언제:** 문장·힌트·아이콘·버튼, 검색 목록의 배치를 변경할 때.
- **실제 코드:** [HelloWorld::render][hello]의 `div`/flex/스타일 조합, [grid_layout.rs][grid]의 `container_query`, [scrollable.rs][scroll], [uniform_list.rs 예제][uniform-example]와 [가변 높이 list][list].
- **변경 주의:** `.id(...)`로 상태 있는 요소를 식별한다. ID는 가장 가까운 ID 조상 아래에서 유일해야 한다. 정렬/필터 가능한 행에는 안정적인 도메인 ID를 권한다. 인덱스만 쓰면 항목 교체 시 상태가 다른 항목에 붙을 위험이 있다. 스크롤 영역의 높이를 제한한다. `uniform_list`는 균일 높이 가정이므로 줄바꿈으로 높이가 달라지는 한국어 행에 그대로 쓰지 않는다. `list`의 `ListState`는 유지하고 화면 밖 높이가 바뀌면 `splice`/`reset` 계약을 확인한다.
- **검증 방법:** 긴 한국어 문장, 작은 창, 빈 목록, 목록 끝, 항목 삽입/필터 후 선택·스크롤 유지, 100%/150% 및 모니터 이동을 확인한다. `container_query` 자식은 컨테이너 자체의 크기를 결정하지 않는다는 제약도 확인한다. 설계의 물리 좌표와 GPUI 논리 픽셀을 혼용하지 않는다.

### 4.5 클릭, 액션, 단축키 연결

- **언제:** 앱 내부 조작이나 향후 포커스 가능한 화면의 키 동작을 추가할 때.
- **실제 코드:** [input.rs][input-example]의 `actions!`, `cx.bind_keys`, `KeyBinding::new`, `key_context`, `track_focus`, `on_action(cx.listener(...))`; 실제 API는 [binding.rs][binding], [context.rs][context], [div.rs][div].
- **변경 주의:** `cx.listener`는 `&mut Self`를 받는 뷰 핸들러를 요소 콜백에 연결한다. 키 바인딩 predicate와 요소의 key context를 맞춘다. `KeyBinding::new`는 잘못된 문자열에 panic하므로 사용자 설정 문자열을 검증 없이 넘기지 않는다. 일반 이벤트는 기본 전파되고 `stop_propagation`으로 멈추지만, 액션 bubble은 기본 중단되며 `propagate`로 이어진다. 두 규칙을 섞지 않는다.
- **변경 주의:** 가이드 `<`/`>` 버튼은 설계상 누름/뗌을 판정 상태 기계에 보내야 한다. 단순 `on_click`으로 장/단 누름 의미를 대체하지 않는다. 비활성 오버레이의 F3/F4는 GPUI 키맵으로 구현하지 않는다.
- **검증 방법:** 올바른 포커스/context에서만 액션이 발동하는지, 부모·자식 중복 처리와 단축키 충돌이 없는지 확인한다. 게임 전경의 누름/뗌·길게 누름은 별도 훅 검증으로 확인한다.

### 4.6 포커스와 향후 텍스트 입력

- **언제:** 앱 내부 포커스를 조정하거나 Phase 6 편집기를 검토할 때. **v1에는 글자 입력 칸이 없다.**
- **실제 코드:** [tab_stop.rs][tab-example]의 `FocusHandle`, `tab_stop`, `track_focus`, `focus_next`/`focus_prev`; [input.rs 예제][input-example]의 `EntityInputHandler`와 [입력 계약][input-api].
- **변경 주의:** 장수 FocusHandle을 뷰가 보관한다. 단순 keydown 문자 연결은 IME 구현이 아니다. 선택·조합 범위의 UTF-16과 Rust 문자열의 UTF-8 인덱스를 구분하고 조합 교체·해제·후보창 좌표를 처리한다. 예제는 paint 단계에서 `ElementInputHandler`를 `window.handle_input`에 등록한다. 일반 입력 예제의 창 활성화는 v1에 적용하지 않는다.
- **검증 방법:** 편집기 도입 시 별도 포커스 정책을 정하고 실제 Windows 한국어 IME에서 초성·중성·종성 조합, 확정/취소, 선택·삭제, 포커스 전환, 후보창 위치를 확인한다. 한글 글꼴 표시나 인터페이스 존재만으로 한국어 입력 지원을 판정하지 않는다.

### 4.7 비동기 결과와 외부 작업자 이벤트 반영

- **언제:** 파일/네트워크/캡처 결과를 UI에 전달할 때.
- **실제 코드:** Oracle [ReportView::send / answered][oracle-report]는 `cx.spawn(async move |view, cx| ...)` 안에서 background 작업을 await하고 foreground의 `view.update(...)`로 결과를 반영한다. [updates.rs][oracle-updates]의 `Following`은 작업 핸들을 필드로 보유한다. 채널 수신 비교는 [xp_overlay.rs][oracle-xp].
- **변경 주의:** `cx.spawn`만으로 무거운 동기 작업이 백그라운드가 되지 않는다. UI 대여를 await 경계로 운반하지 않고 작업자에는 필요한 소유 데이터만 전달한다. 종료 시 작업 핸들, 생산자, 송신자, 수신 루프를 누가 끝낼지 정한다. weak 확인을 이벤트 수신 후에만 하면 이벤트 없는 대기는 남을 수 있다. `detach`와 `.ok()`를 오류·종료 정책으로 무조건 복사하지 않는다. 취소가 이미 수행된 외부 부작용까지 되돌리지는 않는다.
- **변경 주의:** unbounded 채널은 Oracle의 선택이지 프로젝트 권장값이 아니다. 역압·메모리·훅의 블로킹 금지·입력 손실 요구로 결정한다. 최신 상태 갱신과 횟수 보존 입력을 구분한다. 이전 요청이 늦게 끝나 최신 선택을 덮는 경우도 다룬다.
- **검증 방법:** 빠른 연속 요청, 실패, 창 닫힘, 작업자 종료, 이벤트 없는 종료를 확인한다. 수신 backlog에서 입력 횟수가 보존되고 UI가 멈추지 않는지 검사한다. 작업 완료 후 살아 있는 화면에만 결과가 적용되는지 확인한다.

### 4.8 관찰과 구독의 유지·해제

- **언제:** 자식 이벤트를 부모가 받거나 공유 상태 변경을 여러 뷰가 볼 때.
- **실제 코드:** [Zed Workspace][workspace]의 `_subscriptions`와 `cx.on_release`, [ownership 문서][ownership]의 observe/subscribe 비교. 공식 [Subscription][subscription]은 drop 시 해제한다.
- **변경 주의:** 취소할 구독은 구조체에 저장하고 종료 시 drop한다. render마다 같은 구독을 추가하지 않는다. `on_release` 콜백에 해제 대상의 강한 Entity를 캡처하면 마지막 참조가 사라지지 않아 정리를 막을 위험이 있다. weak를 사용하고, 핸들을 즉시 버려 정리 콜백이 취소되는 반대 실수도 피한다. `detach`는 의도한 수명인 경우에만 쓴다.
- **검증 방법:** 화면을 반복 생성/해제한 뒤 이벤트 한 번에 핸들러가 한 번만 호출되는지, 종료 후 호출이 멈추고 자원이 해제되는지 확인한다. 상태 알림과 형식 있는 이벤트가 각각 필요한 소비자에 도달하는지도 확인한다.

### 4.9 재사용 컴포넌트 만들기

- **언제:** 반복되는 행·버튼 모양·스크롤 영역을 공유할 때.
- **실제 코드:** [data_table.rs][table-example]의 `TableRow`와 `RenderOnce`, 외부 Oracle [ScrollArea][oracle-scroll]. Zed의 [Button][zed-button]은 별도 `ui` 크레이트의 예다.
- **변경 주의:** 표시 조합은 기존 요소와 `RenderOnce`/`IntoElement`를 먼저 검토하고, 지속 상태는 Entity 또는 명시적인 keyed state 소유자를 둔다. 프로젝트의 `theme.rs`/`icons.rs`는 §2의 공통 테마·아이콘 구현이며 컴포넌트 라이브러리는 아니다. `gpui::Button`이 제공된다고 쓰거나 Zed UI 의존성을 암묵적으로 도입하지 않는다.
- **검증 방법:** 재렌더·목록 재배치·화면 재진입 후 상태와 콜백이 올바른 항목에 연결되는지 확인한다. 라벨·키보드 조작·접근성은 외형 복사만으로 확보되지 않으므로 필요한 동작을 별도로 확인한다.

### 4.10 멈춘 캡처 이미지와 물리 픽셀 선택

- **언제:** 보정 화면의 이미지 표시·선택 영역·배율 처리를 변경할 때.
- **API 확인:** `img`는 `ImageSource::Render(Arc<RenderImage>)`를 받는다([img.rs:40-46,199-207][img-api]). `RenderImage`의 형식은 **BGRA**이고 전달된 `Frame`의 바이트를 그대로 읽는다([assets.rs:42-75][render-image]). `RgbaImage`라는 컨테이너 이름만 보고 채널을 교환하지 않는다.
- **API 확인:** 이미지 기본 맞춤은 `Contain`이며 `StyledImage::object_fit`으로 바꾼다([img.rs:136-162][img-fit]). `ObjectFit::Fill`은 요소 bounds를 그대로 쓴다([style.rs:44-54][image-bounds]). paint는 요소/이미지 bounds와 원본 데이터를 전달하고([img.rs:490-503][img-paint]), `Window::paint_image`는 원본 크기·바이트와 배율을 반영한 장치 픽셀 경계를 사용한다([window.rs:4879-4916][window-image], [window.rs:3131-3140][snap-bounds]).
- **프로젝트 설계:** 클라이언트 전체 캡처의 물리 픽셀을 원래 위치에 표시하고 선택 좌표도 물리 픽셀로 보관한다(설계 §8). 게임 전경을 가져오지 않는 창 정책은 4.2와 같다.
- **현재 구현(실행 미검증):** `ui/calibrate.rs:107-125,155-224`는 이미지 설정 때만 BGRA `Frame`/`RenderImage`를 만들고, 명시 크기 `물리 크기 / window.scale_factor()`와 `ObjectFit::Fill`로 배치한다. 마우스 위치는 `core::geometry::to_physical`로 바꾼다(`:140-153`). 이 구현의 의도가 1:1 대응이라는 것이지, 실제 게임 화면에서 검증된 모범 사례라는 뜻은 아니다.
- **검증 방법:** [Phase 2B 점검표](ingame-checklist.md#phase-2b-성공-기준-4)에서 100%/150%, 모니터 이동, 원본과 멈춘 화면의 1:1 대응, 색·알파, 역방향·가장자리 끌기, 선택과 저장 PNG 일치, 게임 전경 유지까지 소유자가 확인한다. API 정적 확인이나 순수 자르기 시험으로 대신하지 않는다.

### 4.11 pobb.in 받기와 슬롯별 가져오기 수명

- **언제:** `pobbin.rs`, 슬롯 화면의 가져오기, 요청 취소·재가져오기를 바꿀 때.
- **고정 소스 확인(Zed `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`, 정적 확인):** `App::http_client`/`set_http_client`(`crates/gpui/src/app.rs:1740-1747`), `HttpClient`·`get`(`crates/http_client/src/http_client.rs:123-175`), `AsyncBody::empty`·`from_reader`와 `futures::AsyncRead` 구현(`crates/http_client/src/async_body.rs:32-40,114`), `ReqwestClient::proxy_and_user_agent`(`crates/reqwest_client/src/reqwest_client.rs:66`), `BackgroundExecutor::timer`(`crates/gpui/src/executor.rs:183`). 최신 웹 문서나 crates.io의 같은 이름 크레이트 API로 대체하지 않는다.
- **UA:** 앱 시작에서 `ReqwestClient::proxy_and_user_agent(None, &user_agent)`를 만들고 `cx.set_http_client`로 등록한다. UA는 `http_identity::user_agent(env!("CARGO_PKG_VERSION"))`, 곧 `Exile-GPUI/<버전>`이다. 소유자 결정(2026-11-17)에 따라 연락처 인자·환경 변수는 없다. 이는 MediaWiki·pobb.in 문서가 권하는 연락처 포함 표기와 다른 선택이다. 같은 helper를 `datapack-build wiki`도 쓴다.
- **10초와 본문:** 요청 전송과 본문 읽기를 한 future로 묶어 `executor.timer(10초)`와 `select`로 경주시키고 `AsyncBody`는 `futures::AsyncReadExt`로 2MiB+1바이트까지만 읽는다. `HttpRequestExt::timeout`은 쓰지 않는다. 타이머가 이기면 요청 future를 버린다. `ReqwestClient`는 `send` future가 버려질 때 `abort_handle.abort()`로 요청을 끊는다(`reqwest_client.rs:296-302`). `get(.., follow_redirects = false)`로 다른 호스트로 새지 않는다.
- **수명:** 가져오기 클릭 즉시 `Session::begin_import`가 대상 슬롯·epoch·request를 `ImportToken`으로 고정한다. `ImportJob`은 토큰과 `Task`를 화면 상태에 보관하고 새 가져오기는 같은 슬롯의 이전 작업을 교체한다. 닫기·연결 끊김·확정 편집·종료는 `cancel_import`와 Task 취소를 함께 하며 Alt+Tab 숨김은 취소하지 않는다. 결과는 토큰으로만 `finish_import`에 적용한다. 슬롯 선택만 바뀌었다고 다른 슬롯의 정상 결과를 버리지 않는다.
- **테스트:** 외부 pobb.in 요청 없이 fake `HttpClient`와 GPUI 테스트 dispatcher의 수동 타이머로 재현한다. 이것은 실제 404·네트워크 차단·실제 지연 서버가 아니며 그 확인은 게임 안 점검표 Phase 4의 [미검증] 항목이다.

## 5. GPUI와 컴포넌트 라이브러리의 경계

**확인:** GPUI는 상태·입력·레이아웃·그리기 기반이다. Zed의 [crates/ui manifest][zed-ui-manifest]는 `theme`, `icons`, `component` 등의 내부 의존성과 `GPL-3.0-or-later`를 명시한다. GPUI 자체의 `Apache-2.0`과 다르다. Zed Button을 참고하는 것과 그 코드를 가져오는 것은 다르며, 후자는 의존성·라이선스 검토가 필요하다.

별도 Longbridge `gpui-component`의 [비교 스냅샷][component-manifest] 및 [workspace manifest][component-workspace]는 `b92bb66d148fca10e15d1e3fb77d565ac4d306ec` 기준이다. 이는 프로젝트 채택 버전이 아니다. 해당 `0.9.0` 패키지의 manifest 라이선스는 `Apache-2.0`이며, 실제 채택 시 전체 의존성의 라이선스를 따로 검토한다. `gpui-pre =0.3.11` 계열을 쓰므로 현재 Zed git 의존성과 같은 타입/API라고 가정하지 않는다. 다른 버전의 호환성까지 조사한 결과는 아니다.

**권고:** 현 설계의 소형 UI는 GPUI 요소 조합을 먼저 검토한다. 위젯 라이브러리가 필요하면 해당 버전의 의존 그래프·GPUI source 일치·라이선스·Windows 동작을 확인한 뒤 명시적으로 채택한다. 현재 설계에는 Zed `ui`나 `gpui-component` 채택 근거가 없다.

## 6. 실행과 검증

### 업스트림 예제 실행: 프로젝트 명령과 구분

[공식 examples README][examples-readme]가 제시하는 명령은 **위 SHA의 Zed checkout 루트**에서 `cargo run -p gpui --example hello_world`다. Exile-GPUI 루트에서 실행하는 명령이 아니다. 이 예제는 창을 활성화하므로 게임 위 비활성 오버레이 시험에도 해당하지 않는다. 이 조사에서는 실행하지 않았다.

[Windows 개발 문서][windows-dev]는 MSVC C++ 빌드 도구와 Spectre 라이브러리, Windows SDK, CMake 등을 안내한다. 이는 Zed 전체 개발 전제이며 최소 GPUI 앱에 전부 필수라고 단정하지 않는다. 독립 Build Tools 환경에서는 개발자 셸 설정을 확인한다. [GPUI README][overview]상 Windows의 `gpui_platform`에는 추가 feature가 필요 없으며 Win32/DirectWrite를 사용한다. macOS/Linux용 feature 예제를 무조건 추가하지 않는다.

### 프로젝트 구현 후 확인할 순서

1. `cargo metadata --no-deps --format-version 1`로 workspace와 **package 이름**을 확인한다. 현재 package는 `exile-core`, `exile-platform`, `exile-app`(bin `exile-gpui`), `datapack-build`다. lockfile에서 GPUI 관련 크레이트의 git SHA를 고정 커밋과 대조한다.
2. `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p exile-core`, `cargo test -p datapack-build`, `cargo test -p exile-platform`, `cargo test -p exile-app`, `cargo build -p exile-app --release`를 실행한다(`.github/workflows/ci.yml`의 Windows 작업과 같다). 이 문서는 통과 결과를 기록하지 않는다.
3. `cargo run -p exile-app --example overlay_check -- [--exe <이름>] [--duration-secs <n>]`로 오버레이 점검을, 같은 구간에 `cargo run -p exile-platform --example hook_check -- [--exe <이름>]`을 동시에 실행해 식별 표시 없는 주입 Alt를 기록·판정한다. 두 도구의 통합 구현은 없다. 시각·전경·GPU 성능은 실환경/별도 도구로 확인한다.
4. 변경된 경로의 동작 검증을 수행한다. headless GPUI 테스트가 통과해도 Win32 클릭 통과, 실제 전경, GPU 합성, 한국어 IME가 증명되지는 않는다.

### Windows 수용 조건

**설계 조건, 실행 결과 아님:** §11 P0-1은 4K/150%, 테두리 없는 DX12 카카오 PoE1에서 통과·상호작용·도식 창을 점검한다. 같은 장면에서 오버레이 없음/있음 각각 **60초씩 3회**, PresentMon으로 평균 프레임 시간 증가 **0.5ms 이내**와 PresentMode를 기록한다. 창 동작은 4.2의 반복 클릭·Alt·표시/숨김·좌표 검증을 함께 수행한다. 한국어 문장 깨짐은 실제 화면으로 확인한다.

소스의 Win32 스타일이나 Oracle 저자의 Windows 11/200% 시험 주석은 이 수용 조건을 대신하지 않는다. 기존 GPU/입력 패치를 성능 근거 없이 가져오지 않는다.

## 7. 발견한 불일치와 복사하면 안 되는 부분

아래는 초기 문서 조사에서 발견한 차이다. Phase 3·4의 현재 구현·설계 갱신은 §2 코드 지도에 반영했으며, 아래 나머지 항목은 해당 기능을 고칠 때 대조한다.

- **설계의 package 이름:** 설계의 CI 예시는 `-p exile-gpui`, Phase 0 예시는 `-p exile-app`이다. 실제 package는 `exile-app`이고 `[[bin]] name = "exile-gpui"`는 bin 이름이다. 설계의 `-p exile-gpui` 예시는 쓰지 않는다.
- **설계의 창 반환형:** `open_overlay(...) -> WindowHandle`는 의사 서명이다. 실제 API는 루트 타입 인자가 있는 `WindowHandle<V>`다.
- **자동 검사 범위:** 설계 §10.4의 `overlay_check` 일괄 자동 검사 설명과 파일별 계획이 일치하지 않는다. 주입 Alt는 `hook_check`, PresentMon은 별도 측정이며 한글 시각 판정의 자동 방식도 정의되지 않았다.
- **Oracle 숨김 순서:** 설계는 축소 후 숨김을 기술하지만 [sync_window][oracle-app]는 숨김 후 축소 경로를 가진다. 순서와 재진입을 검증해 선택한다.
- **Oracle의 위험 지점:** [Win32Overlay::wrap][oracle-win32]은 원래 프로시저를 map에 넣은 뒤 교체하며 교체 호출 결과를 확인하지 않는 경로가 있다. 실패 처리·rollback·다른 subclass와의 관계를 검토해야 한다. `Copy` raw HWND를 지연 작업에 넘기는 패턴도 창 파괴/핸들 재사용 안전성을 별도 확인해야 한다. 이를 검증된 모범 코드로 복사하지 않는다.

## 8. 문서를 따라 작업 찾기와 유지보수

대표 작업은 **“가이드 패널의 긴 한국어 문장 배치 변경”**이다. `AGENTS.md` → 이 문서 §2의 코드 지도 → `guide_panel.rs`/`theme.rs` → §4.4 → 업스트림 `HelloWorld::render`와 스크롤 예제 순으로 읽는다. 검증은 긴 문장·좁은 창·150% 배율의 clipping과 §6의 실제 전경 조건으로 이어진다. 두 파일은 현재 구현되어 있지만 게임 안 검증 통과 여부는 [게임 안 점검표](ingame-checklist.md)의 기록과 구분한다.

버전 변경 시 manifest/lockfile과 이 문서의 SHA를 함께 갱신하고, API·예제·Windows 창/메시지 코드 차이를 재검토한다. 기존 링크의 SHA만 기계적으로 바꾸지 않는다. 구현이 생기면 계획 지도를 실제 경로/심볼로 교체하고, 실행한 검사만 환경·명령·결과와 함께 기록한다. 외부 사용례의 위험을 해소하지 않은 채 프로젝트 규칙으로 승격하지 않는다.

### 이번 조사에서 확인한 범위 (2026-11-07)

- 고정 커밋의 공식 소스·예제, Zed 컴포넌트/구독 사용례, Oracle 외부 구현을 정적으로 조사했다. 새 Rust 예제나 제품 코드는 작성하지 않았다.
- (조사 당시 기록) 로컬 `cargo metadata --no-deps --format-version 1`은 manifest 부재로 실패했다. 설치된 기본 컴파일러는 `rustc 1.99.1`; `rustup toolchain list`에는 지정 `1.98.1`이 없었다. 도구 설치나 의존성 변경은 하지 않았다. 이후 Phase 0 workspace가 추가되어 이 서술은 현재 상태가 아니다.
- 문서 검증 도구 설정은 발견되지 않아 일회성 Python 검사로 로컬 링크 5개, reference 정의/사용, 코드 블록 닫힘, 후행 공백을 확인했다. 외부 permalink 45개의 동일 커밋 raw 소스가 모두 HTTP 200으로 조회됐고, 인용한 주요 심볼 24개가 해당 소스에 존재함을 확인했다. 이는 API 실행 검증이 아니다.
- §8의 대표 작업을 (조사 당시) 실제로 따라가 설계의 `theme.rs`/`guide_panel.rs` 계획과 업스트림 Render/스크롤 소스에 도달했다. 기존 설계·브리프 및 `Exile-UI` Git index의 해시는 유지됐다.
- 독립 검토 5개 관점(API, 프로젝트 지도, 안전성, 출처/유지보수, 따라 하기)을 완료했다. 발견한 경미한 누락 3건인 F4 시험 전제, Alt 검사 동시 실행 구간, gpui-component 라이선스 표기를 근거와 대조해 반영했다.
- (조사 당시) 프로젝트 빌드·UI 실행·게임 전경·GPU 성능·한국어 IME는 검증하지 않았다. 이후 Phase 0에서 `overlay_check`를 메모장 대상으로 실행했다(4.1). 게임 전경·GPU 성능·한국어 IME는 여전히 검증하지 않았다. 문서의 향후 검증 절차와 수행 결과를 혼동하지 않는다.

## 근거 링크

아래 링크는 본문의 해당 주장에 연결된다. 로컬 임시 checkout 경로에 의존하지 않도록 커밋 permalink를 사용한다.

[gpui-manifest]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/Cargo.toml
[platform-manifest]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui_platform/Cargo.toml
[toolchain]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/rust-toolchain.toml
[overview]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/README.md
[ownership]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/_ownership_and_data_flow.rs
[hello]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/hello_world.rs
[context]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/app/context.rs
[entity-map]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/app/entity_map.rs
[element]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/element.rs
[div]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/elements/div.rs
[window]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/window.rs
[workspace]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/workspace/src/workspace.rs#L1961-L2131
[platform-entry]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui_platform/src/gpui_platform.rs
[app]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/app.rs
[subscription]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/subscription.rs
[executor]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/executor.rs
[task]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/scheduler/src/executor.rs
[async-context]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/app/async_context.rs
[close-example]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/on_window_close_quit.rs
[platform-api]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/platform.rs
[windows-window]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui_windows/src/window.rs
[windows-events]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui_windows/src/events.rs
[ownership-example]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/ownership_post.rs
[grid]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/grid_layout.rs
[scroll]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/scrollable.rs
[uniform-example]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/uniform_list.rs
[list]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/elements/list.rs
[input-example]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/input.rs
[binding]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/keymap/binding.rs
[tab-example]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/tab_stop.rs
[input-api]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/input.rs
[table-example]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/data_table.rs
[zed-button]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/ui/src/components/button/button.rs
[zed-ui-manifest]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/ui/Cargo.toml
[component-manifest]: https://github.com/longbridge/gpui-kit/blob/b92bb66d148fca10e15d1e3fb77d565ac4d306ec/crates/component/Cargo.toml
[component-workspace]: https://github.com/longbridge/gpui-kit/blob/b92bb66d148fca10e15d1e3fb77d565ac4d306ec/Cargo.toml
[examples-readme]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/examples/README.md
[windows-dev]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/docs/src/development/windows.md
[oracle-manifest]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/Cargo.toml
[oracle-app]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/app.rs
[oracle-win32]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/platform/win32.rs
[oracle-report]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/ui/report_view.rs
[oracle-updates]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/updates.rs
[oracle-xp]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/ui/xp_overlay.rs
[oracle-scroll]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/ui/scrollbar.rs
[img-api]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/elements/img.rs#L40-L46
[render-image]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/assets.rs#L42-L75
[img-fit]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/elements/img.rs#L136-L162
[image-bounds]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/style.rs#L44-L54
[img-paint]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/elements/img.rs#L490-L503
[window-image]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/window.rs#L4879-L4916
[snap-bounds]: https://github.com/zed-industries/zed/blob/b54cc1d0acc8fe3f7581721ee1195516e7581f9d/crates/gpui/src/window.rs#L3131-L3140
