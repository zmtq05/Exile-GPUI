# Exile-GPUI GPUI·Win32 불변 규칙과 고정 커밋 계약

## 1. 적용 범위와 근거

이 문서는 `app`·`platform`에서 창·뷰·입력·비동기 작업을 고칠 때 지킬 **전역 불변 규칙과 외부 GPUI(`05c93905`) 계약·함정**만 다룬다. 프로젝트 내부 파일·심볼·기능 동작의 유일한 기준은 `crates/` 코드이며, 남은 필수 게임 점검은 [owner-checks-todo.md](owner-checks-todo.md)에 있다.

**읽는 범위:** 아래 "반드시 지킬 규칙"은 GPUI·Win32 창·입력을 건드리는 모든 작업에 적용한다. 작업에 해당하는 §4 레시피와 §3을 읽고, 창 정책이나 GPUI 고정 커밋을 바꿀 때는 전체를 읽는다.

### 반드시 지킬 규칙

1. GPUI는 Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로 판단한다. crates.io의 같은 버전이나 최신 문서로 대체하지 않는다(아래 "근거").
2. 게임 중 오버레이는 게임 전경을 가져오지 않는다. [`clippy.toml`](../clippy.toml)이 `App::activate`·`Window::activate_window`·`AttachThreadInput`·`KeyBinding::new` 및 예외 외 `SetForegroundWindow`를 막는다. 전경 전환 예외는 설정 창 표시(`platform::window::show_settings_window`)와 사용자 닫기(✕·Alt+F4·`toggle_settings`) 뒤 게임 복귀(`platform::window::activate_game_after_settings`)뿐이다. 둘 다 App 대여 밖에서 부르고, 재시작·종료에서는 복귀시키지 않는다. 거부되면 경고를 남기고 성공으로 보지 않는다(§4.2).
3. 오버레이는 숨김·비포커스 `PopUp`으로 열고 처음 보이기 전에 `platform`이 `adopt`한다. 고정 패널은 모두 `adopt`된 뒤 조정자가 HWND를 사용한다. 여러 창의 표시·숨김은 단일 전경 조정 작업에서 `await` 없이 차례로 적용하고, 숨은 고정 패널은 다시 보일 때 배치한다(§4.2, §4.12).
4. `SetWindowPos`·`ShowWindow`처럼 동기 창 메시지를 보낼 수 있는 Win32 호출은 App을 대여하지 않은 메인 스레드 구간에서만 한다. render·update·observer·`defer`·next-frame 콜백·`cx.update` 클로저 안에서는 부르지 않는다(§4.2).
5. 게임이 전경일 때의 키 입력은 OS 훅 경로로 받는다. GPUI 키맵·`track_focus`·`on_key_down`으로 옮기지 않는다. 전경 알림을 못 받으면 훅이 입력·길게 누르기 기한 전에 전경 PID를 확인한다(§4.5).
6. 무거운 동기 작업은 백그라운드나 작업자 스레드에서 하고, 늦게 온 결과는 요청 토큰으로 검사한 뒤 반영한다(§4.7, §4.11).
7. 캡처 이미지를 바꾸거나 비울 때 `drop_image`를 부르고, 창 갱신 중이면 `Some(window)`를 넘긴다(§4.10).
8. Win32 스타일·입력·좌표는 `platform`, GPUI 창과 뷰는 `app`, UI와 무관한 데이터·판정은 `core`에 둔다.
9. 실행하지 않은 빌드·시험·화면·IME·게임 점검은 [미검증]으로 적는다. 정적 소스 확인, 자동 시험, PoE 없는 단독 실측은 게임 증거가 아니다(§6).
10. 설정 창에서 조합 중 입력칸을 바꿀 때는 활성 창 루트의 `on_focus`와 Windows의 IME 갱신을 거친 뒤 대상 칸에 포커스를 준다. 조합 중 IME 좌표 갱신은 현재 배치가 준비된 `paint`에서 요청한다. 선택 드래그는 조합 시작이나 포커스 상실 때 끝낸다(§4.6).

### 근거

- **API 기준:** [Zed 고정 소스][overview] `05c93905c57a70f4177a59281dd096ddcaf4a3fd`. [Cargo.toml](../Cargo.toml)과 [Cargo.lock](../Cargo.lock)의 `gpui`, `gpui_platform`, `http_client`, `reqwest_client`가 이 커밋을 사용한다. 버전 숫자(`gpui 0.2.2`, `gpui_platform 0.1.0`)가 같아도 crates.io 소스로 대체하지 않는다. Rust는 [고정 Zed 툴체인][toolchain]과 [rust-toolchain.toml](../rust-toolchain.toml)의 `1.100.0`을 따른다.
- **외부 사용례:** Zed 앱과 PoE2 Oracle `25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4`를 참고하되 창 정책·동작 일치를 가정하지 않는다. 공식 설명보다 고정 예제를 따른다(예: [소유권 설명][ownership]의 `insert_entity` 대신 `cx.new(...)`).

## 2. 업스트림 근거 지도

프로젝트 내부 파일·심볼 목록은 문서에 두지 않고 `crates/`에서 직접 찾는다(PoE2 미구현 2단계 할 일만 [2026-12-01-poe2.md](designs/2026-12-01-poe2.md)에 있다).

- **업스트림 기준 파일:** [hello_world.rs][hello] (생성·레이아웃), [context.rs][context]·[entity_map.rs][entity-map] (상태·콜백), [element.rs][element] (렌더 계약), [div.rs][div] (스타일·입력·스크롤), [window.rs][window] (포커스·창 핸들). 복잡한 패턴은 [Zed Workspace][workspace]를 참고하되 전체 앱 구조를 복사하지 않는다.

## 3. 고정 커밋 GPUI 핵심 계약

- **앱·창·뷰:** `gpui_platform::application().run(...)`으로 시작해 `cx.open_window`로 루트 `Entity<V>`(`V: Render`)를 연다([플랫폼][platform-entry], [App][app], [WindowHandle][window]). 핸들은 창을 살려 두지 않으므로 닫힌 창과 `AnyWindowHandle` downcast 불일치는 오류로 처리한다. `RenderOnce`는 프레임 간 상태를 보존하지 않는다.
- **상태·알림·프레임:** `entity.update`에는 자동 `notify`가 없으므로 표시·관찰 변경에 `cx.notify()`를 호출한다. 갱신 중인 Entity를 자기 핸들로 다시 read/update하면 panic한다. 그리는 중 [`Window::refresh()`][window-refresh]는 무효하고 `notify`의 [창 무효화][draw-invalidation]도 일반 dirty/알림을 넣지 않는다. 애니메이션에만 [`request_animation_frame`][frame-api]을 검토한다.
- **지연 실행·비동기·수명:** [`App::defer`][app-defer]와 [`on_next_frame`][frame-api]은 여전히 `App`을 대여하며 화면 표시 보증이 아니다([프레임 처리][frame-order]). `Context::spawn`/`App::spawn`은 메인 실행기 예약일 뿐 Windows 전경 활성화가 아니다. 무거운 작업은 `background_executor().spawn(...)` (`Send + 'static`)으로 넘긴다([executor.rs][executor]). `Task`는 버리면 취소되고 `detach`하면 계속된다([Task][task]). `WeakEntity`/`AsyncApp`만으로 종료 패닉을 막지 못한다([async_context.rs][async-context]).
- **고정 커밋 Windows·글꼴·입력(정적 확인):**
  - **숨김 창 첫 그리기:** `App::open_window`는 `show: false`여도 반환 전 `window.draw(cx)`를 동기로 호출한다([`app.rs:1690-1695`][open-window-draw]). `TestAppContext::skip_drawing()`은 [`draw_roots`만 건너뛰므로][draw-roots] 배치 검증이 아니다.
  - **글꼴:** [`add_fonts`][add-fonts]는 성공 시 캐시 무효화 및 generation 증가([줄 배치 캐시][font-layout-generation]). `all_font_names`는 Windows 로캘 이름 하나만 반환하므로(한국어 PC에서 `맑은 고딕`만 있고 `Malgun Gothic` 부재) 전체 이름 판정은 DirectWrite `FindFamilyName`을 쓴다. 미설치 글꼴은 [`resolve_font`][resolve-font]가 대체 후 모두 없을 때만 패닉하므로 미설치 이름을 넘기지 않는다. 설치·앱 등록 양쪽 배치 시 DirectWrite 선택은 [미확인]이라 한쪽만 둔다.
  - **창·마우스 캡처:** [`is_window_active`][window-active]·[`observe_window_activation`][observe-activation]을 쓰되 시험 창은 활성화되지 않는다. 누름 시 [`SetCapture`][set-capture], 뗌 시 [`ReleaseCapture`][release-capture]가 불리며 [`div().on_mouse_move`][hover-mouse-move]는 hover 중에만 실행된다.

## 4. 작업별 레시피

### 4.1 창과 루트 뷰 추가

- `open_window` 반환 전 첫 draw가 일어나므로 Win32 설정은 첫 표시 전에 끝낸다.
- 예제의 `cx.activate(true)`나 [닫기 예제][close-example]의 "마지막 창 닫힘 = 앱 종료"를 트레이 앱에 복사하지 않는다.

### 4.2 게임을 활성 상태로 유지하는 오버레이

- GPUI 시작 전 진행 창은 메인 스레드의 platform Win32 창으로 비활성 표시하고 GPUI 시작 전에 파괴한다.
- **생성·숨김·배치:** 숨김(`show: false`)·비포커스(`focus: false`) `PopUp`으로 열고 `App` 대여 밖에서 `adopt` → `flush_deferred` → `show` 순으로 적용한다([WindowOptions][platform-api], [GPUI Windows][windows-window]). `flush_deferred`는 스레드 대기열 전체를 적용하므로 모든 창이 첫 표시 전 `adopt`되어야 한다. `1×1` 축소 숨김 후 재표시 시 원래 물리 사각형을 복원하고 여러 패널은 단일 작업에서 `await` 없이 직렬 적용한다.
- **입력 모드·DPI:** `Passive`는 `WS_EX_LAYERED | WS_EX_TRANSPARENT`로 클릭 통과([layered][win-layered]), `Interactive`는 `WM_MOUSEACTIVATE`에서 `MA_NOACTIVATE`로 활성화만 막는다(`MA_NOACTIVATEANDEAT`는 클릭도 버림, [메시지 계약][win-mouseactivate]). 숨긴 창은 `CW_USEDEFAULT`에서 시작하므로 첫 배치·모니터 이동 시 [`WM_DPICHANGED`][windows-events] 뒤 `outer_rect` 실측을 확인한다.
- **금지 — `App` 대여 중 Win32 재진입:** `SetWindowPos`·`ShowWindow` 등 동기 메시지 호출을 render/update/observer·`defer`·next-frame·`cx.update`에서 부르지 않는다. `05c9390`은 `display_changed`만 실행기로 미루고([`events.rs:961`][win-set-display]) `WM_MOVE`·`WM_SIZE` 콜백은 여전히 메시지 안에서 동기로 호출한다([`events.rs:199`][win-moved], [`:271`][win-resize]).
- **금지 — raw HWND 장수 참조:** [`IsWindow`][win-iswindow]는 핸들 재사용을 구분 못 하므로 파괴 시 지연 작업·대기를 취소하고 세대를 검사한다.
- **설정 창 예외:** 설정 창만 `adopt` 없는 `WindowKind::PopUp` (`WindowKind::Normal`은 작업 표시줄 노출)으로 열고, `App` 대여 밖에서 `show_settings_window`·`activate_game_after_settings`만 쓴다(`AttachThreadInput`·합성 `Alt` 금지, [`clippy.toml`](../clippy.toml)). `WindowControlArea::Drag`의 [`WM_NCHITTEST`][windows-events] `HTCAPTION` 매핑은 정적 확인이며 실기 이동·전경은 [미검증]이다.

### 4.3 상태 변경을 화면에 반영

- 공유 모델 한 곳에서 상태를 갱신하고 뷰가 관찰한다([Counter][ownership-example]). 순서가 필요한 F3/F4 입력은 모두 적용한 뒤 `notify`를 합친다.

### 4.4 한국어 패널 배치와 스크롤

- UI 토큰은 물리 픽셀로 두고 렌더 직전 논리 픽셀화한다. flex 스크롤은 `.id("scroll").flex_1().min_h_0().overflow_y_scroll()`, 고정 행은 `.flex_shrink_0()`, 줄바꿈 자식은 `.flex_1().min_w_0()`을 쓴다. 고정 높이 행은 `\r`·`\n`을 공백 치환 후 `.truncate()`한다([개행 분리][text-line-split]).
- 짧은 목록은 [일반 스크롤][scroll], 긴 균일 목록은 [`uniform_list`][uniform-example] (콜백이 [측정][uniform-measure]·[렌더][uniform-visible]에서 각각 불리므로 부작용 금지), 가변 높이는 [`list`][list]를 쓴다. `ListState`는 `reset` 대신 [`splice`][list-splice]·[`remeasure_items`][list-measure]를 쓴다. 같은 `Entity<V>`를 형제로 두 번 놓으면 [ID가 충돌][view-identity]한다.
- `05c9390`의 [UAX #14][line-breaks] 한/영 줄바꿈은 실화면 확인 대상([미검증])이며, [`container_query`][grid] 자식은 부모 크기를 정하지 않는다.

### 4.5 클릭, 액션, 단축키 연결

- 비활성 오버레이는 `on_click`/`on_mouse_*` + 세대·전경 필터를 쓰고, `theme::settings_hover`는 기존 `.hover`와 중복 적용 시 패닉한다.
- 스크롤 가능한 `Interactive` 비활성 오버레이는 Windows 비활성 창 스크롤이 꺼져 있을 때를 위해 `track_scroll`과 왼쪽 클릭으로 동작하는 `▲/▼` 버튼을 쓴다.
- **고정 커밋 `on_hover`·`WM_MOUSEMOVE` 함정:** [고정 `div.rs`][div]에서 클릭·드래그 요소는 누른 채 이동 시 내부에서도 `on_hover(false)`가 올 수 있고 Windows `WM_MOUSELEAVE`는 `MouseExitEvent`를 보내지 않는다([`events.rs`][windows-events]). `05c9390`은 미눌림 동일 좌표 `WM_MOUSEMOVE`를 버리므로([`events.rs:372-379`][win-same-move]) 재표시·내용 교체 뒤 강조는 뷰 상태로 정한다(실기 [미검증]).
- 포커스 창 액션은 [입력 예제][input-example] (`actions!`, `bind_keys`, `propagate`)를 따르되, [`KeyBinding::new`][binding] (`clippy.toml` 금지)과 [`Keystroke::parse`][keystroke-parse]는 `&'static str` 전용·패닉 위험 때문에 사용자 단축키에 쓰지 않는다. 게임 전경 입력은 OS 훅 경로만 사용하며 `SendInput`은 훅 콜백 밖 메시지 루프에서만 실행한다.

### 4.6 포커스와 텍스트 입력(v1: 설정 창의 한 줄 입력 칸)

- [`EntityInputHandler`][input-api]·[input.rs][input-example]를 따르며 UTF-16/UTF-8 인덱스를 변환하고, 글자 입력은 `WM_CHAR`·IME에 맡긴다([`parse_char_message`][windows-events]가 제어 문자 제거).
- 오래 유지할 `FocusHandle` ([탭 예제][tab-example])을 두고 조합 중 입력칸 전환은 창 루트 `on_focus`로 Windows `update_ime_enabled`를 거친 뒤 다음 프레임에 포커스를 옮긴다. `paint`에서 `scroll_x` 반영 배치 저장 후 [`invalidate_character_coordinates`][ime-coordinates]를 요청하고 `capture_any_mouse_down`으로 조합 중 제출을 막는다. 실기 한국어 IME·후보창은 [미검증]이다.

### 4.7 비동기 결과와 외부 작업자 이벤트 반영

- 무거운 동기 I/O·파싱·캡처는 백그라운드/작업자 스레드로 넘기고, 결과는 짧은 전경 `update`에서 토큰·세대 검증 후 반영한다(`cx.spawn`은 메인 스레드). `Task` 소유로 취소하고 채널 닫기·종료 신호로 대기를 깬다(`detach`/`.ok()` 남용 금지).

### 4.8 관찰과 구독의 유지·해제

- [`Subscription`][subscription]을 소유 필드에 둔다(render 등록·강한 순환 캡처 금지). `observe_in`·`subscribe_in`·`defer_in`은 마지막 draw/`read` 창으로 [현재 창 선택][with-window]을 하며 창이 닫혔거나 갱신 중이면 [콜백이 생략될 수 있다][in-observer]. 공유 모델에 창별 동작을 두지 않는다.

### 4.9 재사용 컴포넌트 만들기

- 표시 전용은 [TableRow][table-example] (`RenderOnce`), bounds 벡터 그리기는 `canvas` + `PathBuilder` + `paint_path` ([`build`][path-build]는 `Result<Path, Error>`)를 우선 검토한다. 직접 배치·히트박스만 [요소 계약][element-phases] (`request_layout` → `prepaint` → `paint`)을 쓰며 `IntoElement`는 [일괄 구현][element-into]되므로 직접 구현하지 않는다. [`Entity::cached`][view-cached]는 고정 크기 부모([Zed pane][pane-cached]) 전용이다.

### 4.10 멈춘 캡처 이미지와 물리 픽셀 선택

- [`ImageSource::Render`][img-api]의 [`RenderImage`][render-image]는 BGRA 바이트를 그대로 읽는다. [`ObjectFit::Fill`][image-bounds]·[`paint_image`][window-image]·[장치 픽셀 경계][snap-bounds]에 맞춰 1:1 배치하고, 이미지 교체·해제 시 [`App::drop_image`][app] (창 갱신 중엔 `Some(window)`)로 아틀라스 누수를 막는다.

### 4.11 pobb.in 받기와 슬롯별 가져오기 수명

- [`ReqwestClient`][reqwest-ua] UA는 `Exile-GPUI/<버전>`만 쓰며 [`get(..., false)`][http-get]로 리다이렉트를 끄고 2MiB+1바이트 제한과 [10초 타이머][http-timer]를 경주시킨다. [`ReqwestClient::send`][reqwest-cancel]의 abort-on-drop은 응답 핸들까지만 적용된다.

### 4.12 시간과 커서에 따라 패널 숨기기

- 만료·표시 판정은 `core` 순수 상태 기계에 두고 단일 전경 조정 작업의 `background_executor().timer`에 합친다. `Passive` 창은 `cursor_physical`과 마지막 배치 사각형을 비교한다(숨김 `hide`가 `1×1`이므로 HWND 크기 읽기 금지).

### 4.13 경로 그리기와 클릭 통과 트리 도식

- [`canvas`][tree-canvas] + [`PathBuilder`][tree-builder] (`stroke`, `fill`, `move_to`, `line_to`, [`arc_to`][tree-arc]) + [`Window::paint_path`][tree-paint]를 쓴다. `arc_to`의 `sweep: true`는 화면 좌표 기준 시계 방향이며, 캔버스는 GPUI 입력을 받지 않고 배치·표시 중 `App`을 대여하지 않는다.

## 5. GPUI와 컴포넌트 라이브러리의 경계

Zed [crates/ui][zed-ui-manifest]는 `GPL-3.0-or-later`이고 Longbridge `gpui-component` ([스냅샷][component-manifest], [workspace][component-workspace] `b92bb66d148fca10e15d1e3fb77d565ac4d306ec`)는 `gpui-pre =0.3.11` 계열이라 비호환이다. GPUI 기본 요소 조합만 사용한다.

## 6. 실행과 검증

1. `gpui` `test-support`와 [`debug_selector`][debug-selector] (`cfg(test)` 또는 `debug_assertions + test-support`에서만 기록, release 미기록)·[`ScrollEvent`][scroll-event]로 결정론적 시험을 작성한다. 시스템 글꼴 의존 시험은 미설치 시 실패한다.
2. 전체 검증은 [AGENTS.md](../AGENTS.md), CI는 [ci.yml](../.github/workflows/ci.yml), 창·훅 실측은 `overlay_check`·`hook_check`, 남은 실게임 필수 점검은 [owner-checks-todo.md](owner-checks-todo.md)를 따른다.
3. 정적 확인·자동 시험·PoE 없는 Win32 실측은 게임 증거가 아니며, 재진입 패닉 부재가 resize/move 드롭 부재를 뜻하지 않는다. 프레임 시간과 표시 지연(DWM 합성 전환)은 별개이며 고정 커밋 갱신 전 결과를 이월하지 않는다.

## 7. 업스트림·외부 예제에서 복사하면 안 되는 부분

- 업스트림 `App::open_window`는 `Result<WindowHandle<V>>`를 반환하지만 비활성 오버레이 래퍼는 첫 표시 전 `adopt` 흐름에 맞춰 캡슐화한다.
- [Oracle `sync_window`][oracle-app] (숨김 후 축소 순서)와 [`Win32Overlay::wrap`][oracle-win32] (이전 프로시저 교체 실패 미검증)는 그대로 복사하지 않는다.

## 8. 문서 유지보수

- **불변 규칙과 계약만 유지:** 앱 내부 파일·심볼 목록이나 기능 규칙은 문서에 두지 않고 `crates/` 코드·주석에 둔다. 창·입력 정책이나 GPUI 계약·금지 규칙이 바뀔 때만 §1·§4를 고친다.
- **절 번호 고정:** `§1`~`§8`과 `§4.1`~`§4.13` 번호는 [`clippy.toml`](../clippy.toml)과 코드 주석이 참조하므로 재정렬하지 않는다. §1 규칙 블록은 10줄 이내로 유지한다.
- **GPUI 고정 커밋 갱신 시:** `Cargo.toml`·`Cargo.lock`·`rust-toolchain.toml`·[AGENTS.md](../AGENTS.md)·이 문서의 SHA를 함께 대조하고, 아래 근거 링크의 줄 범위와 본문 주장을 새 소스에서 확인한 뒤 `pwsh -NoProfile -File tools/check-docs.ps1`로 검증한다.
- **갱신 이력 (`b54cc1d` → `05c9390`, 2026-11-25, Rust `1.98.1` → `1.100.0`):** `Element`→`IntoElement` 일괄 구현·비제네릭 `Path`(§4.9), `Keystroke::parse` `&'static str`(§4.5), `ScrollEvent`·`debug_selector` 조건(§6), `add_fonts` generation 무효화(§3), UAX #14 줄바꿈(§4.4), 모니터 변경 통지 실행기 지연(`#66855`, §4.2), 동일 좌표 `WM_MOUSEMOVE` 드롭(`#55739`, §4.5) 반영.

## 근거 링크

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
[zed-ui-manifest]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/ui/Cargo.toml
[component-manifest]: https://github.com/longbridge/gpui-kit/blob/b92bb66d148fca10e15d1e3fb77d565ac4d306ec/crates/component/Cargo.toml
[component-workspace]: https://github.com/longbridge/gpui-kit/blob/b92bb66d148fca10e15d1e3fb77d565ac4d306ec/Cargo.toml
[oracle-app]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/app.rs
[oracle-win32]: https://github.com/mttzzz/poe2-oracle/blob/25b75b5e5c5e456e1557eacbfc0beaf0f1f472b4/crates/poe2-oracle/src/platform/win32.rs
[img-api]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/elements/img.rs#L36-L42
[render-image]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/assets.rs#L42-L75
[image-bounds]: https://github.com/zed-industries/zed/blob/05c93905c57a70f4177a59281dd096ddcaf4a3fd/crates/gpui/src/style.rs#L44-L54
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
