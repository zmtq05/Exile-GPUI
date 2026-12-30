# 클립보드 트랜잭션 코드 대조

기준은 `5bfafe23`의 Rust다. Windows API와 GPUI는 소스와 모델을 대조했다. 흐름 설정에서는 게임 복사와 해당 취소 규칙을 제외한다. 두 설정에서 채팅 부분 송신과 후속 요청 취소를 검사한다.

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

## 채팅 명령 직접 입력

`f396dc39`에서 [채팅 명령 전송](../../../crates/app/src/paste.rs#L1011)을 UTF-16 직접 입력으로 바꿨다. `5bfafe23`에서 키 송신 실패와 클립보드 복원 경고를 분리했다. 예전 모델은 두 설정 모두 통과했지만 이미 사라진 Ctrl+V와 조건부 복원을 검사했다. 이 차이는 모델에 있었다. 검색·구매의 붙여넣기와 게임 복사에는 여전히 복원 검사가 필요하다.

[송신 순서](../../../crates/platform/src/send.rs#L52)는 Enter, 대기, Ctrl+A, Ctrl 해제, UTF-16 입력, Enter다. 모델은 유효한 명령을 전달받은 뒤부터 검사한다. 슬래시와 서로게이트 쌍을 서로 다른 코드 단위 세 개로 나타냈다. [각 코드 단위](../../../crates/platform/src/send.rs#L624)마다 전경과 취소를 확인한다. 수정키 등으로 송신이 중단되는 경우는 취소 분기로 묶었다. [누름과 뗌](../../../crates/platform/src/send.rs#L489) 중 누름만 성공하면 [해제만 재시도](../../../crates/platform/src/send.rs#L510)한다. 이때 같은 코드 단위를 다시 보내거나 제출하지 않는다. 마지막 Enter를 이미 눌렀다면 [뗌 실패를 복구](../../../crates/platform/src/send.rs#L735)해도 제출은 한 번이다.

`ChatInputOrder`는 채팅 중 클립보드와 저장·게시 번호를 바꾸지 않는지 검사한다. 외부 복사 한 번만 허용한다. `ChatProgressSafe`는 외부 복사가 들어와도 전경을 유지하고 취소되지 않은 명령은 다음 단계로 진행할 수 있는지 확인한다. 입력한 코드 단위가 원문의 앞부분과 일치해야 하며 실제로 전달된 Enter 누름만 센다.

첫 Enter만 보냈을 때는 [대기 중인 게임 요청](../../../crates/app/src/paste.rs#L357)을 취소한다. 독립 쓰기와 취소 뒤 새로 접수한 명령은 남긴다. [화면 전환](../../../crates/app/src/paste.rs#L644) 시에는 대기 중인 검색만 취소한다. [전경 이탈](../../../crates/app/src/paste.rs#L635) 뒤 돌아와도 이미 취소한 게임 작업의 표식은 지워지지 않는다. [결과 분류](../../../crates/app/src/paste.rs#L724) 때 대상이 바뀌면 권한 경고를 숨기고 열린 입력란 경고는 유지한다. `Sent`와 `Cancelled`는 내부 결과다.

[변이 검사](mutations.toml)는 코드 단위 중복, 부분 입력 후 송신 재개, 취소 뒤 입력, 클립보드 변경과 번호 의존성 등 11건을 검출했다. 경계 다섯 곳에는 상위 서로게이트 누름만 전달된 뒤 제출 없이 종료하는 경우와 마지막 Enter 해제 실패를 복구한 경우가 포함된다. 실제 게임의 글자 처리, 임의 길이의 입력과 재시도 지연 시간은 검사하지 않는다.
