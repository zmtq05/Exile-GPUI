# Exile-GPUI UI/UX 개선 Implementation Plan

> 각 Task는 한 에이전트가 맡는다. 파일 소유는 아래 "파일 소유"를 따르고, 두 Task가 같은 파일을 동시에 고치지 않는다. 단계는 체크박스(`- [ ]`)로 추적한다.

**Goal:** [UI/UX 개선 설계](../designs/2026-11-27-ui-ux-improvements.md)(이하 "설계")의 묶음 1·2와 묶음 3의 `3-B`·`3-C`를 구현한다. 설계 §3의 보류 항목(`3-A`, 스크롤 인디케이터, 실시간 미리보기)은 구현하지 않는다.

**Architecture:** 모든 변경은 `crates/app`에 있다. `crates/core`, `crates/platform`, `settings.toml` 스키마는 바꾸지 않는다(설계 §5). 창 사각형 계산은 지금 있는 `app::overlay`·`app::windows`에 그대로 둔다.

**Tech Stack:** Rust 1.100.0(`rust-toolchain.toml`), edition 2024. GPUI는 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`(`Z:/packages/cargo/git/checkouts/zed-a70e2ad075855582/05c9390`), `tray-icon 0.25.1`, `muda 0.20.0`. 새 의존성은 추가하지 않는다.

**Spec:** 설계 문서와 리뷰 기록([1차](../reviews/2026-11-27-ui-ux-improvements-review.md), [재검토](../reviews/2026-11-27-ui-ux-improvements-rereview.md)). 설계 §10 결정표가 리뷰 결론의 기준이다.

## 기준선

- 작업 트리: `Z:/worktrees/antigravity/Exile-GPUI/ui_ux_improvements`, 브랜치 `ui_ux_improvements`, `main` `ccb4c3b`에서 출발.
- 2026-11-27 Z: 여유 공간 445G. 이 작업 트리는 자체 `target/`을 쓴다.
- 2026-11-27 출발점 전체 검사(에이전트 실행, 이 작업 트리, 설계·계획 문서 외 변경 없음):
  - `cargo build --workspace`: 종료 0.
  - `cargo test --workspace --no-fail-fast`: 종료 101. 실패는 `datapack-build`의 두 시험 파일뿐이다.
    - `tests/tree.rs`: `offline::*` 7건 실패(2건 통과).
    - `tests/wiki_map.rs`: `offline::local_fixture_*` 2건 실패(24건 통과).
    - 실패 메시지는 로컬 시험 서버가 상대 EOF를 읽다 OS 오류 10060(TimedOut)을 낸 것이다(`tree.rs:86`). 이 작업과 무관한 기존 실패로 보고 고치지 않는다.
    - `exile-app`·`exile-core`·`exile-platform` 시험은 모두 통과했다.
  - `cargo clippy --workspace --all-targets -- -D warnings`: 종료 0.
  - `cargo fmt --all --check`: 종료 0.
- Task 7의 전체 검사는 위 9건을 뺀 나머지가 통과하는지로 판정한다.

## Global Constraints

- **보존:** 커밋·푸시하지 않는다(소유자가 따로 요청할 때만). 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`, `KakaoClient*.txt`, `docs/reviews/`, 루트의 추적되지 않는 측정 CSV·도구. 실제 로그 원문·캐릭터명·계정·채팅을 문서·픽스처에 옮기지 않는다.
- **검증 기록:** 실행하지 않은 빌드·시험·UI·IME·게임 점검은 [미검증]으로 적는다. 자동 시험, 에이전트 대조, 소유자 게임 보고를 섞지 않는다.
- **Task 중 검사 금지:** Task 1~6은 빌드·시험·clippy·fmt를 돌리지 않는다. 전체 검사는 Task 7에서 한 번 한다.
- **단순성:** 요구를 만족하는 가장 단순한 형태로 만든다. 시험을 위한 단일 구현 trait·래퍼·대형 OS 모의 객체를 만들지 않는다. 설정한 값을 그대로 다시 확인하는 시험(색·문구)은 쓰지 않고 판정 로직을 시험한다(설계 §9, 재검토 R4).
- **선택자:** `character-gems`, `character-set-{i}`, `character-tree-{i}`, `character-delete-{number}`, `settings-*`, `search-row-*`, `calibrate-*`, `purchase-*`, `guide-*` `debug_selector`를 유지한다(설계 §4).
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
- **hover 정책(설계 §6.2):** hover와 `cursor_pointer()`는 설정 창(`SettingsWindow`, `CharacterSettings`, `SettingsEdits`)에만 붙인다. 공용 `theme::button`·`theme::checkbox`에는 넣지 않는다. 기존 `SearchMenu`·`ItemMenuWindow` 줄 hover는 그대로 둔다. 그 밖의 비활성 오버레이에는 hover를 새로 넣지 않는다.

## 공유 계약 (Task 2가 만들고 Task 3·4가 쓴다)

Task 2~4는 동시에 진행한다. 아래 이름과 시그니처는 고정이며, Task 3·4는 Task 2의 구현을 기다리지 않고 이 계약대로 호출한다.

```rust
// crates/app/src/ui/theme.rs
/// 설정 창 전용 버튼. `Disabled`가 아니면 `cursor_pointer()`와 hover 강조를 더한다.
pub fn settings_button(label: impl Into<SharedString>, kind: ButtonKind, theme: &Theme, scale: f32) -> Div;
/// 설정 창의 클릭 가능한 행·체크박스 컨테이너에 `cursor_pointer()`와 hover 테두리(`#4A4A4A`)를 더한다.
pub fn settings_hover(element: Div, scale: f32) -> Div;
```

## 파일 소유

| Task | 단독으로 고치는 파일 |
| --- | --- |
| 1 TextInput | `crates/app/src/ui/text_input.rs`, `crates/app/tests/text_input.rs` |
| 2 테마·가이드 줄 | `crates/app/src/ui/theme.rs`, `crates/app/tests/guide_panel.rs` |
| 3 캐릭터 탭 | `crates/app/src/ui/character_settings.rs`, `crates/app/src/app/slots.rs`, `crates/app/tests/character_settings.rs`, `crates/app/tests/slots.rs` |
| 4 설정 창 | `crates/app/src/ui/settings_window.rs`, `crates/app/src/ui/settings_edit.rs`, `crates/app/tests/settings_window.rs` |
| 5 omni 창 | `crates/app/src/ui/search_menu.rs`, `crates/app/src/ui/item_menu.rs`, `crates/app/src/ui/gem_links.rs`, `crates/app/src/app/windows.rs`, `crates/app/src/app/item_menu.rs`, `crates/app/src/app/mod.rs`, `crates/app/src/app/coordinator/menu.rs`, `crates/app/src/app/coordinator/panels.rs`, `crates/app/src/omni.rs`, `crates/app/src/overlay.rs`, `crates/app/src/app/tests.rs`, `crates/app/tests/search_menu.rs`, `crates/app/tests/item_menu.rs` |
| 6 오버레이·트레이 | `crates/app/src/ui/tree_view.rs`, `crates/app/src/ui/acquire_popup.rs`, `crates/app/src/ui/calibrate.rs`, `crates/app/src/ui/toast.rs`, `crates/app/src/tray.rs`, `crates/app/src/app/coordinator/mod.rs`, `crates/app/tests/calibrate.rs`, `crates/app/tests/acquire_popup.rs`, `crates/app/tests/notices.rs` |
| 7 통합 | `docs/gpui-guide.md`, `docs/ingame-checklist.md`, 이 계획서의 기준선·결과 |

다른 Task의 파일을 고쳐야 하면 그 파일을 고치지 말고 필요한 변경을 보고한다. 통합 단계(Task 7)에서 반영한다.

## Wave 1 (Task 1~6 동시 진행)

### Task 1: `TextInput` 클립보드·가로 스크롤 (설계 1-A)

- [ ] `on_key_down`에서 조합 중이 아니고 `alt`/`platform`/`function`/`shift`가 눌리지 않았을 때 `Ctrl+C`·`Ctrl+X`·`Ctrl+V`를 처리한다. 클립보드는 `cx.write_to_clipboard(ClipboardItem::new_string(..))`와 `cx.read_from_clipboard().and_then(|i| i.text())`를 쓴다. 붙여넣기와 잘라내기는 `replace_text_in_range(None, ..)`를 거쳐 기존 `single_line` 필터를 탄다.
- [ ] `scroll_x: Pixels`를 추가한다. 기존 패턴대로 prepaint에서 계산하고 paint에서 기록한다. 커서가 보이게 `scroll_x`를 조정하고, 텍스트가 칸보다 좁으면 0으로 되돌린다. 텍스트·선택·커서를 `scroll_x`만큼 옮겨 그린다.
- [ ] `index_for_mouse_position`·`bounds_for_range`·`character_index_for_point`에 `scroll_x`를 반영한다.
- [ ] 시험(`tests/text_input.rs`):
  - `Ctrl+C`/`V`/`X`
  - `Ctrl+A` → `Ctrl+V`가 선택 전체를 바꾸는지
  - 붙여넣은 제어 문자가 지워지는지
  - 조합 중에는 무시되는지
  - 스크롤된 상태에서 마우스 위치 → 인덱스와 `bounds_for_range`가 화면 좌표와 맞는지

### Task 2: 테마 헬퍼·체크박스·아이콘-단어 결합 (설계 2-A, 3-B)

- [ ] 위 "공유 계약"의 `settings_button`·`settings_hover`를 만든다. `theme::button`·`theme::checkbox`에는 hover를 넣지 않는다.
- [ ] `theme::checkbox`를 14px(14pt 기준, `theme.px`)로 키우고, 체크 표시를 `ACCENT` 테두리 안에 2px 안쪽 여백을 둔 채움 사각형으로 바꾼다.
- [ ] `rich_line`: `SpanKind::Icon(_)` 바로 뒤에 텍스트 스팬이 오면 다음처럼 묶는다.
  - 첫 공백 전 조각이 `chars().count() <= 8`이면 아이콘과 그 조각을 `div().flex().items_center().flex_shrink_0().max_w_full()` 하나로 묶는다.
  - 8글자를 넘거나 공백이 없는 긴 구간이면 아이콘과 첫 1글자만 묶는다.
  - 나머지는 기존 `styled_run` 규칙(하이라이트·`direction_glyph`)대로 흘린다.
  - 나누는 위치는 순수 함수로 계산한다(예: 결합할 바이트 길이를 돌려주는 함수).
- [ ] 시험: 나누는 위치 함수(짧은 단어, 공백 없는 긴 구간, 8글자 경계, 다중 바이트 한글)를 시험한다. 지금 `guide_panel` 시험의 선택자와 동작은 유지한다.

### Task 3: 캐릭터 탭 (설계 1-C, 2-B 캐릭터 탭)

- [ ] `RuleLayout`과 구분선 `canvas` 그리기를 지운다. 왼쪽 열 구분선은 `div().w_full().h(theme.px(1., scale)).bg(theme::BORDER).flex_shrink_0()`로 바꾼다. 두 열 사이에는 1px 세로 구분선(`#3A3A3A`)을 둔다. 크기 0인 `canvas`에는 `DeleteHold`용 캡처 단계 `MouseMoveEvent` 감시만 남긴다.
- [ ] `gem_row` 사이에 하단 여백과 1px 구분선을 넣는다. `젬` 머리글 옆에 `전체`/`미획득` 토글을 둔다(뷰 로컬 `unacquired_only`, `!gem.acquired`). 막별 헤더는 만들지 않는다.
- [ ] `스킬 세트`·`트리` 제목 옆에 `모두`/`해제` 버튼을 둔다. 활성 조건은 지금의 개별 체크박스와 같다(`writable`, PoB 항목 수 일치). `CharacterEvent::SkillSetsAll(bool)`·`TreesAll(bool)`을 추가하고 `app/slots.rs`에서 한 번에 반영·저장한다. 체크박스 라벨에는 `.flex_1().min_w_0()`을 준다.
- [ ] 가져오기 버튼 문구를 `"클립보드 → 새 슬롯"`·`"클립보드 → 현재 슬롯"`으로 바꾼다.
- [ ] `DeleteHold::release`가 `DeleteRelease::Confirmed(u8) | TooShort | Canceled`를 돌려주게 바꾼다.
  - 창이 활성이고, 세대가 같고, 버튼 안에서 500ms 미만으로 뗐을 때만 `TooShort`로 판정한다. 이때 힌트 `"삭제하려면 0.5초 길게 누르세요"`를 보인다.
  - 힌트는 다음 조작, 삭제, 탭 전환 때 지운다.
- [ ] 이 뷰의 버튼·클릭 행·체크박스 컨테이너에 `settings_button`·`settings_hover`를 쓴다(공유 계약).
- [ ] 시험: `DeleteHold` 세 분기와 힌트 해제, `미획득` 필터, 일괄 선택 저장, 기존 선택자 유지.

### Task 4: 설정 창 (설계 2-B 화면·입력·고급, 드래그)

- [ ] `화면` 탭의 글꼴 입력 관찰자가 조합 중이 아닐 때 `filtered_fonts`를 갱신하게 한다(대소문자 무시 부분 일치). `uniform_list`는 `filtered_fonts`를 그린다. 일치가 없으면 `"일치하는 글꼴 없음"`을 보인다. `화면` 탭에 들어올 때 현재 글꼴이 결과에 있으면 `scroll_to_item`을 부른다.
- [ ] `guide_fade == false`이면 `− N초 +` 버튼을 `Disabled`로, 초 문구를 `MUTED_TEXT`로 그린다.
- [ ] `field_row`를 2줄로 바꾼다. 1행은 라벨 180px과 `.flex_1()` 컨트롤, 2행은 라벨 폭만큼 들여 쓴 `MUTED_TEXT` 도움말이다. `apply_band`는 `saving`일 때 `"저장 후 재시작 중…"`으로 표시한다.
- [ ] 설정 창 상단 제목 영역에 `WindowControlArea::Drag`를 둔다(`is_movable: true`는 Task 5가 `overlay.rs`에서 켠다). 작업 영역 클램프와 위치 저장은 하지 않는다.
- [ ] 이 두 파일의 버튼·클릭 행·체크박스 컨테이너에 `settings_button`·`settings_hover`를 쓴다(공유 계약).
- [ ] 시험(`tests/settings_window.rs`): 글꼴 필터(조합 중 제외, 빈 결과), 자동 숨김을 끄면 `−`/`+`가 비활성이 되는지.

### Task 5: omni 창 — 검색·아이템 메뉴 폭, 젬 링크 (설계 1-B, 1-D, 3-C)

- [ ] 1-D: `menu_width(font_size, client_width) = (360 * font_size).div_ceil(14).min(client_width)`로 바꾸고, `window_height` 상한을 `(480 * font_size).div_ceil(14)`로 바꾼다. `menu_rect_at`·`cursor_menu_rect`는 폭을 인자로 받는다. 아이템 메뉴는 `ItemMenuWindow::width(font_size, client_width)`(기준 240)를 쓴다. 클라이언트 경계 보정은 기존 `clamp_into`를 쓴다.
- [ ] 1-B: `GemLinksView`의 `GemLabel`을 1px 칩으로 감싸고, 대상 젬은 굵게 하고 `ACCENT` 테두리를 준다. 제목 아래와 그룹 사이에 1px 구분선(`#3A3A3A`)을 둔다.
- [ ] 3-C:
  - `Coordinator::handle_omni_input`이 `Press | Pending`일 때 `cursor_physical()`을 읽어 `route_omni_press`에 인자로 넘긴다. `route_omni_press`는 그 값을 `MenuState::begin_omni`에 넘겨 저장한다. `route_omni_press` 안에서 OS 함수를 부르지 않는다.
  - `gem_links_rect(client, font_size, content_height, cursor)`의 폭은 `(400 * font_size).div_ceil(14).min(client.width)`다. 커서가 있으면 `(+16, +16)`에 두고 `clamp_into`로 경계를 맞추고, 없으면 중앙에 둔다.
  - `GemLinksWindow::open`과 `place`는 같은 `font_size`·`cursor`로 이 함수를 부른다.
- [ ] `overlay::open_settings_window`의 옵션을 `is_movable: true`로 바꾼다(Task 4의 드래그용). 오버레이 공용 `hidden_options`는 바꾸지 않는다.
- [ ] 시험:
  - `menu_width`·`window_height` 상한의 글꼴별 값과 클라이언트 상한
  - `ItemMenuWindow::width`
  - `gem_links_rect`의 폭 비례·커서 배치·경계 클램프·중앙 폴백
  - `route_omni_press`가 첫 누름 좌표를 저장하고 이후 단계에서 바꾸지 않는지
  - 지금 `route_omni_press`·`begin_omni`를 부르는 시험은 고정 좌표나 `None`을 넘기도록 고친다.

### Task 6: 인게임 오버레이·트레이 (설계 2-C)

- [ ] `TreeView` 하단에 보조색 한 줄 바를 둔다. 내용은 모드(`기본`/`전체 보기`/`전직 N`), 범례(`● 유지` 흰색·`● 추가` 초록·`● 제거` 빨강, 기존 `theme.rs` 색 상수), 힌트 `Q/E 단계 · W 전체 · 1-4 전직 · Alt 숨김 · 우클릭 이동 · 휠클릭 초기화`다. 클릭 통과 동작(가이드 §4.13)은 그대로 둔다.
- [ ] `AcquireView` 상단에 12px 드래그 그립 바를 둔다(`✕` 왼쪽). 기존 빈 곳 드래그는 유지한다. `checked == true`인 행 이름에 `opacity(0.55)`를 준다. hover는 넣지 않는다.
- [ ] `CalibrateView`:
  - 캡처 원본 기준 선택 크기 `{w} × {h} px`를 표시한다. `const MIN_SELECTION_PX: u32 = 8`보다 작으면 오류색 `"최소 8×8 px 이상 선택하세요"`를 보인다. 기존 인라인 `8` 비교도 이 상수로 바꾼다.
  - `←`/`→` 버튼으로 패널을 우측 상단과 좌측 상단 사이에서 옮긴다(뷰 로컬 `panel_left`).
- [ ] `NoticeView`: `NoticeLevel::Error`이면 패널 테두리를 `#B23A2E`로 한다.
- [ ] 트레이:
  - `디버그 패널`·`로그 읽기 멈춤`을 `CheckMenuItem`으로 바꾸고, `Tray`가 핸들을 보관한다.
  - `Tray::sync(debug_open: bool, paused: bool)`는 마지막 값과 다를 때만 `set_checked`를 부른다. `coordinator/mod.rs`가 트레이 명령 처리 뒤와 훅 이벤트 처리 뒤에 이를 부른다. 단축키 경로(`app/mod.rs`의 `toggle_debug`)는 고치지 않는다.
  - `attach_game`·`detach_game`에서 `set_tooltip`으로 `Exile-GPUI (연결됨)`·`Exile-GPUI (대기 중)`을 설정한다.
- [ ] 시험: `CalibrateState`의 선택 크기·`MIN_SELECTION_PX` 판정, `Tray::sync`가 바뀐 값만 반영하는지(가능하면 순수 비교 함수로 분리). 색·문구 확인 시험은 쓰지 않는다.

## Wave 2

### Task 7: 통합·문서·전체 검사

- [x] Task 1~6이 보고한 다른 소유 파일 변경을 반영한다. 진행 중에 `session.rs`(Task 3), `tests/calibration_store.rs`·`tests/debug_sections.rs`(Task 5)를 소유자 없는 파일로 확인해 각 Task에 배정했다.
- [x] [GPUI 실전 가이드](../gpui-guide.md)를 갱신한다(가이드 §8): §2, §4.2, §4.5, §4.6.
- [x] [게임 안 점검표](../ingame-checklist.md)에 "UI/UX 개선" 절을 추가한다. 소유자 점검은 모두 [미검증]이다.
- [x] 전체 검사(2026-11-27, 에이전트 실행):
  - `cargo build --workspace`: 종료 0.
  - `cargo test --workspace --no-fail-fast`: 실패는 기준선과 같은 `datapack-build` 9건(`tests/tree.rs` 7건, `tests/wiki_map.rs` 2건)뿐이고 나머지는 통과했다.
  - `cargo clippy --workspace --all-targets -- -D warnings`: 종료 0.
  - `cargo fmt --all --check`: 종료 0.
  - 통합 중 고친 것:
    - 설정 창 닫기 버튼: hover를 두 번 지정해 GPUI가 패닉했다. `settings_hover`를 빼고 `cursor_pointer()`만 남겼다.
    - 글꼴 스크롤 시험: 시험 창 배율 2.0에서는 대상 글꼴이 이미 보여 스크롤하지 않는데, 이를 실패로 판정했다. 합성 글꼴 64개와 고정 뷰포트로 바꿨다.
- [x] `reviewer` 최종 점검 결과: P0 없음.
  - 반영: 가로 스크롤된 입력에서 IME 후보창 좌표가 입력 칸 밖으로 나가던 문제. `bounds_for_range`가 좌표를 입력 칸 안으로 제한하고 회귀 시험을 추가했다. 이후 위 전체 검사를 다시 돌렸다.
  - 반영하지 않음:
    - 클립보드를 App 대여 중에 호출하는 점: 고정 GPUI의 일반 사용 방식이고, 가이드 §1의 4번은 `SetWindowPos`·`ShowWindow` 계열을 대상으로 한다.
    - 48px 글꼴과 높이 400px 클라이언트에서 보정 패널 버튼이 화면 밖으로 밀리는 점: 그런 클라이언트 크기가 실제로 쓰이지 않는다고 봤다.
    - 큰 글꼴에서 젬 링크 그룹이 잘리는 점, 메뉴 행이 두 줄로 감기는 점: 소유자 점검표의 "배율·큰 글꼴" 항목에서 확인한다([미검증]).
