# UI/UX 개선 설계 (묶음 1·2·3)

*   **Author:** zmtq05
*   **Status:** 재검토 반영, 구현 준비 완료
*   **Date:** 2026-11-27
*   **기준 문서:** [Exile-GPUI 설계](exile-gpui.md), [UI 개편 설계](2026-11-20-ui-redesign.md), [Phase 6 통합 설정 설계](2026-11-26-phase6-settings.md), [Phase 6 아이템 링크 메뉴 설계](2026-11-26-phase6-context-menu.md), [GPUI 실전 가이드](../gpui-guide.md)
*   **리뷰 기록:** [1차 리뷰](../reviews/2026-11-27-ui-ux-improvements-review.md), [재검토](../reviews/2026-11-27-ui-ux-improvements-rereview.md)

## 1. 의도

[UI 개편 설계](2026-11-20-ui-redesign.md) 반영과 Phase 5(패시브 트리 도식·젬 링크), Phase 6(아이템 링크 메뉴·통합 설정) 구현까지 마친 뒤 전체 UI 코드를 점검한 결과, 입력·가독성 결함과 상호작용 피드백 부족, 당시 초안으로 남긴 배치(`캐릭터` 항목·`보정` 조작 창 등)가 여러 화면에 걸쳐 남아 있다.

이 문서는 묶음 1(결함·핵심 사용성 수정), 묶음 2(조작성·시각 피드백 강화), 묶음 3(v1 범위 밖 확장 검토)의 초안을 2026-11-27 리뷰·재검토 및 소유자 결정으로 다듬은 구현 기준이다. 단순성·비용 대비 효용 검토에 따라 `[ui]` 신규 설정 3종(`3-A`), 공용 커스텀 스크롤 인디케이터(`2-A`), `화면` 탭 실시간 가이드 미리보기(`2-B`)는 보류하고, 확정된 항목만 구현한다.

## 2. 목표

*   **UX1. 입력·편집과 한국어 가독성 결함 해소:** `TextInput`의 클립보드 편집(`Ctrl+C`/`V`/`X`)·가로 스크롤 지원, 젬 링크 창의 한국어 젬 이름 구분, 설정 창 `캐릭터` 항목의 구분선 겹침 수정 및 젬/세트 조작성 개선, 검색·아이템 링크 메뉴 크기의 글자 크기 비례 스케일링.
*   **UX2. 설정 창과 공용 컨트롤의 피드백·탐색성 개선:** 활성 설정 창 버튼·선택 행의 커서/hover 보강, 체크박스 시인성 강화, 글꼴 실시간 필터·현재 글꼴 스크롤, `입력`·`고급` 행 레이아웃 정리, 설정 창 드래그 이동 지원.
*   **UX3. 인게임 오버레이와 트레이의 조작 편의성 강화:** 트리 도식의 현재 모드·범례·단축키 힌트 표시, 획득함 팝업 상단 드래그 핸들과 체크 완료 행 감쇠, 보정 화면 선택 크기 표시·조작 창 위치 전환, 오류 알림 테두리 구분, 트레이 메뉴 체크 상태·연결 상태 툴팁 반영.
    (현행: 푸터 제거, 전직 표시는 헤더로 이동. 2026-12-01, [설계](exile-gpui.md#94-위치-계산과-그리기))
*   **UX4. v1 미니멀·비활성 원칙을 해치지 않는 범위의 확장:** 가이드 인라인 아이콘-단어 줄바꿈 결합, 젬 링크 창 폭 스케일링 및 커서 기준 배치.

## 3. 범위 밖 (보류 항목 포함)

*   **가이드 표시 `[ui]` 신규 설정 3종(`guide_width`, `guide_bottom_margin_pct`, `panel_opacity`) 보류:** 기존 가이드 너비 `640`·하단 `2%`([UI 개편 설계](2026-11-20-ui-redesign.md) §5.4)와 배경 불투명도 `0.92`(같은 문서 §5.1)를 유지한다. [AGENTS.md](../../AGENTS.md) 단순성 원칙(수동 TOML 패처 확장 최소화)에 따라 보류하며, 실제 필요가 확인될 때 개별로 추가한다.
*   **공용 커스텀 스크롤 인디케이터(2-A) 및 `화면` 탭 실시간 가이드 미리보기(2-B) 보류:** 구현·유지 비용 대비 효용을 고려해 보류한다.
*   **`TextInput` 실행 취소(undo) 기록:** 한 줄 설정 입력 칸 범위 밖이다.
*   **설정 창 이동 시 작업 영역 클램프 및 위치 저장:** 일반 창 이동만 다루고 작업 영역 클램프·영구 위치 저장은 범위 밖이다.
*   **`캐릭터` 탭 젬 목록의 막별 묶음 헤더:** 젬마다 막 후보가 여럿이라(`crates/core/src/acquire.rs`), 평면 목록 + `전체`/`미획득` 필터 + 행 구분선까지만 둔다.
*   **단어 색·젬 색의 사용자 팔레트 편집:** [UI 개편 설계](2026-11-20-ui-redesign.md) §3과 같이 고정 팔레트를 유지한다.
*   **게임 중 오버레이의 창 활성화·키보드 포커스 전환:** 일반 설정 창 예외(`platform::window::show_settings_window`) 하나만 유지하며, 게임 중 오버레이는 비활성(`WS_EX_NOACTIVATE`, `MA_NOACTIVATE`) 원칙을 바꾸지 않는다.
*   **신규 기능 추가:** 앱 내 가이드 편집기, 채팅 매크로, 재조합/도유 도구, 폴더 선택 대화상자는 다루지 않는다.
*   **외부 GPUI 위젯 라이브러리 도입:** 기존 `crates/app/src/ui/theme.rs` 조합 패턴을 유지한다.
*   **`입력`·`고급` 설정의 실시간 재적용:** [Phase 6 통합 설정 설계](2026-11-26-phase6-settings.md) §6.1과 같이 저장 후 재시작으로 적용한다.

## 4. 실패로 보는 경우

*   게임 중 어떤 오버레이도 게임 전경을 가져간다(`App::activate`·`Window::activate_window` 사용 포함).
*   비활성 오버레이에서 숨김 뒤 재표시나 내용 교체 직후, 정지된 커서 때문에 잘못된 hover 강조가 선택 상태처럼 보인다([GPUI 실전 가이드](../gpui-guide.md) §4.5).
*   `TextInput`의 `Ctrl+C`/`V`/`X` 또는 가로 스크롤이 한국어 IME 조합(`marked_range`)이나 후보창 좌표(`bounds_for_range`)를 망가뜨린다.
*   큰 글꼴(예: 24~48px)이나 좁은 게임 클라이언트에서 검색 메뉴·아이템 링크 메뉴·설정 창·보정 조작 창·젬 링크 창이 잘리거나 겹친다.
*   기존 자동 시험(`crates/app/tests/*`)이 의존하는 `debug_selector` 이름이나 동작 계약을 예고 없이 깨뜨린다. 특히 `character-gems`, `character-set-{i}`, `character-tree-{i}`, `character-delete-{number}` 및 기존 `settings-*`, `search-row-*`, `calibrate-*`, `purchase-*`, `guide-*` 선택자를 유지해야 한다.

## 5. 제약

*   **GPUI 기준:** Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로 판단하며, [GPUI 실전 가이드](../gpui-guide.md) §1 "반드시 지킬 규칙" 1~9를 따른다.
*   **계층 분리:** 순수 도메인 규칙은 `core`, Win32 창 스타일·클립보드/트레이 플랫폼 동작은 `platform`(또는 기존 `app::tray`), GPUI 뷰·상태는 `app`에 둔다. 기존 창 사각형 좌표 계산(`overlay::guide_rect`, `overlay::gem_links_rect`, `app::windows::menu_rect_at`, `app::windows::cursor_menu_rect`)은 단순성 원칙에 따라 `app`에 그대로 유지하며, 이 설계에서는 `crates/core`와 `settings.toml` 스키마를 바꾸지 않는다.
*   **단순성:** 단위 테스트를 끼워 넣기 위한 단일 구현 trait이나 대형 OS 모의 객체를 추가하지 않고, `theme.rs` 공용 헬퍼 수준으로 단순하게 유지한다.
*   **문서 동기화:** 구현 시 [GPUI 실전 가이드](../gpui-guide.md) §2의 파일·심볼이나 창·입력 정책이 바뀌면 같은 변경에서 가이드도 갱신한다(가이드 §8).

## 6. 검토한 방식과 기존 결정과의 관계

### 6.1 젬 링크 젬 이름 구분 방식

| 방식 | 결정 | 장점 | 단점 |
| --- | --- | --- | --- |
| 1px 칩 테두리 + 대상 젬 강조 테두리/굵게 | **채택 (구현 후 게임 비교)** | 공백이 많은 한국어 젬 이름이 한눈에 분리되고 대상 젬이 명확하다. | 칩 여백만큼 가로·세로 크기가 소폭 늘어난다. 실제 게임 화면에서 `·` 구분점 대비 산만하지 않은지 확인한다(`[미검증]`). |
| `·` 구분점 삽입 | 보류 (대안) | 폭 변화가 거의 없다. | 젬 색과 구분자 색이 섞여 칩보다 덩어리 인지가 약하다. |
| 젬을 세로 한 줄씩 나열 | 기각 | 구분은 가장 명확하다. | 링크 그룹이 여럿일 때 창 높이가 과도하게 커진다. |

### 6.2 비활성 오버레이의 hover 정책

클릭을 받는 비활성 오버레이는 `SearchMenu`, `ItemMenuWindow`, `AcquireView`, `GuideSelect`, `CalibrateView`, `NoticeView` 여섯 가지다. [GPUI 실전 가이드](../gpui-guide.md) §4.5에 따라 고정 커밋 `05c9390`은 버튼을 누르지 않았고 마지막 좌표와 같은 `WM_MOUSEMOVE`를 버리므로, 포인터가 정지한 채 내용이 바뀌거나 숨겼던 창이 다시 보이면 hover 상태가 남을 수 있다. 따라서 **기존 팝업 메뉴(`SearchMenu`, `ItemMenuWindow`)를 뺀 모든 비활성 오버레이에는 hover를 추가하지 않는다.**

| 대상 | 결정 | 이유 |
| --- | --- | --- |
| 활성 설정 창(`SettingsWindow`, `CharacterSettings`, `SettingsEdits`) | **전용 헬퍼로 hover + `cursor_pointer()` 추가** | 일반 창이므로 hover 피드백의 이점이 크고 정지 커서 오인 문제가 적다. |
| 기존 팝업 메뉴(`SearchMenu`, `ItemMenuWindow`) | **기존 줄 hover 유지** | `ItemMenuWindow`와 `SearchMenu`는 이미 줄에 hover 강조를 두고 있으며, 선택 상태가 남는 목록이 아니다. |
| 비활성 오버레이(`AcquireView`, `GuideSelect`, `CalibrateView`, `NoticeView`) 및 공용 `theme::button`·`theme::checkbox` | **hover 없음** | 재표시·키보드(`1`~`9`) 토글 뒤 잘못된 강조가 선택 상태로 오인될 위험을 막는다. `guide_select.rs`·`calibrate.rs`·`toast.rs`가 `theme::button`을, `acquire_popup.rs`가 `theme::checkbox`를 함께 쓰므로 두 공용 헬퍼 자체에는 hover를 넣지 않는다. |

### 6.3 설정 창 이동 방식

현재 `open_settings_window`(`crates/app/src/overlay.rs`)는 `WindowKind::PopUp`에 `is_movable: false`를 사용한다.

| 방식 | 결정 | 비고 |
| --- | --- | --- |
| `is_movable: true` + 제목 영역 `WindowControlArea::Drag` | **채택 (실환경 확인 조건부)** | 고정 `gpui_windows` hit-test는 `is_movable`일 때 `WindowControlArea::Drag`를 `HTCAPTION`으로 돌려주고, `PopUp`은 `WS_EX_TOOLWINDOW \| WS_EX_TOPMOST`로 만들어진다(정적 확인). 실제로 이동되고 작업 표시줄 단추가 숨은 채 남는지는 §8.2에서 확인한다(`[미확인]`/`[미검증]`). |
| 커서 좌표 + `request_place` 직접 드래그 폴백 | 조건부 대안 | API(`overlay::request_place`)는 있으나 `SettingsWindow`용 드래그 로직은 현재 구현되어 있지 않다. `HTCAPTION`이 `PopUp`에서 동작하지 않을 때만 구현을 검토한다. |

작업 영역 클램프와 설정 창 위치 저장은 단순성 원칙에 따라 범위 밖(§3)으로 둔다.

### 6.4 젬 링크 창 위치

| 방식 | 결정 | 장점 | 단점 |
| --- | --- | --- | --- |
| 커서 오른쪽 아래(`+16, +16`) 단일 기본값(클라이언트 경계 클램핑, 커서 없으면 중앙) | **채택** | 젬 위에 마우스를 올리고 누르는 시선 흐름과 일치하며 `[ui]` 설정을 늘리지 않는다. 첫 누름 순간의 `cursor_physical()`을 저장해 넘기고 첫 `GemLinksWindow::place`에서 측정 높이에 맞춰 배치한다. | 중앙 고정을 선호하는 사용자용 전환 옵션은 없다. |
| `[ui]` 옵션(`gem_links_at_cursor`) 추가 | 기각 | — | 설정 항목이 늘어난다. |
| 기존 정중앙 고정(`overlay::gem_links_rect`) 유지 | 기각 | 4K·21:9 화면에서 커서와 시선 이동 거리가 길다. | — |

### 6.5 기존 설계 결정 변경 요약표

이번 결정이 기존 [UI 개편 설계](2026-11-20-ui-redesign.md), [Phase 6 통합 설정 설계](2026-11-26-phase6-settings.md), [Exile-GPUI 설계](exile-gpui.md)를 수정·구체화하는 지점은 다음과 같다.

| 대상 문서·절 | 기존 결정 또는 현재 구현 | 이번 결정 | 묶음 |
| --- | --- | --- | --- |
| [UI 개편 설계](2026-11-20-ui-redesign.md) §5.12 및 현재 구현 | 검색 메뉴와 아이템 메뉴 모두 `cursor_menu_rect`를 통해 `MENU_WIDTH = 360` 물리 px 고정, `MENU_MAX_HEIGHT = 480` 고정 | 검색 메뉴는 `360`·`480`을 `font_size / 14` 비율로 스케일링하고, **아이템 링크 메뉴는 기준 폭 `240`으로 분리(기존 `360px`에서 축소 변경)**해 스케일링한다. | 묶음 1 |
| [UI 개편 설계](2026-11-20-ui-redesign.md) §5.1, §5.11 및 현재 구현 | §5.11은 초안 배치·창 너비 전체 가로선, 현재 구현(`character_settings.rs`)은 `PoB 가져오기`/`교체` 문구·평면 젬 목록 | 왼쪽 열 한정 가로 구분선 + 열 사이 세로 구분선, 젬 행 구분선·`전체`/`미획득` 필터, 세트/트리 일괄 선택, 버튼 문구·짧은 삭제 힌트 보완. | 묶음 1·2 |
| [UI 개편 설계](2026-11-20-ui-redesign.md) §5.7 | §5.7은 초기 위치와 작업 영역만 규정(이동은 미규정). 이후 커밋 `ccb4c3b`에서 일반 창을 `PopUp` 도구 창으로 변경 | `PopUp` 도구 창 상태를 유지한 채 상단 제목 영역 드래그 이동을 허용한다. | 묶음 2 |
| [UI 개편 설계](2026-11-20-ui-redesign.md) §5.9 | 획득함 팝업 빈 곳 드래그만 | 상단 얇은 드래그 그립 바 추가, 체크된 행 이름 감쇠. | 묶음 2 |
| [UI 개편 설계](2026-11-20-ui-redesign.md) §5.10 | 보정 조작 창 우측 상단 고정, 크기 미표시 | 캡처 원본 기준 `W × H px` 크기·최소 크기 안내, `우측 상단 ↔ 좌측 상단` 위치 전환. | 묶음 2 |
| [UI 개편 설계](2026-11-20-ui-redesign.md) §5.13 | 오류 알림 글자색(`#F2C2B8`)만 구분 | 오류 알림 테두리(`#B23A2E`) 구분 추가. | 묶음 2 |
| [Phase 6 통합 설정 설계](2026-11-26-phase6-settings.md) §7.1 | `field_row` 한 줄(라벨·컨트롤·도움말) | 2줄 행(1행: 라벨+컨트롤, 2행: 도움말)으로 경로 입력 폭 확보. | 묶음 2 |
| [Exile-GPUI 설계](exile-gpui.md) Phase 5 젬 링크 | 젬 링크 창 클라이언트 중앙 고정(`gem_links_rect`), 폭 `400` 고정 | `font_size / 14` 비율 폭 스케일링(클라이언트 폭 상한)과 커서 근처 배치 + 경계 클램핑. | 묶음 3 |

## 7. 상세 설계

### 7.1 묶음 1: 결함 및 핵심 사용성 개선

#### 1-A. `TextInput` 복사·붙여넣기·잘라내기 및 가로 스크롤 (`crates/app/src/ui/text_input.rs`)

*   **클립보드 편집:** `TextInput::on_key_down`에서 `!self.is_composing()`이고 `alt`/`platform`/`function` 및 `shift`가 눌리지 않은 상태에서 `Ctrl+C`, `Ctrl+X`, `Ctrl+V`를 처리한다.
    *   `("c", true)`: `selected_range`가 비어 있지 않으면 `content[selected_range]`를 `cx.write_to_clipboard(ClipboardItem::new_string(...))`로 복사한다.
    *   `("x", true)`: `selected_range`가 비어 있지 않으면 클립보드에 복사한 뒤 `self.replace_text_in_range(None, "", window, cx)`로 삭제한다.
    *   `("v", true)`: `cx.read_from_clipboard().and_then(|item| item.text())`로 문자열을 읽어 `self.replace_text_in_range(None, &text, window, cx)`를 호출한다. `single_line`이 줄바꿈·탭을 포함한 모든 제어 문자를 제거하므로 한 줄 규칙이 유지된다. 또한 `Ctrl+V`가 `WM_CHAR`를 만들더라도 고정 `gpui_windows`의 `parse_char_message`가 제어 문자를 걸러내므로 중복 붙여넣기가 일어나지 않는다(§8.1). 실행 취소(undo) 기록은 범위 밖이다(§3).
*   **가로 스크롤:** `TextInput`에 `scroll_x: Pixels` 필드를 추가한다.
    *   `TextElement::prepaint`에서 커서 위치 `cursor_x = line.x_for_index(cursor)`와 가용 폭 `viewport_w = bounds.size.width`를 비교한다. 커서가 현재 가시 범위 `[scroll_x, scroll_x + viewport_w - px(1.)]`를 벗어나면 `scroll_x`를 갱신하고, 전체 텍스트 폭이 `viewport_w` 이하이면 `scroll_x = Pixels::ZERO`로 되돌린다.
    *   `paint`에서는 텍스트와 선택 영역·커서 사각형을 `scroll_x`만큼 왼쪽으로 이동시켜 그리며, 상위 div의 `.overflow_hidden()`이 칸 바깥을 자른다.
    *   `index_for_mouse_position`, `bounds_for_range`, `character_index_for_point` 모두 `scroll_x`를 보정해 클릭 드래그와 IME 후보창 위치가 화면과 일치하도록 한다.

#### 1-B. 젬 링크 창 한국어 가독성 개선 (`crates/app/src/ui/gem_links.rs`)

*   현재 `GemLinksView::render`는 그룹 안의 젬을 `gap_x(theme.px(theme::GAP, scale))`로만 띄워 공백이 포함된 한국어 젬 이름이 서로 붙어 보인다.
*   각 `GemLabel`을 1px 테두리 칩(`px(theme.px(5., scale))`, `py(theme.px(1., scale))`, `rounded(px(2., scale))`, `border(px(theme::BORDER_WIDTH, scale))`, `border_color(theme::BUTTON_BORDER)`)으로 감싼다.
*   `gem.target == true`인 대상 젬은 `FontWeight::BOLD`와 `border_color(theme::ACCENT)`로 강조한다.
*   제목(대상 젬) 아래 및 각 `Group` 사이에 1px 구분선(`#3A3A3A`)과 수직 간격을 두어 묶음 경계를 분명히 한다.

#### 1-C. 설정 창 `캐릭터` 항목 정리 (`crates/app/src/ui/character_settings.rs`)

*   **열 간 구분선 수정:** 현재 `RuleLayout`의 `canvas`가 `columns.size.width` 전체를 가로질러 왼쪽 스크롤 열의 구분선이 오른쪽 `character-gems` 열의 젬 줄 위까지 그려진다. `RuleLayout`을 제거하고, 왼쪽 열(`left`) 안의 구분선 자리를 일반 요소 `div().w_full().h(theme::px(1., scale)).bg(theme::BORDER).flex_shrink_0()`로 바꾼다. 좌우 두 열 사이에는 1px 세로 구분선(`#3A3A3A`)을 둔다. 크기가 0인 `canvas`는 `DeleteHold`용 캡처 단계 `MouseMoveEvent` 감시만 남긴다.
*   **젬 행 구분·필터:** `gem_row` 사이에 하단 여백과 1px 구분선(`#3A3A3A`)을 넣는다. 오른쪽 `젬` 머리글 옆에 `전체` / `미획득` 필터 토글을 추가한다(뷰 로컬 상태 `unacquired_only: bool`, 기본 `false`; `!gem.acquired` 필터링). 막별 헤더는 두지 않는다(§3).
*   **스킬 세트·트리 일괄 선택:** `스킬 세트`와 `트리` 제목 옆에 각각 `모두` / `해제` 작은 버튼을 둔다(현재 슬롯이 `writable`이고 선택 배열 길이가 PoB 항목 수와 일치할 때만 활성). 일괄 변경은 `CharacterEvent::SkillSetsAll(bool)`·`CharacterEvent::TreesAll(bool)`로 한 번에 반영·저장한다(`app/slots.rs` 처리기 추가). 체크박스 라벨은 `.flex_1().min_w_0()`으로 긴 이름의 줄바꿈·잘림을 정리한다.
*   **선택자 유지:** 기존 테스트 선택자 `character-gems`, `character-set-{i}`, `character-tree-{i}`, `character-delete-{number}`는 그대로 유지한다.

#### 1-D. 검색 목록·아이템 링크 메뉴 크기의 글자 크기 비례 스케일링

*   **검색 목록 (`crates/app/src/ui/search_menu.rs`, `crates/app/src/app/windows.rs`):** 고정 `MENU_WIDTH = 360`과 `MENU_MAX_HEIGHT = 480` 대신 `menu_width(font_size: u8, client_width: u32) -> u32` = `(360 * u32::from(font_size)).div_ceil(14).min(client_width)`로 계산하고, `window_height`의 상한도 `(480 * u32::from(font_size)).div_ceil(14)`와 `client.height` 기준 경계에 맞춘다. `menu_rect_at`·`cursor_menu_rect`는 폭을 인자로 받도록 바꾸며, 클라이언트 경계 보정은 기존 `clamp_into`를 그대로 쓴다.
*   **아이템 링크 메뉴 (`crates/app/src/ui/item_menu.rs`, `crates/app/src/app/item_menu.rs`):** 현재 아이템 링크 메뉴도 `cursor_menu_rect`를 통해 `MENU_WIDTH = 360`을 공유하고 있다. 이번 변경에서 `ItemMenuWindow::width(font_size: u8, client_width: u32)`를 새로 도입해 기본 폭을 `240px`(`font_size = 14` 기준, `(240 * u32::from(font_size)).div_ceil(14).min(client_width)`)으로 분리·축소하고, `OpenItemMenu::open`·`place`가 `cursor_menu_rect`에 이 폭을 넘긴다.

---

### 7.2 묶음 2: 조작성 및 시각적 피드백 강화

#### 2-A. 공통 테마·상호작용 상태 (`crates/app/src/ui/theme.rs`)

*   **인터랙션 피드백(활성 설정 창 전용 헬퍼):**
    *   공용 `theme::button`과 `theme::checkbox` 자체는 비활성 오버레이(`GuideSelect`, `CalibrateView`, `NoticeView`, `AcquireView`)에서도 쓰이므로 hover와 `cursor_pointer()`를 넣지 않는다.
    *   대신 `SettingsWindow`·`CharacterSettings`·`SettingsEdits` 전용 헬퍼(예: `theme::settings_button`)와 클릭 가능 행·체크박스 래퍼를 두어, `ButtonKind::Normal`·`ButtonKind::Primary` 버튼(`Disabled` 제외), `selectable` 행, 설정 창 체크박스 컨테이너에 `cursor_pointer()`와 hover 테두리/배경 밝기 변화(`#4A4A4A` 등)를 부여한다.
    *   기존 팝업 메뉴(`SearchMenu`, `ItemMenuWindow`)의 줄 hover는 유지하고, 나머지 비활성 오버레이(`AcquireView`, `GuideSelect`, `CalibrateView`, `NoticeView`)에는 hover를 추가하지 않는다(§6.2).
*   **체크박스 시인성:** `theme::checkbox` 크기를 `14px`(14pt 기준)로 키우고, 체크 시 `ACCENT` 테두리 안에 2px 안쪽 여백을 둔 채움 사각형(또는 `✓` 글리프)을 그려 어두운 배경에서도 빈 상자와 즉시 구별되게 한다.

#### 2-B. 설정 창 사용성 개선 (`settings_window.rs`, `settings_edit.rs`, `character_settings.rs`, `overlay.rs`)

*   **`화면` 탭:**
    *   **글꼴 실시간 필터·현재 글꼴 스크롤 (신규 구현):** 현재 `SettingsWindow`의 `input` 관찰자는 `edits.show_band()`일 때 다시 그리기만 요청한다. 이를 확장해 입력 문자열이 바뀔 때마다(조합 중 제외) 대소문자 무시 부분 일치로 `filtered_fonts`를 갱신하고, `uniform_list`는 `filtered_fonts`를 사용한다. 일치 항목이 없으면 `"일치하는 글꼴 없음"` 문구를 보인다. `화면` 탭을 열거나 전환할 때 현재 적용 글꼴이 필터 결과에 있으면 `font_list.scroll_to_item`으로 맞춘다.
    *   **가이드 자동 숨김 연계 비활성화:** `self.ui.guide_fade == false`이면 `− N초 +` 버튼은 `ButtonKind::Disabled`, 초 문구는 `MUTED_TEXT`로 표시한다.
*   **`입력`·`고급` 탭:**
    *   `field_row`를 2줄 구조로 바꾼다. 1행에는 라벨(`180px`)과 컨트롤(`.flex_1()`), 2행에는 라벨 폭만큼 들여쓰기된 `MUTED_TEXT` 작은 설명 줄을 둔다. 특히 `고급` 탭의 긴 경로 입력 칸이 도움말과 가로 폭을 다투지 않고 끝까지 넓어지게 한다.
    *   `apply_band`에서 `saving == true`일 때 버튼 문구를 `"저장 후 재시작 중…"`으로 표시한다(저장 단계와 `restart::spawn`이 모두 `saving` 구간에 포함되기 때문).
*   **`캐릭터` 탭:**
    *   가져오기 버튼 문구를 `"클립보드 → 새 슬롯"`, `"클립보드 → 현재 슬롯"`으로 구체화한다.
    *   `DeleteHold::release` 반환형을 3분기로 나누어(예: `DeleteRelease::Confirmed(u8) | TooShort | Canceled`), 창이 활성이고 세대가 같으며 버튼 안에서 500ms 미만으로 뗐을 때만 `TooShort`로 판정해 뷰 로컬 힌트 `"삭제하려면 0.5초 길게 누르세요"`를 표시한다(다음 조작·삭제·탭 전환 시 해제). 버튼 밖 이탈·비활성·세대 변경은 조용히 취소한다.
*   **설정 창 드래그 이동:** `SettingsWindow` 상단 제목 영역에 `WindowControlArea::Drag`를 두고, `overlay::open_settings_window`의 `is_movable`을 `true`로 열어 PoB 창과 나란히 옮길 수 있게 한다(§6.3, §8.2 확인 후 최종 확정). 작업 영역 클램프와 위치 저장은 하지 않는다(§3).

#### 2-C. 인게임 오버레이 및 트레이 개선

*   **트리 도식 (`crates/app/src/ui/tree_view.rs`):** `TreeView` 하단에 작은 보조색 한 줄 바를 둔다. 왼쪽부터 현재 화면 모드(`기본` / `전체 보기` / `전직 N`), 색 범례(`● 유지` 흰색 · `● 추가` 초록 · `● 제거` 빨강), 핵심 키 힌트(`Q/E 단계 · W 전체 · 1-4 전직 · Alt 숨김 · 우클릭 이동 · 휠클릭 초기화`)를 표시한다. `ActionKey::TreeHide`는 좌/우 `Alt`이며, `Q/E/W/1-4`는 `crates/core/src/input/bindings.rs`의 고정 대응표 키다.
    (현행: 푸터 제거, 전직 표시는 헤더로 이동. 2026-12-01, [설계](exile-gpui.md#94-위치-계산과-그리기))
*   **획득함 팝업 (`crates/app/src/ui/acquire_popup.rs`):**
    *   상단 `12px` 높이에 얇은 드래그 핸들 바(`✕` 버튼 왼쪽 영역)를 추가하고 중앙에 은은한 가로 점/선 그립을 그려 젬 행을 피하지 않고도 바로 끌 수 있게 한다. 기존 빈 여백 드래그도 유지한다.
    *   체크된(`checked == true`) 젬 줄의 이름에 `opacity(0.55)`를 적용해, 2막 이후 사용자가 미획득으로 체크를 해제한 행이 바로 눈에 띄도록 한다(행 hover는 추가하지 않는다).
*   **화면 보정 (`crates/app/src/ui/calibrate.rs`):**
    *   조작 패널은 선택 화면 위에 떠 있으며 마우스 누름을 소비해 아래로 넘기지 않는다. 선택 영역과 패널이 겹치는 일을 피하기 위해 조작 창 상단에 위치 전환 버튼(`←` / `→`)을 두어 우측 상단과 좌측 상단 사이를 오갈 수 있게 한다(뷰 로컬 상태 `panel_left: bool`).
    *   조작 창에 캡처 원본 기준 현재 선택 크기(`{width} × {height} px`)를 표시하고, 선택이 있으나 최소 크기(`const MIN_SELECTION_PX: u32 = 8`) 미만이면 오류색 `"최소 8×8 px 이상 선택하세요"`를 보인다.
*   **알림 (`crates/app/src/ui/toast.rs`):** `NoticeView`에서 `self.level == NoticeLevel::Error`일 때 패널 테두리 색을 `#B23A2E`로 설정해 안내 알림과 시각적으로 구분한다.
*   **알림 영역 트레이 (`crates/app/src/tray.rs`, `crates/app/src/app/coordinator/mod.rs`):**
    *   `muda 0.20.0`은 Windows에서 `CheckMenuItem`을 누르면 체크 상태를 스스로 뒤집는다.
    *   `Tray`에 `MenuIds`와 함께 두 `CheckMenuItem` 핸들을 보관하고, 문구를 상태 이름인 `디버그 패널`·`로그 읽기 멈춤`(기존 `디버그 패널 켜기/끄기`·`로그 읽기 멈춤/계속`에서 변경)으로 바꾼다.
    *   `toggle_debug` 단축키로 바뀔 때뿐 아니라 트레이 클릭 명령을 처리한 뒤에도 `Coordinator`가 이벤트 루프 스레드에서 실제 런타임 상태(`app_state.debug_open`, `paused`)로 `set_checked`를 다시 호출해 명령이 무시된 경우에도 체크 표시가 어긋나지 않게 한다.
    *   게임 연결(`attach_game`)·해제(`detach_game`) 시 `TrayIcon::set_tooltip`으로 `Exile-GPUI (대기 중)` / `Exile-GPUI (연결됨)`을 갱신한다.

---

### 7.3 묶음 3: 설계 확장 항목 (`3-A` 보류, `3-B`·`3-C` 채택)

> `3-A`(가이드 너비·하단 여백·배경 불투명도 `[ui]` 설정)는 §3에 따라 보류한다.

#### 3-B. 가이드 인라인 아이콘-단어 줄바꿈 결합 (`crates/app/src/ui/theme.rs`)

*   현재 `rich_line`은 `SpanKind::Icon(_)` 이미지와 바로 뒤 텍스트 스팬(`styled_run`)을 별도의 `flex_wrap` 자식으로 두므로, 줄 끝에서 아이콘만 윗줄에 남고 연관 단어가 다음 줄로 넘어갈 수 있다.
*   고정 GPUI는 ICU `LineSegmenter`로 줄바꿈 위치를 정한다. 공백 없는 긴 토큰 전체를 `flex_shrink_0`으로 묶으면 좁은 폭에서 줄이 바뀌지 않아 잘릴 수 있으므로, 묶음 범위를 제한한다.
*   `SpanKind::Icon(_)` 직후에 텍스트 스팬이 이어지면, 첫 공백 전까지의 조각이 **`chars().count() <= 8`일 때만** 아이콘과 그 첫 단어 조각을 하나의 `div().flex().items_center().flex_shrink_0().max_w_full()`로 묶는다. 첫 공백 전 조각이 8글자를 넘거나 공백 없는 긴 구간이면 아이콘과 **첫 1글자**만 묶어 아이콘 고립을 막고, 나머지 텍스트는 일반 줄바꿈이 되는 `styled_run`으로 흘려보낸다.

#### 3-C. 젬 링크 창 위치 및 폭 개선 (`crates/app/src/overlay.rs`, `crates/app/src/ui/gem_links.rs`, `crates/app/src/app/coordinator/menu.rs`)

*   `OmniInput`에는 커서 좌표가 없고 `GemLinksWindow::open` 시점의 초기 높이는 1이며 측정 높이는 `place`에서 확정된다.
*   `crates/app/src/app/mod.rs`의 `route_omni_press`에서 `Immediate` 지역은 `ActionPhase::Press`, `ShortLong` 지역은 `ActionPhase::Pending`으로 첫 누름이 한 번만 들어오고 이후 뗌·길게 판정(`Short`·`Long`·`Release`)은 `begin_omni`로 다시 들어오지 않는다. 따라서 첫 누름(`Press | Pending`)에 한 번만 커서를 잡아 `MenuState`에 저장해 두면 길게 누르는 동안 커서가 움직여도 배치 기준이 바뀌지 않는다.
*   `cursor_physical()`은 OS 호출이므로 시험에서 가짜 훅으로 돌리는 `route_omni_press` 안에서 부르지 않는다. `Coordinator::handle_omni_input`이 `Press | Pending`일 때 읽어 `route_omni_press`에 인자로 넘기고, `route_omni_press`는 이를 `MenuState::begin_omni`의 인자로 넘겨 저장한다. 시험은 고정 좌표나 `None`을 넘긴다.
*   `GemLinksWindow::open`과 `GemLinksWindow::place`는 같은 `font_size`·`cursor`로 `overlay::gem_links_rect(client, font_size, content_height, cursor)`를 부른다. `open`은 지금처럼 높이 1로 첫 폭을 정해 그 폭에서 내용 높이를 재고, `place`는 측정된 `self.measured.get()` 높이로 배치한다. 두 호출의 폭이 같아야 첫 `place`에서 폭이 바뀌어 측정 높이가 어긋나지 않는다.
*   `gem_links_rect`는 1-B 칩 추가로 가로 폭이 늘고 큰 글꼴에서도 잘리지 않도록 기본 폭 `400`을 `(400 * u32::from(font_size)).div_ceil(14).min(client.width)`로 스케일링한다. `cursor`가 있으면 `cursor.x + 16`, `cursor.y + 16`을 기준 좌상단으로 삼아 `clamp_into(..., client)`로 경계를 맞추고, `None`이면 기존처럼 클라이언트 중앙에 둔다.

## 8. 확인 결과 및 남은 확인 사항

### 8.1 리뷰에서 정적 확인 완료

Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`, `tray-icon 0.25.1`, `muda 0.20.0` 소스 대조 결과(실제 실행 동작은 `[미검증]`):

1.  **클립보드 API (`gpui`):** `App::read_from_clipboard`는 `Option<ClipboardItem>`, `write_to_clipboard`는 `ClipboardItem`을 받으며 `ClipboardItem::new_string`과 `text() -> Option<String>`이 있다. 시험 플랫폼(`TestAppContext`)도 클립보드를 지원한다. `Ctrl+V`가 `WM_CHAR`를 만들더라도 `gpui_windows`의 `parse_char_message`가 제어 문자를 거르므로 중복 붙여넣기가 발생하지 않는다.
2.  **트레이 API (`tray-icon 0.25.1` / `muda 0.20.0`):** `CheckMenuItem::new(text, enabled, checked, accelerator)`, `CheckMenuItem::set_checked(bool)`, `TrayIcon::set_tooltip(Option<S>)`가 있으며 Windows에서는 이벤트 루프 스레드에서 호출해야 한다. `muda 0.20.0`은 Windows에서 체크 항목 클릭 시 체크 상태를 스스로 뒤집는다.
3.  **스크롤 핸들 (`gpui`, 보류 참고):** `ScrollHandle`은 `offset()`, `max_offset()`, `bounds()`를 제공하고 `UniformListScrollHandle`은 `base_handle` 필드로 접근한다(스크롤 인디케이터는 §3 보류).
4.  **설정 창 hit-test (`gpui_windows`):** `is_movable`일 때 `WindowControlArea::Drag`에 대해 `HTCAPTION`을 반환하며, `WindowKind::PopUp`은 `WS_EX_TOOLWINDOW | WS_EX_TOPMOST`로 생성된다.

### 8.2 구현·실환경에서 확인 필요

1.  **설정 창 `PopUp` 드래그 이동:** `WindowKind::PopUp` + `titlebar: Some(...)` + `is_movable: true` + `WindowControlArea::Drag` 조합이 실제 Windows에서 정상 이동되고 작업 표시줄 단추가 나타나지 않는지(`[미확인]` / `[미검증]`, 불가 시 §6.3 폴백 검토).
2.  **한국어 IME + 가로 스크롤:** `scroll_x`가 적용된 상태에서 `bounds_for_range`가 Windows 한국어 IME 후보창 위치를 올바르게 따라가는지(`[미검증]`).
3.  **젬 링크 칩 가독성:** 실제 PoE1 화면에서 1px 칩 테두리가 `·` 구분점 대비 산만하지 않은지(`[미검증]`).

## 9. 구현 순서 및 검증 계획

### 구현 단계

1.  **1단계 (묶음 1):** `TextInput` 클립보드·가로 스크롤 → `GemLinksView` 칩/구분선 → `CharacterSettings` `RuleLayout` 제거·젬 행 구분/필터·일괄 선택 → `SearchMenu`/`ItemMenuWindow` 폭·높이 스케일링.
2.  **2단계 (묶음 2-A·2-B):** `theme.rs` 설정 창 전용 hover 헬퍼·체크박스 시인성 → 설정 창(`화면` 글꼴 필터/`scroll_to_item`/자동 숨김 비활성화, `입력`/`고급` 2줄 행·`"저장 후 재시작 중…"`, `캐릭터` 문구/`DeleteHold` 짧은 클릭 힌트, 상단 드래그 이동).
3.  **3단계 (묶음 2-C):** `TreeView` 하단 모드·범례·`Alt 숨김` 바 → `AcquireView` 상단 그립 바·체크 감쇠 → `CalibrateView` 크기 표시·좌/우 위치 전환 → `NoticeView` 오류 테두리 → `Tray` `CheckMenuItem` 핸들 보관·체크/툴팁 동기화.
    (현행: 푸터 제거, 전직 표시는 헤더로 이동. 2026-12-01, [설계](exile-gpui.md#94-위치-계산과-그리기))
4.  **4단계 (묶음 3):** `rich_line` 제한적 아이콘-단어 결합 → `GemLinksWindow` 폭 스케일링·첫 누름(`Press | Pending`) 커서 캡처 및 첫 `place` 배치.

### 검증 계획

*   **자동 검사 (구현 후 실행):**
    *   `crates/core`: 이 설계에서는 수정 없음.
    *   `crates/app`:
        *   `overlay::gem_links_rect` `font_size / 14` 폭 스케일링·커서 배치·경계 클램핑·중앙 폴백 및 `app::windows::menu_rect_at`/`cursor_menu_rect` 폭/높이 스케일링 테스트.
        *   `TextInput`: `Ctrl+C`/`V`/`X`, `Ctrl+A` → `Ctrl+V`, 조합 중 무시, 가로 스크롤 시 `index_for_mouse_position`·`bounds_for_range`·`character_index_for_point` 오프셋 테스트.
        *   `SearchMenu`·`ItemMenuWindow`: 글자 크기별 폭(360 vs 240 기준)·높이 상한 테스트.
        *   `CharacterSettings`: `DeleteHold` 3분기(`Confirmed`·`TooShort`·`Canceled`) 및 힌트 해제, `미획득` 필터, `스킬 세트`/`트리` 일괄 선택, 기존 `debug_selector` 유지 테스트.
        *   `SettingsWindow`: 글꼴 실시간 필터, 자동 숨김 꺼짐 시 `−`/`+` 비활성 테스트.
        *   `CalibrateState`: 선택 크기 계산 및 `MIN_SELECTION_PX` 검증 테스트.
        *   `Tray`: OS 모의 객체 없이 트레이/단축키 상태 동기화 순수 로직 테스트.
    *   전체: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`.
*   **소유자 실환경·게임 점검 (실행 전까지 `[미검증]`):**
    *   Windows 한국어 IME 조합 중·확정 후 `TextInput` 복사/붙여넣기 및 긴 경로 가로 스크롤 시 후보창 위치 확인.
    *   설정 창 제목 드래그 이동 시 작업 표시줄 단추가 나타나지 않는지, 창 전환/재시작 후 동작 확인.
    *   100%·150%·4K 배율 및 큰 글꼴(예: 24px)에서 가이드 줄바꿈·검색 메뉴·아이템 링크 메뉴·젬 링크 칩/폭/커서 위치·보정 창 잘림 없음과 게임 전경 유지 확인.
    *   비활성 오버레이 재표시·키보드 토글 뒤 정지 커서에서 잘못된 hover 강조가 남지 않는지 확인.

## 10. 리뷰 결정 기록

| 리뷰 항목 | 결정 | 근거 |
| --- | --- | --- |
| 1차 §10 #1 (`[ui]` 신규 설정 3종 `3-A`), `2-A` 스크롤 인디케이터, `2-B` 실시간 미리보기 | **모두 보류** | 단순성 원칙(수동 TOML 패처 확장 최소화)과 비용 대비 효용 기준(§3). |
| 1차 F1 (`1-D` 아이템 링크 메뉴 폭) | **`240px` 기준으로 분리** | 기존 `360px` 공유에서 의도적 축소 변경으로 명시(§6.5, §7.1). |
| 1차 §10 #2 (`3-C` 젬 링크 창 위치) | **커서 기준 단일 기본값 채택** | 설정 옵션 없이 첫 누름 커서 좌표 저장 후 첫 `place` 적용(§6.4, §7.3). |
| 1차 §10 #3 (`1-B` 젬 링크 구분 방식) | **1px 칩 테두리 우선 구현 후 게임 화면 비교** | 한국어 젬 이름 분리 효과가 큼, 실게임 비교는 `[미검증]`(§6.1). |
| 1차 M1·§10 #4, 재검토 R1·R2 (비활성 오버레이 hover) | **`theme::button` 유지, 설정 창 전용 hover 헬퍼 분리, 메뉴(`SearchMenu`·`ItemMenuWindow`) 외 모든 비활성 오버레이 hover 제외** | `CalibrateView`·`NoticeView`·`GuideSelect`가 `theme::button`을 공유하므로 공용 버튼은 유지하고 설정 창만 분리(§6.2, §7.2). |
| 1차 §10 #5 (`1-C` 젬 목록 막별 헤더) | **넣지 않음** | 젬마다 막 후보가 여럿이라 평면 목록 + `전체`/`미획득` 필터로 제한(§3, §7.1). |
| 1차 M3 (설정 창 이동 클램프·위치 저장) | **범위 밖** | 일반 창 이동만 지원하고 단순성 유지(§3, §6.3). |
| 1차 M8 (`1-D` 검색 목록 높이 상한) | **`font_size / 14` 비율 스케일링** | 큰 글꼴에서도 한 번에 보이는 줄 수를 유지하고 `clamp_into`로 화면 내 제한(§7.1). |
| 재검토 R3 (`2-C` 트레이 체크 동기화) | **`Tray`에 `CheckMenuItem` 핸들 보관, 상태명 문구(`디버그 패널`·`로그 읽기 멈춤`), 트레이 명령 처리 후에도 `set_checked` 재호출** | `muda` 클릭 시 자동 토글되므로 무시된 명령에서도 실제 상태와 어긋나지 않게 유지(§7.2). |
| 재검토 R4 (§9 시험 목록) | **단순 속성 확인 테스트(`NoticeView` 테두리 색, `CalibrateView` 좌우 전환) 제외** | 판정 로직과 핵심 흐름 위주 시험 기준 준수(§9). |
| 재검토 R5 (`3-C` 커서 캡처 시점) | **첫 누름(`Press \| Pending`)에만 캡처, `Coordinator::handle_omni_input`에서 읽어 `route_omni_press` → `begin_omni` 인자로 전달** | 길게 누르는 동안 커서가 이동해도 배치 기준 고정. `route_omni_press` 시험이 실제 커서에 의존하지 않게 OS 호출을 코디네이터에 둔다(§7.3). |
| 재검토 R6 (`3-B` 길이 기준) | **`chars().count() <= 8`** | 유니코드 스칼라 개수 기준으로 명시(§7.3). |
| 재검토 R7 (`3-C` 젬 링크 창 폭) | **`400` 기준 `font_size / 14` 비율 스케일링 채택** | 1-B 칩 추가 및 큰 글꼴에서의 잘림 방지, 클라이언트 폭 상한 적용(§6.5, §7.3). |
| 3차 확인 (`3-C` `open` 폭) | **`open`과 `place`가 같은 `font_size`·`cursor`로 `gem_links_rect` 호출** | `open`이 정한 폭에서 내용 높이를 재므로 `place`와 폭이 달라지면 측정 높이가 한 번 어긋난다(`gem_links.rs`의 `open`·`place`, §7.3). |
