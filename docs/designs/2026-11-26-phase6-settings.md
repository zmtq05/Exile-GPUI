# Phase 6: 통합 설정의 나머지 항목

*   **Author:** zmtq05
*   **Status:** 구현 반영, 소유자 점검 [미검증]
*   **Date:** 2026-11-26
*   **기준 문서:** [Exile-GPUI 설계](exile-gpui.md)(§4 설정, §13 Phase 6), [UI 개편 설계](2026-11-20-ui-redesign.md)(§5.7 일반 설정 창, §5.11 배치 초안). GPUI 작업은 [GPUI 실전 가이드](../gpui-guide.md) §1과 §2의 "일반 설정 창" 행을 따른다.
*   **후속 변경:** 현재 설정 창의 항목 구성은 [ESC 메뉴와 설정 창 §4.1](2026-12-01-exile-ui-feel.md#41-항목)을 따른다. 아래는 통합 설정을 처음 구현할 때의 설계다.

## 1. 의도

v1은 `settings.toml`을 외부 편집기로 고치고 앱을 다시 켜야 단축키·`[timing]`·경로가 바뀐다. 설정 창에는 `캐릭터`와 `화면` 항목만 있다. 소유자가 원하는 것은 **Exile-UI의 설정 메뉴와 같은 용도**다. 처음 설치할 때나 키가 겹칠 때 설정 창에서 값을 고르고, 버튼 하나로 앱을 다시 띄워 적용한다. 게임하면서 값을 바꿔 가며 맞추는 실시간 조절 도구가 아니다.

Exile-UI 근거: `Exile-UI/modules/settings menu.ahk`의 `Settings_hotkeys`/`Settings_hotkeys2`는 단축키를 고치면 빨간 `restart` 버튼을 보이고, 누르면 키 유효성·중복을 검사한 뒤 `hotkeys.ini`에 쓰고 `Reload`한다. 다시 뜰 때 `reload settings` 값으로 같은 설정 항목을 연다. 가벼운 값(애니메이션, 글자 크기)은 즉시 저장·적용한다.

## 2. 목표

*   **S1.** 설정 창에서 `settings.toml`의 모든 값을 고칠 수 있다. `[ui]`는 기존 `화면` 항목이 맡고, 나머지는 새 `입력`·`고급` 항목이 맡는다.
*   **S2.** 단축키는 칸을 누르고 실제 키를 눌러 기록한다.
*   **S3.** 잘못된 값과 단축키 충돌은 고치는 즉시 해당 칸 아래에 보이고, 잘못된 상태로는 적용할 수 없다.
*   **S4.** `다시 시작해서 적용` 한 번으로 바뀐 값만 파일에 쓰고(주석·순서·다른 값 보존), 앱을 다시 띄워 같은 설정 항목을 연다.

## 3. 범위 밖

*   **실행 중 적용.** 훅 대응표·로그 리더·붙여넣기 작업자·데이터 팩·가이드 감시를 실행 중에 다시 만들지 않는다. 새 값은 재시작으로만 반영한다(소유자, 2026-11-26: Exile-UI와 같은 용도).
*   **`settings.toml` 외부 편집 감시.** 외부 편집은 지금처럼 재시작해야 반영된다.
*   **폴더 선택 창.** 경로는 거의 바꾸지 않으므로(소유자 답: 바꿔 본 적 없음) 글자 칸만 둔다.
*   **`화면`·`캐릭터` 항목의 동작 변경.** 즉시 적용·저장 방식 그대로다.
*   **Context-menu poedb 버튼, 앱 내 가이드 편집기, Exile-UI와 다르게 둔 v1 동작(트리·젬 링크).** 같은 Phase 6의 별도 설계다.
*   **기본 단축키 값 변경.** 네 창 토글 기본값(꺼짐)은 그대로다.

## 4. 실패로 보는 경우

*   적용하다가 `settings.toml`의 주석·순서·고치지 않은 값이 바뀌거나 사라진다.
*   적용 후 새 프로세스와 옛 프로세스가 동시에 키보드 훅을 걸거나, 단일 실행 검사에 걸려 "이미 실행 중입니다"로 끝난다.
*   재시작 때문에 슬롯·앱 상태·보정·`[ui]` 저장이 끝나기 전에 프로세스가 끝난다.
*   충돌하는 단축키를 저장해, 다음 게임 연결 때 `단축키 설정 오류`로 훅 전체가 켜지지 않는다.
*   게임 중 오버레이가 전경을 가져간다. 활성화 예외는 지금처럼 일반 설정 창 하나, `platform::window::show_settings_window` 한 곳이다.
*   GPUI 키 입력이 Alt 조합을 받지 못하는데도 조용히 다른 입력 경로(Win32 창 프로시저 등)로 바꾼다. 이 경우 멈추고 소유자에게 묻는다(§8).

## 5. 제약

*   GPUI는 Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로 판단한다. 가이드 §1의 규칙 1~9를 그대로 따른다. 특히 Win32 호출은 `platform`, GPUI 창·뷰는 `app`, 데이터·판정은 `core`에 둔다(규칙 8).
*   설정 창이 활성일 때는 게임 훅이 아니라 GPUI 키 이벤트로 키를 받는다. 기존 `closes_settings`(`crates/app/src/ui/settings_window.rs`)가 같은 경로이며, `CapsLock`은 `LocalKey::Capslock`(수정키 상태 변화)로 따로 들어온다.
*   `main.rs`는 인자가 하나라도 있으면 CLI(`exile_app::cli::main`)로 간다. 재시작 표시는 인자로 넘기지 않는다(§7.6).
*   단일 실행은 `platform::instance::single_instance("Local\\Exile-GPUI")`이며 이미 잡혀 있으면 실패한다.
*   정상 종료 순서는 트레이 `TrayCommand::Quit` 처리(`crates/app/src/app.rs`)에 있다. 창·훅·붙여넣기 작업자를 멈추고 보정·복사·`[ui]`·슬롯·앱 상태 저장을 기다린 뒤 `cx.quit()`한다.
*   `[ui]` 저장(`core::settings::save_ui`)은 `toml_edit`로 값의 span만 바꾸고, `core::state::store::save_atomic_bytes`로 원자 교체한다. 새 저장도 같은 방식이다.

## 6. 검토한 방식

### 6.1 적용 시점

| 방식 | 결정 | 이유 |
| --- | --- | --- |
| 저장 후 재시작(`다시 시작해서 적용`) | **채택(소유자)** | Exile-UI와 같다. 지금 코드는 이 값들을 모두 시작 때 한 번 읽으므로, 재시작하면 기존 경로로 그대로 반영된다. |
| 실행 중 적용 | 기각 | 훅 대응표, 로그 리더, 붙여넣기 작업자, 팩·가이드 감시를 각각 다시 만들어야 한다. 용도(가끔 한 번 정함)에 비해 크다. |

### 6.2 단축키 기록 방식

| 방식 | 결정 | 장점 | 단점 |
| --- | --- | --- | --- |
| GPUI 키 이벤트(`closes_settings` 경로 확장) | **채택(소유자)** | 기존 경로. `CapsLock`·키 이름·Shift+숫자 처리가 이미 있다. | Alt 조합(`WM_SYSKEYDOWN`)이 GPUI까지 오는지 고정 커밋 소스로 확인해야 한다. |
| `platform` 창 프로시저에서 `WM_KEYDOWN`/`WM_SYSKEYDOWN` 스캔 코드 | 기각 | 훅 대응표와 같은 스캔 코드 기준. Alt에 강하다. | GPUI 입력 흐름 옆에 두 번째 입력 경로가 생기고, 한글 입력 칸과의 겹침을 따로 맞춰야 한다. |
| 기록 중에만 저수준 훅 | 기각 | — | 훅은 게임 연결과 수명을 같이한다. `Win+L` 같은 OS 예약 키는 훅으로도 받지 못한다. |

### 6.3 단축키 입력 형태

| 방식 | 결정 |
| --- | --- |
| 눌러서 기록 | **채택(소유자)** |
| Exile-UI처럼 키 이름을 글자로 적기 | 기각(소유자) |

### 6.4 항목 배치

| 방식 | 결정 | 이유 |
| --- | --- | --- |
| `캐릭터 · 화면 · 입력 · 고급` (`입력` = 단축키 + 키 입력 타이밍) | **채택(소유자)** | `시간`이라는 항목 이름이 모호하다(소유자). omni 키와 omni 길게 누름처럼 함께 맞추는 값이 한 화면에 있다. |
| `캐릭터 · 화면 · 단축키 · 시간 · 고급` | 기각(소유자) | 위와 같다. |

### 6.5 파일로만 고치던 값

`[paths]`, `[progress]`, `[capture]`, `[debug]`는 `고급` 항목에 넣는다(소유자). 처음에는 경로를 빼자고 제안했으나 소유자가 "파일에서만 고칠 수 있는 것들은 고급 설정으로 화면에 넣어"로 정했다.

## 7. 결정 사항

### 7.1 설정 창 항목

`SettingsSection`은 `Character`(캐릭터), `Display`(화면), `Input`(입력), `Advanced`(고급) 순서다. 기본으로 여는 항목은 지금처럼 `캐릭터`다. 창 크기는 기존 초안(물리 1200×860)을 유지하고 내용이 넘치면 오른쪽 내용 영역만 세로로 스크롤한다.

**`입력`**

```
프로그램 단축키
  이전 단계          [ F3 ]                guide_prev        (필수)
  다음 단계          [ F4 ]                guide_next        (필수)
  omni 키            [ CapsLock ]          omni              (필수)
  범용 목록          [ (없음) ] [지우기]   universal
  가이드 보이기/숨기기 [ (없음) ] [지우기] toggle_guide
  가이드 선택 창     [ (없음) ] [지우기]   toggle_guide_select
  설정 창            [ (없음) ] [지우기]   toggle_settings
  디버그 패널        [ (없음) ] [지우기]   toggle_debug
게임 키 (게임 설정과 같게)
  패시브 트리        [ P ]                 game_passive_tree (필수)
  └ 프로그램이 가로채지 않습니다. 트리 도식을 닫을 때를 알기 위해 씁니다.
키 입력 타이밍 (ms)
  omni 길게 누름     [−] 200  [+]          omni_long_press_ms
  F3/F4 길게 누름    [−] 1000 [+]          long_press_ms
  Ctrl+C 뒤 대기     [−] 100  [+]          copy_wait_ms
  붙여넣기 간격      [−] 100  [+]          paste_delay_ms
  휠 넘김 간격       [−] 300  [+]          wheel_throttle_ms
```

**`고급`** (맨 위에 "보통은 바꿀 필요가 없습니다. 비워 두면 자동입니다.")

```
경로
  로그 파일          [ 자동: … ]           log_file
  게임 폴더          [ 자동: … ]           game_dir
  데이터 팩 폴더     [ 자동: … ]           datapack_dir
  가이드 폴더(유지관리자) [ 자동: … ]      guide_dir
  게임 실행 파일 이름 [ PathOfExile_KG.exe, PathOfExile_x64_KG.exe ]  game_exe_names
진행 · 감지
  자동 진행 앞보기(페이지) [−] 3 [+]       lookahead_steps
  화면 감지 허용 오차      [−] 15 [+]      tolerance
디버그
  디버그 패널 [ ]   강제 다시 그리기 [ ]   실패한 캡처 저장 [ ]
```

각 행의 설명 문구는 화면에 한 줄로 붙인다. 칸 이름의 최종 문구는 구현자가 정하되 위 의미를 지킨다.

### 7.2 대기 변경과 적용 띠

*   `입력`·`고급`에서 고친 값은 창 하나에 하나인 **대기 설정**(`Settings` 사본)에 모인다. 첫 기준은 실행 중 설정이며 저장 성공 뒤에는 실제로 병합·저장된 값이 기준이다. 항목을 옮겨도 대기 설정은 유지된다.
*   기준과 다른 값이 하나라도 있으면 창 아래에 `변경 N개 · [되돌리기] · [다시 시작해서 적용]` 띠가 나타난다. N은 기준과 다른 키 수다. 값을 다시 원래대로 돌리면 그 키는 세지 않는다.
*   `되돌리기`는 대기 설정을 기준으로 되돌리고 오류 표시를 지운다.
*   창을 닫으면(✕, Alt+F4, `toggle_settings`) 적용하지 않은 대기 설정은 버린다. 확인 대화상자는 두지 않는다(Exile-UI와 같음).
*   오류가 하나라도 있거나 한글 입력 칸이 조합 중이면 `다시 시작해서 적용`은 비활성이다.
*   `화면`·`캐릭터`는 대기 설정과 무관하게 지금처럼 즉시 적용된다.

### 7.3 단축키 기록

*   키 칸을 누르면 그 칸이 **기록 중**(`키를 누르세요…`)이 된다. 한 번에 한 칸만 기록 중이며, 다른 칸을 누르면 그쪽으로 옮긴다.
*   수정키(`Ctrl`·`Shift`·`Alt`·`Win`)만 누르고 있는 동안은 기록이 끝나지 않는다. 주키가 눌리는 순간 그때의 수정키와 함께 `Hotkey`로 기록하고 기록 중을 끝낸다. 같은 키를 누른 채 반복 입력(`is_held`)은 무시한다.
*   기록할 수 있는 주키는 `Hotkey::parse` 문법과 같다: `F1`~`F24`, `A`~`Z`, `0`~`9`, `CapsLock`, `Tab`, `Space`, `Esc`, `Enter`, `` ` ``. 다른 키는 칸 아래에 `지원하지 않는 키입니다`를 보이고 기록 중을 유지한다.
*   `CapsLock`은 `LocalKey::Capslock`(켜짐 상태 변화)으로 기록한다. 기존 `closes_settings`의 판정과 같은 입력이다.
*   **취소:** 기록 중에 수정키 없는 `Esc`를 누르거나 칸 밖을 누르거나 창이 비활성이 되면 원래 값을 둔다. 예외로 `game_passive_tree` 칸은 수정키 없는 `Esc`를 값으로 기록하고, 취소는 칸 밖 클릭·비활성으로만 한다. 이유: 수정키 없는 `Esc`는 트리·휠 모드의 닫기 키와 항상 겹쳐 프로그램 단축키가 될 수 없고, `game_passive_tree`는 `Esc`와 같으면 중복 등록하지 않는 게임 키다(`bindings.rs`).
*   기록 중에는 설정 창 자체의 닫기 단축키(`closes_settings`)를 판정하지 않는다.
*   `지우기`는 선택 단축키 다섯 개에만 있으며 값을 `None`(파일에는 `""`)으로 만든다.
*   GPUI `Keystroke`에서 `Hotkey`로 바꾸는 함수는 `closes_settings`의 키 이름 대응을 거꾸로 쓴 순수 함수로 두고 단위 시험한다. Shift+숫자·백틱은 기존처럼 `keyboard_mapper`로 바뀐 글자를 되돌려 판정한다. `Modifiers::platform`은 `Win`, `function`은 무시한다.
*   OS가 먼저 가져가는 조합(`Win+L` 등)은 앱에 오지 않는다. 기록되지 않을 뿐 오류 처리는 하지 않는다.

### 7.4 검사

검사는 `core`의 순수 함수로 두고, 대기 설정이 바뀔 때마다 돌린다. 결과는 칸별 오류로 보인다.

*   **단축키 충돌:** `exile_core::input::bindings::build_tables(&pending, platform::keys::resolve)`를 그대로 돌린다. `BindingError::Conflict { first, second }`의 두 이름 중 사용자가 방금 고친 칸(없으면 둘 다)에 `<다른 쪽 이름>과(와) 같은 키입니다`를 보인다. 상대가 트리 도식 고정 키(`tree_q` 등)나 휠 `Esc`면 "트리 도식의 Q", "휠 넘기기의 Esc"처럼 보인다. `BindingError::Resolve`는 그 칸에 `이 키를 이 키보드에서 찾을 수 없습니다`.

| 키 | 범위 | `−/+` 한 칸 |
| --- | --- | --- |
| `omni_long_press_ms`, `long_press_ms` | 1~60000 (기존) | 10 |
| `copy_wait_ms`, `paste_delay_ms` | 0~2000 (새 범위) | 10 |
| `wheel_throttle_ms` | 0~5000 (새 범위) | 10 |
| `lookahead_steps` | 0~20 (새 범위) | 1 |
| `tolerance` | 0~255 (새 범위, 사용처가 이미 `min(255)`) | 1 |

새 범위는 `core::settings`의 상수로 두고 **파일 해석(`Settings::parse`)에서도 같은 범위를 검사**한다(기존 `long_press_ms` 방식). 화면에서 막은 값을 파일에서는 받는 불일치를 없애기 위해서다. 범위 밖 값이 든 기존 파일은 시작 때 파싱 오류(줄 번호 포함)와 기본값 실행이 된다.

*   **경로:** 빈 값은 자동이다. 창을 열 때와 경로가 바뀔 때 해당 경로를 백그라운드에서 확인한다. 결과가 현재 값과 같고 경로가 존재하지 않으면 칸 아래에 경고(주황, `WARNING`)를 보이되 적용은 막지 않는다. `log_file`은 파일, 나머지는 폴더로 확인한다.
*   **게임 실행 파일 이름:** 쉼표로 나눈 뒤 앞뒤 공백을 지우고 빈 조각을 버린다. 하나도 남지 않으면 오류다.

### 7.5 저장

*   `core::settings`에 `[ui]` 저장(`save_ui`)을 일반화한 함수를 둔다. 입력은 대기 설정과 기준 설정이고, **기준과 다른 키만** 원문에서 값의 span을 바꾸거나 빠진 키를 넣는다. 기존 `save_ui`의 일반 표·인라인 표·점 표기 처리와 줄 끝 보존 규칙을 그대로 따른다. `save_ui`는 이 일반 함수를 쓰도록 바꾸고 따로 남기지 않는다.
*   쓰기 전에 현재 파일을 다시 읽는다. 전체가 `Settings::parse`를 통과하지 못하면 쓰지 않고 띠에 `설정 파일을 해석하지 못했습니다 (N행 M열): …`를 보인다.
*   편집한 원문을 다시 `Settings::parse`해 결과의 바꾼 키가 대기 값과 같은지 확인한다. 병합 결과에 공백이 아닌 실행 파일 이름이 하나 이상 있어야 하며 `build_tables`의 단축키 검사도 통과해야 `save_atomic_bytes`로 교체한다. 실패하면 쓰지 않고 띠에 오류를 보인다. 창을 연 뒤 외부 편집으로 생긴 문제도 검사한다.
*   창을 연 뒤 외부 편집기로 같은 키를 고쳤다면 대기 값이 이긴다. 다른 키의 외부 편집은 보존된다.
*   단축키는 `Hotkey::label()`(수정키 `Ctrl+Shift+Alt+Win` 순 정규화), `None`은 `""`로 쓴다. `game_exe_names`는 TOML 문자열 배열로 쓴다.

### 7.6 재시작

순서 (`다시 시작해서 적용`):

1.  검사(§7.4)와 저장(§7.5). 실패하면 띠에 오류를 보이고 멈춘다. 앱은 그대로 돈다.
2.  `std::env::current_exe()`를 환경 변수 `EXILE_GPUI_RESTART=<옛 PID>:<항목>`과 함께 인자 없이 띄운다. `<항목>`은 적용을 누를 때 보고 있던 항목(`character`|`display`|`input`|`advanced`)이다. 다른 환경 변수(`EXILE_GPUI_HOME` 등)는 그대로 물려준다. 띄우기 실패면 띠에 오류를 보이고 멈춘다. 파일은 이미 저장됐으므로 문구는 `저장했지만 다시 시작하지 못했습니다. 앱을 직접 다시 켜 주세요`다.
    적용 요청은 창과 별개로 끝까지 처리한다. 저장 중 창을 닫아도 성공하면 한 번만 재시작을 요청하고, 창이 없을 때의 실패는 로그에 남긴다.
3.  옛 프로세스는 트레이 `종료`와 **같은 정상 종료 순서**를 밟는다. 이 순서를 함수로 꺼내 트레이 종료와 재시작이 같이 쓴다. 저장이 다 끝난 뒤 끝난다.
4.  새 프로세스는 `app::run`에서 단일 실행 검사 **전에** `EXILE_GPUI_RESTART`를 읽고 지운다. 옛 PID 프로세스가 끝날 때까지 최대 15초 기다린 뒤 `single_instance`를 잡는다. 프로세스 대기는 `platform`의 새 함수(`OpenProcess(SYNCHRONIZE)` + `WaitForSingleObject`)로 한다. 옛 프로세스가 이미 없으면 바로 진행한다. 15초가 지나면 지금처럼 "이미 실행 중입니다"로 끝난다. 값이 형식에 맞지 않으면 무시하고 보통 시작한다.
5.  새 프로세스는 시작을 마친 뒤 설정 창을 `<항목>`으로 연다. 여는 경로는 트레이 `설정`과 같은 `SettingsDoor`이고 활성화는 `show_settings_window` 한 곳이다.

전경: Windows는 전경 프로세스가 띄운 프로세스에 전경 권한을 준다. 옛 프로세스의 설정 창이 활성인 상태에서 띄우므로 새 설정 창이 앞으로 올 것으로 보지만 **[미검증]**이다. 거부되면 기존처럼 경고 로그만 남기고 우회하지 않는다.

### 7.7 기존 문서 반영 (같은 변경에서)

*   `docs/designs/exile-gpui.md`: Overview·문제 정의·Non-Goals의 "단축키·경로·`[timing]` 편집은 Phase 6" 서술, §4 설정(외부 편집 재시작, 설정 창 저장 예외에 `입력`·`고급`의 재시작 적용 추가, 새 범위), §13 Phase 6 행과 진행 순서에 이 설계 링크.
*   `docs/gpui-guide.md` §2 "일반 설정 창" 행에 새 심볼(키 기록, 대기 설정, 재시작)을 더한다(가이드 §8).
*   `README.md` 설정 절: 설정 창에서 고치는 방법, `다시 시작해서 적용`, 새 범위.
*   `docs/ingame-checklist.md`에 `## Phase 6: 통합 설정` 절(준비·환경·자동 검사·소유자 점검)을 더한다.
*   `docs/designs/2026-11-20-ui-redesign.md`와 `docs/reviews/`는 당시 기록이므로 고치지 않는다.

## 8. 먼저 확인할 것

구현 첫 작업으로 고정 커밋 `05c93905`의 GPUI Windows 플랫폼 소스에서 다음을 확인하고 결과를 이 문서 §8 아래에 적는다.

*   `WM_SYSKEYDOWN`(Alt 조합, `F10`)이 `KeyDownEvent`로 뷰에 오는지.
*   `Win` 수정키가 `Modifiers::platform`으로 오는지.
*   `Tab`·`Enter`·`Space`가 포커스 이동 등 다른 처리에 먼저 쓰이지 않는지.

Alt 조합이 오지 않으면 구현을 멈추고 소유자에게 묻는다. 선택지는 Alt 조합 기록 포기, §6.2의 창 프로시저 방식이다.

### 확인 결과

Zed `05c93905`의 Windows 소스를 정적으로 확인했다. GPUI 근거 경로는 Zed 체크아웃 루트 기준이며, 실제 키 입력은 [미검증]이다.

*   **Alt 조합·F10:** GPUI가 관리하는 창의 `WM_SYSKEYDOWN`은 `WM_KEYDOWN`과 같은 경로로, `TranslateMessage`·`DispatchMessageW` 전에 `KeyDownEvent`로 전달된다(`crates/gpui_windows/src/platform.rs:575-588,1175-1191,1320-1336`, `crates/gpui_windows/src/events.rs:426-450,1573-1610`). 창 콜백은 포커스 경로의 키 처리로 넘긴다. 매칭된 키 바인딩이나 앞선 리스너가 소비하지 않으면 캡처 리스너와 버블 리스너(`on_key_down`)가 받는다(`crates/gpui/src/window.rs:2285-2296,6348-6353,6642-6643,6728-6805,6857-6874,6900-6929`, `crates/gpui/src/elements/div.rs:516-545`).
    `Alt+F4`·`Alt+Space`·`F10`을 먼저 거르는 분기는 없다. GPUI가 전파를 중단하면 기본 Windows 처리를 건너뛴다. 전파가 유지되거나 키 변환·입력 콜백을 사용할 수 없으면 일반 Win32 처리로 넘긴다. 창 프로시저는 `WM_SYSKEYDOWN`·`WM_SYSCHAR`·`WM_SYSCOMMAND`를 `DefWindowProcW`로 넘기므로 시스템 메뉴나 창 닫기 기본 동작이 가능하다. 메시지 펌프를 거치지 않고 창 프로시저에 직접 온 `WM_SYSKEYDOWN`은 `KeyDownEvent`로 바뀌지 않는다. Windows가 `WM_CLOSE`를 보내면 GPUI 닫기 콜백이 받는다(`crates/gpui_windows/src/platform.rs:581-588,1184-1191`, `crates/gpui_windows/src/window.rs:1468-1479`, `crates/gpui_windows/src/events.rs:99-109,149-169,318-322,426-450`).
*   **Win 수정키:** `current_modifiers`는 `GetKeyState`로 왼쪽·오른쪽 Win 중 하나라도 눌렸으면 `platform: true`를 만들고 Windows의 `function`은 항상 `false`로 둔다. Win 자체와 CapsLock은 키 누름 대신 상태가 바뀔 때 `ModifiersChanged`를 보낸다. 설정 창은 기존 `LocalKey::Capslock` 경로에서 잠금 상태 변화를 확인한다(`crates/gpui_windows/src/events.rs:1539-1575,1785-1805`; 앱 `crates/app/src/ui/settings_window.rs:221-225,694-699`).
*   **Tab·Enter·Space:** 각각 `tab`·`enter`·`space`인 `KeyDownEvent`로 들어온다(`crates/gpui_windows/src/events.rs:426-450,1580-1586,1631-1650`). GPUI는 키맵을 리스너보다 먼저 검사하므로 바인딩이 있으면 이벤트를 보류하거나 소비할 수 있다. 다만 기본 키맵은 비어 있고, `focus_next`·`focus_prev`는 명시적으로 호출하는 API이지 Tab을 자동 처리하는 경로가 아니다(`crates/gpui/src/window.rs:2798-2818,6728-6805`, `crates/gpui/src/app.rs:1056,2868-2872`, `crates/gpui/src/keymap.rs:16-23`). `crates/app`에서 `bind_keys`·`KeyBinding` 등록은 찾지 못했다. 기존 설정 창의 `capture_key_down`은 자식의 버블 단계보다 앞서므로, 포커스된 글꼴 입력 칸의 Enter 제출이나 GPUI 요소의 Enter·Space 키를 뗄 때의 클릭 변환보다 먼저 받는다. 전파된 키의 `WM_CHAR`는 키 누름 처리 뒤에 생기는 별도 문자 입력이다. Tab·Enter에 해당하는 제어문자는 걸러지고 Space는 입력 처리기가 있으면 삽입할 수 있다(`crates/gpui/src/window.rs:6900-6929`, `crates/gpui/src/elements/div.rs:3125-3189`, `crates/gpui_windows/src/platform.rs:581-588`, `crates/gpui_windows/src/events.rs:470-477,1415-1444`; 앱 `crates/app/src/ui/settings_window.rs:679-693`, `crates/app/src/ui/text_input.rs:185-188,412-416`).
*   **Shift+숫자·반복:** 숫자열 `VK_0`~`VK_9`에 Shift가 눌리면 `key`는 자판에 따른 Shift 문자로 바뀌고, 변환이 성공하면 `modifiers.shift`를 지운다(예: 미국 자판의 `Shift+1`은 `key = "!"`). `key_char`는 Shift를 지우기 전에 실제 키 상태로 `ToUnicode`를 호출해 얻은 별도 입력 문자다(다른 수정키·자판에 따라 `key`와 다르거나 없을 수 있다). `is_held`는 두 키 누름 메시지에서 모두 `lParam`의 이전 키 상태 비트 30을 사용하므로 첫 누름은 `false`, 자동 반복은 `true`다(`crates/gpui_windows/src/keyboard.rs:148-160,174-207,209-238,241-247`, `crates/gpui_windows/src/events.rs:426-436,1631-1698`, `crates/gpui_windows/src/platform.rs:1184-1191`).

## 9. 검증

자동 검사(구현자가 실행해 결과를 기록):

*   `core`: 일반화한 저장(바꾼 키만 바뀌고 주석·순서·다른 값 보존, 인라인 표·점 표기, 빠진 키 삽입, 해석 실패 파일 거부), 새 범위의 파싱 오류, 충돌 오류를 칸 이름으로 바꾸는 함수.
*   `app`: `Keystroke`/`LocalKey` → `Hotkey` 변환(지원 키 전부, Shift+숫자, CapsLock, 지원하지 않는 키, Esc 취소와 `game_passive_tree` 예외), 대기 설정의 변경 수·되돌리기, `EXILE_GPUI_RESTART` 해석.
*   `platform`: 끝난 PID와 없는 PID 기다리기.
*   전체: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`.

소유자 점검(실행 전까지 **[미검증]**, 점검표 Phase 6 절):

*   `CapsLock`, `Ctrl+Shift+F5`, `Alt+Q`, `` ` ``, `Win+F1` 기록. 지원하지 않는 키 표시.
*   트리 도식 키(`Q`)와 겹치는 omni 기록 시 즉시 오류, 적용 비활성.
*   `다시 시작해서 적용` 뒤 트레이 아이콘이 하나만 남고, 새 설정 창이 `입력`으로 열리며 앞으로 오는지. 바꾼 키가 게임에서 동작하는지.
*   적용 뒤 `settings.toml`의 주석·순서 보존(파일 대조).
*   `고급`의 경로 칸 한글 입력(IME)과 존재하지 않는 경로 경고.
*   창을 닫으면 대기 변경이 버려지는지.

## 10. 구현자에게 맡기는 것

*   칸 이름·설명 문구의 최종 표현(§7.1의 의미 유지).
*   대기 설정·기록 상태를 `SettingsWindow` 안에 둘지 별도 뷰로 나눌지.
*   경로 칸 `자동: …`에 보일 실제 값의 계산(게임 미연결 시 로그 파일은 `게임 폴더\logs\KakaoClient.txt` 같은 설명 문구로 대신해도 된다).
*   충돌 상대 이름(`tree_q` 등)의 한국어 표기.

## 11. 이 설계에서 에이전트가 정한 것 (소유자 확인 대상)

*   창을 닫으면 대기 변경을 확인 없이 버린다.
*   새 숫자 범위(§7.4)와 이를 파일 해석에도 적용하는 것.
*   존재하지 않는 경로는 경고만 하고 적용을 막지 않는다.
*   `game_exe_names`는 쉼표로 구분한 한 줄 칸.
*   같은 키의 외부 편집보다 대기 값이 이긴다.
*   재시작 표시는 인자가 아니라 환경 변수, 옛 프로세스 대기는 최대 15초.
*   `Esc` 취소와 `game_passive_tree`의 `Esc` 예외.
