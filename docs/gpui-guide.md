# Exile-GPUI 실전 가이드

## 1. 적용 범위와 근거

이 문서는 Exile-GPUI의 `app`·`platform`에서 창·뷰·입력·비동기 작업을 고칠 때 참고하는 가이드다. 작업 파일은 §2, GPUI 계약은 §3, 권장 패턴과 안티패턴은 §4, 검증 방법과 결과 기록 위치는 §6, 이 문서를 고치는 규칙은 §8에 있다. 기능 규칙(값·문구·조건)은 [설계](designs/exile-gpui.md)에, 판정과 통과 여부는 [게임 안 점검표](ingame-checklist.md)와 `docs/phaseN-results.md`에 있으며 이 문서에 옮겨 적지 않는다.

**읽는 범위:** 아래 "반드시 지킬 규칙"은 GPUI·Win32 창·입력을 건드리는 모든 작업에 적용한다. 그런 작업은 §2에서 해당 행을 찾아 그 행의 레시피와 §3을 읽는다. 문서 전체는 창 정책이나 GPUI 고정 커밋을 바꿀 때 읽는다.

### 반드시 지킬 규칙

1. GPUI는 Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로 판단한다. crates.io의 같은 버전이나 최신 문서로 대체하지 않는다(아래 "근거").
2. [설계](designs/exile-gpui.md)상 게임 중 오버레이는 게임 전경을 가져오지 않는다. `App::activate`·`Window::activate_window`는 [`clippy.toml`](../clippy.toml)이 막는다. 전경 전환 예외는 설정 창 표시(`platform::window::show_settings_window`)와 사용자가 설정 창을 닫을 때(✕·Alt+F4·`toggle_settings`)의 게임 복귀(`platform::window::activate_game_after_settings`)뿐이다. 둘 다 App 대여 밖에서 부르고, 재시작·종료 경로에서는 복귀시키지 않는다. 거부되면 경고를 남기고 전경 전환 성공으로 보지 않는다(§4.2).
3. 오버레이는 숨김·비포커스 `PopUp`으로 열고 처음 보이기 전에 `platform`이 `adopt`한다. 고정 패널은 모두 `adopt`된 뒤 조정자가 HWND를 사용한다. 여러 창의 표시·숨김은 단일 전경 조정 작업에서 `await` 없이 차례로 적용하고, 숨은 고정 패널은 다시 보일 때 배치한다(§4.2, §4.12).
4. `SetWindowPos`·`ShowWindow`처럼 동기 창 메시지를 보낼 수 있는 Win32 호출은 App을 대여하지 않은 메인 스레드 구간에서만 한다. render·update·observer·`defer`·next-frame 콜백·`cx.update` 클로저 안에서는 부르지 않는다(§4.2).
5. 게임이 전경일 때의 키 입력은 OS 훅 경로로 받는다. GPUI 키맵·`track_focus`·`on_key_down`으로 옮기지 않는다. 전경 알림을 못 받으면 훅이 입력·길게 누르기 기한 전에 전경 PID를 확인한다(§4.5).
6. 무거운 동기 작업은 백그라운드나 작업자 스레드에서 하고, 늦게 온 결과는 요청 토큰으로 검사한 뒤 반영한다(§4.7, §4.11).
7. 캡처 이미지를 바꾸거나 비울 때 `drop_image`를 부르고, 창 갱신 중이면 `Some(window)`를 넘긴다(§4.10).
8. Win32 스타일·입력·좌표는 `platform`, GPUI 창과 뷰는 `app`, UI와 무관한 데이터·판정은 `core`에 둔다.
9. 실행하지 않은 빌드·시험·화면·IME·게임 점검은 [미검증]으로 적는다. 정적 소스 확인, 자동 시험, PoE 없는 단독 실측은 게임 증거가 아니다(§6).
10. 설정 창에서 조합 중 입력칸을 바꿀 때는 활성 창 루트의 `on_focus`와 Windows의 IME 갱신을 거친 뒤 대상 칸에 포커스를 준다. 조합 중 IME 좌표 갱신은 현재 배치가 준비된 `paint`에서 요청한다. 선택 드래그는 조합 시작이나 포커스 상실 때 끝낸다(§4.6).

### 근거

- **API 기준:** [Zed 고정 소스][overview] `05c93905c57a70f4177a59281dd096ddcaf4a3fd`. [workspace manifest](../Cargo.toml)와 [잠금 파일](../Cargo.lock)의 `gpui`, `gpui_platform`, `http_client`, `reqwest_client`는 이 커밋을 사용한다. manifest의 버전([`gpui` 0.2.2][gpui-manifest], [`gpui_platform` 0.1.0][platform-manifest])이 같아도 crates.io 소스로 대체하지 않는다. Rust는 [고정 Zed 툴체인][toolchain] 및 [프로젝트 설정](../rust-toolchain.toml)의 `1.100.0`을 따른다.
- **외부 사용례:** Zed 앱과 PoE2 Oracle `25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4`를 참고한다. [Oracle manifest][oracle-manifest]는 이 프로젝트의 현재 고정 커밋이 아닌 이전 커밋 `b54cc1d`에 고정되어 있다. Oracle은 외부 사용례일 뿐, 창 관리 정책이나 PoE1/카카오 동작이 같다는 근거는 아니다.

### 표기

- `API 확인`은 고정 소스의 계약, `외부 사용례`는 다른 앱의 선택, `권장`은 이 프로젝트에 적용할 방법이다. `피할 것`은 이 프로젝트에서 금지했거나 실제로 문제를 일으킨 방법, `경계 구분`은 비슷해 보이는 API의 차이, `검증`은 확인 방법과 그 방법이 다루지 않는 범위다.
- `[미검증]`은 실행하지 않은 빌드·시험·화면·게임 점검이다. `[미확인]`은 소스나 실행으로 사실을 확정하지 못한 것이다(예: 같은 이름 글꼴을 DirectWrite가 어느 쪽으로 고르는지).
- 공식 설명과 고정 예제가 다르면 고정 예제를 따른다. 예를 들어 [공식 소유권 설명][ownership]의 `insert_entity`/`new_entity` 표현보다 고정 예제의 `cx.new(...)`를 따른다.

## 2. 먼저 찾을 코드

### 프로젝트 코드 지도

GPUI·창·입력을 바꿀 때 먼저 열어 볼 현재 구현의 색인이다. **아래 파일은 수정·대조 대상 위치이지, 검증 없이 복제할 모범 사례가 아니다.** 기능 범위와 후속 계획(Phase 5 트리·젬 링크)은 [설계](designs/exile-gpui.md#진행-순서), 사용자 조작은 [README](../README.md)를 따른다. 계획의 경로·시그니처를 현재 구현처럼 인용하지 않는다. 표의 경로는 각 크레이트의 `src/` 기준이다.

| 변경할 작업 | `app` | `platform`·`core` | 레시피 |
| --- | --- | --- | --- |
| 고정 패널의 생성·표시·숨김·재배치 | [`app/mod.rs`](../crates/app/src/app/mod.rs): `run`. [`app/coordinator/mod.rs`](../crates/app/src/app/coordinator/mod.rs): `start`에서 숨김 창 다섯 개를 열고 전경 작업에서 모두 `adopt`한 뒤 조정자를 만든다. [`app/windows.rs`](../crates/app/src/app/windows.rs): `Windows::show_panel`, `panel_visibility`, `panel_rect`. [`overlay.rs`](../crates/app/src/overlay.rs): `OverlayWindow`, `open_hidden_overlay`, `adopt_overlay`, `request_place`, `guide_rect`, `OverlayWindow::close` | [`platform/window.rs`](../crates/platform/src/window.rs): `adopt`, `WindowMode`, `hide`, `place`, `flush_deferred`, `forget` | §4.1–4.2 |
| 아이템 링크 메뉴·획득함 팝업 첫 배치 | [`app/item_menu.rs`](../crates/app/src/app/item_menu.rs): `OpenItemMenu::place`. [`ui/item_menu.rs`](../crates/app/src/ui/item_menu.rs): `ItemMenuWindow`. [`ui/acquire_popup.rs`](../crates/app/src/ui/acquire_popup.rs): `AcquireWindow::place`. `overlay.rs`: `place_overlay_and_measure`. [`app/coordinator/panels.rs`](../crates/app/src/app/coordinator/panels.rs): `Coordinator::sync_panels`에서 표시된 획득함의 훅 영역을 게시한다. | `platform/window.rs`: `place`, `flush_deferred`, `outer_rect`(메시지 없이 실제 물리 사각형을 읽는다) | §4.2, §4.5 |
| 일반 설정 창(활성화·한글 입력·내용 맞춤·재시작) | `overlay.rs`: `open_settings_window`, `settings_rect`(처음은 작업 영역 가로 가운데·세로 1/8, 이후 왼쪽 위를 유지하되 경계 안으로 보정). [`app/settings_door.rs`](../crates/app/src/app/settings_door.rs): `SettingsDoor::open`·`last_section`, `settings_input`, `NativeSettings`(App 대여 밖에서 배치). [`ui/settings_window.rs`](../crates/app/src/ui/settings_window.rs): `SettingsWindow`·`FittedSettings`(prepaint에서 내용 크기 측정), `closes_settings`, `SettingsSection::{General, Client, Hotkeys, ScreenChecks, Guide}`. [`ui/settings_edit.rs`](../crates/app/src/ui/settings_edit.rs): `measure_labels`, `SettingsEdits::probe_path`. [`ui/hotkey_record.rs`](../crates/app/src/ui/hotkey_record.rs): `record_key`(`gpui_key_name`은 `closes_settings`와 공유). [`ui/pending_settings.rs`](../crates/app/src/ui/pending_settings.rs): `PendingSettings`. [`restart.rs`](../crates/app/src/restart.rs): `spawn`, `spawn_without_settings`, `take_from_env`. `UiSettings::submit_apply`가 저장·재시작을 수행하고 `ApplyResult::RestartStarted`를 조정 작업에 보낸다. `Coordinator::graceful_quit`은 `UiSettings::begin_quit`으로 재시작을 막고 `drain_saves`로 두 저장을 기다린다. | `platform/window.rs`: `show_settings_window`, `activate_game_after_settings`, `settings_work_area`, `settings_frame`(Win32 바깥·안쪽 크기 차이). [`platform/fonts.rs`](../crates/platform/src/fonts.rs): `family_installed`. [`platform/process.rs`](../crates/platform/src/process.rs): `wait_process_exit` | §3, §4.2, §4.6–4.7 |
| 설정 창의 글자 버튼·hover·한 줄 입력 | [`ui/theme.rs`](../crates/app/src/ui/theme.rs): 바깥 테두리에 `panel_frame`, 설정 창 전용 글자 버튼에 `settings_button`·`settings_hover`. [`ui/fonts.rs`](../crates/app/src/ui/fonts.rs): `resolve_theme`. `ui/text_input.rs`: `TextInput`의 클립보드 편집과 `scroll_x`, `TextElement::paint`의 IME 좌표 갱신과 드래그 리스너 | — | §4.5–4.6 |
| 게임 자동 감지·사용자 경로·데이터 팩 | [`app/mod.rs`](../crates/app/src/app/mod.rs): `startup_game`. [`dirs.rs`](../crates/app/src/dirs.rs): `AppDirs::resolve_home`·`new(home, game)`·`last_game_path`, `migrate_legacy_poe1`. [`app/coordinator/mod.rs`](../crates/app/src/app/coordinator/mod.rs): `attach_game`이 감지 결과를 저장하고 다른 게임이면 `restart::spawn_without_settings`로 다시 시작한다. [`session.rs`](../crates/app/src/session.rs): `Session::game`, `guide_missing`. [`ui/guide_panel.rs`](../crates/app/src/ui/guide_panel.rs): 사용할 PoE2 가이드가 없을 때 안내를 그린다. | [`core/game.rs`](../crates/core/src/game.rs): 게임 종류 `Game`. [`platform/game.rs`](../crates/platform/src/game.rs): 프로세스 구조체 `Game::install_game_guess`. [`core/paths.rs`](../crates/core/src/paths.rs): `game_home`, `datapack_dir`. `core/patch.rs`: `compare(game, …)`. `core/datapack/load.rs`: `DataPack::load(dir, expected_game)`, `LoadError::GameMismatch`. `core/pob`: `Pob.game`, `PobError::GameMismatch` | §4.7, [PoE2 지원 §2](designs/2026-12-01-poe2.md#2-결정) |
| 진행·알림·한국어 레이아웃 | [`session.rs`](../crates/app/src/session.rs): `Session`, `DisplayedStep.area`(표시 페이지의 지역), `guide_warning`(로그 상태·다른 리그 팩 경고). [`ui/mod.rs`](../crates/app/src/ui/mod.rs): `SessionModel`. [`ui/guide_panel.rs`](../crates/app/src/ui/guide_panel.rs), [`ui/debug_panel.rs`](../crates/app/src/ui/debug_panel.rs), 순수 줄 모델 [`ui/debug_sections.rs`](../crates/app/src/ui/debug_sections.rs)(상태 묶음의 `로그`, 진행 묶음의 `페이지 지역` 줄. `경로 밖` 줄은 없다). [`ui/toast.rs`](../crates/app/src/ui/toast.rs): `NoticeWindows`(짧은 알림·선택 알림). [`ui/theme.rs`](../crates/app/src/ui/theme.rs), [`ui/icon_set.rs`](../crates/app/src/ui/icon_set.rs), [`ui/icons.rs`](../crates/app/src/ui/icons.rs)(알림 영역과 실행 파일의 공용 아이콘) | [`core/progress.rs`](../crates/core/src/progress.rs): `Progress::on_area`(다음 페이지·우회·따라잡기). [`core/guide/view.rs`](../crates/core/src/guide/view.rs): `page`, `VisibleStep.page` | §4.3–4.4, §4.8–4.9 |
| 가이드 자동 숨김 | [`app/mod.rs`](../crates/app/src/app/mod.rs): `GuideFadeWatch`. [`app/windows.rs`](../crates/app/src/app/windows.rs): `Windows::guide_placement`. [`app/coordinator/panels.rs`](../crates/app/src/app/coordinator/panels.rs): `Coordinator::sync_panels`의 `fade_visible`·`next_fade_check`. `session.rs`: `guide_page_generation`, `in_town`. `ui/settings_window.rs`의 `가이드` 항목 | [`core/guide_fade.rs`](../crates/core/src/guide_fade.rs): `GuideFade`. [`core/settings.rs`](../crates/core/src/settings.rs): `save_ui`. [`platform/mouse_pos.rs`](../crates/platform/src/mouse_pos.rs): `cursor_physical` | §4.12 |
| 그림 힌트·지역 배치 그림·미궁 배치 오버레이 창 | [`app/coordinator/overlays.rs`](../crates/app/src/app/coordinator/overlays.rs): `GuideHint`, `Coordinator::sync_guide_hint`가 요청·페이지·지역·전경 세대를 확인하고 지역 배치 그림(`[ui] zone_layouts`, `Session::in_town`)과 가이드 그림 힌트를 각각 별도 창으로 연다. PoE1에서 `[ui] lab_layout`이 켜져 있고 현재 지역이 미궁이면 같은 길게 누름이 `HintStage::Lab`으로 가서 둘 대신 `LabWindow`를 열고, 지역이 바뀌어도 미궁 안이면 키를 뗄 때까지 둔다. `app/mod.rs`: `MenuInput::GuideHintLoaded`·`LabLoaded`·`LabImport`·`LabAction`. [`ui/guide_hint.rs`](../crates/app/src/ui/guide_hint.rs): `GuideHintPictures::load`·`LoadedHints::load`는 백그라운드에서 JPEG를 읽고, `GuideHintWindow`는 `overlay.rs`의 `guide_hint_rect`(가이드 HWND 옆)나 `layout_column_rect`(게임 창 왼쪽 세로 한 줄, `LayoutPlan`)로 배치한다. [`ui/lab.rs`](../crates/app/src/ui/lab.rs): `LabWindow`(`WindowMode::Interactive`, 게임 클라이언트 하단 중앙)·`Snapshot`, 닫을 때와 그림을 바꿀 때 `drop_image`. [`app/coordinator/lab.rs`](../crates/app/src/app/coordinator/lab.rs): `LabState`(추적·저장 자료 수명), `sync_lab`, `start_lab_import`. [`app/lab_import.rs`](../crates/app/src/app/lab_import.rs): `LabFiles`(`<game_home>/lab/`), `ImportJob`(백그라운드 클립보드 감시와 HTTP). `session.rs`: `displayed_hint` | [`core/layouts.rs`](../crates/core/src/layouts.rs): `parse_file_name`, `zone_pictures`, `LayoutPicture`. [`core/lab.rs`](../crates/core/src/lab.rs): `Compass`, `Tracker`, `availability`, `layout_size`, `layout_crop`. [`core/guide/view.rs`](../crates/core/src/guide/view.rs): `first_picture_hint`. [`core/input/bindings.rs`](../crates/core/src/input/bindings.rs): `BindingKind::HoldTap`. [`platform/hook/dispatch.rs`](../crates/platform/src/hook/dispatch.rs): `GUIDE_HINT_HOLD_MS`. [`platform/clipboard.rs`](../crates/platform/src/clipboard.rs): `read_image`, `sequence`. `platform/window.rs`: `WindowMode::Passive`·`Interactive`, `monitor_rect`, `outer_rect`. 팩 쪽은 `datapack-build/src/layouts.rs`(내려받기·캐시)와 `pack.rs`의 `copy_layouts` | §4.2, §4.5, §4.7 |
| 가이드의 작은 글씨·타이머 표시 | [`ui/guide_panel.rs`](../crates/app/src/ui/guide_panel.rs): 본문 글머리·`sub` 들여쓰기, `Session::campaign_timer_display`. `ui/theme.rs`: `rich_line`, `SpanKind::Hint` 색. `ui/settings_window.rs`: `toggle_campaign_timer`. `app/coordinator/mod.rs`: `poll_campaign_timer`, `enqueue_campaign_runs`; `app/pumps.rs`: `sample_campaign_timer`. [`save_queue.rs`](../crates/app/src/save_queue.rs): `SaveQueue::append_csv` | [`core/timer.rs`](../crates/core/src/timer.rs): `CampaignTimer`, `CampaignClock`, `TimerStatus`. `core/state/slot.rs`: `SlotState::campaign_timer`. [`platform/keys.rs`](../crates/platform/src/keys.rs): `last_input_age` | §4.4, §4.7, §4.11 |
| 게임 전경의 키·검색·붙여넣기·채팅 매크로·네 창 토글·획득함 숫자·트리 입력·ESC 판정 | [`app/pumps.rs`](../crates/app/src/app/pumps.rs): `hook_pump`, `hook_record_pump`, `HookFeedback`. [`app/coordinator/mod.rs`](../crates/app/src/app/coordinator/mod.rs): `Coordinator::poll_attachment`(훅 종료 시 분리·재연결, 넘침 확인). [`app/mod.rs`](../crates/app/src/app/mod.rs): `RuntimeAppState::next_menu_input`. [`app/coordinator/menu.rs`](../crates/app/src/app/coordinator/menu.rs): `Coordinator::handle_chat_macro`. [`app/settings_door.rs`](../crates/app/src/app/settings_door.rs): `settings_input`. [`omni.rs`](../crates/app/src/omni.rs): `MenuState`, `Purchase`. [`ui/search_menu.rs`](../crates/app/src/ui/search_menu.rs), [`ui/acquire_popup.rs`](../crates/app/src/ui/acquire_popup.rs), [`paste.rs`](../crates/app/src/paste.rs): `PasteWorker` | [`core/input/bindings.rs`](../crates/core/src/input/bindings.rs): `build_tables`의 트리 대응표·채팅 매크로 단축키. [`core/input/machine.rs`](../crates/core/src/input/machine.rs): `ActionPhase::Pending`. [`platform/hook/dispatch.rs`](../crates/platform/src/hook/dispatch.rs): `Dispatcher::on_key`(첫 누름의 큐 입장 판정과 omni 누름 알림), `Dispatcher::widget_escape`, `Dispatcher::seed_held_keys`, `EventRetry`(전경·종료 재전송), `ESC_SCAN`, `HookEvent::EscapeLongPress`·`DismissEscapeMenu`. [`platform/hook/thread.rs`](../crates/platform/src/hook/thread.rs): `HookInbox`(동작·디버그 기록 분리), `HookCleanup`, `HookHandle::set_mode`, `replay_key_taps`, `WM_REPLAY_KEY_TAPS`. [`platform/send.rs`](../crates/platform/src/send.rs): `replay_key_tap`. [`platform/hook/controls.rs`](../crates/platform/src/hook/controls.rs): `MenuWatch`, `Controls::escape_menu`. [`platform/hook/mode.rs`](../crates/platform/src/hook/mode.rs): `ModeEnded`. [`platform/hook/wheel.rs`](../crates/platform/src/hook/wheel.rs): `TreeMouse`, `MouseEvent::Button`, `MouseEvent::TreeWheel`, `TreeWheel` | §4.5, §4.7 |
| 아이템 링크·채팅 매크로 메뉴 닫기·선택 | [`app/item_menu.rs`](../crates/app/src/app/item_menu.rs): `OpenItemMenu::{open_links, open_commands}`, `sync_item_menu_placement`, `take_dismissed_item_menu`. [`ui/item_menu.rs`](../crates/app/src/ui/item_menu.rs): `ItemMenuWindow`. `omni.rs`: `Decision::ItemMenu`. 숨긴 채 마우스 훅 준비를 확인하고 배치한 뒤, `outer_rect`로 읽은 실제 물리 사각형이 요청과 같을 때만 관찰을 켜고 표시한다. 배치가 실패하거나 다르면 숨긴 채 닫는다. 표시 뒤 물리 사각형이 바뀌면 옮기지 않고 닫는다. | [`platform/instance.rs`](../crates/platform/src/instance.rs): `open_url`(App 대여 밖). `platform/hook/dispatch.rs`: `HookEvent::DismissItemMenu`. `platform/hook/thread.rs`: `HookHandle::prepare_item_menu`·`activate_item_menu`·`clear_item_menu`(바깥 왼쪽 클릭과 수정키 없는 `Esc`를 가로채지 않고 알림). `platform/hook/controls.rs`: `ItemMenuWatch`를 일반화한 `MenuWatch` | §4.2, §4.5 |
| ESC 메뉴 배치·명령·닫기 | [`app/menu_widget.rs`](../crates/app/src/app/menu_widget.rs): `OpenMenuWidget`. [`ui/menu_widget.rs`](../crates/app/src/ui/menu_widget.rs): `MenuWidget`·`WidgetCommand::{ToggleTimer, ResetTimer}` 등. `app/mod.rs`: `MenuInput::MenuWidgetPicked`. [`app/coordinator/menu.rs`](../crates/app/src/app/coordinator/menu.rs): `handle_widget_command`가 타이머 시작·정지·초기화를 `Session`에 넘긴다. [`app/coordinator/overlays.rs`](../crates/app/src/app/coordinator/overlays.rs): `TransientOverlays::menu_widget` | `platform/hook/thread.rs`: `HookHandle::prepare_escape_menu`·`escape_menu_mouse_prepared`·`activate_escape_menu`·`clear_escape_menu`. `platform/window.rs`: `monitor_rect` | §4.2, §4.5 |
| omni 복사·화면 감지·누름 판정 합류 | [`app/pumps.rs`](../crates/app/src/app/pumps.rs): `hook_pump`. [`app/coordinator/menu.rs`](../crates/app/src/app/coordinator/menu.rs)의 `Coordinator::handle_omni_input`이 첫 누름에 커서 좌표를 읽어 [`app/mod.rs`](../crates/app/src/app/mod.rs)의 `route_omni_press` → [`omni.rs`](../crates/app/src/omni.rs)의 `MenuState::begin_omni`로 넘긴다. `omni.rs`: `OmniJoin`, `decide_by`, `hold_after`. 요청 번호·전경 세대를 대조하고 화면 결과는 확정할 때 현재 맥락을 확인한다. [`capture_worker.rs`](../crates/app/src/capture_worker.rs): `CaptureJob::Detect`. | [`platform/hook/dispatch.rs`](../crates/platform/src/hook/dispatch.rs): `HookEvent::Action { action, at }`의 훅 시각. [`core/item_text.rs`](../crates/core/src/item_text.rs): `parse`. [`core/gem_links.rs`](../crates/core/src/gem_links.rs): `links_for` | §4.5, §4.7 |
| 검색·아이템 링크 메뉴 크기 | `ui/search_menu.rs`: `menu_width`, `window_height`. `ui/item_menu.rs`: `ItemMenuWindow::width`. `app/windows.rs`: `menu_rect_at`, `cursor_menu_rect` | — | §4.2, §4.4 |
| 붙여넣기 휠 세션 | `app/coordinator/menu.rs`가 `omni.rs`의 `PasteState::step_for_epoch`로 휠 입력을 전달한다. | `platform/hook/mode.rs`가 관측한 모드 토큰의 세대를 `platform/hook/wheel.rs`의 `MouseEvent::Wheel`에 싣는다. | §4.5 |
| 젬 링크 창 | [`omni.rs`](../crates/app/src/omni.rs): `Decision::Gem`과 `gem_link_groups`가 `LinkTarget`으로 젬 ID 또는 미가공 젬 종류를 넘긴다. [`ui/gem_links.rs`](../crates/app/src/ui/gem_links.rs): `GemLinksView`, `GemLinksWindow`; `open`과 `place`가 같은 글꼴 크기와 첫 누름 좌표로 `overlay.rs`의 `gem_links_rect`를 호출한다. `open_hidden_overlay`로 열고 전경 조정 작업이 배치·표시·제거한다. | [`core/gem_links.rs`](../crates/core/src/gem_links.rs): `LinkTarget::{Cut, Uncut}`, `links_for`가 대상 젬이 든 활성 그룹을 고르고 `LinkGem::target`으로 강조를 전달한다. `platform/window.rs`: `WindowMode::Passive` | §4.1–4.2, §4.4 |
| PoE2 젬 세공 패널 | [`omni.rs`](../crates/app/src/omni.rs): `Decision::GemCut` → `MenuEffect::GemCut`. [`app/coordinator/menu.rs`](../crates/app/src/app/coordinator/menu.rs): 패널 열기, `MenuInput::GemCutSearch`, 전경 세대와 창 ID 확인. [`ui/gem_cut.rs`](../crates/app/src/ui/gem_cut.rs): `GemCutView`, `GemCutWindow`. `overlay.rs`: `gem_cut_rect`. `paste.rs`: `PasteWorker`의 공통 검색 붙여넣기 | [`core/gem_cut.rs`](../crates/core/src/gem_cut.rs): `for_set`. `core/item_text.rs`: `GemItem::Uncut(GemKind)`. `core/datapack`: `GemEntry.kind`. `platform/send.rs`: `right_click_at`, 공통 `paste_steps`(Enter 없음). `platform/hook/thread.rs`: `HookHandle::watch_gem_cut`; `HookEvent::GemCutEscape`·`GemCutAlt`. `platform/window.rs`: `WindowMode::Interactive` | §4.2, §4.5, §4.7 |
| 트리 도식·헤더 창(PoE1) | [`ui/tree_view.rs`](../crates/app/src/ui/tree_view.rs): `TreeOverlay`, `TreeScreen`, `Diagram::new`·`Diagram::paint`(숙련 효과 번호와 대체 도식의 바뀐 노드 고리 포함). `TreeWindow`가 도식과 `TreeHeaderView`의 창을 함께 열고 표시·숨김·닫기한다. `overlay.rs`의 `tree_header_rect`가 헤더를 도식과 별도로 배치한다. [`tree_cache.rs`](../crates/app/src/tree_cache.rs): `TreeCache::get_or_load`. 감지 당시 훅 모드 표와 요청·전경 세대를 확인해 표시한다. [`app/coordinator/panels.rs`](../crates/app/src/app/coordinator/panels.rs)에서 실제 훅 모드와 표시를 맞춘다. | `platform/hook/thread.rs`: `mode_ticket`, `enter_tree`. `platform/window.rs`: `WindowMode::Passive`. [`tree/layout.rs`](../crates/core/src/tree/layout.rs): `position`, `edge_geometry`. [`tree/data.rs`](../crates/core/src/tree/data.rs): `TreeData::load(path)`, `Node::mastery_ordinal`. `core/tree`: 데이터·비교·배치, `tree/changes.json` 기준 최신 트리 대체 | §4.2, §4.5, §4.7, §4.13 |
| 트리 도식 위치·배율·투명도 저장 | [`ui/tree_view.rs`](../crates/app/src/ui/tree_view.rs): `TreeWindow::place_final`은 표시 중 최종 배치 시 App 대여 밖에서 `overlay.rs`의 `place_overlay_and_measure`를 호출하고 실측 사각형을 넘긴다. `overlay.rs`: `tree_physical_scale`, `tree_window_size`, `tree_rect_for_size`, `tree_anchor_screen`, `tree_rect_for_anchor`, `tree_drag_rect`. [`app/mod.rs`](../crates/app/src/app/mod.rs): `RuntimeAppState::save_tree_rect`, `save_tree_rect_and_scale`, `save_tree_opacity`. `SaveQueue` | `MouseEvent::Button { button, down, point }`의 물리 좌표로 이동 시작·종료, `MouseEvent::TreeWheel`(Ctrl+휠 배율·Shift+휠 투명도). 중간 배치만 `cursor_physical`로 읽는다. `AppState.window_rects["tree"]`(물리 화면 좌표), `AppState.tree_scale`, `AppState.tree_opacity` | §4.2, §4.5, §4.13, [설계 §9.4](designs/exile-gpui.md#94-위치-계산과-그리기) |
| 게임 Ctrl+C 복사·검색 붙여넣기·채팅 명령·조건부 복원 | [`paste.rs`](../crates/app/src/paste.rs): `PasteWorker::copy`·`submit`(검색)·`submit_chat`·`write`(아이템 링크 레벨 문자열, 전경 검사 없음)는 같은 대기열에서 처리한다. [`app/coordinator/menu.rs`](../crates/app/src/app/coordinator/menu.rs)에서 `PasteOutcome::CopyFailed`는 보존 한도 초과를 알리고, `PasteOutcome::InputBlocked`는 `elevation` 알림으로 게시한다. 입력란이 열린 채 막힌 `PasteOutcome::ChatFailed`는 입력란 확인 알림도 함께 게시한다. | [`platform/send.rs`](../crates/platform/src/send.rs): `copy_steps`, `run_copy`, `paste_steps`(Enter 없음), `chat_steps`, `run`·`run_chat`의 `SendRun`. [`platform/clipboard.rs`](../crates/platform/src/clipboard.rs): `Saved::capture_with_sequence`(복사 가능한 공개 형식을 열거 순서대로 보존), `read_text_with_sequence`, `restore_if_sequence`, `set_private_text_if_sequence`, `restore_if_unchanged`. 복사는 소유 창 검사 후 확보한 번호로 복원하고, 검색과 채팅은 저장 번호로 게시를 확인하고 요청별 게시 번호로 복원한다. | §4.5, §4.7 |
| 가이드·검색 목록 다시 읽기, 사본 알림 | [`watch.rs`](../crates/app/src/watch.rs): 읽기·검사. [`app/pumps.rs`](../crates/app/src/app/pumps.rs)의 `watch_pump`: 가이드 결과는 `MenuInput::GuideReload`로 보내 조정자가 `Session`에 적용하고, 검색 목록은 `MenuInput::SearchReloaded`로 보내 메뉴·붙여넣기 상태를 정리한 뒤 교체한다. `copy_notice_pump`: `MenuInput::CopyNotices` → `NoticeWindows` 선택 알림, 버튼은 `ChoiceClick` → `MenuInput::NoticeChoice` | — | §4.7–4.8 |
| 멈춘 화면의 캡처·선택·저장 | [`app/windows.rs`](../crates/app/src/app/windows.rs): `start_calibration`. [`capture_worker.rs`](../crates/app/src/capture_worker.rs), [`ui/calibrate.rs`](../crates/app/src/ui/calibrate.rs): `CalibrateView::render`의 창 단위 Capture 리스너와 물리 픽셀 최소 선택 크기 `MIN_SELECTION_PX`. [`calibration_store.rs`](../crates/app/src/calibration_store.rs) | [`platform/capture/wgc.rs`](../crates/platform/src/capture/wgc.rs): `WgcCapturer::capture`. [`core/geometry.rs`](../crates/core/src/geometry.rs): 좌표 변환 | §4.10 |
| PoB 가져오기·캐릭터·저장 완료 | [`ui/character_settings.rs`](../crates/app/src/ui/character_settings.rs)(설정 창 `가이드`; `Session::guide_uses_optionals`로 `선택 항목`을 표시하며 PoE2에서는 `gem_column`과 밴딧·도서관을 숨긴다): `DeleteHold::release` → `DeleteRelease::{Confirmed, TooShort, Canceled}`, `CharacterEvent::{ConfirmConditions, ResetProgress, SkillSetsAll, TreesAll}`. [`app/slots.rs`](../crates/app/src/app/slots.rs): `SlotOverlay`(`ImportJob`). [`session.rs`](../crates/app/src/session.rs): `Session::set_conditions`, `reset_progress`, `set_skill_sets_all`·`set_trees_all`. [`ui/guide_select.rs`](../crates/app/src/ui/guide_select.rs), [`pobbin.rs`](../crates/app/src/pobbin.rs), [`slots.rs`](../crates/app/src/slots.rs): `ImportToken`. [`save_queue.rs`](../crates/app/src/save_queue.rs): `SaveTracker` | [`core/guide/conditions.rs`](../crates/core/src/guide/conditions.rs): `Conditions::requires_progress_reset`. [`core/progress.rs`](../crates/core/src/progress.rs): `Progress::relocate_after_filter` | §4.5, §4.7, §4.11 |
| 알림 영역 메뉴·연결 상태 | [`tray.rs`](../crates/app/src/tray.rs): `Tray::sync`가 `CheckMenuItem`의 체크 상태를 맞추고, `Tray::set_connected`가 연결 상태 툴팁을 바꾼다. `app/coordinator/mod.rs`: 트레이·훅 입력과 게임 연결·해제 경로에서 호출한다. | — | §4.5 |
| 실환경 창·훅 진단(역할이 다른 별도 도구) | [`examples/overlay_check.rs`](../crates/app/examples/overlay_check.rs): `overlay.rs`의 `open_overlay` 사용 | [`platform` `examples/hook_check.rs`](../crates/platform/examples/hook_check.rs) | §6 |
| 게임 연결 시 초기 전경과 훅 종료 | [`app/coordinator/mod.rs`](../crates/app/src/app/coordinator/mod.rs)의 `Coordinator::attach_game`, [`app/windows.rs`](../crates/app/src/app/windows.rs)의 `Attached::stop` | [`platform/hook/thread.rs`](../crates/platform/src/hook/thread.rs)의 `HookHandle::initial_foreground`·`request_stop`·`join` | §4.5, §4.7 |

### 삭제한 창과 대체 위치

UI 개편에서 아래를 없앴다. 계획·옛 보고서·Phase 4 기록에 이 이름이 나오면 현재 코드에서는 오른쪽 위치를 본다.

| 없앤 것 | 지금 위치 |
| --- | --- |
| `ui/slot_screen.rs`(`SlotScreen`, 오른쪽 버튼 삭제) | 설정 창 `가이드` 항목의 `character_settings.rs`(`삭제` 버튼 `DeleteHold`), 가이드 선택 창 `guide_select.rs` |
| `ui/regex_menu.rs`(`RegexMenuState`) | `omni.rs`의 `MenuEffect::Purchase`(메뉴 없이 바로 붙여넣기)와 `ui/acquire_popup.rs`(획득함 팝업) |
| `ToastView`와 오른쪽 아래 고정 알림 창 | `ui/toast.rs`의 `NoticeWindows`(알림마다 창 하나) |
| 가이드 `<` `?` `>` 버튼과 버튼용 `KeyMachine`·GPUI 타이머 | 없음. 수동 이동은 F3/F4 훅 경로(`Session::apply_action`)만 남는다 |
| `ui/icons.rs`의 벡터 아이콘 | 글 속 `{@이름}`은 `core/guide/placeholder.rs`에서 해석하고 `ui/theme.rs`의 `rich_line`이 `ui/icon_set.rs`의 팩 PNG(`IconSet`)로 표시한다. `icons.rs`에는 알림 영역과 실행 파일이 공유하는 아이콘만 남는다 |
| `app.json`의 `window_rects` 키 `toast`·`slot`·`regex_menu` | 읽을 때 무시한다. `acquire_popup`을 더했다 |
| `tests/slot_screen.rs` | `tests/ui/character_settings.rs`, `tests/ui/settings_window.rs`, `tests/ui/guide_select.rs`, `tests/ui/acquire_popup.rs`, `tests/ui/notices.rs` |

### 근거를 찾는 업스트림 지도

[hello_world.rs][hello]의 `HelloWorld::render`와 `run_example`은 생성·레이아웃의 최소 출발점이다. [context.rs][context], [entity_map.rs][entity-map]는 상태·콜백, [element.rs][element]는 렌더 계약, [div.rs][div]는 스타일·입력·스크롤, [window.rs][window]는 포커스·창 핸들 계약이다. 복잡한 앱 패턴은 [Zed Workspace][workspace]와 Oracle 예제를 비교하되 전체 앱 구조를 복사하지 않는다.

## 3. 작업에 필요한 핵심 계약

### 앱, 창, 뷰

**API 확인:** `gpui_platform::application().run(...)`으로 앱을 시작하고, `cx.open_window(options, |window, cx| cx.new(...))`에서 `Entity<V>`(`V: Render`)를 창의 루트로 만든다. `Result<WindowHandle<V>>`의 핸들은 창을 살려 두지 않으므로 닫힌 창은 갱신 오류로 처리한다. 타입을 지워야 하는 경계에서만 `AnyWindowHandle`을 검토하며, 그 downcast 경계에서는 루트 타입 불일치도 오류로 처리한다. 근거: [플랫폼 진입점][platform-entry], [App::open_window][app], [WindowHandle][window].

[`Render`][element]는 `&mut self`인 뷰에서 요소 트리를 만든다. `RenderOnce`는 값으로 받은 표시 컴포넌트를 소비한다. 화면을 넘나드는 상태는 뷰나 모델에 두고, 매번 만드는 표시 객체가 다음 프레임에도 상태를 보존한다고 가정하지 않는다. `Element`를 직접 구현할 때의 단계는 §4.9를 따른다.

### 상태와 다시 그리기

**API 확인:** `App`이 데이터를 소유하고 `Entity<T>`는 강한 핸들이다. `entity.read(cx)`로 읽고 `entity.update(cx, |state, cx| ...)`로 바꾼다. `update`에는 자동 `notify`가 없다. 관찰·표시에 영향을 주는 변경에 `cx.notify()`를 호출한다(`write`나 `as_mut`의 자동 통지와 구분). 갱신 중인 Entity를 그 자신의 핸들로 다시 read/update하면 panic할 수 있으므로 콜백의 `&mut T`를 쓴다. 근거: [entity_map.rs][entity-map], [context.rs][context].

`notify` 횟수와 관찰자 호출·프레임 수는 일대일이 아니다. 그리는 중에는 [`Window::refresh()`][window-refresh]가 아무 일도 하지 않고, `notify`의 [창 무효화 경로][draw-invalidation]도 일반 갱신처럼 창을 dirty로 표시하거나 알림 효과를 넣지 않는다. 렌더링 중 이 두 API를 호출했다고 다음 프레임이나 관찰자 호출이 보장되지는 않는다. 상태 전이는 입력·작업 완료 콜백에서 처리하고, 애니메이션처럼 새 프레임이 필요할 때만 [`request_animation_frame`][frame-api]을 검토한다.

**경계 구분:** [`App::defer`][app-defer]는 현재 효과 주기가 끝날 때 실행하지만 `App` 대여는 풀지 않는다. [`on_next_frame`][frame-api]도 콜백에 `&mut Window`와 `&mut App`을 주고, Windows가 화면에 프레임을 표시했다는 보증이 아니다. 이 커밋의 [프레임 처리][frame-order]는 콜백을 실행한 뒤 창이 dirty이거나 강제 렌더 요청이 있을 때 draw한다. 동기 Win32 호출의 경계는 §4.2를 따른다.

### 이벤트, 포커스, 작업의 수명

- **상태와 이벤트:** `observe`/`notify`는 변경 관찰, `subscribe`/`emit`은 `EventEmitter<Evt>`의 형식 있는 이벤트다. 구독 수명과 다중 창 규칙은 §4.8을 따른다.
- **전경과 백그라운드:** `Context::spawn`은 `WeakEntity<T>`와 `&mut AsyncApp`을, `App::spawn`은 `&mut AsyncApp`을 사용하는 클로저를 GPUI 메인 스레드에 예약한다. 이는 Windows의 전경 창을 활성화한다는 뜻이 아니다. `background_executor().spawn(...)`은 별도 실행기이며 future와 결과에 `Send + 'static`이 필요하다. 근거: [context.rs][context], [App][app], [executor.rs][executor].
- **수명:** `Task`를 버리면 취소되고 `detach`하면 작업이 계속된다. `WeakEntity::update`는 Entity가 해제되면 실패할 수 있다. `AsyncApp`도 약한 App 참조를 쓰지만 일부 접근은 종료 뒤 panic할 수 있으므로 weak만으로 종료를 처리하지 않는다. 근거: [Task][task], [entity_map.rs][entity-map], [async_context.rs][async-context].
- **포커스:** GPUI 키맵은 앱 창의 내부 포커스 경로에 적용된다. 앱 전역 `on_action`도 Win32 전역 단축키가 아니다. 비활성 오버레이의 게임 입력은 OS 훅에서 받는다.

### 고정 커밋에서 확인한 Windows·글꼴·입력 사실

정적 소스 확인이며 실행 증거가 아니다. 실행으로 본 것은 따로 표시한다.

- **숨김 창의 첫 그리기:** `App::open_window`는 창을 만든 뒤 반환하기 전에 `window.draw(cx)`를 동기로 한 번 부른다([`app.rs:1690-1695`][open-window-draw], Windows에서 첫 렌더 경합 때문이라는 주석). `show: false`와 무관하므로 숨긴 채 만든 알림·팝업 창도 첫 draw가 생성 직후 실행된다. `TestAppContext::skip_drawing()`을 켠 시험에서도 동기 `draw` 호출은 그대로지만 [`draw_roots`는 건너뛰므로][draw-roots] 그 호출만으로는 배치·그리기가 실행됐다고 볼 수 없다.
- **글꼴 등록과 설치 판정:** `TextSystem::add_fonts`([`text_system.rs:302`][add-fonts])는 글꼴 등록에 성공하면 글꼴 해석 캐시를 비우고 generation을 올린다. 창별 줄 배치 캐시는 [generation 변경을 감지하면][font-layout-generation] 비워진다. `all_font_names`(같은 파일 `:291`)는 등록한 글꼴도 포함하며, Windows에서는 패밀리마다 현재 로캘 이름(없으면 `en-US`)을 하나만 고른다. 갱신 전 개발 PC(한국어 Windows)에서 220개 중 `맑은 고딕`은 있고 `Malgun Gothic`은 없었다(일회성 탐침, 갱신 후 [미검증]). 그래서 설치 판정은 `all_font_names` 또는 `platform::fonts::family_installed`(DirectWrite `FindFamilyName`, 모든 지역화 이름)로 한다. 같은 이름을 설치와 앱 등록 양쪽에 두었을 때 DirectWrite의 선택은 [미확인]이라 한쪽만 둔다.
- **미설치 글꼴 이름:** `TextSystem::resolve_font`는 글꼴을 찾지 못하면 대체 목록을 차례로 시도하고, 성공한 대체 결과는 캐시에 남기며 모두 없을 때만 패닉한다([`text_system.rs:570-630`][resolve-font]). 갱신 전 개발 PC에서는 미설치 이름이 `Segoe UI`로 대체되어 멈추지 않았다(일회성 탐침, 갱신 후 [미검증]). 앱은 미설치 이름을 GPUI에 넘기지 않는다. 그때 한글 표시 모양은 [미검증]이다.
- **입력과 커서:** `EntityInputHandler`([`input.rs`][input-api])와 `Window::handle_input`·`ElementInputHandler`로 IME 조합을 받는다(§4.6). 보정 화면은 `CursorStyle::Crosshair`([`platform.rs:3124`][cursor-crosshair])를 쓴다.
- **창 활성 상태:** `Window::is_window_active`([`window.rs:3369`][window-active])로 읽고 `Window::activate_window`는 금지다(§4.2). `Context::observe_window_activation`([`context.rs:410`][observe-activation])으로 활성 상실을 받는 삭제 홀드 취소는 GPUI 시험 창이 활성화되지 않아 자동 시험 밖이다.
- **마우스 캡처:** 고정 GPUI는 마우스 누름에서 [`SetCapture`][set-capture]를 호출하고 어느 버튼이든 떼면 [`ReleaseCapture`][release-capture]를 호출한다. [`div().on_mouse_move`][hover-mouse-move]는 요소가 hover 상태일 때만 실행된다(정적 확인). 비활성 `WS_EX_NOACTIVATE` 창에서의 창 밖 드래그·휠은 PoE 없이 Win32 단독으로 실측했다(에이전트 실측, Windows `MouseWheelRouting=0x2` 환경). 실게임에서의 동작은 [미검증]이다.

## 4. 작업별 레시피

### 4.1 창과 루트 뷰 추가

- **권장:** [hello_world.rs][hello]의 `open_window` → `cx.new` → `Render`를 창 생성의 출발점으로 삼는다. 비활성 패널은 `open_hidden_overlay`로 열고, App 대여가 끝난 뒤 `adopt_overlay`를 호출한다. 동적 생성·파괴 창의 수명 제약은 §7을 확인한다. `open_window`가 반환하기 전에 첫 draw가 일어나므로([`app.rs:1690-1695`][open-window-draw]) Win32 설정은 “첫 draw 전”이 아니라 **첫 표시 전**에 끝내는 것이 목표다.
- **피할 것:** 예제의 `cx.activate(true)`나 포커스 설정은 옮기지 않는다(`App::activate`와 `Window::activate_window`는 [`clippy.toml`](../clippy.toml)에서 금지한다). [닫기 예제][close-example]의 “마지막 창 닫힘 = 앱 종료”도 트레이가 남는 앱의 정책이 아니다.
- **검증:** 창 생성 오류, 닫힌 핸들의 갱신, 트레이에서 다시 열기와 종료를 구분해 확인한다. 전경·성능 점검 범위와 P0-1 결과는 §6에 있다.

### 4.2 게임을 활성 상태로 유지하는 오버레이

- **권장 — 생성·숨김·재표시 순서를 분리:** 숨김(`show: false`)·비포커스(`focus: false`) `PopUp`으로 열고, `platform`이 비활성 Win32 정책을 적용한 뒤 표시한다. 배치 요청은 대기열에 넣기만 하고, `App` 대여 밖 전경 작업에서 `adopt` → (필요 시 `exclude_from_capture`) → `flush_deferred` → 필요 시 `show` 순으로 적용한다. `flush_deferred`는 그 창만이 아니라 스레드의 대기열 전체를 적용하므로, 여러 창을 연달아 만들면 아직 `adopt`하지 않은 다른 창의 배치가 먼저 적용될 수 있다. 보장되는 것은 각 창이 **처음 보이기 전에** `adopt`된다는 점이다. 스왑체인 메모리 절감을 위해 `1×1`로 축소한 뒤 숨기는 정책에서는, 다시 보일 때 반드시 원래 물리 사각형으로 복원(`place` → `flush_deferred`)한 뒤 보인다. 여러 패널의 표시·숨김은 단일 전경 조정 작업에서 `await` 없이 직렬 적용해 오래된 요청이 최신 전경 상태를 덮지 않게 하고, 알림 창은 편집 화면 위에서 보이도록 마지막에 올린다. 근거: [WindowOptions][platform-api], [GPUI의 Windows 창 생성·활성화][windows-window].
- **권장 — 두 입력 모드를 구분:** `Passive`는 `WS_EX_LAYERED | WS_EX_TRANSPARENT`로 클릭을 아래 창에 넘긴다([Microsoft의 layered window 계약][win-layered]). `Interactive`는 클릭을 받되 `WM_MOUSEACTIVATE`에서 `MA_NOACTIVATE`로 활성화만 막는다. `MA_NOACTIVATEANDEAT`는 클릭도 버린다([Microsoft 메시지 계약][win-mouseactivate]). 두 모드 모두 `WS_EX_NOACTIVATE`를 유지하고 `SW_SHOWNOACTIVATE`·`SWP_NOACTIVATE`로 표시·배치한다.
- **DPI 변경 시 배치 확인:** 고정 GPUI에서 `show: false`로 생성한 창은 `CW_USEDEFAULT` 위치에서 시작한다. 첫 배치 또는 다른 모니터로 이동할 때 DPI가 바뀌면 [`WM_DPICHANGED` 처리][windows-events]가 제안 사각형을 적용한다. `place_overlay_and_measure`는 `place` → `flush_deferred` → `outer_rect`로 확인하고, 요청과 다르면 한 번 더 배치한 뒤 마지막 실측 사각형을 반환한다. 아이템 메뉴와 획득함 팝업은 사각형이 맞고 게임이 전경일 때 표시하며, 훅에 요청 사각형을 넘기는 것은 각 호출부가 맡는다.
- **젬 링크와 알림 창의 첫 배치:** 숨긴 상태에서 물리 사각형이 요청과 다르면 한 번 더 배치한다. 보정 뒤 게임 전경을 다시 확인하고 표시한다. 알림 창은 최초 배치와 보정을 각각 일괄 적용하고, 처음 표시할 때 만료 시계를 시작한다.
- **피할 것 — 옵션을 보증으로 해석:** `PopUp`은 Windows에서 topmost/toolwindow를 고를 뿐이고 투명 배경은 입력 투과가 아니다. [고정 GPUI의 `WM_MOUSEACTIVATE` 처리][windows-events]는 `MA_ACTIVATE`를 반환한다. `Window::activate_window`는 Windows에서 합성 `VK_MENU` 입력까지 보낼 수 있으며, `App::activate`와 함께 [`clippy.toml`](../clippy.toml)로 v1 사용을 차단한다.
- **피할 것 — 대여 중 Win32 재진입:** `SetWindowPos`, `ShowWindow`처럼 동기 창 메시지를 보낼 수 있는 호출은 render/update/observer, `defer`, next-frame 콜백에서 직접 실행하지 않는다. `cx.spawn`으로 옮겨도 그 안의 `cx.update` 클로저에서는 다시 대여 중이다. **App을 대여하지 않은 메인 스레드 구간**에서 실행한다. 프로젝트의 `overlay_check`에서는 `defer` 경로의 resize/move 콜백이 `RefCell already borrowed`로 버려진 바 있다. 고정 커밋 `05c9390`은 모니터가 바뀔 때의 `display_changed` 통지만 실행기로 미룬다([`events.rs:961`][win-set-display]). `WM_MOVE`·`WM_SIZE`의 `moved`·`resize` 콜백은 여전히 메시지 안에서 동기로 꺼내 부르므로([`events.rs:199`][win-moved], [`:271`][win-resize]) 이 규칙은 그대로다.
- **피할 것 — raw HWND를 장수 참조로 사용:** 창 파괴 시 지연 작업과 배치를 취소하거나 해당 창 세대와 대조한다. `forget`은 배치 대기열만 비우며, HWND를 이미 캡처한 작업을 취소하지 않는다. [`IsWindow`][win-iswindow]만으로 핸들 재사용을 구분할 수 없다(현재 `open_overlay`의 한계는 §7 참고). `hide`도 해당 창의 대기 배치를 지운다. 숨은 고정 패널은 다시 표시할 때 배치 요청을 넣는다(§4.12).
- **예외 — 설정 창 표시와 사용자 닫기 뒤 게임 복귀:** 설정 창은 오버레이가 아니다. `open_settings_window`는 작업 표시줄 단추 없는 맨 위 도구 창(`WindowKind::PopUp`: `WS_EX_TOOLWINDOW | WS_EX_TOPMOST`)으로 만들고 `adopt`하지 않는다. 일반 앱 창(`WindowKind::Normal`)은 게임 위에서 열면 작업 표시줄이 나타났다(소유자 보고, 2026-11-26). App 대여 밖에서 `platform::window::show_settings_window`로 보이고 활성화를 시도한다(`SW_RESTORE`/`SW_SHOW` 뒤 `SetForegroundWindow`). 사용자가 닫을 때(✕·Alt+F4·`toggle_settings`)는 연결된 게임을 `platform::window::activate_game_after_settings`로 창 제거 전에 활성화한다. 같은 경계에서 호출하며 재시작·종료에서는 호출하지 않는다. 두 전경 전환 모두 거부되면 경고를 남기고 성공으로 보지 않는다. 합성 Alt나 `AttachThreadInput`으로 우회하지 않으며 [`clippy.toml`](../clippy.toml)의 GPUI 활성화 금지는 그대로다. 활성 설정 창은 훅 대신 `capture_key_down`(CapsLock은 `on_modifiers_changed`)으로 `toggle_settings` 키를 받아 닫는다(`closes_settings`). 실제 게임 전경 전환은 [미검증]이다([선택 점검](ingame-checklist.md#esc-메뉴와-설정-창)).
- **설정 창 측정과 이동:** `FittedSettings`가 prepaint에서 내용의 물리 크기를 게시하고 `NativeSettings`가 App 대여 밖에서 Win32 프레임 크기를 합쳐 배치한다. 항목 전환 뒤에는 현재 왼쪽 위를 기준으로 한다. `open_settings_window`는 `is_movable: true`로 열고, `SettingsWindow` 헤더에서 `✕`를 제외한 제목 영역에 `WindowControlArea::Drag`를 둔다. [고정 `gpui_windows/src/events.rs`][windows-events]의 `WM_NCHITTEST`는 이동 가능한 창의 `Drag` 영역에 `HTCAPTION`을 반환한다(정적 확인). 이동 자체를 강제 보정하거나 위치를 저장하지 않는다. 실제 이동과 작업 표시줄 여부는 [UI/UX 개선 점검표](ingame-checklist.md#uiux-개선)에서 본다.
- **설정 창의 단축키 기록:** 기록 중에는 `closes_settings`를 건너뛰고, 결과와 관계없이 받은 키의 GPUI 전파를 멈춘다. 기록을 끝낸 누름의 자동 반복도 소비해야 `Alt+F4`·`F10` 등이 Windows의 기본 창 닫기·시스템 메뉴 동작으로 이어지지 않는다. `다시 시작해서 적용`은 앱 소유 `UiSettings`가 백그라운드에서 처리한다. 파일 저장과 새 프로세스 시작이 모두 성공하면 `ApplyResult::RestartStarted`가 조정 작업의 정상 종료로 이어진다(§4.7).
- **검증:** 두 모드의 클릭 수신 대상과 게임 전경을 각각 확인한다. 첫 표시 예약 직후 닫기·빠른 재생성·다른 모니터 이동도 점검한다. 반복·주입 Alt·물리 좌표·성능 기준은 §6을 따른다.

### 4.3 상태 변경을 화면에 반영

- **권장:** [Counter 예제][ownership-example]처럼 상태를 갱신한 뒤 화면이 읽는 값이 바뀌면 알린다. 상태 전이는 공유 모델 한 곳에서 적용하고 관찰하는 뷰가 표시한다. 공유 상태를 뷰별로 복제하거나 `render`마다 새 Entity로 만들지 않는다.
- **피할 것:** F3/F4 입력을 마지막 값 하나로 덮어쓰기. 순서가 필요한 입력은 모두 적용한 뒤 알림을 합친다. `notify`가 입력을 보관하지도, 중간 상태를 모두 화면에 표시하지도 않는다.
- **검증:** 게임이 전경이고 이동할 페이지가 충분할 때([G2(b) 점검표](ingame-checklist.md#g2b-빠른-f4-50번과-강제-다시-그리기-비교)) 로그 입력을 멈춘다. F4를 빠르게 50번 눌러 실제 누름 수와 페이지 이동 수가 같은지 `force_redraw` 켬/끔 각각에서 대조한다. 다시 표시한 창의 상태도 확인한다.

### 4.4 한국어 패널 배치와 스크롤

- **권장 — 물리 픽셀 스케일링과 flex 스크롤 제약:** 설계상 UI 크기 토큰은 물리 픽셀로 두고 렌더링 직전 `core::geometry`의 단일 변환 경로(`physical_to_logical`)로 논리 픽셀화한다(캡처 원본의 1:1 대응은 §4.10). flex column 안의 스크롤 영역에는 `.id("scroll").flex_1().min_h_0().overflow_y_scroll()`을, 스크롤에 밀리지 않아야 할 헤더·버튼·행에는 `.flex_shrink_0()`을, 긴 한국어 줄바꿈이 필요한 flex row 자식에는 `.flex_1().min_w_0()`을 둔다.
- **권장 — 목록 크기와 행 높이로 선택:** 짧은 목록은 [일반 스크롤][scroll]로 시작하고 뷰포트 높이를 제한한다. 긴 균일 높이 목록은 [`uniform_list`][uniform-example], 줄바꿈으로 행 높이가 달라지는 긴 목록은 [`list`][list]를 검토한다. `uniform_list`의 콜백은 [측정][uniform-measure]과 [보이는 범위 렌더][uniform-visible]에서 각각 호출될 수 있으므로, 받은 범위만 구성하고 입력 소비나 파일 저장을 하지 않는다.
- 검색·아이템 링크 메뉴의 고정 높이 행은 표시할 라벨의 `\r`·`\n`을 공백으로 바꾼 뒤 `.flex_1().min_w_0().truncate()`를 적용한다. 고정 GPUI는 명시적 [개행에서 줄을 나눈다][text-line-split]. `필요` 배지에는 `.flex_shrink_0()`을 적용한다.
- **권장 — 측정과 위치를 따로 유지:** `ListState`를 뷰에 보관한다. 항목 삽입·교체·삭제에는 [`splice`][list-splice], 같은 항목의 높이 변경에는 [`remeasure_items`][list-measure]를 쓴다. 글꼴 크기처럼 전체 항목에 영향을 주면 `remeasure`를 검토한다. `reset`은 논리 스크롤 위치까지 지우므로 높이 캐시만 갱신할 때 쓰지 않는다.
- **피할 것 — 순번을 항목 정체성으로 사용:** 요소 `.id(...)`는 가장 가까운 ID 조상 아래에서 유일해야 한다. 정렬·필터·삭제 뒤에도 상태가 따라가야 하는 행은 안정적인 도메인 ID를 쓴다. 같은 `Entity<V>`(`V: Render`)를 형제로 두 번 배치하면 [내부 요소 ID가 충돌할 수 있으므로][view-identity] 모델만 공유하고 뷰나 ID 조상은 나눈다.
- **검증:** 긴 한국어 문장·좁은 창·빈 목록·목록 끝·필터 후 선택과 스크롤 위치를 확인한다. 줄바꿈 후보 계산이 [Unicode UAX #14 기반으로 바뀌었으므로][line-breaks], 가이드와 검색 목록에서 한글·영문이 섞이거나 문장 부호가 붙은 줄의 끊김과 잘림을 실제 화면에서 확인한다(갱신 후 [미검증]). [`container_query`][grid]를 쓰면 자식이 컨테이너 크기를 정하지 않는 제약도 확인한다.

### 4.5 클릭, 액션, 단축키 연결

- **권장 — v1 비활성 오버레이는 마우스 이벤트로 연결:** `on_click`, `on_mouse_down`/`on_mouse_up`/`on_mouse_up_out`에 `cx.listener`를 붙여 뷰의 `&mut Self`를 연결한다. 배경으로 마우스 이벤트 전파를 막을 때는 `stop_propagation`을 호출한다. 전경 상실·상태 전이 직후의 stale 클릭은 상태 세대와 전경 상태로 거른다.
- **권장 — 설정 창 전용 글자 버튼과 hover:** 테두리 없는 `theme::settings_button`과 배경만 바꾸는 `theme::settings_hover`(손가락 커서)는 설정 창의 버튼과 클릭 가능한 행에 쓴다. 이미 `.hover`가 있는 요소에 다시 씌우지 않는다(고정 GPUI가 `hover style already set`으로 패닉한다). 공용 `theme::button`·`theme::checkbox`는 바꾸지 않고 `SearchMenu`·`ItemMenuWindow`의 기존 행 hover는 유지한다.
- **피할 것 — `on_hover`를 커서 이탈의 보증으로 해석:** [고정 `div.rs`][div]에서 클릭·드래그 리스너가 있는 요소는 왼쪽 버튼을 누른 채 마우스가 조금만 움직여도, 아직 요소 안에 있는데 `on_hover(false)`가 올 수 있다. GPUI는 `MouseExitEvent`에도 hover를 해제하지만, Windows의 `WM_MOUSELEAVE`는 창의 hover 상태를 갱신할 뿐 그 이벤트를 보내지 않는다([고정 `events.rs`][windows-events]). `HoverListenerMode::InputModalityIndependent`는 키보드 입력 때 hover 판정을 끄는 동작만 없앤다. hover 표시, 누른 채 요소 밖으로 나간 취소(`on_mouse_up_out`), 창 전체 이탈을 서로 다른 조건으로 처리한다.
- **피할 것 — 창을 다시 그리면 hover가 갱신된다고 가정:** 고정 커밋은 버튼을 누르지 않았고 창이 마지막으로 기록한 좌표와 같은 `WM_MOUSEMOVE`를 버린다([`events.rs:372-379`][win-same-move]). 이 좌표는 창마다 하나이고 이탈 때도 지우지 않는다. 그래서 포인터가 멈춘 채 내용이 바뀌거나, 숨겼던 창이 같은 자리에 다시 보이면 실제로 움직이기 전까지 GPUI의 hover 상태가 이전 값으로 남을 수 있다. 표시·숨김이나 내용 교체 뒤 강조가 맞아야 하는 상태는 hover 이벤트에 맡기지 않고 뷰 상태로 정한다. 실제 화면 확인은 [GPUI 갱신 점검표](ingame-checklist.md#gpui-고정-커밋-갱신-점검표) 8번이며 [미검증]이다.
- **권장 — 포커스가 있는 창(향후 편집기 등)의 앱 내부 키 조작:** [입력 예제][input-example]의 `actions!`, `cx.bind_keys`, `key_context`, `track_focus`, `on_action(cx.listener(...))`를 따른다. 액션 bubble은 기본적으로 중단되므로 다음 핸들러에도 보내려면 `propagate`를 호출한다. 근거: [context.rs][context], [div.rs][div].
- **피할 것:** [`KeyBinding::new`][binding]은 키 문자열로 `&'static str`을 받고 잘못된 키 문자열·context predicate에는 panic하므로 사용자 설정 파싱에 쓰지 않는다. 고정 커밋에서는 [`Keystroke::parse`][keystroke-parse]도 `&'static str`만 받으므로(`#65970`) 실행 중 만든 문자열을 넘길 수 없다. 사용자 단축키는 `core::settings::Hotkey`로 해석한다. 짧게/길게 누르기 판정을 `on_click`으로 대체하지 않고, v1 비활성 오버레이(`focus: false`)의 전역 키나 창 조작을 `track_focus`/GPUI 키맵으로 옮기지 않는다.
- **권장 — 게임 전경의 창 토글·획득함 숫자는 훅 경로:** 네 `toggle_*` 키는 기본 대응표(`build_tables`)에 누름 동작으로 들어가 게임 전경에서 훅이 소비한다. 획득함 팝업의 윗줄 숫자 `1`~`9`는 팝업이 보이고 게임이 전경일 때만 `HookHandle::set_acquire_digits`로 훅이 가로챈다(트리 모드의 전직 숫자 `1`~`4`는 트리 대응표가 우선). 이것을 GPUI 키맵·`on_key_down`으로 옮기지 않는다. 팝업 위 휠은 팝업 목록이 스크롤될 때만 훅이 통과시킨다(`set_acquire_rect`). 팝업을 끄는 동안에는 창 밖에서 뗌이 배달되지 않아도 끝나도록 12ms마다 `cursor_physical`·`primary_button_down`(읽기 전용)을 읽는다.
- **권장 — ESC 메뉴 판정과 재생을 분리:** 기본 모드·게임 전경·수정키 없음이며 열린 아이템 링크 메뉴가 없으면 ESC를 소비한다. 250ms에 도달하면 길게이고, 그 전에 떼면 `INPUT_MARK`로 표시한 누름·뗌을 다시 보낸다. 탭 도중 Ctrl·Alt·Shift·Win을 눌렀거나 재생 직전에 수정키가 눌려 있으면 재생하지 않는다. ESC와 그림 힌트 키의 `SendInput`은 훅 콜백 안이 아니라 `WM_REPLAY_KEY_TAPS`로 깨우는 훅 스레드 메시지 루프에서만 실행한다. ESC 메뉴는 `WindowMode::Interactive`로 열고, 열린 동안 마우스 훅이 바깥 클릭을 알린다. 모드별 우선순위와 닫기 동작은 [ESC 메뉴 설계 §2–3](designs/2026-12-01-exile-ui-feel.md#2-esc)를 따른다.
- 붙여넣기 휠 스크롤은 훅이 관측한 세대가 현재 세션의 세대와 같을 때만 적용한다.
- 초기 전경 PID는 전경 알림 훅을 설치한 뒤 읽는다. 전경 알림을 등록하지 못하면 `hook/foreground.rs`의 `refresh_foreground`가 입력과 타이머의 길게 누르기를 판정하기 전에 PID를 읽는다. PID를 얻지 못하면 새 누름과 휠을 통과시키고, 이미 막은 키·트리 버튼의 뗌은 기존 훅 경로에서 정리한다.
- `Coordinator::attach_game`은 훅 설치 직후의 전경값을 `HookHandle::initial_foreground`로 받는다. 동작 큐가 가득 차면 새 누름을 통과시키고 해당 누름의 반복과 뗌도 통과시킨다. 이미 막은 누름의 반복과 뗌은 계속 막는다. `HookHandle::request_stop`은 수동 리셋 이벤트를 신호하고, `join`과 `Drop`은 같은 이벤트로 종료를 요청하고 스레드에 합류한다. `HookCleanup`은 정상 종료와 패닉 모두에서 훅과 타이머를 해제한다. 종료 요청 없이 동작 채널이 닫히면 코디네이터가 현재 연결을 분리해 다시 탐색한다.
- 새 훅을 설치할 때 이미 눌린 키는 첫 뗌까지 통과시킨다. 큐가 가득 차도 모드 종료와 트리 열기 취소를 처리하고, 모드 종료와 드래그 뗌은 전송할 자리가 생기면 다시 보낸다.
- **검증:** 비활성 오버레이는 클릭·길게 누르기·이탈 취소 뒤 게임 전경 유지와 중복·stale 발동 차단을 확인한다. 게임 전경의 전역 키 누름·뗌·길게 누르기는 별도 훅 경로를 점검하고, 향후 포커스 창의 액션은 의도한 context에서만 발동하고 부모·자식에서 중복 적용되지 않는지 본다.

### 4.6 포커스와 텍스트 입력(v1: 설정 창의 한 줄 입력 칸)

**v1의 글자 입력은 일반 설정 창의 한 줄 입력 칸(`ui/text_input.rs`의 `TextInput`) 하나뿐이다.** 게임 중 오버레이에는 입력 칸이 없다. Phase 6의 경로·숫자 칸도 이 입력을 쓰고, 단축키 칸은 `record_key`로 키를 기록한다.

- **API 확인:** [`EntityInputHandler`][input-api]와 예제 [`input.rs`][input-example]를 바탕으로 paint에서 `Window::handle_input`에 `ElementInputHandler`를 등록한다. 글자 키는 입력 처리기(WM_CHAR·IME)에 맡긴다. [입력 계약][input-api]의 UTF-16 선택·조합 범위와 Rust 문자열의 UTF-8 인덱스를 구분해 변환한다.
- **권장:** 오래 유지할 `FocusHandle`을 뷰에 보관한다([탭 이동 예제][tab-example]). 설정 창에서 `일반` 항목을 열면 글꼴 입력 칸에 포커스를 준다. 키 누름은 편집 키(Backspace, Delete, ←, →, Shift 선택, Home, End, Ctrl+A/C/X/V, Enter)만 처리하고 IME 조합 중에는 클립보드 단축키도 IME에 맡긴다. `Enter`는 조합이 끝났을 때만 제출이다. 한 줄 칸은 초기값·교체·붙여넣기에서 제어 문자를 제거한다. [고정 Windows 입력 처리][windows-events]도 `parse_char_message`에서 `WM_CHAR`의 제어 문자를 버리므로 `Ctrl+V`의 키 누름으로 붙여넣은 뒤 문자가 다시 삽입되지 않는다.
- 글꼴 `적용`과 `다시 시작해서 적용`은 항상 `capture_any_mouse_down`에서 누름 시점의 상태를 읽고, 조합 등으로 적용할 수 없으면 전파를 멈춘다. [고정 GPUI][div]가 버블 단계에서 클릭용 누름을 기록하기 전에 차단한다. 조합 중 입력칸을 바꾸면 `SettingsWindow` 루트에 포커스를 주고 활성 창 렌더가 끝날 때 오는 루트 `on_focus`를 기다린다. 루트에 머문 Windows 프레임의 `update_ime_enabled`가 조합을 확정하고 입력 컨텍스트를 해제한 뒤 다음 프레임에서 대상 칸을 포커스한다. 비활성 시험 창은 루트 `on_focus`를 전달하지 않는다.
- 설명이 필요한 설정값은 입력 칸이 아니라 라벨에서 GPUI `.tooltip(...)`로 설명한다(`settings_edit::setting_label`).
- **권장 — 가로 스크롤 좌표를 함께 맞춘다:** `TextInput`은 캐럿이 보이도록 `scroll_x`를 갱신한다. 마우스 좌표에서 글자 위치를 찾을 때는 입력 칸 기준 X에 `scroll_x`를 더하고, `bounds_for_range`와 그리기 원점에서는 빼서 화면 위치를 맞춘다.
- 조합 중인 포커스 칸은 `paint`에서 배치와 `scroll_x`를 저장한 뒤 [`invalidate_character_coordinates`][ime-coordinates]를 요청한다. 이 API의 next-frame 콜백은 draw보다 먼저 실행되므로 편집 핸들러에서는 이전 배치만 무효화한다.
- 칸 밖에서도 선택을 이어가도록 `paint`에서 `window.on_mouse_event`의 Capture 단계로 이동을 받는다. 왼쪽 버튼과 입력칸 포커스를 확인하고, 포커스 이탈 정리와 IME 조합 시작에서 선택 드래그를 즉시 끝낸다.
- **피할 것:** keydown을 문자로 이어 붙이는 것으로 IME를 대신하지 않는다. 예제의 `cx.activate(true)` 같은 창 활성화는 옮기지 않는다(§4.2). 한글 글꼴 표시를 한글 조합 입력 확인으로 해석하지 않는다.
- **검증 범위:** [`tests/ui/text_input.rs`](../crates/app/tests/ui/text_input.rs)는 GPUI 시험 플랫폼에서 조합 시작·확정·취소, `Enter`, 클립보드와 가로 스크롤 좌표를 다룬다. 실제 Windows 한국어 IME의 조합·확정/취소·선택/삭제·포커스 전환은 [미검증]이며 [UI 개편 점검](ingame-checklist.md#ui-개편-소유자-점검)에서 본다. 긴 입력이 가로로 스크롤될 때의 한국어 IME 후보창 위치도 [미검증]이며 [UI/UX 개선 점검표](ingame-checklist.md#uiux-개선)에서 본다. Windows 설정 창 활성화·IME·전경 보존을 자동 시험으로 판정하지 않는다. `toggle_settings`를 Enter·Esc·Space로 지정하면 IME 조합 중에도 설정 창이 먼저 닫힌다.

### 4.7 비동기 결과와 외부 작업자 이벤트 반영

- **권장 — 실행 위치를 나눈다:** 파일 읽기·파싱·캡처 등 무거운 동기 작업은 필요한 소유 데이터만 넘겨 백그라운드나 해당 작업자 스레드에서 실행한다. 돌아온 결과는 짧은 전경 update에서 반영한다. 외부 사용례: Oracle의 [결과 반영][oracle-report]과 [작업 핸들 보관][oracle-updates]. `cx.spawn`만 호출하면 무거운 일이 메인 스레드에 남는다.
- 재시작용 설정 저장은 백그라운드에서 실행한다. 저장이 끝나면 `UiSettings::begin_quit`과 같은 메인 실행기에서 종료 상태를 읽고 중간 `await` 없이 `restart::spawn`을 호출한다. 이 함수는 자식 프로세스가 끝날 때까지 기다리지 않는다.
- **권장 — 취소와 결과 유효성을 나눈다:** 수명이 제한된 작업은 소유자가 `Task`를 보관해 교체·종료 때 취소한다. 늦게 도착한 결과는 요청 식별자와 대상 수명으로 검사한다(§4.11). 취소는 이미 실행된 부작용을 되돌리거나 시작된 동기 파싱을 즉시 중단하지 않는다.
- **피할 것 — 종료와 과부하를 암묵적으로 처리:** 이벤트가 와야만 weak 수명을 확인하는 루프는 이벤트가 없으면 남을 수 있다. 채널 닫기나 종료 신호로 대기를 깨우고, `detach`나 `.ok()`로 종료·실패를 일괄 처리하지 않는다. [Oracle의 unbounded 수신 경로][oracle-xp]는 외부 선택이다. 최신 좌표처럼 덮어써도 되는 값과 모든 순서를 보존할 입력을 구분하고 훅을 막지 않는 역압 정책을 택한다.
- **검증:** 연속 요청이 역순으로 완료되는 경우, 입력 backlog, 작업자 오류, 창 닫힘과 이벤트 없는 종료를 각각 확인한다. 원하는 대상에 최신 결과만 적용되는지 본다.

### 4.8 관찰과 구독의 유지·해제

- **권장:** 초기화 시 관찰·구독을 등록하고 반환된 [`Subscription`][subscription]을 소유 필드에 넣어 필요할 때 해제한다. [Zed Workspace][workspace]의 `_subscriptions`가 외부 사용례다. `Subscription::detach`는 핸들로 조기 해제할 수 없게 하며 `Task::detach`와는 다른 계약이다.
- **피할 것 — 수명 역전:** render마다 같은 구독을 추가하지 않는다. `on_release`의 구독을 즉시 버리면 콜백도 취소된다. 반대로 콜백이 해제 대상의 강한 `Entity`를 잡으면 마지막 참조가 남아 정리가 막힐 수 있다. GPUI가 내부에서 weak를 써도 사용자 클로저의 강한 캡처가 바뀌지는 않는다.
- **피할 것 — 등록 창에 고정된다고 가정:** `observe_in`·`subscribe_in`·`defer_in`은 콜백을 소유한 Entity(관찰·구독하는 쪽, `defer_in`을 부른 쪽)를 기준으로 [현재 창 선택][with-window]을 거친다. 그 창은 마지막 draw에서 이 Entity에 접근한 창이다. 뷰로 렌더하지 않고 `read`만 해도 접근으로 기록되며, draw 기록 전에는 처음 연결된 창을 쓴다. 선택된 창이 닫혔거나 이미 갱신 스택에 있으면 [콜백이 생략될 수 있다][in-observer]. 여러 창이 읽는 공유 모델에는 창별 동작을 두지 않는다. 창별 동작은 각 창의 뷰와 구독에 두고, 특정 창이 필수라면 명시적인 창 핸들과 닫힘 처리를 둔다.
- **검증:** 재생성 후 한 이벤트에 한 번 호출되는지, 해제 후 호출이 없는지, 두 창의 렌더 순서를 바꾸거나 한 창을 닫아도 올바른 창에 반영되는지 확인한다.

### 4.9 재사용 컴포넌트 만들기

- **권장 — 기존 요소부터 조합:** 표시 전용 행·버튼은 [TableRow 예제][table-example]의 `RenderOnce`처럼 만든다. 상태는 Entity나 명시적인 keyed state가 소유한다. [Oracle ScrollArea][oracle-scroll]와 [Zed Button][zed-button]은 외부 조합 예이지 `gpui::Button` 같은 내장 위젯이 아니다.
- **권장 — 경량 벡터 그리기는 `canvas`, 직접 배치는 커스텀 `Element`:** 아이콘이나 패시브 트리 도식처럼 bounds 기준 경로 그리기만 필요하면 커스텀 `Element` 전에 `canvas` + `PathBuilder` + `window.paint_path`부터 검토한다. [`PathBuilder::build`][path-build]는 `Result<Path, Error>`를 반환하며 `Path`는 비제네릭이다. 직접 배치나 히트박스까지 필요할 때만 [요소 계약][element-phases]을 사용한다. `Element`에는 [`IntoElement`가 일괄 구현되므로][element-into] 직접 구현하지 않는다. `request_layout`에서 배치를 요청하고, bounds가 정해진 `prepaint`에서 hitbox와 그리기 자료를 만들고, `paint`에서 그린다. 단계 간 자료는 `RequestLayoutState`/`PrepaintState`로 넘긴다. bounds를 모르는 `render`에서 그 계산이나 동기 I/O를 하지 않는다.
- **피할 것 — 무조건 캐시:** [`Entity::cached(style)`][view-cached]는 콘텐츠를 측정해 크기를 정하지 않는다. 부모 제약으로 크기가 정해지고 갱신 시 무효화할 수 있는 뷰가 측정상 병목일 때만 검토한다. Zed의 [크기가 정해진 pane][pane-cached] 같은 경우다. 콘텐츠에 따라 높이가 달라지는 한국어 행에 그대로 쓰지 않는다.
- **검증:** 재렌더·재배치·화면 재진입 뒤 항목과 콜백이 맞는지, 크기·글꼴·배율이 변해도 표시가 갱신되는지 확인한다. 키보드 조작과 접근성은 외형을 복사했다고 갖춰지지 않는다.

### 4.10 멈춘 캡처 이미지와 물리 픽셀 선택

- **API 확인:** [`ImageSource::Render`][img-api]는 `Arc<RenderImage>`를 받는다. [`RenderImage`][render-image]는 BGRA `Frame` 바이트를 그대로 읽으므로 `RgbaImage`라는 컨테이너 이름만 보고 채널을 바꾸지 않는다. 기본 맞춤은 [`Contain`][img-fit]이고 [`ObjectFit::Fill`][image-bounds]은 요소 bounds를 그대로 쓴다. [요소 paint][img-paint]와 [Window::paint_image][window-image]는 원본 이미지와 [장치 픽셀 경계][snap-bounds]를 구분한다.
- **권장:** 새 이미지가 왔을 때만 `RenderImage`를 만들어 렌더에서 공유한다. 이전 이미지를 교체하거나 비울 때는 [`App::drop_image`][app]로 각 창의 스프라이트 아틀라스에서 그 이미지를 지운다. 창을 갱신하는 동안에는 그 창이 `App`의 창 목록에서 잠시 빠지므로 `cx.drop_image(previous, Some(window))`로 현재 창을 넘긴다. `None`은 창 갱신 밖(예: 전경 작업에서 부르는 `Entity::update`)에서만 쓴다. 설계의 1:1 대응을 위해 `core::geometry::physical_to_logical`로 물리 크기를 논리 크기로 바꿔 `Fill`로 배치하고, 드래그는 `to_physical`을 거쳐 물리 픽셀로 보관한다.
- 보정 드래그는 `canvas`의 paint에서 등록한 창 단위 `window.on_mouse_event`의 Capture 단계로 이동을 받는다. 창 밖 좌표도 캡처 경계로 제한해 미리보기에 반영하고, 왼쪽 버튼 없이 움직이거나 창 밖에서 버튼을 떼면 드래그를 끝낸다.
- **피할 것:** 이전 `RenderImage`를 `drop_image` 없이 버리거나 창 갱신 중 `None`을 넘겨 아틀라스 항목을 남기지 않는다. 매 프레임 이미지 바이트를 복사하거나, 화면의 논리 좌표를 캡처 원본의 인덱스로 바로 쓰지도 않는다. 정적 구현이 1:1을 목표로 한다는 것과 게임 화면에서 맞았다는 것은 다르다.
- WGC 캡처 대상의 `Closed` 이벤트를 받으면 세션과 캐시를 버리고 다음 캡처 요청에서 다시 연결한다. 열린 세션에서 새 프레임 대기가 끝나면 직전 프레임을 재사용한다.
- **검증:** [Phase 2B 점검표](ingame-checklist.md#phase-2b-성공-기준-4)의 필수 6단계(150% 저장 PNG 대조·감지·전경 등)와 선택 점검(100%/150% 픽셀 대응·색/알파·모니터 이동·역방향/가장자리 선택)을 구분해 확인한다. 순수 자르기 시험으로 대신하지 않는다.

### 4.11 pobb.in 받기와 슬롯별 가져오기 수명

- **권장 — 받아오기와 해석을 분리:** 앱이 [`ReqwestClient`][reqwest-ua]를 만들고 [`App::set_http_client`][app]로 등록한다. UA는 소유자 결정대로 `Exile-GPUI/<버전>`만 쓴다. 네트워크 요청은 링크 입력에만 쓰며, base64·압축·XML 해석은 백그라운드에서 실행한다. 기존 슬롯의 저장 원문을 재해석할 때는 요청하지 않는다.
- **권장 — 요청과 본문을 함께 제한:** [`get(..., false)`][http-get]으로 리다이렉트를 끄고, `AsyncBody`를 2MiB+1바이트까지만 읽어 초과를 판정한다. 요청 전송부터 본문 읽기까지 하나의 future로 묶어 [10초 타이머][http-timer]와 경주시킨다. 타이머는 부하로 늦게 완료될 수 있고, 그 뒤의 파싱 시간까지 제한하지는 않는다.
- **피할 것 — 취소를 확대 해석:** 타이머가 이기면 대기 중인 future를 버린다. 고정 [`ReqwestClient::send`][reqwest-cancel]의 abort-on-drop은 응답을 얻는 요청 작업의 핸들에 적용된다. 후속 본문 읽기는 스트림을 버리는 경계이며 같은 abort 핸들의 보장을 받는다고 설명하지 않는다.
- **권장 — 요청 대상을 토큰으로 고정:** 요청은 대상(슬롯·epoch·요청 번호)을 고정한 토큰으로 묶고, 대상별 `Task` 소유자가 같은 대상의 이전 작업을 교체한다. 결과를 적용할 때도 토큰을 다시 검사한다. 창을 닫거나 앱을 끝낼 때는 그 범위의 `Task`를 버려 취소한다. 어떤 사건이 토큰을 무효화하고 어느 창의 작업을 언제 취소하는지는 [설계 §4의 "슬롯별 수명과 요청"](designs/exile-gpui.md#4-슬롯-설정-상태q6)을 따른다.
- **검증:** 가짜 `HttpClient`와 GPUI 테스트 디스패처의 수동 타이머로 실패와 시간·크기 경계를 재현한다. 승인 링크의 정상 가져오기는 Phase 4 필수 소유자 점검에 포함되지만, 실제 404·네트워크 끊김·10초/2MiB 경계는 [선택 점검](ingame-checklist.md#선택-점검)에서 [미검증]이다.

### 4.12 시간과 커서에 따라 패널 숨기기

가이드 자동 숨김이 이 패턴을 쓴다. 유지 조건·시간·설정 같은 기능 규칙은 [설계 §3.8](designs/exile-gpui.md#38-진행-모델)과 [§4](designs/exile-gpui.md#4-슬롯-설정-상태q6)를 따른다.

- **권장 — 판정과 시계를 분리:** 표시 여부와 만료 시각은 `core`의 순수 상태 기계(`GuideFade::update`)가 정하고, 앱은 그 결과를 `panel_visibility`의 입력으로만 넘긴다. 표시·숨김은 다른 패널과 같은 단일 전경 조정 작업에서 적용하고(§4.2), 만료 시각은 그 작업이 다음에 기다릴 시간(`background_executor().timer(delay)`)에 합친다. 기능마다 GPUI 타이머 `Task`나 `request_animation_frame`을 따로 두지 않는다.
- **권장 — 클릭 통과 창의 커서 위치는 Win32 좌표로 판정:** `Passive`(`WS_EX_TRANSPARENT`) 창은 GPUI 마우스·hover 이벤트를 받지 않는다. `cursor_physical`을 필요한 동안만 주기적으로(가이드는 약 100ms) 읽어 앱이 마지막으로 배치한 물리 사각형과 `PhysicalRect::contains`로 비교한다. 숨긴 창은 `hide`가 1×1로 줄이므로 HWND의 현재 크기를 읽지 않는다.
- **권장 — 숨은 창의 변화는 모델에서 감지:** 숨은 창은 그려지지 않으므로 렌더 호출이나 `notify`로 변화를 알아내지 않는다. 모델의 세대 값(가이드는 `Session::guide_page_generation`)이 바뀌면 실제 표시 대상을 이전 값과 비교한다.
- **권장 — 숨은 동안의 배치는 다시 보일 때:** 클라이언트 사각형이 바뀌어도 숨은 창은 배치하지 않고, 다시 보일 때 `Windows::show_panel`이 현재 사각형으로 복원한다. 보이는 동안 바뀌었다면 표시 조정 뒤 다시 배치한다.
- **피할 것:** 사용자가 닫은 상태와 자동 숨김 상태를 한 값으로 합치지 않는다(`guide_open`과 `fade_visible`을 따로 두고 표시를 정할 때만 둘 다 본다). 화면과 무관한 설정 값이 바뀔 때 `cx.refresh_windows()`를 부르지 않는다(`UiSettings::apply`는 글꼴·글자 크기가 바뀔 때만 부른다).
- **검증:** 순수 상태 기계의 단위 시험과 설정 시험은 판정 규칙만 다룬다. 실제 숨김·재표시·유지 조건은 [게임 안 점검표](ingame-checklist.md#가이드)의 가이드-8~11과 설정-7에서 본다.

### 4.13 경로 그리기와 클릭 통과 트리 도식

- **API 확인:** 고정 Zed의 [`canvas`][tree-canvas]는 `pub fn canvas<T>(prepaint: impl 'static + FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> T, paint: impl 'static + FnOnce(Bounds<Pixels>, T, &mut Window, &mut App)) -> Canvas<T>`다. [`PathBuilder`][tree-builder]는 `stroke(width: Pixels) -> Self`, `fill() -> Self`, `move_to(&mut self, to: Point<Pixels>)`, `line_to(&mut self, to: Point<Pixels>)`, [`arc_to(&mut self, radii: Point<Pixels>, x_rotation: Pixels, large_arc: bool, sweep: bool, to: Point<Pixels>)`][tree-arc], [`build(self) -> Result<Path, Error>`][path-build]를 제공한다. [`Window::paint_path`][tree-paint]의 `pub fn paint_path(&mut self, path: Path, color: impl Into<Background>)`는 paint 단계에서만 부른다.
- **API 확인:** [`arc_to`][tree-arc]는 Lyon에 `sweep`을 그대로 넘긴다. 화면 좌표는 y가 아래로 증가하므로 양의 각도를 선택하는 `sweep: true`는 시계 방향이다.
- **권장:** 트리 좌표와 연결을 상태가 바뀔 때 준비하고, 캔버스 bounds의 논리 픽셀에 맞춰 선을 먼저, 노드 원을 나중에 그린다. 캔버스는 GPUI 입력을 받지 않는다. 물리 커서 샘플링과 위치 적용은 단일 전경 조정 작업에서 하고, 배치·숨김·표시 중에는 `App`을 대여하지 않는다. 훅 모드는 첫 표시 뒤 켠다.
- **검증:** 순수 시험은 노드 집합과 물리 사각형을 다룬다. 실제 렌더링·클릭 통과·끌기·게임 전경과 입력 복귀는 [미검증]이다.

## 5. GPUI와 컴포넌트 라이브러리의 경계

**API 확인:** GPUI는 상태·입력·레이아웃·그리기 기반이다. Zed의 [crates/ui manifest][zed-ui-manifest]는 `theme`, `icons`, `component` 등의 내부 의존성과 `GPL-3.0-or-later`를 명시한다. GPUI 자체의 `Apache-2.0`과 다르다. Zed Button을 참고하는 것과 그 코드를 가져오는 것은 다르며, 후자는 의존성·라이선스 검토가 필요하다.

별도 Longbridge `gpui-component`의 [비교 스냅샷][component-manifest] 및 [workspace manifest][component-workspace]는 `b92bb66d148fca10e15d1e3fb77d565ac4d306ec` 기준이다. 이는 프로젝트 채택 버전이 아니다. 해당 `0.9.0` 패키지의 manifest 라이선스는 `Apache-2.0`이며, 실제 채택 시 전체 의존성의 라이선스를 따로 검토한다. `gpui-pre =0.3.11` 계열을 쓰므로 현재 Zed git 의존성과 같은 타입/API라고 가정하지 않는다. 다른 버전의 호환성까지 조사한 결과는 아니다.

**권장:** 현 설계의 소형 UI는 GPUI 요소 조합을 먼저 검토한다. 위젯 라이브러리가 필요하면 해당 버전의 의존 그래프·GPUI source 일치·라이선스·Windows 동작을 확인한 뒤 명시적으로 채택한다. 현재 설계에는 Zed `ui`나 `gpui-component` 채택 근거가 없다.

## 6. 실행과 검증

### 자동 검사와 실환경 점검

1. 저장소 루트에서 `cargo metadata --no-deps --format-version 1`로 패키지 이름을 확인한다. 앱 패키지는 `exile-app`, 실행 파일은 `exile-gpui`다. GPUI 의존성을 건드렸다면 `Cargo.lock`의 git source와 resolved SHA도 대조한다.
2. 변경을 직접 덮는 시험부터 실행한다. UI 뷰·비동기 타이머 계약은 `gpui` `test-support`(`TestAppContext`, `VisualTestContext`, `TestDispatcher`)와 `debug_selector`/`debug_bounds`, 외부 시계·네트워크·Win32 의존성 주입 분리로 결정론적으로 검증한다(기존 시험 위치: [`tests/ui/character_settings.rs`](../crates/app/tests/ui/character_settings.rs), [`tests/ui/settings_window.rs`](../crates/app/tests/ui/settings_window.rs), [`tests/logic/pobbin.rs`](../crates/app/tests/logic/pobbin.rs)). [`debug_selector`][debug-selector]는 GPUI가 `cfg(test)`이거나 `debug_assertions`와 `test-support`가 함께 켜졌을 때만 기록한다. 앱의 release 통합 시험에서는 의존성 GPUI에 이 조건이 성립하지 않으므로 selector 기반 검증은 기본 프로필에서 실행한다. 스크롤 모의 입력은 deprecated 별칭 `ScrollWheelEvent` 대신 [`ScrollEvent`][scroll-event]를 쓰며, `source`의 기본값은 `ScrollSource::Pointer`다. 프로젝트 전체 확인이 필요하면 Z: 여유 공간을 확인한 뒤 `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`을 실행한다. `clippy`는 [`clippy.toml`](../clippy.toml)의 `disallowed-methods`로 v1 금지 활성화 API 호출도 차단한다. 시스템 글꼴에 의존하는 시험(`Malgun Gothic`, `Arial`)은 그 글꼴이 없으면 실패한다. 플랫폼별 CI 절차는 [워크플로](../.github/workflows/ci.yml)를 기준으로 한다.
3. 창·입력 정책을 바꿨다면 `cargo run -p exile-app --release --example overlay_check -- --exe <게임 실행 파일>`과 `cargo run -p exile-platform --release --example hook_check -- --exe <게임 실행 파일>`을 같은 구간에 실행한다. 전자는 스타일·전경·좌표·표시/숨김 반복을, 후자는 식별 표시 없는 주입 Alt와 기록 손실(`overflow`)을 확인한다. 한국어 표시와 클릭 통과·상호작용은 실제 화면에서 보고, GPU 합성은 별도로 측정한다.
4. 게임 내 기능은 [게임 안 점검표](ingame-checklist.md)의 해당 조건을 따른다. 빌드·헤드리스 GPUI 테스트·파일 대조가 통과해도 실제 전경, 클릭 통과, GPU 합성, 한국어 IME까지 확인한 것은 아니다.

### 결과 기록 위치와 해석

판정·통과 여부와 측정값은 이 문서에 옮겨 적지 않는다. 아래 원기록을 본다.

| 범위 | 기준 | 결과 |
| --- | --- | --- |
| P0-1 오버레이(전경 유지·주입 Alt·재진입·물리 좌표·PresentMon) | [설계 §11](designs/exile-gpui.md#11-phase-0-시험-계획과-분기) | [Phase 0 결과](phase0-results.md#p0-1-오버레이) |
| Phase 1~4 | [설계 진행 순서](designs/exile-gpui.md#진행-순서) | [Phase 1 판정](phase1-results.md#판정), [Phase 2B 필수 점검](ingame-checklist.md#필수-점검-phase-2b), [Phase 3 필수 점검](ingame-checklist.md#필수-점검-phase-3), [Phase 4 판정](phase4-results.md#판정) |
| UI 개편과 이후 추가분(설정 창, 획득함, 가이드 자동 숨김 등) | [UI 개편 설계 §7](designs/2026-11-20-ui-redesign.md#7-끝내는-조건) | [UI 개편 소유자 점검](ingame-checklist.md#ui-개편-소유자-점검)(에이전트 대조·실측 표와 인계 항목 포함) |
| GPUI 고정 커밋 갱신 | [설계 §10.4](designs/exile-gpui.md#104-gpui-고정-커밋-갱신-점검표) | [GPUI 갱신 점검표](ingame-checklist.md#gpui-고정-커밋-갱신-점검표) |

결과를 읽을 때는 다음을 구분한다.

- 정적 소스 확인, 자동 시험(GPUI 시험 창·순수 함수), PoE 없는 Win32 단독 실측은 게임 증거가 아니다. 소유자 게임 보고와 따로 적는다.
- 재진입 패닉이 없었다는 기록은 버려진 resize/move 콜백이 없었다는 뜻이 아니다(§4.2).
- 평균 프레임 시간과 표시 지연은 다른 지표다. P0-1은 프레임 시간 기준을 통과했지만 오버레이가 보이는 동안 합성 모드로 바뀌어 표시 지연이 늘었다.
- 한글 문장 표시를 한국어 IME 입력 확인으로 해석하지 않는다.
- 필수 점검 통과를 선택 점검이나 유예 항목의 통과로 넓히지 않는다.
- GPUI 고정 커밋을 올리기 전의 실행 결과를 새 커밋의 결과로 옮겨 적지 않는다.

### 업스트림 예제는 별도 환경에서 실행

[공식 예제 README][examples-readme]의 `cargo run -p gpui --example hello_world`는 **고정 SHA의 Zed checkout 루트**에서 실행한다. 창을 활성화하는 예제이므로 이 프로젝트의 비활성 오버레이 검증을 대신하지 않는다. [Zed Windows 개발 문서][windows-dev]의 MSVC·Spectre 라이브러리·Windows SDK·CMake는 Zed 전체 개발 안내다. [GPUI README][overview]상 Windows의 `gpui_platform`은 추가 feature 없이 Win32/DirectWrite를 사용하므로 macOS/Linux용 feature를 복사하지 않는다.

## 7. 발견한 불일치와 복사하면 안 되는 부분

- **창 생성 함수의 반환형:** `open_hidden_overlay`와 진단 예제의 `open_overlay`는 `Result<OverlayWindow<V>>`를 반환한다. 예제에서는 반환 뒤 예약된 작업에서 `adopt`가 실행된다. 업스트림 `App::open_window`의 반환형은 `Result<WindowHandle<V>>`다.
- **고정 패널과 동적 창의 수명:** 고정 패널(가이드·디버그·검색 목록·보정·가이드 선택)은 조정 작업 시작부에서 `adopt`한 뒤 앱 수명 동안 유지한다. 하나라도 `adopt`에 실패하면 열린 패널을 닫고 시작 오류를 저장한 뒤 앱을 종료한다. 알림 창(`NoticeWindows`)과 획득함 팝업(`AcquireWindow`)은 `open_hidden_overlay`·`OverlayWindow::close`를 쓰고 각 소유자가 `adopt`한다. 알림은 열기·`adopt` 실패 후 재시도하지만 획득함은 그 구매 요청을 실패 처리하고 오류를 알린다. 새 구매 입력은 새 요청이다. 동적으로 닫히는 창에 예약 작업을 추가할 때는 파괴 시 작업 취소나 창 세대 검증을 둔다.
- **Oracle 숨김 순서:** 설계는 축소 후 숨김을 기술하지만 [Oracle의 `sync_window`][oracle-app]에는 숨김 후 축소 경로가 있다. 창 정책을 변경할 때는 최종 상태뿐 아니라 그 순서에서 발생하는 동기 메시지와 재진입을 확인한다.
- **Oracle의 서브클래싱:** [Oracle의 `Win32Overlay::wrap`][oracle-win32]에는 이전 프로시저를 맵에 넣고 교체 결과를 확인하지 않는 경로가 있다. 이 패턴을 복사하지 말고 설치 실패 시 원상 복구, 다른 서브클래스와의 공존, 파괴 후 예약 작업의 핸들 수명을 검토한다.

## 8. 문서를 따라 작업 찾기와 유지보수

예를 들어 가이드에서 긴 한국어 문장의 배치를 고칠 때는 §2의 `app/windows.rs::panel_rect`·`overlay::guide_rect`·`guide_panel.rs`·`theme.rs`에서 현재 패널 크기와 높이 제약을 확인하고 §4.4에서 스케일링·목록 방식을 고른다. 검증은 긴 문장·좁은 창·150% 배율에서 잘림과 행 선택을 보고, 창 정책까지 손댔다면 §6의 전경 점검을 추가한다.

### 이 문서를 고칠 때

- **기능 작업에서:** §2의 파일·심볼을 옮기거나 지우거나 새 창·입력 경로를 더하면 같은 변경에서 §2를 고친다. 창·입력 정책이나 GPUI 사용 패턴(새 API, 새 금지, 새로 확인한 함정)이 바뀌면 §1 "반드시 지킬 규칙"과 §4의 해당 레시피를 고친다. 기능 규칙만 바뀌면 설계·README·점검표를 고치고, 이 문서는 그 절을 링크만 한다.
- **기록:** 판정·통과 여부와 측정값은 점검표와 결과 문서에만 적고 §6에는 위치만 둔다.
- **절 번호:** 다시 매기지 않는다. 코드 주석과 [`clippy.toml`](../clippy.toml)이 §4.2·§4.5·§4.10처럼 번호로 가리킨다. 새 레시피는 §4 끝에 다음 번호로 붙인다. 레시피를 없애면 제목과 "삭제: 대체 위치" 한 줄을 남긴다.
- **가리키는 방법:** 다른 문서·계획·코드 주석에서 이 문서를 가리킬 때는 줄 번호 대신 절 번호나 절 제목을 쓴다. 지난 계획의 줄 번호 인용은 당시 기록이라 고치지 않는다.
- **Zed 인용:** 본문에 permalink를 직접 쓰지 않고 아래 "근거 링크"의 참조 정의로 둔다. 커밋을 올릴 때 한 곳에서 대조하기 위해서다.
- **규칙 블록:** §1 "반드시 지킬 규칙"은 10줄 이내로 유지한다. [`AGENTS.md`](../AGENTS.md)와 서브에이전트에게 주는 context가 이 블록을 옮겨 쓴다.

### GPUI 고정 커밋을 올릴 때

[GPUI 고정 커밋 갱신 점검표](ingame-checklist.md#gpui-고정-커밋-갱신-점검표)([설계 §10.4](designs/exile-gpui.md#104-gpui-고정-커밋-갱신-점검표))를 따른다. manifest·잠금 파일·`rust-toolchain.toml`·이 가이드의 SHA를 함께 대조하고 API 계약·대표 예제·Windows 창/메시지 코드의 차이를 읽는다. SHA만 일괄 치환하지 않는다. 근거 링크의 줄 범위를 새 소스에서 다시 찾고, 링크한 코드가 바뀐 곳은 본문 주장을 다시 확인한다. 커밋 사이의 계약 변화는 아래 갱신 기록에 남기고, 점검 결과는 점검표에 적는다. 실행하지 않은 항목은 [미검증]으로 둔다.

### 고정 커밋 갱신 기록

- **`b54cc1d` → `05c9390`(2026-11-25, Rust `1.98.1` → `1.100.0`):** 코드 수정은 [갱신 설계 §5.3](designs/2026-11-25-gpui-upgrade.md#53-시험-빌드에서-확인한-수정-목록)에 있다. 이 문서에 반영한 계약 변화는 `Element`의 `IntoElement` 일괄 구현과 비제네릭 `Path`(§4.9), `Keystroke::parse`의 `&'static str`(§4.5), `ScrollEvent`와 `debug_selector` 기록 조건(§6), 글꼴 등록의 generation 무효화(§3), UAX #14 줄바꿈(§4.4)이다. `gpui_windows`의 `PopUp` 스타일, `activate`의 합성 `VK_MENU`, `WM_MOUSEACTIVATE`의 `MA_ACTIVATE`, `WM_NCHITTEST`는 그대로다. 모니터 변경 통지를 실행기로 미루는 것(`#66855`, §4.2)과 같은 좌표의 `WM_MOUSEMOVE`를 버리는 것(`#55739`, §4.5)이 바뀌었다. 정적 확인이며 게임 결과는 GPUI 갱신 점검표에 있다.

## 근거 링크

아래 링크는 본문의 해당 주장에 연결된다. 로컬 임시 checkout 경로에 의존하지 않도록 커밋 permalink를 사용한다.

[gpui-manifest]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/Cargo.toml
[platform-manifest]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_platform/Cargo.toml
[toolchain]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/rust-toolchain.toml
[overview]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/README.md
[ownership]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/_ownership_and_data_flow.rs
[hello]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/hello_world.rs
[context]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app/context.rs
[entity-map]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app/entity_map.rs
[element]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/element.rs
[div]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/div.rs
[window]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs
[workspace]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/workspace/src/workspace.rs#L2029-L2198
[platform-entry]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_platform/src/gpui_platform.rs
[app]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app.rs
[subscription]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/subscription.rs
[executor]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/executor.rs
[task]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/scheduler/src/executor.rs
[async-context]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app/async_context.rs
[close-example]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/on_window_close_quit.rs
[platform-api]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/platform.rs
[windows-window]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/window.rs
[windows-events]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/events.rs
[ownership-example]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/ownership_post.rs
[grid]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/grid_layout.rs
[scroll]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/scrollable.rs
[uniform-example]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/uniform_list.rs
[list]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/list.rs
[input-example]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/input.rs
[binding]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/keymap/binding.rs
[tab-example]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/tab_stop.rs
[input-api]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/input.rs
[table-example]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/data_table.rs
[zed-button]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/ui/src/components/button/button.rs
[zed-ui-manifest]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/ui/Cargo.toml
[component-manifest]: https://github.com/longbridge/gpui-kit/blob/b92bb66d148fca10e15d1e3fb77d565ac4d306ec/crates/component/Cargo.toml
[component-workspace]: https://github.com/longbridge/gpui-kit/blob/b92bb66d148fca10e15d1e3fb77d565ac4d306ec/Cargo.toml
[examples-readme]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/examples/README.md
[windows-dev]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/docs/src/development/windows.md
[oracle-manifest]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/Cargo.toml
[oracle-app]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/app.rs
[oracle-win32]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/platform/win32.rs
[oracle-report]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/ui/report_view.rs
[oracle-updates]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/updates.rs
[oracle-xp]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/ui/xp_overlay.rs
[oracle-scroll]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/ui/scrollbar.rs
[img-api]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/img.rs#L36-L42
[render-image]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/assets.rs#L42-L75
[img-fit]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/img.rs#L132-L158
[image-bounds]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/style.rs#L44-L54
[img-paint]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/img.rs#L486-L499
[window-image]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L5564-L5601
[snap-bounds]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L3701-L3710
[draw-invalidation]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L175-L203
[window-refresh]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L2730-L2738
[app-defer]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app.rs#L2615-L2620
[frame-api]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L3073-L3097
[frame-order]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L2043-L2089
[win-layered]: https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#layered-windows
[win-mouseactivate]: https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-mouseactivate
[win-iswindow]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-iswindow
[uniform-measure]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/uniform_list.rs#L654-L676
[uniform-visible]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/uniform_list.rs#L474-L504
[list-splice]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/list.rs#L487-L491
[list-measure]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/list.rs#L354-L416
[view-identity]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/view.rs#L202-L251
[with-window]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app.rs#L2467-L2487
[in-observer]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app/context.rs#L893-L927
[element-phases]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/element.rs#L52-L111
[view-cached]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/view.rs#L250-L260
[pane-cached]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/workspace/src/pane_group.rs#L523-L537
[reqwest-ua]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/reqwest_client/src/reqwest_client.rs#L66-L68
[http-get]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/http_client/src/http_client.rs#L117-L146
[http-timer]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/executor.rs#L197-L206
[reqwest-cancel]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/reqwest_client/src/reqwest_client.rs#L297-L317
[open-window-draw]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app.rs#L1690-L1695
[add-fonts]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/text_system.rs#L302-L307
[resolve-font]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/text_system.rs#L570-L630
[cursor-crosshair]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/platform.rs#L3124
[window-active]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L3369
[observe-activation]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/app/context.rs#L410
[set-capture]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/events.rs#L485
[release-capture]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/events.rs#L515
[hover-mouse-move]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/div.rs#L303-L313
[ime-coordinates]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L7292-L7302
[font-layout-generation]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/text_system/line_layout.rs#L756-L770
[line-breaks]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/text_system/line_wrapper.rs#L543-L547
[text-line-split]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/text_system.rs#L819
[path-build]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/path_builder.rs#L283-L287
[element-into]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/element.rs#L145-L150
[debug-selector]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/div.rs#L902-L924
[scroll-event]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/interactive.rs#L520-L555
[win-set-display]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/events.rs#L958-L972
[win-same-move]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/events.rs#L372-L379
[win-moved]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/events.rs#L199-L202
[win-resize]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui_windows/src/events.rs#L271-L274
[keystroke-parse]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/platform/keystroke.rs#L120
[draw-roots]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L3884-L3889
[tree-canvas]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/canvas.rs#L10-L13
[tree-builder]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/path_builder.rs#L124-L174
[tree-arc]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/path_builder.rs#L195-L210
[tree-paint]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/window.rs#L5238-L5254
