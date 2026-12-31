# 플랫폼의 unsafe 감사 기록

기준 커밋 `689086c2`의 Rust 파일 56개 중 36개에 `unsafe`가 338곳 있었다. `src`에 288곳, 통합 시험과 예제에 50곳이다. 아래 표는 **수정 전 줄 번호**를 검사 조건별로 묶었다. 파일 링크는 수정한 코드를 연다. 한 줄에 두 블록이 있으면 같은 번호를 두 번 적었다.

파일별 작업 기록(`git show 013b951b:worklog-platform-unsafe.tsv`)에서 반례, 수정 결과와 커밋을 찾을 수 있다. 첫 행의 전체 합계는 파일별 합산에서 뺀다. 새 파일과 재검토 행의 개수는 0으로 기록했다. `unsafe`가 없는 파일에서도 호출 순서, 공유 타입과 비Windows 재노출을 확인했다.

## 호출자가 확인할 변경

- Windows와 비Windows 모두 타이머를 만들 때 `FineTimer::begin()`을 쓴다. 직접 생성할 수 없게 해 시작하지 않은 타이머를 해제하지 않도록 했다.
- 일반 복사, 조건부 복사, 임시 붙여넣기에 쓰는 텍스트가 UTF-16 종단을 포함해 64MiB를 넘으면 `ClipboardError::TooLarge`를 반환한다. 클립보드는 그대로 둔다.
- 파일 내용을 직접 저장하지 못하면 [셸의 CF_HDROP 규격](https://learn.microsoft.com/en-us/windows/win32/shell/clipboard)에 맞는 전체 경로와 파일 설명자가 필요하다. 상대 경로만 있으면 원본을 바꾸기 전에 중단한다.
- 창 배치와 표시 상태 변경은 창을 만든 스레드에서 실행한다. 훅을 중지하면 기존 붙여넣기의 모드 확인은 실패한다. 로그 판독기 핸들을 버려도 중지를 요청한다.

## 종료 순서와 실패 주입

- `manual_left_ctrl_recovery_unblocks_shortcuts_without_another_release_retry`는 룬 시세 조회에서 왼쪽 Ctrl 해제와 재시도 다섯 번이 모두 실패한 뒤 사용자가 직접 키를 눌렀다 떼는 상황을 재현한다. 다음 단축키를 보낼 수 있고, 뒤늦게 해제를 요청해도 Ctrl을 두 번 떼지 않는다. 실제 키 입력은 보내지 않는다.
- `shutdown_before_v_releases_ctrl_and_clipboard_in_either_window_order`와 `shutdown_after_v_never_repeats_delivery_even_when_release_fails`는 창과 훅을 닫는 순서를 바꿔 가며 붙여넣기를 중단한다. V를 누르기 전에 중지하거나 패닉이 나면 V를 보내지 않는다. 이미 보냈다면 키 해제에 실패해도 다시 보내지 않는다. 작업자 스레드가 살아 있는 동안 다른 스레드에서 클립보드를 다시 열 수 있는지도 확인한다. 창, 훅, 타이머와 잠금은 실제 Windows 자원이고 키 전송은 대역이다.
- `concurrent_scene_publishers_leave_the_mouse_flag_in_sync`는 두 스레드가 서로 다른 화면을 게시한 뒤 마우스 훅이 필요한지 나타내는 값과 마지막 화면을 512회 대조한다. 닫힌 화면의 마지막 참조를 게시자가 회수하는지, 같은 화면을 다시 게시해도 중복 참조가 남지 않는지는 약한 참조로 확인한다.
- `handles_return_to_baseline_after_success_error_and_early_return`는 별도 프로세스에서 32회 반복한 뒤 커널 핸들 수를 비교한다. 시험 중 이벤트 수신기 해제를 생략했을 때 89개에서 121개로 늘었다. 해당 변이를 제거한 뒤 40회 실행해 모두 기준 개수로 돌아왔다.
- `native_destroy_can_run_after_the_overlay_queues_have_been_dropped`는 스레드 종료 때 두 대기열에 접근할 수 없게 된 뒤 마지막 창을 파괴한다. `a_reentrant_move_during_final_destruction_is_discarded`는 파괴 메시지를 처리하면서 다시 배치를 요청한다.
- `failed_and_nested_reads_balance_global_locks`는 직접 할당한 메모리의 잠금 수를 관찰한다. `contention_does_not_close_the_other_threads_clipboard`는 실제 클립보드를 잠그기만 하고 내용은 읽거나 바꾸지 않는다.
- `failed_reopen_preserves_a_new_lock_on_the_same_thread`는 재잠금 중 다른 창이 잠금을 얻은 상황을 만든다. 이전 가드가 여전히 잠금을 보유한 것으로 처리하면 새 창의 잠금까지 풀어 시험이 실패한다. [클립보드 번호](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboardsequencenumber)는 지연 렌더링 때도 바뀔 수 있어 다시 연 뒤 소유자를 확인한다.
- `GetWindowSubclass`를 쓰던 시도는 공용 컨트롤 5.82 환경에서 실행 파일이 로드되지 않아 폐기했다. 최종판은 배치 정리와 오버레이에 별도 식별자를 쓴다. `dumpbin /imports`로 라이브러리 시험과 통합 시험 실행 파일 모두 해당 함수에 의존하지 않음을 확인했다. 두 실행 파일에서 창 시험 21건과 7건을 다시 통과했다.

## 확인 범위

- 시험이 직접 다루지 않은 분기는 코드에서 소유자, 호출자, 입력 길이와 해제 순서를 확인했다. 실패를 반환할 수 있는 OS 정리 호출의 성공까지 보장할 수는 없다. TLC는 저장소에 있는 상태 모델의 범위에서만 동작 순서를 검사한다.
- `ffi_callback`은 콜백 본문과 패닉 값의 소멸을 각각 보호한다. 소멸 중 또 패닉을 일으키면 두 번째 패닉 값은 해제하지 않는다. 프로세스 중단이나 잘못된 네이티브 포인터를 복구하지는 못한다.
- [미검증] 사용자 클립보드를 교체하는 시험 7건은 실행하지 않았다. 격리 스테이션 생성이 거부돼 셸 복사·붙여넣기 시험은 본문에 진입하지 못했다. 시험 도구는 이 조기 반환도 성공으로 집계한다.
- [미검증] OCR 언어 전환 시험에서 한 번 빈 문자열이 나왔다. 같은 묶음을 64회 재실행해도 재현되지 않았다. 이후 시험 이미지가 단색이면 OCR 호출 전에 실패하도록 바꾸고, 언어와 입력 문구를 실패 메시지에 추가했다. 12건씩 1스레드와 8스레드로 번갈아 64회 실행해 통과했다. 최초 실패 원인은 확정하지 못했다.
- [미검증] Linux 대상은 전체 빌드 대상의 컴파일 검사와 Clippy까지 통과했다. 이 환경에서 Linux 바이너리는 실행하지 않았다.

## 창과 트레이

| 파일 | 기준 줄 | 확인한 조건과 결과 |
|---|---|---|
| [src/window.rs](src/window.rs) | 81 | 스타일의 이전 값 0과 실패를 구분한다. 소유 스레드가 다르면 첫 스타일 변경 전에 거절한다. |
| [src/window.rs](src/window.rs) | 93, 108, 111, 116 | 오버레이만 마우스 활성화를 차단한다. `WM_NCDESTROY`를 처리하는 다른 프로시저가 배치를 다시 요청해도 배치와 표시 기록을 남기지 않는다. `forget`은 스레드 로컬 저장소가 이미 해제된 경우에도 패닉을 내지 않는다. |
| [src/window.rs](src/window.rs) | 132, 147, 154, 159, 173 | 설정 창의 입력기 콜백은 조합을 마친 뒤 받은 메시지를 그대로 전달한다. 유효한 입력기 문맥에만 조합 완료를 요청한 뒤 `ImmReleaseContext`를 호출한다. |
| [src/window.rs](src/window.rs) | 189, 228, 255 | `adopt`와 `set_mode`는 소유 스레드에서만 스타일을 바꾼다. DWM 속성 크기는 지역 변수와 일치한다. 장식 설정에 실패해도 활성화 방지를 유지한다. |
| [src/window.rs](src/window.rs) | 297, 325, 361, 363, 429 | 배치는 적용 직전에도 취소할 수 있다. 크기가 `i32` 범위를 넘으면 거절한다. `ShowWindow`의 이전 가시성과 `SetWindowPos`의 성공 여부를 구별한다. |
| [src/window.rs](src/window.rs) | 469, 474, 488, 503, 509, 516 | 전경 창이 없으면 오버레이로 판단하지 않는다. 숨기기와 캡처 제외는 소유 스레드로 제한한다. 설정 창은 숨길 때 크기를 유지한다. |
| [src/window.rs](src/window.rs) | 524, 533, 549, 560, 573, 593 | 모니터와 창은 빌린 핸들이다. 좌표 차이를 넓은 정수로 구하고, 작업 영역과 DPI는 출력 버퍼를 채운 호출이 성공한 뒤에 쓴다. |
| [src/window.rs](src/window.rs) | 617, 624, 626, 642, 655, 657, 667, 679, 691 | 설정 창 표시 전에 핸들을 확인한다. 게임 창 활성화는 PID가 일치할 때만 시도한다. 깜빡임 API의 반환값은 이전 상태다. |
| [src/window.rs](src/window.rs) | 705, 749, 793, 859, 869, 905, 934, 944, 962, 1001, 1015, 1019, 1034 | 숨은 시험 창을 생성한 스레드에서 가드가 파괴한다. 반복 등록, 겹치는 창, 설정 창, 닫힌 핸들, 파괴 중 재예약과 TLS 종료를 실제 창으로 확인했다. |
| [tests/unit/window.rs](tests/unit/window.rs) | 18, 20, 26, 35, 38, 73, 144 | 테스트 클래스는 한 번 등록한다. 콜백은 기본 프로시저로 전달만 한다. 임의의 핸들 값을 역참조하지 않는다. 중복 등록과 마지막 배치가 이기는 동작을 확인했다. |
| [src/tray.rs](src/tray.rs) | 24, 40, 48, 70, 92, 100, 108, 115 | 메뉴 항목이 메뉴의 참조를 유지하고 마지막 참조를 버릴 때 `DestroyMenu`를 호출한다. 항목 수의 음수와 명령 ID 범위 초과를 거절한다. |
| [src/tray.rs](src/tray.rs) | 125, 142, 150 | 실행 모듈은 빌리고 `LR_SHARED` 없이 읽은 아이콘은 `DestroyIcon`으로 해제한다. 툴팁은 UTF-16 한 문자와 종단을 함께 넣을 수 있을 때만 추가한다. |
| [src/tray.rs](src/tray.rs) | 209, 220 | 알림 영역 갱신과 메뉴의 중첩 메시지 루프 동안 상태를 붙잡는다. 중간에 사라진 창으로 명령을 보내지 않는다. 삭제 실패를 주입해 재시도를 확인했다. |
| [src/tray.rs](src/tray.rs) | 269, 298, 317, 346, 354, 357 | 창 스레드의 약한 참조로 상태를 찾고 `WM_NCDESTROY`에 제거한다. `GWLP_USERDATA`에서 포인터를 복구하지 않는다. 패닉 값 소멸 중 재패닉과 파괴 중 툴팁 변경을 주입했다. |
| [src/tray.rs](src/tray.rs) | 434, 454, 469, 492 | 시험용 아이콘과 창도 가드가 소유한다. 등록 실패 후 재시도와 실제 작업 표시줄 복구를 각각 확인했다. |

## 클립보드

| 파일 | 기준 줄 | 확인한 조건과 결과 |
|---|---|---|
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 32, 39 | 타이머 해상도 요청이 성공했을 때만 같은 주기로 한 번 해제한다. 실패와 성공을 주입해 해제 횟수를 확인했다. |
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 51, 70, 79 | 잠금을 시도하기 전에 메시지 전용 창을 소유한다. 열기 오류와 패닉 뒤 `IsWindow`가 거짓이고, 실제 경합 실패 뒤 기존 잠금은 유지됐다. |
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 91, 104, 121, 138, 148 | 다시 열기 전 닫기 성공 여부를 기록한다. 소유 창과 게시 핸들, 쓰기 번호를 다시 확인한다. 가드는 열린 경우에만 닫고 이어 창을 파괴한다. |
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 159, 164, 177, 180, 188 | 형식 열거의 0을 해석하기 전에 마지막 오류를 초기화한다. 확장 메타파일은 전용 API로 크기를 조회하고 반환 바이트 수가 맞을 때만 저장한다. |
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 222, 230, 234, 236, 257, 272, 288 | 잠금은 열린 클립보드나 시험 소유 메모리를 빌린다. `GlobalSize`와 남은 예산을 확인한 뒤 현재 프로세스에서 읽어 소유한 버퍼에 복사한다. 중첩 잠금과 읽기 실패 뒤 잠금 수가 0으로 돌아왔다. |
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 297, 306, 320 | 표식은 고정 길이 바이트로 읽는다. 글은 소유한 바이트에서 첫 번째 완전한 UTF-16 널까지만 읽고 잘못된 대리 쌍의 문자열 변환은 거절한다. |
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 326, 352 | 빈 할당과 잠금 실패를 거절한다. 이동 가능한 할당은 잠금을 푼 후에만 게시한다. 성공하면 Windows에 넘기고 실패하면 `Owned`가 해제한다. |
| [src/clipboard/win32.rs](src/clipboard/win32.rs) | 371, 382 | 시험용 전역 메모리로 빈 값, 대리 쌍, 중간 널, 빠진 종단과 마지막 1바이트를 대조했다. |
| [src/clipboard/snapshot.rs](src/clipboard/snapshot.rs) | 129 | 등록 형식의 이름은 고정 버퍼와 반환 길이로 제한한다. 보존 예산에서 실제 크기를 뺀다. 경로와 설명자는 같은 저장본에서 읽는다. |
| [src/clipboard/snapshot.rs](src/clipboard/snapshot.rs) | 247, 252 | 재게시할 전역 메모리와 확장 메타파일을 먼저 준비한다. 준비 실패 시 이미 만든 핸들은 가드가 정리한다. |
| [src/clipboard/snapshot.rs](src/clipboard/snapshot.rs) | 349, 377, 391, 408, 449, 464, 493, 516 | 시험의 원본 할당은 복사가 끝날 때까지 유지한다. `CF_HDROP` 오프셋, 정렬, 종단, 설명자 개수와 순서를 바꿔 잘못된 대체를 거부하는지 검사했다. |
| [src/clipboard/image.rs](src/clipboard/image.rs) | 25, 30, 41, 46, 124, 127, 136 | 외부 포인터에서 직접 픽셀을 읽는 코드를 없앴다. 헤더, 마스크, 팔레트, 행 간격과 전체 길이를 먼저 확인한 뒤 필요한 행만 해석한다. |
| [src/clipboard/image.rs](src/clipboard/image.rs) | 200, 209, 248, 268 | 24비트 행 패딩, 위에서 아래로 저장된 32비트 픽셀, 비표준 마스크, 잘린 행과 RGBA 변환 후 예산 초과를 확인했다. |
| [src/clipboard/transaction.rs](src/clipboard/transaction.rs) | 107, 250 | 일반·조건부·임시 쓰기는 종단 포함 64MiB 한도를 먼저 검사한다. 조건부 쓰기는 비우기 직전 번호를 확인한다. 임시 게시 실패 때 같은 열기 구간에서 복구를 시도한다. |
| [src/clipboard/transaction.rs](src/clipboard/transaction.rs) | 400 | 대역으로 비우기와 각 형식의 게시 실패를 주입했다. 복원 중 한 형식이 실패해도 나머지 형식을 시도한다. |
| [src/clipboard/mod.rs](src/clipboard/mod.rs) | 77, 154, 160 | 등록에 실패했거나 제외 표식이 있으면 원문을 읽지 않는다. 자체 쓰기는 0이 아닌 번호와 16바이트 식별자가 모두 맞아야 한다. |
| [src/clipboard/mod.rs](src/clipboard/mod.rs) | 193, 196 | 소유 창이 없는 경우와 창의 PID 조회에 실패한 경우를 구분한다. 지연 게시 때문에 읽기 전과 후의 번호가 다를 수 있다. |
| [src/clipboard/mod.rs](src/clipboard/mod.rs) | 283 | 소유 창 없는 글의 예산 초과 시 복원에 쓸 번호를 반환하지 않는지 시험했다. |
| [tests/clipboard.rs](tests/clipboard.rs) | 54, 89, 105, 132, 143, 157 | 시험 창과 메모리도 성공한 호출만 소유한다. 빈 할당과 정상 텍스트 할당을 실행했다. |
| [tests/clipboard.rs](tests/clipboard.rs) | 225, 232, 243, 247, 250, 259, 279 | 시작 시 복구 가능한 형식인지 검사하고 마지막 시험 쓰기의 번호가 그대로일 때만 복원한다. 사용자 클립보드를 교체하는 시험은 실행하지 않았다. |
| [tests/clipboard.rs](tests/clipboard.rs) | 484, 578, 601, 614 | 형식 비교 전에 크기를 확인한다. 지연 렌더링 콜백의 게시 오류는 패닉 없이 처리하고 파괴 때 서브클래스를 제거한다. 실제 게시 경로는 코드로 확인했다. |
| [tests/clipboard.rs](tests/clipboard.rs) | 638, 727, 749, 770, 815 | 시험에서 열어 둔 구간에서만 표식과 DIB를 읽고 비교 전에 크기를 확인한다. 실제 교체 경로는 코드로 확인했다. |
| [tests/clipboard_shell.rs](tests/clipboard_shell.rs) | 40, 51, 60, 88, 96 | 새 스테이션을 확보해야만 전환한다. 원래 스테이션과 데스크톱을 복구한 뒤 새 핸들을 닫는다. 이 환경에서는 생성 권한이 없어 시험 본문을 실행하지 못했다. |
| [tests/clipboard_shell.rs](tests/clipboard_shell.rs) | 127, 157, 181 | OLE 초기화, 항목 ID, 메뉴와 클립보드의 소유권을 가드로 분리했다. 셸의 파일 목록과 이동 효과를 읽는 경로는 코드로 확인했다. |

## 입력 훅과 키 전송

| 파일 | 기준 줄 | 확인한 조건과 결과 |
|---|---|---|
| [src/hook/thread.rs](src/hook/thread.rs) | 95, 143, 147 | 틱은 감싸는 정수로 비교한다. 중단 이벤트는 `OwnedHandle` 하나가 소유한다. 초기화가 실패하면 작업 스레드의 정리를 기다린다. |
| [src/hook/thread.rs](src/hook/thread.rs) | 400, 423 | 신호를 보내는 동안 이벤트를 빌린다. 게시 중 스레드 ID가 반납되지 않도록 보호한다. 종료 후 모드 변경과 자기 스레드 합류를 막았다. |
| [src/hook/thread.rs](src/hook/thread.rs) | 474, 479, 526, 549, 551 | 스레드 메시지 큐를 만든 뒤에 준비를 알린다. 전경 훅 설치 실패 시 폴링한다. 감시 타이머가 0이면 시작을 실패시킨다. |
| [src/hook/thread.rs](src/hook/thread.rs) | 562, 574, 607, 616, 636 | 대기 중에는 이벤트를 유지한다. 대기 실패·종료·정상 반환 때 상태를 떼고 등록한 훅과 타이머를 정리한다. `WM_QUIT`과 마지막 핸들의 재진입 해제를 실행했다. |
| [src/hook/thread.rs](src/hook/thread.rs) | 792, 794 | 실행 모듈은 빌리고 키보드 훅만 소유한다. 제거 실패 시 보유한 핸들을 유지하고 이미 사라졌다는 오류는 중복 해제하지 않는다. |
| [src/hook/keyboard.rs](src/hook/keyboard.rs) | 39, 84, 104 | 키의 상위 비트와 좌우 수정키를 확인한다. 표본을 읽는 전후로 합성 키의 소유 여부를 확인한다. |
| [src/hook/keyboard.rs](src/hook/keyboard.rs) | 111, 119, 135 | `HC_ACTION`일 때만 유효한 키보드 구조체를 콜백 안에서 빌린다. 널이거나 처리 중 패닉이 나면 다음 훅에 전달한다. |
| [src/hook/keyboard.rs](src/hook/keyboard.rs) | 231, 576, 584 | 재생용 메시지는 값만 보낸다. 타이머 생성 실패 때 감시 틱이 만료를 복구한다. 해제에 실패하면 ID를 남긴다. |
| [src/hook/mouse.rs](src/hook/mouse.rs) | 31, 64, 69, 69 | 설치한 마우스 훅을 제거한 뒤에만 보유 상태를 지운다. 설치 실패와 일시적인 해제 실패를 주입했다. 69행에는 모듈 조회와 훅 설치가 각각 있다. |
| [src/hook/mouse.rs](src/hook/mouse.rs) | 96, 100, 107, 122, 127, 133 | `HC_ACTION` 마우스 구조체만 콜백 안에서 참조한다. 하위 함수는 참조를 받는다. 처리하지 않은 입력은 원래 인자 그대로 넘긴다. |
| [src/hook/foreground.rs](src/hook/foreground.rs) | 84, 108 | 오래된 전경 이벤트를 그대로 쓰지 않고 현재 PID를 확인한다. 콜백 패닉을 막고 키보드 훅 해제에 실패하면 중복 설치하지 않는다. |
| [src/hook/tests.rs](src/hook/tests.rs) | 2351, 2391, 2397, 2647 | 전경 알림이 없거나 늦는 경우, 좌우 Ctrl과 합성 키를 구별하는 경우를 확인한다. 대역의 상태를 시험마다 분리했다. |
| [src/hook/tests.rs](src/hook/tests.rs) | 3532, 3702, 3824, 5536, 5765 | 훅을 잃고 다시 설치하는 동안 놓친 입력과 바인딩 교체 시 타이머를 확인한다. 대화형 훅 시험은 직렬로 실행했다. |
| [src/send.rs](src/send.rs) | 78, 169, 290 | 우클릭 전에 위치·전경·창 PID를 검사한다. 가상 키와 스캔 코드 정보는 값으로 넘기고 전송 배열을 호출이 끝날 때까지 유지한다. |
| [src/send.rs](src/send.rs) | 405 | 마지막 오류를 초기화하고 실제 전송 개수를 검사한다. 중도 취소와 패닉 시 이 실행에서 누른 키를 역순으로 뗀다. Ctrl 소유권 재진입과 경합을 대역으로 재현했다. |
| [src/send_tests.rs](src/send_tests.rs) | 60 | `INPUT_KEYBOARD`를 확인한 뒤 해당 공용체 필드만 읽는다. 실제 키를 보내지 않고 부분 성공, 실패, 중복 해제와 V 직전 종료를 검사했다. |

## 캡처와 문자 인식

| 파일 | 기준 줄 | 확인한 조건과 결과 |
|---|---|---|
| [src/capture/wgc.rs](src/capture/wgc.rs) | 137 | `Map` 성공 직후 컨텍스트와 텍스처를 빌린 가드를 만든다. 이후 오류가 나도 `Unmap`을 한 번 호출한다. |
| [src/capture/wgc.rs](src/capture/wgc.rs) | 267, 284, 303 | D3D 출력의 성공과 포인터 유무를 모두 확인한다. 세션을 만들기 전에 실패해도 `Closed` 구독을 해제한다. 세션, 풀, 장치 순서로 닫는다. |
| [src/capture/wgc.rs](src/capture/wgc.rs) | 430, 433, 453, 465 | 살아 있는 프레임에서만 표면을 얻는다. 크기와 형식, 샘플 수, 배열과 밉 레벨이 맞을 때만 텍스처를 복사한다. 프레임 교체와 선택 실패 때 이전 참조의 해제를 확인했다. |
| [src/capture/wgc.rs](src/capture/wgc.rs) | 494, 511, 520, 552, 566 | 창 좌표를 읽는 중 움직이면 다시 측정한다. 원본 범위 안에서만 복사한다. CPU 읽기용 텍스처가 만들어졌는지 확인한다. |
| [src/capture/wgc.rs](src/capture/wgc.rs) | 572, 587, 593 | 널 포인터, 짧은 행, 마지막 행까지의 길이와 주소 덧셈 초과를 거절한다. 행 간격에 포함된 패딩은 슬라이스에 넣지 않는다. |
| [src/capture/hdr.rs](src/capture/hdr.rs) | 17, 23, 28, 32, 40, 46 | 클라이언트 영역 확인 후 모니터를 찾는다. DXGI의 열거 종료와 API 오류를 구분한다. 팩터리, 어댑터와 출력은 각 COM 참조가 소유한다. |
| [src/capture/mod.rs](src/capture/mod.rs) | 61 | 창이 없거나 사각형이 뒤집힌 경우를 거절한다. 차이와 끝 좌표는 넓은 정수로 계산하고 빈 내부 영역은 빈 이미지로 반환한다. |
| [src/ocr.rs](src/ocr.rs) | 241 | 시험용 DIB는 초기화한 뒤 그리기를 끝내고 복사한다. 인식 입력은 BGRA 길이까지 검사한다. 완료 등록 실패와 시간 초과에 취소를 요청한다. 늦게 도착한 결과의 소멸자 패닉도 콜백 안에서 처리한다. |
| [src/winrt.rs](src/winrt.rs) | 14, 26, 31 | 성공한 `RoInitialize` 호출만 같은 스레드에서 해제한다. 기존 STA는 빌린다. TLS 소멸 중 재호출은 오류를 반환한다. 전역 팩터리와 비동기 작업 때문에 MTA 사용권 하나는 프로세스 수명 동안 남긴다. |
| [tests/capture.rs](tests/capture.rs) | 33, 36, 62, 64 | 그리기 콜백에서 무효 인덱스와 유효하지 않은 DC·브러시를 확인한다. 음수와 최댓값을 보내도 이어지는 정상 패턴을 처리했다. |
| [tests/capture.rs](tests/capture.rs) | 88, 98, 101, 120, 136, 148 | 시험 창은 생성 직후 가드에 보관한다. 표시 중 오류와 정상 종료 모두 생성 스레드에서 파괴한다. |
| [tests/capture.rs](tests/capture.rs) | 240, 250 | 시험 창에 타이머를 붙여 연속으로 다시 그린다. WGC가 새 프레임을 읽는지, 작업 스레드가 먼저 끝나도 되는지 실제 창으로 검사했다. |
| [examples/ocr_eval.rs](examples/ocr_eval.rs) | 69 | 그리기 도중 없는 글꼴을 주입한 뒤 남은 GDI 객체를 세었다. 선택 복원, DC 해제와 비트맵·글꼴 소멸을 공용 시험 가드로 처리한다. |

## 인스턴스와 프로세스

| 파일 | 기준 줄 | 확인한 조건과 결과 |
|---|---|---|
| [src/instance.rs](src/instance.rs) | 28, 40, 42, 44, 55 | 빈 이름과 내부 널을 먼저 거절한다. 뮤텍스 생성 직후 기존 인스턴스 여부를 읽는다. 중복인 경우에도 반환된 핸들은 닫는다. |
| [src/instance.rs](src/instance.rs) | 62, 69, 79, 87 | 이벤트를 빌리는 동안에만 신호를 확인한다. 전송자가 연 핸들은 신호 성공 여부에 관계없이 닫는다. 동일 이름의 다른 종류 객체와 중복 수신을 확인했다. |
| [src/instance.rs](src/instance.rs) | 97, 102, 104, 111 | 문서 폴더 조회에 실패해도 반환된 출력은 `CoTaskMemFree`로 해제한다. 성공한 널 종료 경로만 복사한다. 메시지 안의 널은 대체 문자로 바꾼다. |
| [src/instance.rs](src/instance.rs) | 253, 262, 268 | 셸 호출 전 인자의 마지막 널과 중간 널을 확인한다. 현재 스레드가 MTA이면 별도 STA가 호출을 마칠 때까지 기다린다. 성공한 COM 초기화만 해제한다. |
| [src/instance.rs](src/instance.rs) | 318, 322, 350, 360, 366 | 잘못된 이름과 객체 종류 충돌을 주입했다. 셸 호출 전후로 호출자 아파트가 바뀌지 않는지 검사했다. |
| [src/game.rs](src/game.rs) | 45, 86, 88, 94, 101 | 프로세스 스냅숏은 열거가 중간에 끝나도 닫는다. 이름의 종단을 확인하고 열거 완료와 오류를 구별한다. |
| [src/game.rs](src/game.rs) | 131, 133, 137 | 실행 경로 조회용 프로세스 핸들만 소유한다. 반환 길이가 버퍼에 들어가고 직후에 널이 있어야 경로로 인정한다. |
| [src/game.rs](src/game.rs) | 154, 156, 158 | `EnumWindows`가 반환할 때까지 검색 상태를 유지한다. `Cell`로 결과만 갱신한다. 널 문맥과 극단 좌표를 시험하고 패닉 시 열거를 중단한다. |
| [src/game.rs](src/game.rs) | 194, 197, 211, 220, 225, 232, 238, 246 | PID 조회 성공을 확인한다. 전경이 없거나 창이 사라진 경우를 별도로 처리한다. 클라이언트 좌표는 두 API가 성공해야 쓴다. |
| [src/process.rs](src/process.rs) | 22 | 실행 파일 경로가 비었거나 중간에 널이 있으면 조회하지 않는다. 현재 실행 파일에 널과 접미사를 붙여 재현했다. |
| [src/process.rs](src/process.rs) | 29, 31, 45, 51 | 현재 프로세스의 의사 핸들은 빌린다. 별도로 연 프로세스는 생성 시각 조회의 성공 여부와 무관하게 닫는다. |
| [src/process.rs](src/process.rs) | 71, 79, 89 | 열어 둔 같은 프로세스에서 생성 시각 비교와 대기를 수행한다. 유한 대기는 밀리초로 올림하고 무한 대기와 구별한다. `WAIT_FAILED`에만 마지막 오류를 읽는다. |
| [src/elevation.rs](src/elevation.rs) | 17, 28, 40, 42, 46 | 프로세스와 토큰 핸들을 따로 소유한다. 토큰 정보의 반환 길이가 구조체 크기와 같아야 한다. 불완전한 출력과 PID 0을 시험했다. |
| [src/file_id.rs](src/file_id.rs) | 21, 35 | 파일 식별자는 열린 파일을 빌려 조회한다. 양쪽 경로의 내부 널을 거절한다. 실제 이동 시험으로 접미사 잘림과 기존 대상 보존을 대조했다. |
| [src/log_reader.rs](src/log_reader.rs) | 371 | 시간 변환 전후에 범위를 검사한다. 변환 오류와 부분 출력을 주입했다. 종료 시 막힌 송신을 깨우고 재개용 파일을 닫는다. 파일 단독 열기로 해제를 확인했다. |

## 진단과 데스크톱 조회

| 파일 | 기준 줄 | 확인한 조건과 결과 |
|---|---|---|
| [src/diag.rs](src/diag.rs) | 36, 42, 47, 53 | 스타일 오류와 최상위 창·전경 창의 널 반환을 처리한다. 조회한 창은 소유하지 않는다. |
| [src/diag.rs](src/diag.rs) | 59, 92 | 가상 화면의 경계와 좌표를 넓은 정수로 검사한다. 이동과 누름만 전송되면 버튼 해제만 제한된 횟수로 재시도한다. |
| [src/keys.rs](src/keys.rs) | 80, 95, 125, 134, 147, 150 | 이름 조회는 키 색인, 반환 길이, UTF-16 종단과 대리 쌍을 확인한다. 시스템 시각은 값으로 받고 마지막 입력 시각은 초기화한 구조체에 받는다. |
| [src/dpi.rs](src/dpi.rs) | 14, 21 | 호출 스레드에서 재정의한 DPI와 프로세스 기본값을 구별한다. 새 스레드에서 기본값을 확인하고 성공만 기억한다. 별도 시험 프로세스로 검증했다. |
| [src/mouse_pos.rs](src/mouse_pos.rs) | 11, 25 | 커서 API가 실패하면 일부만 쓴 좌표도 버린다. 주 버튼 교환과 상위 비트 판정을 대역으로 확인했다. |
| [src/fonts.rs](src/fonts.rs) | 31 | DirectWrite 인터페이스는 COM 참조가 소유한다. [문자열 길이](https://learn.microsoft.com/en-us/windows/win32/api/dwrite/nf-dwrite-idwritelocalizedstrings-getstringlength)에 종단 한 칸을 더한다. 앱은 이름당 UTF-16 65,535단위로 제한한다. 마지막 칸의 초기값을 0과 다르게 두고 누락된 종단을 검출했다. |
| [src/console.rs](src/console.rs) | 6 | 부모 콘솔에 연결한 뒤 별도 핸들을 받지 않는다. 다시 연결하려다 실패해도 이미 연결된 콘솔 상태가 유지되는지 별도 프로세스에서 확인했다. |

## 수정 후 위치와 검사 결과

`12b0e5f7` 기준으로 Rust 파일 60개 중 39개에 `unsafe`가 340곳 있다. 이 중 `src`에 276곳, 예제와 통합 시험에 64곳이다. 줄 번호는 해당 커밋 기준이다.

<details>
<summary>수정 후 파일별 줄 번호</summary>

| 개수 | 파일 | 수정 후 줄 |
|---:|---|---|
| 2 | [examples/ocr_eval.rs](examples/ocr_eval.rs) | 71, 85 |
| 6 | [src/capture/hdr.rs](src/capture/hdr.rs) | 17, 24, 29, 33, 41, 47 |
| 1 | [src/capture/mod.rs](src/capture/mod.rs) | 64 |
| 16 | [src/capture/wgc.rs](src/capture/wgc.rs) | 137, 305, 323, 342, 474, 477, 498, 510, 539, 556, 565, 597, 611, 617, 634, 640 |
| 3 | [src/clipboard/mod.rs](src/clipboard/mod.rs) | 76, 160, 193 |
| 7 | [src/clipboard/snapshot.rs](src/clipboard/snapshot.rs) | 131, 259, 264, 387, 469, 545, 578 |
| 2 | [src/clipboard/transaction.rs](src/clipboard/transaction.rs) | 106, 261 |
| 32 | [src/clipboard/win32.rs](src/clipboard/win32.rs) | 32, 34, 65, 94, 121, 131, 149, 159, 170, 175, 188, 191, 199, 249, 251, 255, 260, 292, 312, 322, 355, 380, 413, 429, 460, 462, 465, 485, 500, 508, 543, 555 |
| 1 | [src/console.rs](src/console.rs) | 6 |
| 6 | [src/diag.rs](src/diag.rs) | 41, 46, 52, 58, 68, 131 |
| 3 | [src/dpi.rs](src/dpi.rs) | 33, 43, 49 |
| 5 | [src/elevation.rs](src/elevation.rs) | 17, 28, 41, 43, 47 |
| 2 | [src/file_id.rs](src/file_id.rs) | 24, 37 |
| 1 | [src/fonts.rs](src/fonts.rs) | 32 |
| 19 | [src/game.rs](src/game.rs) | 45, 89, 91, 97, 104, 137, 139, 143, 172, 175, 190, 203, 219, 232, 235, 248, 260, 267, 309 |
| 1 | [src/hook/foreground.rs](src/hook/foreground.rs) | 104 |
| 9 | [src/hook/keyboard.rs](src/hook/keyboard.rs) | 38, 83, 103, 110, 118, 133, 229, 574, 582 |
| 6 | [src/hook/mouse.rs](src/hook/mouse.rs) | 57, 62, 62, 89, 93, 100 |
| 9 | [src/hook/tests.rs](src/hook/tests.rs) | 2377, 2417, 2423, 2697, 3598, 3768, 3890, 5650, 5879 |
| 17 | [src/hook/thread.rs](src/hook/thread.rs) | 97, 157, 161, 440, 468, 521, 526, 573, 597, 600, 611, 623, 667, 700, 862, 883, 885 |
| 16 | [src/instance.rs](src/instance.rs) | 44, 57, 72, 81, 92, 106, 116, 125, 143, 293, 302, 310, 350, 394, 423, 455 |
| 6 | [src/keys.rs](src/keys.rs) | 80, 95, 128, 145, 158, 161 |
| 1 | [src/log_reader.rs](src/log_reader.rs) | 379 |
| 2 | [src/mouse_pos.rs](src/mouse_pos.rs) | 14, 32 |
| 1 | [src/ocr.rs](src/ocr.rs) | 258 |
| 9 | [src/process.rs](src/process.rs) | 28, 35, 37, 51, 57, 77, 85, 94, 121 |
| 4 | [src/send.rs](src/send.rs) | 78, 165, 343, 458 |
| 2 | [src/send_tests.rs](src/send_tests.rs) | 61, 622 |
| 26 | [src/tray.rs](src/tray.rs) | 24, 40, 48, 70, 92, 100, 108, 115, 125, 142, 150, 212, 232, 286, 314, 335, 364, 372, 411, 436, 481, 496, 525, 550, 565, 588 |
| 59 | [src/window.rs](src/window.rs) | 93, 98, 106, 118, 132, 147, 153, 160, 171, 219, 243, 258, 265, 270, 284, 309, 340, 453, 502, 534, 537, 605, 645, 665, 683, 692, 700, 708, 717, 733, 744, 757, 777, 802, 809, 811, 830, 843, 845, 855, 867, 879, 905, 914, 969, 1023, 1061, 1073, 1085, 1220, 1338, 1354, 1363, 1368, 1379, 1478, 1500, 1576, 1593 |
| 4 | [src/winrt.rs](src/winrt.rs) | 18, 26, 35, 38 |
| 13 | [tests/capture.rs](tests/capture.rs) | 33, 36, 69, 71, 95, 105, 108, 128, 144, 156, 190, 285, 295 |
| 25 | [tests/clipboard.rs](tests/clipboard.rs) | 55, 90, 105, 135, 146, 160, 177, 183, 248, 255, 266, 270, 273, 282, 302, 507, 601, 624, 638, 641, 665, 754, 776, 797, 842 |
| 11 | [tests/clipboard_shell.rs](tests/clipboard_shell.rs) | 36, 51, 63, 72, 110, 126, 169, 177, 204, 230, 240 |
| 1 | [tests/console.rs](tests/console.rs) | 9 |
| 3 | [tests/dpi.rs](tests/dpi.rs) | 14, 23, 29 |
| 1 | [tests/resource_lifetime.rs](tests/resource_lifetime.rs) | 13 |
| 2 | [tests/support/ocr_dib.rs](tests/support/ocr_dib.rs) | 18, 54 |
| 6 | [tests/unit/window.rs](tests/unit/window.rs) | 18, 20, 34, 44, 53, 56 |

</details>

Windows 전체 대상 시험에서 543건이 성공으로 집계됐다. 셸 시험의 조기 반환 1건을 빼면 542건이다. 기본 실행에서 제외한 29건 중 라이브러리 12건, 훅 통합 4건과 캡처 6건은 대화형 데스크톱에서 별도로 통과했다. 나머지 7건은 사용자 클립보드를 덮어쓰므로 실행하지 않았다. 앱의 Windows 전체 대상도 컴파일 검사를 통과했다.

아래 표의 수는 최종 TLC 실행에서 설정별로 방문한 서로 다른 상태 수다. 12개 설정이 모두 통과했고 남은 대기 상태는 0개였다.

| 표기 | 스킬 | 기본 설정 | Flow 설정 |
|---|---|---:|---:|
| 창 | `overlay-pipeline` | 362 | 240 |
| 클립보드 | `clipboard-transactions` | 183,603 | 2,467 |
| 훅 | `verify-win32-hook-capture` | 24,123 | 71 |
| 메뉴 | `verify-omni-menu-paste` | 5,153 | 10 |
| 휠 | `wheel-paste-acquire` | 158,523 | 212 |
| 시작 | `startup-datapack` | 9,432 | 없음 |
| 로그 | `log-campaign-map` | 1,585 | 없음 |

<details>
<summary>12월 29일의 커밋별 검사 결과 34건</summary>

2026년 12월 29일 각 커밋 직전에 성공한 명령 출력을 대조했다. 모든 행에서 스테이징한 변경의 개인정보 검사, 전체 포맷 검사, 플랫폼 전체 대상 Clippy와 기본 시험이 통과했다. 시험 수는 기본 `cargo test -p exile-platform`의 성공·무시 집계다. 별도 실행한 예제와 데스크톱 시험은 제외했다. 셸 시험의 조기 반환도 성공 집계에 들어간다. 키 이름 커밋은 검사 결과의 일부가 잘려 종료 상태만 기록했다. 원본 명령 출력은 저장소에 포함하지 않았다.

| 커밋 | 완료 시각 UTC | 성공 | 무시 | 통과한 TLC 모델 |
|---|---|---:|---:|---|
| `ae0ae604` | 13:24:31 | 447 | 19 | 창 |
| `4278cc08` | 13:31:40 | 454 | 19 | 클립보드 |
| `d0a12ea4` | 13:33:23 | 455 | 19 | 클립보드 |
| `5f2f3dfc` | 13:36:41 | 459 | 19 | 창 |
| `ddd120b7` | 13:43:33 | 464 | 19 | 훅, 메뉴, 휠 |
| `1ed09ac1` | 13:46:14 | 470 | 19 | 훅 |
| `e6c413a6` | 13:50:35 | 473 | 19 | 해당 없음 |
| `6094db24` | 13:52:21 | 475 | 19 | 훅 |
| `72e44cf1` | 13:56:05 | 479 | 19 | 시작 |
| `a3e24c7a` | 13:58:42 | 483 | 20 | 창 |
| `5298d40b` | 14:02:42 | 485 | 20 | 시작 |
| `74043800` | 14:04:41 | 488 | 20 | 클립보드 |
| `933e3d36` | 14:05:53 | 492 | 20 | 해당 없음 |
| `b255b4b9` | 14:07:08 | 통과 | 출력 일부 생략 | 해당 없음 |
| `0fe7b2b9` | 14:08:18 | 496 | 20 | 해당 없음 |
| `4cd1815b` | 14:12:01 | 498 | 20 | 해당 없음 |
| `81b4e1a4` | 14:13:14 | 501 | 20 | 해당 없음 |
| `8d2c626c` | 14:14:18 | 503 | 20 | 해당 없음 |
| `ef1701e0` | 14:15:46 | 505 | 20 | 해당 없음 |
| `17d803bc` | 14:16:42 | 506 | 20 | 해당 없음 |
| `98f44724` | 14:20:30 | 509 | 20 | 로그 |
| `820b0423` | 14:25:29 | 509 | 23 | 훅, 메뉴, 휠 |
| `253855b4` | 14:27:05 | 511 | 23 | 창 |
| `f1f176e8` | 14:31:54 | 517 | 23 | 클립보드, 훅, 메뉴, 휠 |
| `8c7375f6` | 14:36:39 | 518 | 24 | 클립보드 |
| `3d077b7a` | 14:39:24 | 518 | 25 | 창, 클립보드, 훅, 메뉴, 휠 |
| `fd22ce9f` | 14:41:38 | 519 | 25 | 시작 |
| `1d725e61` | 14:46:57 | 521 | 25 | 창 |
| `6eea8602` | 14:51:02 | 522 | 25 | 창 |
| `dda6ab9f` | 14:54:55 | 522 | 25 | 해당 없음 |
| `47da50d0` | 15:00:36 | 522 | 26 | 클립보드 |
| `d26e9666` | 15:02:51 | 523 | 26 | 클립보드 |
| `cf160bb2` | 15:03:46 | 524 | 26 | 해당 없음 |
| `0d329620` | 15:07:46 | 525 | 26 | 해당 없음 |

</details>

12월 30일 후속 커밋의 검사 결과는 파일별 작업 기록(`git show 013b951b:worklog-platform-unsafe.tsv`)에 이어서 기록했다.

## 재검사

저장소 루트의 PowerShell에서 실행한다. TLC는 저장소의 `tools/check-formal-models.sh`가 요구하는 Java와 TLA+ 도구를 사용한다.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = 'line-tables-only'
$env:CARGO_BUILD_JOBS = '4'
bash tools/check-formal-models.sh clipboard-transactions overlay-pipeline verify-win32-hook-capture verify-omni-menu-paste wheel-paste-acquire startup-datapack log-campaign-map
python .github/scripts/check_privacy.py --staged
cargo fmt --all --check
cargo clippy -p exile-platform --all-targets -- -D warnings
cargo test -p exile-platform
cargo test -p exile-platform --all-targets
cargo test -p exile-platform --test clipboard_shell -- --nocapture
cargo test -p exile-platform --example ocr_eval -- --test-threads=1
cargo check --locked -p exile-app --all-targets --offline
cargo check -p exile-platform --all-targets --target x86_64-unknown-linux-gnu
cargo clippy -p exile-platform --all-targets --target x86_64-unknown-linux-gnu -- -D warnings
python .github/scripts/check_privacy.py --base 689086c292740a6677693af2b94064757828a339
```

아래 시험은 대화형 Windows 데스크톱에서 실행한다. 시험용 창과 알림 영역 아이콘이 잠시 표시될 수 있다. 실제 클립보드에 쓰는 `tests/clipboard.rs`의 무시된 시험은 이 명령에 포함하지 않았다.

```powershell
cargo test -p exile-platform --lib -- --ignored --test-threads=1
cargo test -p exile-platform --test hook_thread -- --ignored --test-threads=1
cargo test -p exile-platform --test capture -- --ignored --test-threads=1
```
