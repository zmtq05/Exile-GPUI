# 클립보드 트랜잭션 코드 대조

기준은 `2150aa53`의 Rust다. Windows API와 GPUI는 소스와 모델을 대조했다. 두 설정에서 동일한 안전 규칙과 활성 속성을 검사하되, Flow에는 게임 복사가 없다.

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
