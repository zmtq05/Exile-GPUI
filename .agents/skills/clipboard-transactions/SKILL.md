---
name: clipboard-transactions
description: "TLC로 클립보드 저장·게시·복원, 입력란과 PoB 일반 복사, 게임 키 송신과 복사 대기, 합성 Ctrl 소유권, 지연된 편집과 제출 순서를 검사한다."
---

# 클립보드 트랜잭션 (XB-8)

## 검증 기록

- **Sync commit:** `5bfafe23`
- 모델은 `spec/ClipboardTransactions.tla`, 상태 이름과 전이 설명은 `spec/view.mjs`에 있다.
- 기본 설정 `spec/ClipboardTransactions.cfg`는 일곱 시나리오를 검사한다. 생성 553,900개, 고유 197,520개다.
- `spec/ClipboardTransactionsFlow.cfg`는 게임 복사와 그 전용 불변식을 제외한다. 게임 처리 중 PoB 쓰기와 독립 쓰기는 0회다. 일반 복사 자체는 두 설정 모두 검사한다. 생성 16,917개, 고유 7,510개다.
- 두 설정 모두 TLC 2.19와 Java 25에서 불변식, 교착 상태와 활성 검사를 통과했다. [코드 대조와 반례](../../../tools/formal-traces/clipboard-transactions/AUDIT.md)에 범위를 기록했다. 채팅의 복원 순서 검사를 직접 입력 순서와 클립보드 보존 검사로 바꿨다.

## 실행

저장소 루트에서 실행한다. 스크립트는 임시 폴더에서 설정별로 TLC를 실행하고 종료할 때 정리한다. `TLA2TOOLS`가 있으면 해당 JAR을 사용한다.

```powershell
$env:PATH = "C:\Program Files\Git\usr\bin;C:\Program Files\Git\bin;" + $env:PATH
& "C:\Program Files\Git\bin\bash.exe" tools/check-formal-models.sh clipboard-transactions
& "C:\Program Files\Git\bin\bash.exe" tools/formal-traces/run.sh --boundaries clipboard-transactions
& "C:\Program Files\Git\bin\bash.exe" tools/formal-traces/run.sh --mutations clipboard-transactions
python -B .github/scripts/formal_coverage.py check
node --check .agents/skills/clipboard-transactions/spec/view.mjs
pwsh -NoProfile -File tools/tests/check-docs.ps1
```

두 설정의 `PASS`와 각 명령의 종료 코드 0을 확인한다. 문서 검사는 PowerShell 7이 필요하다. 반례는 임시 폴더에 모델과 설정을 복사하고 그 폴더에서 다음 명령으로 재현한다. Flow를 검사할 때는 설정 파일 이름만 바꾼다.

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config ClipboardTransactions.cfg ClipboardTransactions.tla
```

상태도를 볼 때는 `/statechart`에 모델과 `spec/view.mjs`를 지정하고 저장소 밖의 새 출력 폴더를 쓴다. 두 설정 모두 500개 상태를 넘으므로 그림은 임시 Flow 설정의 `Scenarios`를 `{"pob"}`로 제한한다. 전체 검증에는 원래 설정을 쓴다.

## 보호하는 동작과 실패 시 영향

| 불변식 | 검사하는 동작 |
|---|---|
| `NeverClobberExternalClipboard` | 임시 게시·롤백·복원이 저장 후 들어온 쓰기를 덮지 않는다. 독립 쓰기와 일반 복사는 요청 뒤 바뀐 다른 사람의 복사를 덮지 않는다. |
| `PublicCopySafe` | PoB는 다시 저장할 수 있는 공개 텍스트다. 번호 0으로 게시하지 않는다. `Written(None)`도 성공이지만 확인하지 못한 번호를 다음 요청이 따라가면 안 된다. `Skipped`는 성공이 아니다. |
| `AllFormatsAttempted` | 초기 상태에서 `Prepared` 정의를 검사한다. 실패 조합 8가지에서 세 형식을 모두 시도하고 하나라도 실패한 경우에만 오류를 남기는지 확인한다. 실제 복원 루프는 Rust 테스트 `restore_attempts_every_prepared_format_after_a_publish_failure`가 확인한다. |
| `WarningPreserved` | 게시 실패로 원본을 잃었을 때 취소가 실패 메시지를 가리면 `PostSendWarning`을 보낸다. 취소되지 않은 게시 실패는 `Failed`로 알린다. 부분 복원과 복원 잠금 실패(`lockBusy`)는 모두 `restore`로 분류하고 경고한다. V 전달 뒤 후속 입력이 중단돼도 경고한다. |
| `NoDuplicatePasteAfterDelivery` | V 또는 C는 요청당 최대 한 번 전달한다. 검색·구매에서 V를 전달했다면 뒤늦게 취소해도 `Done`이다. 재시도로 같은 글이 두 번 들어가지 않는다. |
| `CancelledCopyReportsCancelled` | 게임 복사 결과를 분류할 때 취소됐다면 `CopyCancelled`다. 취소한 아이템 메뉴나 복사 오류가 뜨지 않는다. |
| `NoStuckSyntheticKeys` | 송신이 끝나면 이 실행이 누른 키가 남지 않는다. |
| `ModifierOwnership` | 송신 단계별 Ctrl 소유권과 룬 키 해제 실패 후 재시도까지 소유권을 유지하는지 검사한다. 룬 분기의 `OwnsLeftCtrl` 등식은 정의만 대조한다. 실제 훅과 룬의 Ctrl 소유권은 Rust 테스트 `only_physical_left_ctrl_takes_over_a_rune_hold`가 확인한다. |
| `NoStaleClipboardEdit` | 포커스와 편집 번호가 같은 경우에만 지연된 결과를 적용한다. 잘라내기는 게시 성공 후에만 삭제한다. 삽입한 경우에만 줄바꿈이나 제출을 처리한다. 제출 처리 뒤 다음 읽기의 편집 번호를 잡는다. |
| `SelectionNotification` | `TiUserEdit`이 기록한 `tiNotify`의 구조를 검사한다. 선택 이동과 내용 편집 모두 편집 번호를 바꾸고 내용 편집만 `notified`를 참으로 설정한다. 알림 전달 순서는 탐색하지 않는다. 실제 구독자 알림은 Rust 테스트 `selection_moves_do_not_notify_edit_observers`가 확인한다. |
| `ReadSequenceIsCurrent` | 게임 글을 실제로 읽은 뒤의 번호를 쓰고 복원 직전 번호와 대조한다. |
| `DeferredInputOrder`, `SubmitBeforeRead` | 한글 조합 중 적용을 금지한다. 연속된 제출은 다음 읽기 전에 따로 처리하고 연속 줄바꿈은 두 번 편집한다. |
| `ChatProgressSafe`, `ChatInputOrder` | Ctrl을 뗀 뒤 UTF-16 코드 단위를 순서대로 입력한다. 누름만 전달되면 해제만 재시도하고 제출하지 않는다. 채팅은 클립보드를 바꾸지 않으며 외부 복사 뒤에도 입력을 이어갈 수 있다. 첫 Enter만 보냈으면 대기 중인 게임 작업만 취소한다. 게임 연결이 바뀌면 열린 입력란 경고는 유지하고 권한 경고는 숨긴다. |
| `ChatCancellation` | 대기 중인 검색·채팅·독립 쓰기 중 화면 전환은 검색만 취소한다. 전경 이탈 뒤 돌아와도 기존 작업은 취소 상태로 남으며 새 채팅 명령은 자신의 표식으로 시작한다. |
| `ChatReturns` | 송신, 키 해제, 후속 요청 취소와 결과 처리가 계속 가능하면 결국 끝나야 한다. |
| `WorkerProgress` | 상태가 바뀌는 다음 전이에 대한 약한 공정성 아래에서 유한한 작업이 완료되는지 확인한다. |
| `TypeOK` | 시나리오, 클립보드 값과 소유자 종류, 송신 단계, 키 집합, Ctrl 개수, 경고와 대기 상태의 범위를 확인한다. |

## 코드와 모델의 대응

경로는 `crates/platform/src` 또는 `crates/app/src` 기준이다. 이 함수의 호출자, 상태를 쓰는 코드나 검사 순서가 달라지면 모델을 대조한다.

| 코드 | 모델 |
|---|---|
| `clipboard/snapshot.rs`의 `Saved::capture_between`, `capture_open` | `Save`, `Capture`. 비공개 원본은 빈 스냅숏으로 남고 공개 PoB 글은 보존한다. |
| `clipboard/mod.rs`의 `matches_write_sequence`, `is_our_current_write`, `read_text_with_sequence`, `OUR_WRITE`, `OUR_SEQUENCE` | `PublicPublish`, `PasteRestoreGuard`, `CopyRead`, `ourWrite`, `ourSeq` |
| `clipboard/transaction.rs`의 `set_private_text_if_sequence`, `replace`, `roll_back`, `restore_if_unchanged`, `is_current_text`, `restore_when_current`, `restore_if_sequence`, `restore_saved`, `restore_prepared` | `Publish`, `PasteRestoreGuard`, `PasteRestore`, `CopyRestore`, `RestoreSaved`, `Prepared`, `Attempt` |
| 같은 파일의 `write_text_if_sequence`, `conditional_write`, `publish_text`, `ClipboardWriteOutcome` | `PublicPublish`, `PublicError`, `PublicConfirm`. 잠금 안에서 번호를 다시 비교하고 `CF_UNICODETEXT`만 쓴다. 비공개 식별자와 전역 번호를 바꾸지 않는다. |
| `clipboard/win32.rs`의 `Clipboard::finish_write`, `finish_restore` | `FinishWrite`는 소유자와 핸들을 확인한다. `FinishRestore`와 `PublicConfirm`은 재잠금 후 소유자와 번호를 확인한다. |
| `app/slots.rs`의 `CharacterEvent::CopyPob`, `PobCopies::run`, `sequence_matches` | `pob`의 `PublicStart`, `PublicCheck`와 게임 중 `PobWrite`. 직전 쓰기 한 쌍만 인정한다. 번호를 확인하지 못하면 `last_write`를 비운다. |
| `ui/text_input.rs`의 `TextInputClipboard::with_sequence`, `sequence_after_own_writes`, `write`, `copy_selection` | `field`의 `PublicStart`, `PublicCheck`, `FieldTarget`, `PublicConfirm`. 확인한 번호 쌍만 FIFO 순서로 따라간다. |
| 같은 파일의 `paste`, `await_paste`, `finish_paste`, `continue_paste`, `watch_clipboard_focus`, `clipboard_edit_is_current`, `notify_edit`, `notify_selection`, `selection_changed` | `TiStart`, `TiWorker`, `TiApply`, `TiResume`, `TiUserEdit`, `TiBlur`, `TiRefocus`. 삽입 가능 여부는 `edit`, `insert`, `fitting`의 결과로 나타낸다. |
| `send.rs`의 `run_steps`, `run_inputs`, `run_sequence`, `HeldKey::new`와 `Drop`, `PendingKeys::release_held`, `run_paste`, `run_copy`, `SyntheticModifiers`, `owns_modifier`, `hold_lcontrol_with`, `release_lcontrol_with` | `ReserveCtrl`, `SendStep`, `Release`, `SendDone`, `OwnsLeftCtrl`, `RuneReserve`, `RunePress`, `RuneRelease` |
| `paste.rs`의 `publish`, `perform`, `process`, `send_failure`, `post_send_warning`, `retry_restore` | `PublishError`, `ClassifyPublish`, `PasteResult`, `RestoreReport`, `FinishRestore`. 게시 오류와 취소를 읽는 시점을 분리한다. |
| `send.rs`의 `chat_inputs`, `run_chat_with`, `send_tap_once`, `retry_release`, `paste.rs::perform_chat`, `State::cancel`, `process` | `ChatBegin`, `ChatStep`, `ChatRelease`, `ChatAbort`, `ChatReenter`, `ChatReport`, `ChatViewChanged`, `ChatFocusLost`, `ChatFocusBack` |
| 같은 파일의 `perform_copy`, `wait_copy`, `Win32Backend::send`와 `send_copy`, 전경·요청 취소 | `CopyGate`, `CopyPoll`, `CopyRead`, `CopyResult`, `StillOk`, `LoseForeground`, `RequestCancel` |
| 같은 파일의 `PasteWorker::write`, `State::advance_writes`, `perform_write` | `ClickWrite`, `QueueWrite`, `AdvanceWrites`, `WriteSave`, `WritePublish` |

## 변경 근거와 변이 검사

`4f730ca7`에서 복원 중 한 형식에 실패해도 다음 형식을 시도하고 취소로 가려진 게시 손실을 경고하도록 바뀌었다. 근거는 `restore_attempts_every_prepared_format_after_a_publish_failure`와 `cancelled_paste_keeps_publish_loss_warning`이다.

`b6abbe8d`에서 PoB 비공개 복사와 입력란의 무조건 쓰기를 번호가 일치하는 공개 복사로 바꿨다. `published_pob_copy_without_sequence_succeeds_without_tracking`과 `published_cut_without_sequence_removes_selection`은 번호가 없어도 게시 성공으로 처리함을 확인한다. 마지막 읽기까지 미루던 Enter는 이제 입력한 위치에서 처리한다. `queued_enter_submits_before_the_next_paste`와 `selection_moves_do_not_notify_edit_observers`가 순서와 알림의 근거다. 합성 수정키 등록은 `HeldKey::new`가 송신보다 앞선다.

채팅은 `f396dc39`에서 Ctrl+V를 UTF-16 직접 입력으로 바꿨고 `5bfafe23`에서 키 송신 실패와 복원 경고를 분리했다. `chat_sends_the_original_text_even_when_the_clipboard_is_busy`, `chat_releases_ctrl_before_typing_and_submits_after_all_utf16_units`, `partial_unicode_tap_only_retries_the_release_and_never_submits`가 근거다.

임시 복사본마다 아래 결함 하나만 넣었다. 괄호 안은 초기 상태를 포함한 반례 상태 수다. 기본이라고 표시한 경우 외에는 Flow를 썼다. 각 변이에서 해당 불변식 위반과 TLC의 비정상 종료를 확인했다.

| 변이 | 검출한 불변식 |
|---|---|
| 공개 게시에서 잠금 안 번호 비교 제거(5), PoB만 비교 제거(5) | `NeverClobberExternalClipboard` |
| 번호 0 허용(4), 미확인 게시를 실패로 처리(5), 미확인 번호 기록(5) | `PublicCopySafe` |
| 입력란 쓰기 두 번째 연결 누락(9), 직전 PoB 쓰기 무시(6), PoB를 비공개로 저장(기본 3) | `PublicCopySafe` |
| 앞 형식 실패 시 세 번째 게시 생략 | `AllFormatsAttempted` 초기 상태에서 실패 |
| 부분 복원을 성공으로 분류(기본·Flow 각각 8), 복원 잠금 실패를 성공으로 분류(기본 붙여넣기 8, 복사 12) | `WarningPreserved` (TLC 종료 코드 12) |
| 취소된 게시 손실 경고 제거(5), 복원 오류 경고 제거(8) | `WarningPreserved` |
| Ctrl 선등록 제거(5), 정리 시 카운터 감소 누락(7), 룬 해제 실패 때 소유권 해제(4) | `ModifierOwnership` |
| 제출을 기다리지 않고 다음 읽기 시작(4), 제출 전 번호 재사용(5), 번호 미확인 시 잘라내기 생략(4), 편집 번호 비교 제거(5) | `NoStaleClipboardEdit` |
| 선택 이동도 편집으로 알림(2) | `SelectionNotification` |
| 취소된 게임 복사도 원래 결과 반환(기본 10) | `CancelledCopyReportsCancelled` |
| 전달보다 취소 먼저 판정(11) | `NoDuplicatePasteAfterDelivery` |
| UTF-16 코드 단위 중복, 부분 입력 후 송신 재개, 외부 복사 시 중단, 취소 뒤 새 작업 취소, 게임 대상 변경 무시 | `ChatProgressSafe` |
| 채팅 시작 시 클립보드 번호 변경, 독립 쓰기까지 취소, 취소 뒤 UTF-16 입력 | `ChatInputOrder` |
| 화면을 바꿀 때 채팅까지 취소하거나 전경 복귀로 이전 취소 표식을 지움 | `ChatCancellation` |
| 열린 채팅창에서 후속 요청 취소 생략 후 정지(기본) | `ChatReturns` |
| 정리할 때 키를 누른 채로 반환(기본 7) | `NoStuckSyntheticKeys` |

## 한계와 가정

- `Game` 경로의 요청은 검색·구매 붙여넣기 또는 게임 복사 한 건이다. 기본 설정은 외부 쓰기, 공개 PoB 쓰기, 뒤따르는 독립 쓰기를 각각 최대 한 번 허용한다. 두 요청이 끝나면 더 이상 결과에 영향을 주지 않는 쓰기는 생략한다. 송신이 끝나면 지역 변수인 단계 번호와 실패 사유를 버리고 실제 키 상태, 소유권, 전달 횟수와 반환값을 남긴다.
- 일반 복사에서는 같은 번호에서 요청한 입력란 쓰기 세 건 또는 PoB 두 건을 검사한다. 다른 쓰기 한 번이 번호 확인 전후와 재잠금 사이에 들어올 수 있다. PoB 최신 티켓 검사 두 번은 중단 분기 하나로 합쳤다. 두 번째 요청이 첫 게시 직전에 들어와 직전 번호를 따라가는 경우를 포함한다. 번호 0은 모르는 번호다. 번호 순환, FIFO 용량 초과, 서로 다른 작업 큐 전체의 동시 실행은 검사하지 않는다.
- 클립보드를 연 구간은 원자적이다. 닫기와 재잠금 사이는 별도 단계다. 쓰기마다 번호를 1 올리고, 대기 중인 독립 쓰기가 있으면 지연 렌더링으로 번호가 한 번 더 바뀔 수 있다. 비공개 쓰기는 번호, 식별자, 텍스트 일치를 확인한다. 복원 루프는 준비한 형식 세 개의 실패 조합 여덟 가지를 검사한다. 게임 경로에서는 일부 게시 실패를 한 결과로 묶는다. 원본 바이트와 핸들 수명은 검사하지 않는다.
- 게임 복사는 게임 PID 소유 또는 전경 게임의 소유자 없는 카카오 아이템 글을 허용한다. `ForeignOwnerlessItems = FALSE`는 대기 중 다른 프로그램이 소유자 없는 같은 형식의 글을 쓰지 않는다고 가정한다. 이 조건이 깨지면 다른 복사를 게임 결과로 잘못 판단해 복원으로 덮을 수 있다.
- `Game` 경로의 송신은 Ctrl↓, V 또는 C↓, 해당 키↑, Ctrl↑로 줄였다. 재시도는 한 단계로 합쳤다. `PermanentReleaseFailure = FALSE`이므로 매번 키 해제에 실패하는 환경은 제외한다. 룬 시나리오는 다른 Ctrl 소유권 수를 0 또는 1로 고정한다. 실제 훅 표본 경쟁, 다른 수정키와 겹치는 송신, 게임이 글을 읽는 시점, `still_ok`와 V 누름 사이의 변경은 검사하지 않는다.
- 입력란은 한 번의 사용자 편집 또는 선택 변경, 한 번의 포커스 이탈과 복귀, 최대 두 번의 읽기를 다룬다. 첫 읽기 뒤 연속 최대 두 번의 줄바꿈·제출과 추가 읽기의 대표 순서를 시작 시 고른다. 제출 처리기가 글을 비울 수 있고, 이후 포커스가 없거나 조합 중이면 중단한다. IME 전체, 색상 복원, 실제 GPUI 알림 전달, 길이 제한 계산과 임의 길이의 대기열은 제외한다.
- 채팅은 유효한 명령을 전경 게임에 보내는 시점부터 시작한다. Enter, 대기, Ctrl+A, Ctrl 해제, UTF-16 코드 단위 세 개(슬래시와 서로게이트 쌍), 마지막 Enter를 12단계로 검사한다. 유니코드 누름과 뗌은 한 번에 요청하고 누름만 전달되면 해제 재시도를 한 단계로 묶는다. 명령 검증과 실제 문자 인코딩은 Rust 테스트에서 확인한다. 게임 작업 두 건과 기본 설정의 독립 쓰기 한 건은 취소 표본이다. 중단 뒤 새 채팅 한 건을 허용한다.
- 채팅의 대상 변경은 결과 분류 때 같은 게임인지로 한정한다. 검색·구매의 대상 변경에 따른 `InputBlocked` 재분류, 실제 경고 전달 횟수와 내용, 취소 원인별 시간 제한은 검사하지 않는다. 보기 변경과 구매 지역 변경은 해당 요청을 취소하는 효과만 반영한다.

## 실패 판정

1. 반례에서 첫 상태부터 실제 함수와 잠금 경계를 대조한다. 코드에서 불가능한 단계가 있으면 모델을 고친다.
2. 모든 단계가 가능하면 제품 결함으로 보고한다. 도입 커밋, 재현 순서, 사용자 피해를 기록한다. 통과시키려고 불변식을 약화하지 않는다.
3. 동작을 의도적으로 바꿨다면 이전 약속과 새 약속, 근거를 남긴다. 두 설정과 관련 변이를 다시 확인한 뒤 동기화 커밋을 갱신한다. 실행이 막혔다면 이전 커밋을 유지한다.
