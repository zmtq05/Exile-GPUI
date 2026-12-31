# 플랫폼의 unsafe 검토

`crates/platform`의 `unsafe`를 고치거나 새로 쓸 때 지킬 조건과 다시 확인하는 방법이다. 2026년 12월에 338곳을 줄 단위로 대조한 표와 커밋별 결과는 `git show 8b3c2386:crates/platform/unsafe-audit.md`에 있다.

## 호출자가 지킬 조건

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
```

아래 시험은 대화형 Windows 데스크톱에서 실행한다. 시험용 창과 알림 영역 아이콘이 잠시 표시될 수 있다. 실제 클립보드에 쓰는 `tests/clipboard.rs`의 무시된 시험은 이 명령에 포함하지 않았다.

```powershell
cargo test -p exile-platform --lib -- --ignored --test-threads=1
cargo test -p exile-platform --test hook_thread -- --ignored --test-threads=1
cargo test -p exile-platform --test capture -- --ignored --test-threads=1
```
