# 적대적 리뷰 수정 계획 (2026-11-28)

- 기준 커밋: `cbdced8` (작성 시점 HEAD)
- 원 보고서: [docs/reviews/2026-11-27-adversarial-code-review.md](../reviews/2026-11-27-adversarial-code-review.md) (수정 금지)
- 판정 근거: 위원회 교차 검토 4라운드(Astra 6.2·Opus 5.5). 두 리뷰어 모두 **정적 소스 대조만** 했다. 아래 수정안의 빌드·시험·UI·IME·게임 동작은 모두 [미검증]이다.
- 기준 GPUI: Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`. 로컬 체크아웃 `Z:\packages\cargo\git\checkouts\zed-a70e2ad075855582\05c9390`.
- 원 보고서의 항목 번호(C-·H-·M-·L-)를 그대로 쓴다. "추가"는 교차 검토에서 새로 나온 항목이다.

## 0. 작업 규칙

- `AGENTS.md`를 따른다. GPUI·Win32 창·입력을 건드리는 단계는 [GPUI 실전 가이드](../gpui-guide.md) §1 "반드시 지킬 규칙", §2 해당 행, §3을 먼저 읽는다. §2의 파일·심볼이나 창·입력 정책이 바뀌면 같은 변경에서 가이드를 고친다(§8).
- 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`, `KakaoClient*.txt`, `docs/reviews/`, 루트의 추적되지 않는 CSV·도구. 실제 로그 원문·캐릭터명·계정·채팅을 문서·픽스처·커밋에 옮기지 않는다.
- 요청 없이 커밋·푸시하지 않는다. 각 항목은 요구를 만족하는 가장 단순한 형태로 고친다. 테스트용 단일 구현 trait·래퍼를 늘리지 않는다.
- 각 단계를 끝낼 때 전체 검사를 돌린다. 먼저 Z: 여유 공간을 확인한다.
  `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- 결과를 기록할 때 자동 검사, 에이전트 대조, 소유자 게임 보고를 나누어 적는다. 실행하지 않은 것은 [미검증]이다.

## 1단계: 데이터·개인정보 보존, 작은 확정 수정

| 항목 | 위치 | 수정 | 확인 |
|---|---|---|---|
| **추가: `--patch` 경로 이동** | `datapack-build/src/main.rs` `run`(CLI와 `build.toml` 병합 직후), `pack.rs` `run` | 병합 직후, 경로로 쓰기 전에 `exile_core::patch::PatchVersion::parse(&cfg.patch)?`를 부른다. 현재는 `../../..`가 `dist.join("exile-gpui-data-{patch}")`를 거쳐 `remove_dir_all`이 저장소 루트까지 지울 수 있다. | 잘못된 패치값이 경로 사용 전에 거부되는 시험 |
| **H-15(별개 결함): P0-5 게시 순서** | `datapack-build/src/wiki.rs` `run`의 `ensure!(report.wiki_gems != 0)` | 조건을 `report.passes_p05()`로 바꾼다(`wiki_gems != 0` 포함). 실패하면 기존 `vendor/`·`report.json`을 보존하고, 오류에 건수와 매칭률을 남긴다. `main.rs`의 사후 검사는 그대로 둔다. | 95% 미달일 때 기존 산출물이 바뀌지 않는 시험. 기존 성공 시험(1개 중 1개 매칭) 유지 |
| **H-1: 클립보드 게시 확인** | `platform/src/clipboard.rs` `finish_write`·`set_private_text`, `app/src/paste.rs` 붙여넣기 `send` | ① 재잠금 뒤 소유자·핸들이 다르면 `Err(PublishedWrite)`를 돌려준다. ② 성공하면 그 잠금 안에서 얻은 **요청별 게시 번호**를 돌려준다. ③ 붙여넣기 `still_ok`를 `owns_foreground(pid) && clipboard::sequence() == 게시 번호`로 바꾼다. 복사 경로 `send_copy`와 같은 형태이고, `send::run_steps`가 모든 `Down` 직전에 부르므로 Delete·Ctrl·V가 모두 덮인다. 공유 전역 번호를 나중에 다시 읽지 않는다. | 외부 쓰기가 끼면 송신이 취소되는 시험. 기존 조건부 복원 유지. 게임이 `SendInput` 뒤 늦게 읽는 잔여 구간은 한계로 남는다 |
| **H-10: 빈 클라이언트 사각형** | `app/src/overlay.rs` `settings_rect` | 한 축이라도 0이면 이미 구한 작업 영역으로 대체한다. | 0 크기 입력 단위 시험 |
| **H-2: 시작 오류 상자** | `app/src/app/mod.rs` 시작 콜백, `app/src/main.rs` | 시작 콜백에서는 오류를 보관하고 `cx.quit()`만 부른다. `run()`이 돌려준 오류를 기존 진입점에서 표시한다. | `quit` 뒤 `run()`이 반환하는지 [미검증]. 확인 필요 |
| **H-14: 익명화 헤더** | `datapack-build/src/anonymize.rs` | 출력 형식은 유지한다. 첫 `] ` 앞부분이 표준 헤더 정규식(예: `^\d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2} \d+ [0-9a-f]+ \[[A-Z]+ Client \d+$`)과 맞지 않는 줄은 버린다. Web root 줄은 고정 호스트·고정 경로에, `PatchVersion::parse`로 검증한 패치 번호만 넣어 다시 만든다. 런타임 파서 `core::log::parse`의 느슨한 계약은 바꾸지 않는다. | `datapack-build/tests/fixtures/log_sample.txt`는 축약 헤더라서 0/11줄이 맞는다. **표준형 합성 헤더로 갱신**하고 기존 기대치(6줄, 범위 3줄)를 유지한다. 비표준 앞부분이 제외되는 사례를 추가한다. 실제 클라이언트 헤더 문법 전체는 [미검증] |

## 2단계: 입력 오염, 기능 상실, 자원 복구

| 항목 | 위치 | 수정 | 확인 |
|---|---|---|---|
| **추가: 전경 훅 설치 실패** | `platform/src/hook/thread.rs` (`SetWinEventHook` 실패 처리, `handle_key`·`handle_mouse`) | `win_event`가 무효이면 판정 전에 `foreground_pid()`로 실제 PID를 확인하고 `set_foreground`를 부른다. 확인되기 전에는 가로채지 않는다. 감시 타이머만으로 보정하는 안은 쓰지 않는다. | [미검증]. 설치 실패를 만드는 시험은 어렵다. 판정 순서를 코드로 대조한다 |
| **H-5 ①: `VK_PACKET`** | `platform/src/hook/thread.rs` `handle_key` | `kb.vkCode == VK_PACKET`이면 디스패처를 거치지 않고 상태 갱신 없이 바로 통과시킨다. 지금은 유니코드 값이 스캔 코드 인덱스와 겹쳐 바인딩 판정에 들어갈 수 있다(예: U+003B와 F1). | 가능하면 디스패처 단위 시험 |
| **H-6: 훅 재설치 뒤 고착** | `platform/src/hook/thread.rs` `reinstall`, `dispatch.rs` `reset`, 트리 마우스 차단 비트 | 일괄 초기화는 하지 않는다. 재설치에 성공한 시점에, 소유권이 남은 키 슬롯(`latched`·`blocked`·`passed`)과 `tree_mouse.blocked` 버튼만 `GetAsyncKeyState`로 물리 상태와 대조해, 뗀 것으로 확인된 것만 정리한다. 키 슬롯은 스캔 코드·확장 비트에 대응하는 가상 키로 조회한다. 트리 비트를 정리한 뒤 마우스 훅이 아직 필요한지 다시 판단한다. 누른 채 전경만 왕복한 키는 소유권을 유지한다. | `platform/tests/hook_dispatch.rs` 기존 시험 유지. UAC에서 실제로 `KEYUP`이 빠지는지는 소유자 확인 |
| **H-12: 시작 역스캔** | `core/src/log/tail.rs` 역스캔, 호출부 `app/src/app/windows.rs` | 블록 사이에 종료(취소) 여부를 확인한다. 한 줄이 상한을 넘으면 이전 개행까지 통째로 버린다. 총 스캔 상한은 넣지 않는다. | 개행 없는 큰 입력, 취소 시험 |
| **M-6 ①: 고정 패널 HWND** | `app/src/overlay.rs` `open_overlay`, `app/src/app/coordinator/mod.rs` | 고정 패널은 `adopt`가 성공한 뒤에만 조정자가 HWND를 쓴다. 실패하면 시작 오류로 처리한다. 동적 창의 계약은 바꾸지 않는다. **가이드 §2의 고정 패널 행을 같은 변경에서 고친다.** | 코드 대조 |
| **H-8: WGC 복구** | `app/src/capture_worker.rs` `WgcSource`, `platform/src/capture/{mod,wgc}.rs` | ① `CaptureError::Api`에 HRESULT를 보존한다. ② `DXGI_ERROR_DEVICE_REMOVED`/`RESET`이면 `Capturer`를 버리고 다음 요청에서 다시 만든다. ③ 세션이 무효가 된 오류는 `session = None`으로만 비워 기존 `bind` 경로로 다시 연결한다. ④ 처음 생성 실패는 다음 요청에서 다시 시도하고, `client_size`도 그 실패에 막히지 않게 한다. ⑤ 새 프레임 없는 타임아웃(캐시 프레임 반환)은 고장으로 보지 않는다. ⑥ WinRT 초기화 실패의 스레드 단위 캐시는 이 수정으로 복구되지 않는다고 주석에 적는다. | [미검증]. 장치 상실은 실측 어려움 |
| **C-2 ①②: IME와 `적용`** | `app/src/ui/settings_window.rs` (`적용` 버튼, 글꼴 입력 관찰자), `app/src/ui/settings_edit.rs` `finish_composition` | ① 조합 중 렌더에서는 `적용`에 `on_click`을 달지 않는다(`.when(!composing, ...)`). 비활성 스타일만으로는 부족하다. 고정 GPUI는 mouse-down을 받은 프레임에 클릭 리스너가 있어야 `pending_mouse_down`을 기록하므로(`gpui/src/elements/div.rs`), 조합 중에 시작한 클릭은 발화하지 않는다. 조합이 시작·끝날 때 부모를 `notify`해 버튼 상태가 제때 다시 그려지게 한다. `apply_typed`의 실행 시점 가드는 유지한다. ② blur 때 포커스를 잃은 **그 입력칸만** `unmark_text`로 정리한다. `적용` 핸들러에서 `finish_composition`을 먼저 부르지 않는다. | `app/tests/settings_window.rs`의 `enter_during_composition_does_not_apply_a_partial_font` 유지. 조합 중 클릭이 적용되지 않는 시험 추가. 실제 한국어 IME [미검증] |
| **C-2 ③: 입력칸 사이 OS 조합 누출** | `settings_edit.rs`의 필드 전환, `text_input.rs` | **1안만 구현하고, 소유자 실측 전에는 완료로 적지 않는다.** 다른 칸이 조합 중일 때 새 칸을 누르면 그 mouse-down을 소비한다. 텍스트를 받지 않는 `SettingsWindow` 포커스로 옮기고, **루트의 `on_focus`가 실제로 그려진 것을 관측한 뒤** 다음 프레임에 대상 칸으로 포커스를 준다. mouse-down에서 곧바로 `on_next_frame`으로 B를 예약하면 첫 draw가 B를 볼 수 있어 안 된다. 그러면 GPUI가 paint 끝 `update_ime_enabled`에서 true→false 전환으로 `CPS_COMPLETE`와 컨텍스트 해제를 스스로 한다. 클릭 위치 캐럿 배치는 생략된다. **2안(`ImmNotifyIME(CPS_CANCEL)`)은 자동으로 대체하지 않는다.** 조합을 취소하는 입력 정책 변경이므로 소유자가 결정하고 가이드 §2도 고쳐야 한다. | 채택 기준: 앞 칸에 최종 글자가 정확히 한 번 남고 다음 칸에는 들어가지 않는다. 소유자 IME 실측 필요 |
| **H-3: 다중 DPI 첫 배치** | `app/src/app/item_menu.rs` `OpenItemMenu::place`, `app/src/ui/acquire_popup.rs` 첫 배치 | **새 HWND의 첫 배치에서만** `place` → `flush_deferred` → `outer_rect`가 요청과 다르면 한 번 더 `place` → `flush` → 결과 확인 순서로 한다(`settings_door.rs`가 이미 쓰는 패턴). 다시 일치할 때만 훅을 무장하고 표시한다. 획득 팝업은 첫 표시 전에 맞춘다. 요청 사각형이 훅 hit box로 가기 때문이다. 근거: 고정 GPUI는 `show: false`이면 `initial_placement`를 `activate()`에서만 적용하므로, 창은 `CW_USEDEFAULT` 위치에서 시작하고 DPI가 다른 모니터로 옮길 때 `WM_DPICHANGED` 제안 사각형으로 크기가 바뀐다. 훅 무장·표시·전경 확인은 각 호출부에 남긴다. 토스트 일괄 flush는 보존하고, 트리 드래그마다 두 번 배치하지 않는다. | DPI가 다른 구성에서 아이템 메뉴를 연달아 열어도 표시되고, 실측 영역과 훅 영역이 같은지 소유자 실측 필요 |

## 3단계: 드문 경로, 잠재 결함, UX

| 항목 | 위치 | 수정 |
|---|---|---|
| **L-1: 복사 복원** | `platform/src/clipboard.rs` `read_text_with_sequence`, `app/src/paste.rs` `perform_copy` | 같은 열기 구간에서 소유자와 공개 여부(`may_read_current`)를 함께 판정한다. **소유자 불명이면서 비공개인 새 내용**만 읽기와 `restore_if_sequence`를 모두 건너뛴다. `text.is_some()` 일괄 조건은 쓰지 않는다. `app/tests/paste.rs`의 `private_clipboard_is_not_read`(게임 소유 비공개 복사는 복원)와 `ownerless_game_copy_still_restores`는 그대로 통과해야 한다. |
| **L-3: 빈 가이드 재로드** | `app/src/session.rs` `reload_guide`, `app/src/slots.rs` | 슬롯 적재와 같은 패턴을 쓴다. 허용 조건에 `can_restore_empty_view`를 쓰고, 빈 보기면 `relocate`를 건너뛰며(`progress.rs`의 `view[0]` 패닉 방지) 기존 `empty_acquisition_view` 안내를 낸다. 전체 슬롯 선검증은 유지한다. |
| **추가: 훅 큐 포화** | `platform/src/hook/thread.rs`·`dispatch.rs` 전경 알림 | `Foreground(false)`의 `try_send`가 실패하면 플래그를 켠다. 다음 `emit`이나 감시 타이머 때 `Foreground(false)`를 먼저 보내고, 현재 전경이 참이면 이어서 `Foreground(true)`를 보낸다. 둘 다 성공했을 때만 플래그를 끈다. 소비자 `ForegroundEpoch`는 `false`를 받아야 세대를 올리기 때문이다. |
| **H-11: 휠 종료 레이스** | `platform/src/hook/thread.rs` `end_mode`·`store_mode`, `app/src/omni.rs`, `app/src/app/coordinator/menu.rs` | `ModeEnded(Wheel)`에 종료된 휠 세대(토큰 상위 32비트)를 싣는다. `set_mode(Wheel)`은 새 토큰을 돌려준다. 앱은 `WheelSession`과 거기서 만든 `pending`에 진입 세대를 기록하고, 세대가 같은 세션과 그 파생 요청만 정리한다. 휠에서 나오지 않은 `PasteNow`·`Purchase`는 남긴다. 현재 `hook.mode_ticket()`만 비교하는 안은 새 `pending`까지 지우므로 쓰지 않는다. |
| **H-4: 틱 산술** | `app/src/omni.rs` `hold_after`·`MenuState::omni_delay`, `core/src/input/machine.rs` 대조 | 역전된 tick과 정상 wrap-around를 일관되게 판정한다(예: 경과값이 `i32::MAX`를 넘으면 0). `Immediate → Purchase` 오발은 도달할 수 없으므로 구매 분기는 고치지 않는다. |
| **추가 2b: skip과 젬 목록** | `datapack-build/src/tables.rs` skip 분기 | 같은 파일의 `target_offer` 패턴처럼 `rule.gems`(빈 목록이면 전부)에 해당하는 choice만 지우고, 비어 버린 offer는 제거한다. `validate`에서 조합을 거부하지 않는다(설계가 젬별 skip을 정의한다). 현재 `tools/datapack/exceptions.toml`의 skip 규칙은 모두 빈 목록이라 출력이 바뀌지 않아야 한다. |
| **추가: 메뉴 닫기** | `app/src/app/coordinator/menu.rs` `apply_menu_effect` | 닫는 effect 목록에 `Purchase`·`PasteNow`를 추가한다. H-1 수정과 별개인 UX 정리다. |
| **C-1: WGC 매핑 방어** | `platform/src/capture/wgc.rs` `read_region` | 성공한 `Map`의 null 포인터와 짧은 `RowPitch`를 검사하고, 실패를 돌려주기 전에 `Unmap`을 짝 맞춘다. |
| **H-3 나머지 창** | 젬 링크·토스트·트리 | 필요하면 숨김 창의 최초 물리 배치와 확인만 공통화한다. 매 배치마다 두 번 flush하지 않는다. |
| **H-5 ②: AltGr** | `platform/src/hook/dispatch.rs` `MODIFIER_KEYS` | **소유자가 실제 배열을 확인한 뒤**에만 한다. 필요하면 합성 Ctrl(`0x21D`)을 별도 side 비트로 추적해, 그 뗌이 물리 LCtrl 비트를 지우지 않게 한다. 같은 좌측 비트에 넣는 안은 쓰지 않는다. 재설치 시 `GetAsyncKeyState`가 둘을 구분하지 못하는 한계는 남는다. |

## 4. 고치지 않는 것 (합의된 오탐·보류)

- H-15 원 주장(`meta.files` 해시 미검증, P0-5 분자 정의): 설계대로다.
- M-12 설정 중복 키 디스크 손상: 재파싱이 원자적 쓰기보다 먼저라 성립하지 않는다. 수동 TOML 패처는 확장하지 않는다.
- H-6 일괄 초기화, H-7 `SetWindowSubclass` 전면 교체: 하지 않는다. H-7은 Low로 보류한다.
- H-14의 "검증한 필드만 재구성"은 replay 형식 영향을 확인한 뒤로 미룬다.

## 5. 소유자 결정·실측이 필요한 것

1. ~~C-2 ③ 1안이 실패하면 2안(`CPS_CANCEL`, 조합 취소 정책) 채택 여부~~ — 1안 통과(소유자 보고, 2026-11-30)로 결정할 필요 없음
2. ~~H-5 ② AltGr: 실제 키보드 배열~~ — 해당 없음(소유자 결정, 2026-12-01)
3. 실측: DPI가 다른 모니터 구성에서 아이템 메뉴·획득 팝업, 한국어 IME 입력칸 전환, 관리자 창·UAC를 거친 뒤 단축키·마우스 버튼 고착

## 6. 진행 기록

단계마다 아래에 결과를 덧붙인다. 각 항목은 자동 검사, 에이전트 대조, 소유자 게임 보고로 나눠 적고, 실행하지 않은 것은 [미검증]으로 둔다.

- 1단계 (HEAD 기준 `cbdced8` 일치 확인):
  - **추가(`--patch` 경로 이동)**: `crates/datapack-build/src/{main,pack}.rs`, `crates/datapack-build/tests/pack.rs`. 병합 직후 및 `pack::run` 진입 시 `PatchVersion::parse(&cfg.patch)` 검사 추가.
    - 자동 검사: `invalid_patch_is_rejected_before_touching_paths` 포함 `datapack-build` 시험 131개 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
  - **H-15(P0-5 게시 순서)**: `crates/datapack-build/src/wiki.rs`, `crates/datapack-build/tests/wiki_map.rs`. 게시 전 `report.passes_p05()` 검사 및 건수·매칭률 오류 메시지 출력.
    - 자동 검사: `p05_match_rate_below_threshold_preserves_existing_vendor_and_report` 포함 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과. 실서비스 Wiki 게시 [미검증].
  - **H-1(클립보드 게시 확인)**: `crates/platform/src/clipboard.rs`, `crates/app/src/paste.rs`, `crates/app/tests/paste.rs`. `finish_write` 재잠금 뒤 소유자·핸들 불일치 및 `seq == 0` 시 `Err(PublishedWrite)` 반환, 성공 시 요청별 게시 번호 반환, 붙여넣기 `still_ok`를 `owns_foreground(pid) && clipboard::sequence() == seq`로 변경.
    - 자동 검사: `exile-app` `paste` 시험 40개(외부 쓰기 취소 회귀 시험 포함), `exile-platform` 단위 시험 통과.
    - 에이전트 대조: `send::run_steps`의 모든 `Step::Down` 직전 검사 확인. 참고(범위 외 기록): `reviewer-astra-fast`가 `coordinator/menu.rs`의 아이템 레벨 복사(`set_private_text`)와 붙여넣기 120ms 대기 중 `restore_if_unchanged`의 전역 `OUR_SEQUENCE`/`OUR_WRITE` 공유 가능성을 지적했으나, 계획상 "기존 조건부 복원 유지" 범위를 보존해 본 단계에서는 변경하지 않음.
    - 소유자 게임 보고 / 실클립보드·게임 입력: [미검증].
  - **H-10(빈 클라이언트 사각형)**: `crates/app/src/overlay.rs`. `settings_rect`에서 `client`의 `width == 0 || height == 0`이면 `work`로 대체.
    - 자동 검사: `overlay` 단위 시험 7개(`(0,0)`, `(0,h)`, `(w,0)` 포함) 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과. 실제 설정 창 표시 [미검증].
  - **H-2(시작 오류 상자)**: `crates/app/src/app/mod.rs`. 시작 콜백에서 오류 보관 후 `cx.quit()`만 호출하고 `run()` 반환 오류를 `main.rs`에서 표시.
    - 자동 검사: 워크스페이스 빌드·시험·클리피·포맷 통과.
    - 에이전트 대조: 고정 Zed `05c9390` `gpui_windows/src/platform.rs`의 `quit()` → `PostQuitMessage(0)` → `run()` 반환 경로 및 `main.rs` 오류 표시 경로 확인.
    - 실제 Windows 시작 실패 시 `quit()` 뒤 `run()` 반환 및 오류 상자 표시: [미검증].
  - **H-14(익명화 헤더)**: `crates/datapack-build/src/anonymize.rs`, `crates/datapack-build/tests/{anonymize.rs,fixtures/log_sample.txt}`. 첫 `] ` 앞부분 표준 헤더 검사, `WebRoot` 고정 호스트·경로 + `PatchVersion::parse` 재구성, 합성 픽스처 표준 헤더 갱신.
    - 자동 검사: `anonymize` 시험 8개(전체 6줄, 범위 3줄, 비표준 헤더 제외, Web root 재구성) 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과. 실제 클라이언트 헤더 문법 전체: [미검증].
  - **1단계 전체 검사** (Z: 여유 공간 425.06 GB): `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` 모두 종료 코드 0 통과.
- 2단계:
  - **추가(전경 훅 설치 실패)**: `crates/platform/src/hook/thread.rs`. `win_event` 무효 시 키·마우스 콜백과 길게 누름 타이머에서 `foreground_pid()`로 PID를 확인하고 `set_foreground` 호출. PID 미확인 시 누름은 가로채지 않고 통과시키며, 기존 차단 키·트리 버튼의 뗌은 소유권 고착을 막기 위해 해제 경로 처리.
    - 자동 검사: `exile-platform` 단위 시험 69개, `hook_dispatch` 28개, `hook_thread` 2개, `hook_wheel` 4개 통과.
    - 에이전트 대조: `reviewer-astra-fast` 리뷰 지적(데드라인 타이머·PID 미확인 UP 경로) 반영 후 판정 순서 대조.
    - 실제 `SetWinEventHook` 설치 실패: [미검증].
  - **H-5 ①(`VK_PACKET`)**: `crates/platform/src/hook/thread.rs`. `kb.vkCode == VK_PACKET`이면 상태 갱신·디스패처 진입 없이 통과.
    - 자동 검사: F3와 스캔 코드가 겹치는 `VK_PACKET` 입력 단위 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
  - **H-6(훅 재설치 뒤 고착 — 계획 편차 기록)**: `crates/platform/src/hook/{thread,dispatch}.rs`. 일괄 초기화 없이, 재설치 성공 시 `GetAsyncKeyState`로 뗌이 확인된 비차단(`passed`) 키 슬롯만 정리하고 마우스 훅 필요성은 `sync_mode`에서 재판단. **계획 편차(`architect-opus` 자문 반영)**: Windows `WH_KEYBOARD_LL`/`WH_MOUSE_LL`이 삼킨(`blocked`) 키·트리 버튼은 `GetAsyncKeyState`에 눌림이 기록되지 않아 0으로 읽히므로, 이를 정리하면 "누른 채 전경 왕복 시 소유권 유지"를 깨뜨린다. 따라서 차단 입력은 소유권을 유지하며(놓친 UP이 있어도 다음 누름의 뗌에서 `take`/비트로 자가 복구, 영구 고착 아님) 한계를 주석에 명시.
    - 자동 검사: `platform/tests/hook_dispatch.rs` 기존 28개 유지 + 차단 슬롯 유지·통과 슬롯 정리 단위 시험 통과.
    - 에이전트 대조: `architect-opus` 자문 및 코드 대조 완료.
    - 삼킨 키의 비동기 상태, 실제 UAC 중 `KEYUP` 유실·첫 누름 손실, 대화형 데스크톱 시험 5개: [미검증] (소유자 확인 필요).
  - **H-12(시작 역스캔 — 호출부 차이 기록)**: `crates/core/src/log/tail.rs`, `crates/core/tests/log_tail.rs`, `crates/platform/src/log_reader.rs`. 블록 간 취소 확인, 상한 초과 줄 이전 개행까지 통째로 폐기, 총 스캔 상한 없음. **코드 차이**: 계획의 `app/src/app/windows.rs`는 이미 종료 신호를 보내고 있었고, 실제 역스캔 호출부는 `crates/platform/src/log_reader.rs`여서 여기에 취소 신호를 연결.
    - 자동 검사: `exile-core` `log_tail` 시험(개행 없는 큰 입력·취소 포함) 및 `exile-platform` `log_reader` 16개 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
  - **M-6 ①(고정 패널 HWND)**: `crates/app/src/overlay.rs`, `crates/app/src/app/mod.rs`, `crates/app/src/app/coordinator/mod.rs`, `docs/gpui-guide.md`(§1·§2·§4.1–4.2·§7 갱신). 고정 패널 5개 모두 App 대여 밖 메인 스레드에서 `adopt` 성공 뒤에만 조정자가 HWND 사용, 실패 시 열린 창 정리·시작 오류 저장·`cx.quit()`.
    - 자동 검사: 워크스페이스 빌드·시험·클리피·포맷 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과(`gpui-guide.md` §2 고정 패널 행 동기화 확인).
    - 실제 `adopt` 실패 종료·오류 상자 표시 및 진단 예제 실행: [미검증].
  - **H-8(WGC 복구)**: `crates/platform/src/capture/{mod,wgc}.rs`, `crates/app/src/capture_worker.rs`. ① `CaptureError::Api` HRESULT 보존, ② `DXGI_ERROR_DEVICE_REMOVED`/`RESET` 시 `Capturer` 폐기 후 재생성, ③ 세션 무효 및 `GraphicsCaptureItem::Closed` 관찰 시 `session = None`으로 기존 `bind` 재연결, ④ 최초 생성 실패 재시도 및 `client_size` 독립 유지, ⑤ 무프레임 타임아웃 캐시 프레임 유지, ⑥ WinRT 스레드 단위 초기화 실패 미복구 주석 명시.
    - 자동 검사: `exile-platform` 캡처 단위 시험 및 `exile-app` `capture_worker` 13개 통과.
    - 에이전트 대조: `reviewer-astra-fast` 리뷰 지적(`GraphicsCaptureItem::Closed`) 반영 후 코드 대조.
    - 실제 GPU 장치 상실·대상 창 종료 후 재연결·화면 필요 WGC 시험 5개: [미검증].
  - **C-2 ①②(IME와 `적용`)**: `crates/app/src/ui/settings_window.rs`, `crates/app/src/ui/settings_edit.rs`, `crates/app/tests/settings_window.rs`. 조합 중 렌더에서 `적용` `on_click` 미부착(`.when(!composing, ...)`), 캡처 단계 mouse-down `is_composing()` 방어, 조합 시작·종료 시 부모 `notify`, `apply_typed` 가드 유지, blur 시 포커스 잃은 칸만 `unmark_text`, `적용` 핸들러 선행 `finish_composition` 제거.
    - 자동 검사: `settings_window` 42개(`enter_during_composition_does_not_apply_a_partial_font` 유지 + 조합 중 클릭 비적용 시험 포함), `text_input` 10개 통과.
    - 에이전트 대조: 고정 GPUI `05c9390` `elements/div.rs` `pending_mouse_down` 경로 대조.
    - 실제 한국어 IME 동작: [미검증].
  - **C-2 ③(입력칸 사이 OS 조합 누출 — 1안 구현, 소유자 실측 통과)**: `crates/app/src/ui/{settings_window,settings_edit,text_input}.rs`, `crates/app/tests/settings_window.rs`. 1안만 구현(다른 칸 조합 중 클릭 시 mouse-down 소비 → `SettingsWindow` 루트 포커스 → 루트 `on_focus`·그리기 프레임 후 다음 프레임에 대상 칸 포커스; `defer_in` 우회 제거). 2안(`ImmNotifyIME(CPS_CANCEL)`) 미구현.
    - 자동 검사: 비활성 `VisualTestContext` 한계(공개 창 활성화 API 부재) 안에서 포커스 전환 보류·조합 유지 시험 통과.
    - 에이전트 대조: 고정 GPUI `05c9390`의 `on_focus`, paint 끝 `update_ime_enabled` true→false 전환 순서 대조.
    - 소유자 IME 보고(2026-11-30): 통과 — 설정 창 한 칸에서 한글 조합 중 다른 칸을 클릭했을 때 앞 칸에 글자가 한 번 남고 새 칸에는 들어가지 않음. 2안은 채택하지 않는다.
  - **H-3(다중 DPI 첫 배치 — 구현 완료, 소유자 실측 대기)**: `crates/app/src/overlay.rs`(`place_first_overlay`), `crates/app/src/app/item_menu.rs`, `crates/app/src/ui/acquire_popup.rs`, `crates/app/src/app/coordinator/panels.rs`. 새 HWND 첫 배치에서만 `place` → `flush_deferred` → `outer_rect` 불일치 시 1회 재시도 후 일치할 때만 훅 무장·표시. 토스트 일괄 flush와 트리 드래그 보존.
    - 자동 검사: `acquire_popup` 8개 및 `exile-app --lib` 첫 배치 재시도 단위 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
    - 소유자 실측: [미검증] — 다중 DPI 환경에서 연속 아이템 메뉴 표시 및 실측 영역=훅 영역 확인 전에는 완료로 적지 않음.
  - **2단계 전체 검사** (Z: 여유 공간 418.36 GB): `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` 모두 종료 코드 0 통과.
- 3단계:
  - **L-1(복사 복원)**: `crates/platform/src/clipboard.rs`, `crates/app/src/paste.rs`, `crates/app/tests/paste.rs`. 같은 클립보드 열기 구간에서 소유자와 공개 여부(`may_read_current`)를 함께 판정해 소유자 불명이면서 비공개인 새 내용만 읽기와 `restore_if_sequence`를 모두 건너뜀.
    - 자동 검사: `exile-app` `paste` 시험 41개(`private_clipboard_is_not_read`, `ownerless_game_copy_still_restores`, 소유자 불명 비공개 건너뛰기 회귀 시험 포함) 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과. 실클립보드·실게임 복사 복원 [미검증].
  - **L-3(빈 가이드 재로드)**: `crates/app/src/session.rs`, `crates/app/src/slots.rs`, `crates/app/tests/session.rs`. `can_restore_empty_view` 허용 조건 적용(첫 저장 전 런타임 진행 위치 포함), 빈 보기에서 `relocate` 건너뛰고 `empty_acquisition_view` 안내 출력, 전체 슬롯 선검증 유지.
    - 자동 검사: `session` 회귀 시험(저장 전/후 빈 가이드 재로드 및 무효 가이드 거부) 통과.
    - 에이전트 대조: `reviewer-astra-fast` 지적(첫 저장 전 런타임 진행 위치) 반영 완료.
  - **추가(훅 큐 포화)**: `crates/platform/src/hook/{dispatch,thread}.rs`. `Foreground(false)` 또는 단독 `Foreground(true)` `try_send` 실패 시 재전송 상태(`Reset`/`Restore`) 기록, 다음 `emit`·감시 타이머에서 `false`→(필요 시 `true`) 순으로 재전송하고 둘 다 성공할 때만 해제.
    - 자동 검사: `exile-platform` 단위 시험(큐 포화 및 1칸 잔여 `Foreground(true)` 단독 실패 복구 시험 포함) 통과.
    - 에이전트 대조: `reviewer-astra-fast` 지적(`Foreground(true)` 단독 실패) 반영 완료.
  - **H-11(휠 종료 레이스)**: `crates/platform/src/hook/{dispatch,mod,thread,wheel}.rs`, `crates/platform/tests/hook_{thread,wheel}.rs`, `crates/app/src/{omni,paste}.rs`, `crates/app/src/app/coordinator/menu.rs`. `set_mode(Wheel)` 토큰 반환, `ModeEnded(Wheel)`과 `MouseEvent::Wheel`에 휠 세대(상위 32비트) 적재, `WheelSession`과 파생 `pending`에 진입 세대 기록해 같은 세대만 정리하고 휠 외 `PasteNow`·`Purchase` 및 새 세션 보존.
    - 자동 검사: `exile-app` `omni` 휠 세대 회귀 시험 및 `exile-platform` 훅 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 지적(`MouseEvent::Wheel` 세대 대조) 반영 완료.
  - **H-4(틱 산술)**: `crates/core/src/input/machine.rs`, `crates/app/src/omni.rs`. 정상 wrap-around와 역전된 tick(경과 > `i32::MAX` 시 0)을 일관되게 판정, `Purchase` 분기는 `ShortLong` 전용임을 대조해 유지.
    - 자동 검사: `exile-core`·`exile-app` 틱 산술 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
  - **추가 2b(skip과 젬 목록)**: `crates/datapack-build/src/tables.rs`, `crates/datapack-build/tests/tables.rs`. `skip` 분기에서 `rule.gems`(빈 목록이면 전부)에 해당하는 choice만 제거하고 비어 버린 offer 제거. 현재 `tools/datapack/exceptions.toml`의 `a2q9`·`a4q6`은 빈 목록이라 기존 출력 불변 확인.
    - 자동 검사: `datapack-build` `tables` 24개 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과. 전체 데이터팩 재생성 비교 [미검증].
  - **추가(메뉴 닫기)**: `crates/app/src/app/coordinator/menu.rs`, `crates/app/tests/search_menu.rs`. `apply_menu_effect`의 닫기 effect 목록에 `Purchase`·`PasteNow` 추가.
    - 자동 검사: `search_menu` 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
  - **C-1(WGC 매핑 방어)**: `crates/platform/src/capture/wgc.rs`. `Map` 성공 직후 null 포인터·짧은 `RowPitch`·범위 초과를 검사하고 RAII 가드로 오류 반환 전 `Unmap` 짝 맞춤.
    - 자동 검사: `exile-platform` `capture` 단위 시험 16개 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과. 실제 창·게임 WGC 캡처 [미검증].
  - **H-3 나머지 창(젬 링크·토스트·트리 — 구현 완료, 소유자 실측 대기)**: `crates/app/src/ui/{gem_links,toast,tree_view}.rs`, `docs/gpui-guide.md`. 젬 링크·트리는 새 HWND 첫 배치에 `place_first_overlay` 사용, 토스트는 일괄 flush 후 불일치한 새 창만 모아 1회 재보정하며, 2차 불일치 후에도 매 주기 이중 flush가 반복되지 않고 첫 표시·만료 시계가 정상 시작되도록 정리. 트리 드래그 단일 배치 보존.
    - 자동 검사: `exile-app` `notices` 포함 전체 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 지적(2차 불일치 루프 방지) 반영 및 App 대여 밖 호출 확인.
    - 소유자 실측: [미검증] — 혼합 DPI 환경에서 젬 링크·토스트·트리 첫 표시와 드래그 확인 전에는 완료로 적지 않음.
  - **H-5 ②(AltGr — 해당 없음, 구현하지 않음)**: `crates/platform/src/hook/dispatch.rs` `MODIFIER_KEYS` 미수정. 에이전트 대조(2026-11-30): 소유자 PC의 입력 언어는 한국어(`00000412`) 하나이고 키보드 계층 드라이버는 `kbd101a.dll`(오른쪽 Alt = 한/영)이라 AltGr 합성 Ctrl이 생기지 않는다. 소유자가 2026-12-01에 "해당 없음"으로 결정했다.
  - **3단계 최종 전체 검사** (Z: 여유 공간 416.83 GB): `cargo build --workspace`, `cargo test --workspace` (92개 스위트, 1,326개 통과, 0개 실패, 12개 ignored), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` 모두 종료 코드 0 통과.
- 후속 단계 (원 보고서 잔여 High 3건 + 주요 Medium 9건 — Paseo `architect-opus`·`reviewer-astra-fast` 검증/리뷰, `worker-sol-fast` 구현):
  - **H-9(URL 퍼센트 인코딩 및 `open_url`/`open_folder` 방어)**: `crates/core/src/item_menu.rs`, `crates/core/tests/item_menu.rs`, `crates/platform/src/instance.rs`. 동적 경로·프래그먼트만 공백→`_` 및 UTF-8 `%HH` 인코딩(고정 앵커·계산기 쿼리 보존), `open_url` 2,048바이트·ASCII URI·`%HH`·명시적 `https://`·유효 authority 검증, `open_folder` 내부 NUL 거부·`is_dir()` 확인·`"explore"` 동사 사용.
    - 자동 검사: `exile-core` `item_menu` 및 `exile-platform` `instance` 단위 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
    - 실제 브라우저·탐색기 실행: [미검증].
  - **H-13(PoB XML 구조 상한·캐싱 및 클립보드 할당 예산 + 리뷰 클립보드 경합 3건)**: `crates/core/src/pob/xml.rs`, `crates/core/tests/pob_import.rs`, `crates/platform/src/clipboard.rs`, `crates/platform/tests/clipboard.rs`, `crates/app/src/paste.rs`, `crates/app/src/app/coordinator/menu.rs`, `crates/app/tests/paste.rs`.
    - PoB: 설계 §9.1의 2 MiB 입력·64 MiB 팽창 계약 유지, `parse_xml`에 깊이 64·전체 요소 65,536·보관 Gem 4,096 상한과 문서 단위 `nameSpec` 캐시(미확인 경고 순서·중복 보존) 추가.
    - 클립보드: 공개 텍스트+DIB 합계 64 MiB 예산·`try_reserve_exact` 적용(초과 시 `Err(ClipboardError::Read)`로 중단), `read_open_text`의 읽기 오류와 형식 부재 구분(소유 창 없는 초과 공개 텍스트 복원 금지), 붙여넣기·아이템 레벨 복사에 `capture_with_sequence()` → `EmptyClipboard` 직전 시퀀스 재확인, 붙여넣기 복원에 요청별 게시 번호 대조 적용.
    - 자동 검사: `pob_import`, `clipboard`, `paste` 회귀 시험 포함 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 리뷰 및 수정 대조 통과.
    - 실제 시스템 클립보드 경합·대용량 스크린샷: [미검증].
  - **H-16(설정 적용 오류·상태 띠 보존 및 종료 중 재시작 방지)**: `crates/app/src/ui/settings_window.rs`, `crates/app/src/ui/settings_edit.rs`, `crates/app/src/app/coordinator/mod.rs`, `docs/gpui-guide.md`. `UiSettings::apply_error` 보존·재오픈 전달, `show_band()`에 `|| self.saving` 추가, `graceful_quit` 첫 `await` 전 `begin_quit()` 호출, 파일 저장만 백그라운드에서 수행하고 `quitting` 확인·`restart(section)`을 메인 실행기에서 중간 `await` 없이 처리. `SettingsEdits`의 `'다시 시작해서 적용'` 버튼에도 C-2 연계 `capture_any_mouse_down` 가드 추가.
    - 자동 검사: `exile-app --lib` 수명 시험 및 `settings_window` 회귀 시험 통과.
    - 에이전트 대조: `architect-opus` 검증 + `reviewer-astra-fast` 리뷰 및 재검토 통과.
    - 실제 설정 저장·트레이 종료 중 재시작 동작: [미검증].
  - **M-1(`Drop` 이중 패닉 중단 방지 및 `CaptureWorker` 패닉 복구)**: `crates/app/src/{capture_worker,paste,save_queue}.rs`, `crates/app/tests/capture_worker.rs`. 세 `Drop`의 `join().expect` → 오류 로그 및 `Mutex` poison 회수, `CaptureWorker` 작업자 스레드 패닉 시 채널 선폐쇄 + 진행 중/큐 대기 중/후속 제출 요청 모두 `CaptureResult::Error` 전달.
    - 자동 검사: `capture_worker` 패닉 회귀 시험(진행 중·대기 중·후속 제출·Drop) 통과.
    - 에이전트 대조: `architect-opus` 검증 + `reviewer-astra-fast` 리뷰 지적 반영 후 소스 대조 완료.
  - **M-2 · M-3(IME 후보창 좌표 갱신 및 경계 밖 드래그·고착 방지)**: `crates/app/src/ui/{text_input,calibrate,character_settings,settings_window,settings_edit}.rs`, `crates/app/tests/{text_input,calibrate}.rs`, `docs/gpui-guide.md`.
    - M-2: 고정 Zed `05c9390`에서 `on_next_frame`이 draw 전 실행되므로, `TextElement::paint`에서 `last_layout`·`last_bounds`·`scroll_x` 저장 뒤 `is_focused && marked_range.is_some()`일 때 `window.invalidate_character_coordinates()` 호출.
    - M-3: `TextInput`과 `CalibrateView`의 드래그 이동을 paint 중 등록하는 창 단위 Capture `window.on_mouse_event`로 전환하고 `pressed_button != Some(Left)` 시 종료, `character_settings` 홀드에도 동일 검사 추가, `TextInput` blur·조합 시작·설정 창 비활성화(`observe_window_activation`) 시 `cancel_mouse_selection()` 호출.
    - 자동 검사: `text_input`, `calibrate`, `character_settings`, `settings_window` 회귀 시험 통과.
    - 에이전트 대조: `architect-opus` 고정 Zed `05c9390` 대조 + `reviewer-astra-fast` 리뷰·재검토 반영 완료.
    - 실제 Windows 한국어 IME 후보창 위치, 창 비활성화·경계 밖 드래그·우클릭 해제: [미검증].
  - **M-4(`CursorExit` 순서)**: `crates/app/src/app/coordinator/mod.rs`. `CursorExit` 판정을 `drain_menu_inputs`·`restarting` 뒤, `refresh_calibration_targets`·`sync_panels` 앞으로 이동.
    - 에이전트 대조: `architect-opus` 검증 + `reviewer-astra-fast` 정적 리뷰 통과. 실제 메뉴 클릭 직후 커서 이탈: [미검증].
  - **M-5(숨긴 오버레이 재팽창 방지)**: `crates/platform/src/window.rs`, `crates/app/src/app/coordinator/{mod,menu}.rs`, `crates/app/src/app/windows.rs`, `docs/gpui-guide.md`. `window::hide` 선두 `forget(hwnd)` 추가 및 숨긴 고정 패널(`[1, 4]`, 보정 창, 메뉴 창) 배치 요청 `shown` 가드. `set_mode` `SWP_FRAMECHANGED`는 `adopt` 첫 표시 전 단독 호출이라 보류.
    - 자동 검사: `exile-platform` `window` 단위 시험(`place`→`hide` 뒤 `has_deferred() == false`) 통과.
    - 에이전트 대조: `architect-opus` 검증 + `reviewer-astra-fast` 정적 리뷰 통과. 실제 스왑체인 메모리·화면: [미검증].
  - **M-8(소켓 값 문법 검증 및 `parse_legion` 조기 중단 수정)**: `crates/core/src/item_text.rs`, `crates/core/src/item_menu.rs`, `crates/core/tests/{item_text,item_menu}.rs`. 소켓 값 전체 `^[RGBWAS]([- ][RGBWAS])*$` 검증(기존 임의 라벨 계약 유지), `parse_legion` 숫자 없음·오버플로 시 다음 줄 `continue`. `vendor_regex` 한국어 공백은 실게임 한클 검색창 [미검증] 및 설계 §12·기존 시험 계약 보존으로 보류.
    - 자동 검사: `item_text`, `item_menu`, `regex_gen` 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 대조 통과.
  - **M-9(감시·검색 ID 대소문자 무시/장치명 + 경로 탐침 디바운스)**: `crates/app/src/watch.rs`, `crates/app/tests/watch.rs`, `crates/core/src/search_strings.rs`, `crates/core/tests/search_strings.rs`, `crates/app/src/ui/settings_edit.rs`, `crates/app/tests/settings_window.rs`, `docs/gpui-guide.md`. `watch::classify` ASCII 대소문자 무시, `search_strings` 중복/예약 ID 대소문자 처리·`CON .foo`·위첨자 `¹²³` 차단(`COM0`/`LPT0` 기존 시험 허용 유지), `SettingsEdits::probe_path` 초기 즉시·편집 300ms 디바운스·필드당 실행 중 1건+대기 1건 제한(`GameExeNames` 제외).
    - 자동 검사: `watch`, `search_strings`, `settings_window` 디바운스 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 정적 리뷰 통과. 실제 UNC SMB 지연 환경: [미검증].
  - **M-10(고정 높이 메뉴 행 긴 라벨·명시적 개행 겹침 방지)**: `crates/app/src/ui/{search_menu,item_menu}.rs`, `crates/app/tests/{search_menu,item_menu}.rs`, `docs/gpui-guide.md`. 표시용 라벨 `\r`/`\n` 공백 정규화 + `.flex_1().min_w_0().truncate()`, 헤더 `.truncate()`, `"필요"` 배지 `.flex_shrink_0()`.
    - 자동 검사: `search_menu`·`item_menu` 긴 라벨 및 두 줄 개행 회귀 시험 통과.
    - 에이전트 대조: `reviewer-astra-fast` 리뷰·재검토 통과. 실제 한국어 말줄임 표시: [미검증].
  - **M-11(훅 종료 이벤트·초기 전경 공유·콜백 로그 제거)**: `crates/platform/src/hook/thread.rs`, `crates/platform/tests/hook_thread.rs`, `crates/app/src/app/windows.rs`, `crates/app/src/app/coordinator/mod.rs`, `docs/gpui-guide.md`. Win32 수동 리셋 종료 이벤트(`CreateEventW` + `MsgWaitForMultipleObjectsEx` + `PeekMessageW` 드레인 루프)로 `request_stop`/`join`/`Drop` 통합, `SetWinEventHook` 설치 뒤 재샘플링한 초기 `game_foreground`를 `HookHandle::initial_foreground()`로 앱과 공유, 콜백 도달 설치 실패 로그 2건 제거(통계 유지). `send.rs`·`game.rs` 스택 버퍼와 `LogReaderHandle` `Drop`은 `architect-opus` 검증상 낮은 위험·자가 종료로 보류.
    - 자동 검사: `exile-platform` 전체 및 `hook_thread` `stops -- --ignored` 2건 통과.
    - 에이전트 대조: `architect-opus` 검증 + `reviewer-astra-fast` 리뷰 지적 반영 후 소스 대조 완료. 실제 메시지 큐 포화·PoE 전경 전환: [미검증].
  - **후속 단계 최종 전체 검사** (Z: 여유 공간 408.44 GB): `cargo build --workspace`, `cargo test --workspace` (92개 스위트, 1,359개 통과, 0개 실패, 13개 ignored), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` 모두 종료 코드 0 통과. 스테이징 변경 없음(미커밋 보존).
