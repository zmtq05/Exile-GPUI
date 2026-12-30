# 클립보드 트랜잭션 코드 대조

기준은 `2150aa53`의 Rust다. Windows API와 GPUI는 소스와 모델을 대조했다. 흐름 설정에서는 게임 복사와 해당 취소 규칙을 제외한다. 두 설정에서 채팅 부분 송신과 후속 요청 취소를 검사한다.

| 소스 | 확인한 경계 | 대응 전이와 판정 |
| --- | --- | --- |
| `platform/clipboard/mod` | `matches_write_sequence`는 0을 거부한다. `read_text_with_sequence`는 잠금 직후 번호를 확인하고 읽은 뒤의 번호를 반환한다. | `CopyRead`가 지연 렌더링 후 번호를 보관하도록 수정했다. |
| `platform/clipboard/snapshot` | `Saved::capture_between`은 잠금 한 번 안에서 전후 번호를 얻는다. 비공개 내용의 원문은 저장하지 않는다. | `Capture`, `Save`에서 빈 스냅숏과 공개 데이터를 구분한다. 형식별 바이트 한도는 제외한다. |
| `platform/clipboard/transaction` | `publish_text`, `replace`, `restore_when_current`, `restore_prepared`는 열기 구간 안에서 번호를 확인하고 준비된 형식을 마지막까지 시도한다. | `PublicPublish`, `Publish`, `RestoreSaved`, `AllFormatsAttempted`와 대조했다. 실제 복원 호출 수는 Rust 쪽 검사에 남는다. |
| `platform/clipboard/win32` | `finish_write`는 소유 창과 핸들을 재확인하고 `finish_restore`는 소유 창과 0이 아닌 번호를 확인한다. | `FinishWrite`, `FinishRestore`, `PublicConfirm`의 재잠금 사이에 다른 쓰기를 허용한다. |
| `platform/send` | `HeldKey::new`가 먼저 Ctrl을 예약한다. `release_held`는 재시도 중 차단도 누적하지만 마지막 키 해제를 복구하면 성공이다. | `ReserveCtrl`, `SendStep`, `Release`에서 최초 실패와 별개인 정리 중 차단을 추가했다. |
| `app/paste` | `perform_copy`는 확인한 읽기 후 번호로 복원한다. `retry_restore`는 복원을 확인했을 때만 `advance_writes`를 호출한다. `process`는 V 전달 뒤 취소를 성공으로 처리한다. | `ReadSequenceIsCurrent`가 읽기와 복원 직전의 조건을 독립 확인한다. `NoDuplicatePasteAfterDelivery`와 `WarningPreserved`를 유지한다. |
| `app/app/slots` | `PobCopies::run`은 직전 번호 쌍 하나만 따라가며 게시 후 번호를 모르면 이력을 비운다. | `PublicCheck`, `PublicConfirm`, `PublicCopySafe`가 입력란의 FIFO 이력과 구분한다. |
| `app/ui/text_input` | `clipboard_edit_is_current`, `continue_paste`, `notify_edit`는 조합 상태, 선택 변경, 제출 뒤 지연 실행 순서를 사용한다. | `TiUserEdit`, `TiApply`, `TiResume`에 조합과 연속된 제출·줄바꿈을 반영했다. |

## 진행 보장과 한계

`WorkerProgress`는 다른 쓰기와 사용자 편집 횟수에 상한이 있고 상태가 바뀌는 다음 단계가 계속 가능하면 언젠가 실행된다는 약한 공정성 아래에서 검사한다. 게임 요청과 그 뒤의 독립 쓰기, 공개 복사, 시작한 편집 및 룬 Ctrl 해제 재시도가 대상이다. 실패나 취소로 끝나도 완료다. 룬 키를 계속 누르고 있는 사용자에게 해제를 요구하지 않는다. 처리 시간 상한과 무한한 입력 경쟁은 보장하지 않는다.

`ForeignOwnerlessItems = FALSE`와 `PermanentReleaseFailure = FALSE`는 기존 가정이다. 다른 프로세스가 소유자 없이 게임과 같은 형식을 쓰는 경우, 해제 송신이 영구 실패하는 경우에는 안전성을 주장하지 않는다. 게임 복사 도중 번호 변화는 대기 중인 독립 쓰기가 구분할 수 있을 때 한 번 허용한다. 줄바꿈 두 번은 둘 다 입력란에 들어가는 경우다.

## 반례 검증

- 읽은 뒤의 번호 대신 이전 번호를 저장하면 `ReadSequenceIsCurrent`가 실패한다.
- 연속된 제출을 다음 읽기로 취급하면 `SubmitBeforeRead`가 실패한다.
- 텍스트 시나리오 사본에서 `TiResume`을 정지 상태로 대체하면 대기열에 후속 입력을 남긴 채 8번째 상태에서 정지한다. `WorkerProgress`가 이 실행을 거부한다.

## 2차 대조에서 확인한 채팅 부분 송신

[송신 순서](../../../crates/platform/src/send.rs#L46)는 Enter, 대기, Ctrl+A와 Ctrl+V, Enter다. [성공한 누름](../../../crates/platform/src/send.rs#L363)만 센다. [키 해제 재시도](../../../crates/platform/src/send.rs#L583)에서 마지막 Enter 뗌 실패를 복구하면 성공이다. 그 단계 직전에 취소한 경우에는 정리 후에도 후속 입력 중단이 남는다.

[perform_chat](../../../crates/app/src/paste.rs#L1010)은 V를 보냈으면 기다리고, 보내기 전이면 기존 내용을 조건부 복원한다. 열기 오류에만 [세 번 더 시도](../../../crates/platform/src/types.rs#L10)하며 각 시도 사이에 다른 복사가 들어올 수 있다. 형식 일부만 복원했거나 잠금 재시도를 소진하면 경고한다. `Stranded`이면 [현재 큐](../../../crates/app/src/paste.rs#L359)의 독립 쓰기 이외 작업을 취소한다. 이후 [새로 제출한 요청](../../../crates/app/src/paste.rs#L604)은 새 취소 표식을 받는다.

[화면 전환](../../../crates/app/src/paste.rs#L646)은 검색과 구매, 복사를 취소해도 채팅은 중단하지 않는다. 여기서는 검색과 채팅, 독립 쓰기가 대기한다. [전경 이탈](../../../crates/app/src/paste.rs#L637)은 게임 요청에 취소 표식을 세운다. 돌아와도 이미 취소한 작업의 표식은 지워지지 않는다. 전환과 전경 왕복을 한 번씩 허용한다. 열린 채팅 입력란 때문에 대기 중인 명령을 취소한 뒤에도 전경과 대상이 있으면 새 명령을 접수할 수 있다. `ChatCancellation`은 화면 전환 때 취소 범위를 넓힌 경우와 복귀하면서 기존 표식을 지운 경우를 검출했다.

[결과 분류](../../../crates/app/src/paste.rs#L777)에서 Enter가 한 번만 나갔다면 전경을 잃었어도 열린 채팅 입력란을 알린다. 대상 PID가 바뀌면 권한 경고만 제외한다. 모델의 `Sent`와 `Cancelled`는 내부 처리 결과다. 채팅은 검색처럼 별도 완료 메시지를 보내지 않는다. 실제 창의 입력 내용이나 지연 시간은 보장하지 않는다. 독립 쓰기의 취소 여부까지 검사하며 이후 쓰기 번호의 승계는 기존 `Game` 경로에서 검사한다.

V 이후 복원, 다른 복사 덮어쓰기, 잠금 재시도 한 번 누락, 취소 범위 확대, 대상 재확인 누락을 각각 검출했다. 취소 단계를 멈추면 `ChatReturns`가 실패한다. Windows 호출과 앱 시험은 실행하지 않았다.
