# 슬롯 저장과 종료 대조

`2150aa53`의 저장 경로를 대조했다. [Rust 리플레이](README.md)는 임시 폴더의 실제 바이트와 반환값을 확인한다. 앱 작업자와 전경의 교차 실행은 아래 소스를 읽고 유한한 순서로 모델링했다.

| 소스 | 구현과 검증 범위 |
| --- | --- |
| `app/slots`, `app/session/mod` | `SlotCell::retire`가 수명을 바꾸고 대기를 무효화한다. `begin_import`는 단조 증가하는 요청 번호를 쓰고 `finish_import`는 적용 전에 `take_import`로 토큰을 소비한다. `DropImport`로 취소와 파싱 실패도 포함했다. 모델은 요청 번호가 겹치지 않는 두 요청에서 최신 번호를 비교하고 수명과 예약 대상을 별도로 검사한다. |
| `app/session/edits`, `app/session/follow` | `reset_progress`의 가져오기 무효화와 `undo_login`의 저장 대상 변경을 확인했다. `Edit`은 직렬화할 값의 변화를 뜻한다. `RuntimeSlot::saved_state`의 첫 진입 전 지역 보존과 필드별 복원은 한 값으로 묶었다. |
| `app/app/startup`, `app/app/mod` | `enqueue_shutdown`은 `enqueue_slots`로 삭제를 먼저 처리한다. `snapshots`는 평소 바뀐 슬롯의 기한과 진행 중인 재시도를 확인하고 종료 시 활성 슬롯이나 변경한 슬롯을 쓴다. `DrainSlots`는 두 요청 사이에 작업자가 삭제를 꺼내는 경우를 포함한다. |
| `app/save_queue` | `SaveTracker::current_slot`은 경로의 최신 세대·대상과 현재 수명을 확인한다. 실제 경로 하나에서 같은 수명으로 재생성 뒤 쓰기 전 도착한 삭제 결과도 유효하다. `DeliverSaveDone`과 `SlotSaveDoneUpdatesRetry`에 반영했다. 작업자는 대기 작업을 모두 마친 뒤 실패 묶음을 원래 세대로 한 번 더 시도한다. 교체 요청이 지나간 묶음은 병합하지 않는다. |
| `app/app/coordinator/lifecycle` | `poll_campaign_timer`는 기한이 지난 재시도를 깨운다. `drain_save_and_notices`와 `graceful_quit` 모두 현재 응답을 `finish_slot_save`에 넘긴다. 실패는 변경 표시와 3초 대기를 복구한다. 종료 시 작업자 합류 후에도 `done_rx`를 비운다. |
| `app/app/coordinator/map_tracker`, `core/map_tracker` | `enqueue_map_runs`는 기록을 읽을 때까지 대기하다가 종료 때 강제로 `take_run_changes`를 호출한다. `apply_map_run_notes`는 유일한 유효 행만 갱신한다. `save_csv_recovery`는 완성된 앞 행을 확인해 빼고 캠페인과 맵 기록을 따로 쓴다. 대기 중 수정한 맵 메모는 그 행에 붙이고 나머지는 JSON에 남긴다. |
| `core/state/store`, `core/state/slot` | `load_or_default`는 지원 버전을 넘으면 원본을 보호한다. 그 외에는 원래 바이트를 다시 파싱해 중복 필드를 찾는다. `SlotState`는 형식 1과 2를 읽으며 진행의 `null`을 기본값으로 바꾼다. 앱의 `load_slots`에서 `RuntimeSlot::restore`를 거쳐 `snapshots`까지 `writable`을 전달한다. 코어의 범용 `update_atomic`을 슬롯에 적용한 별도 시나리오는 실행 직전에 다시 읽는다. |
| `core/state/store` | `recover_backup_if_missing`은 목적지가 없을 때 일반 파일인 백업만 복원한다. `save_atomic_if_matches`는 예상 원본이 없으면 배타적으로 생성하고 원본이 있으면 비교 후 게시한다. 복구가 기존 파일을 덮거나 생성이 복원본을 덮지 않는지 검사한다. |

## 반례와 한계

- 1차 감사에서 일반 설정은 49,222개, 흐름에서 385개의 서로 다른 상태를 검사했다. 새 `CleanResidentHasCopy`는 실패 응답을 아직 한 번도 받지 않은 슬롯까지 검사한다. 변경 표시 누락, 취소한 토큰 유지, 현재 삭제 응답 무시, 종료 재시도 완료 누락을 각각 주입하면 검사가 실패한다.
- 더 새 형식에 저장을 허용하거나 중복 필드를 놓치거나 보관 실패 시 원본을 잃으면 `SlotReadProtectsOriginal`이 실패한다. 외부 교체 전의 허가를 쓰거나 읽기 전용에서 편집을 실행하거나 직렬화 실패 때 파일을 바꾸면 `ReadOnlySlotSkipsUpdate`가 검출한다. 직렬화 오류를 성공으로 처리하면 `SlotSerializationFailureKeepsFile`이 실패한다.
- 캠페인 복구 누락과 이미 검증한 행의 중복 복구는 `UnwrittenCampaignRowsReachRecovery`가 검출한다. 기존 파일 위로 복원하거나 새 파일을 쓰는 변형은 각각 `BackupRespectsDestination`과 `ExclusiveCreation`에서 실패한다.
- 종료를 시작한 뒤 `Next` 또는 `FlowNext`가 계속 가능하면 진행한다는 약한 공정성을 적용한다. `JoinWorker`를 제거하거나 합류 뒤 결과 소비만 막으면 활성 속성이 실패한다. 후자는 일곱 번째 상태부터 멈춘다. 재시도 성공, 강제 종료 후의 저장, 평상시 타이머의 실제 주기는 보장하지 않는다.
- 슬롯 한 경로와 CSV 한 경로는 별도 시나리오다. 서로 다른 경로의 스케줄, 행과 메모가 섞인 묶음, 임의 바이트 손상, 복구 파일 자체의 쓰기 실패는 모델 밖이다. `StageBackup`은 중단 당시 파일 배치를 설정하는 단계로, 중단 가능한 모든 시스템 호출을 실행하지 않는다.

## 2차 대조에서 확인한 조건부 저장

[작업자](../../../crates/app/src/save_queue.rs#L314)는 CSV 원본을 예상값으로 넘긴다. [조건부 저장](../../../crates/core/src/state/store.rs#L180)은 백업을 복원하고 원본을 대조한 뒤 백업으로 옮긴 파일을 다시 읽는다. 두 읽기 사이에 원본이 바뀌면 옮긴 바이트를 복원하고, 게시 직전 다른 대상이 먼저 생기면 그 파일을 보존하고 충돌을 반환한다. 새 시나리오는 두 경합을 모델에서만 주입한다. 실제 시험은 임시 파일을 쓰고 공개 API가 반환한 뒤 두 경로를 확인한다.

[메모 편집](../../../crates/core/src/map_tracker.rs#L338)은 같은 키를 두 번 보면 그 키를 제외한다. 재시도 때 마지막 편집까지 제외하면 추가 쓰기가 없어도 작업이 끝난다. 모델은 그때도 종료 재시도가 끝났음을 기록한다. `SwapReturns`는 개별 입출력 단계가 계속 가능하면 진행한다는 전제 아래 비교를 통과한 작업이 중간 파일을 둔 채 정지하지 않는지 검사한다. 프로세스가 중단된 경우에는 다음 호출을 강제하지 않는다.

두 번째 검사는 기본 설정 49,465개와 흐름 설정 457개 상태를 확인했다. 옮긴 파일 재검사 생략, 새 대상 덮어쓰기, 이동 후 처리 중단, 재시도 중 중복 키 무시를 각각 주입했다. `SwapCustody`, `SwapPreservesArrivals`, `SwapReturns`, `DuplicateNeverSaved`가 순서대로 실패했다.

두 설정이 같은 종료 조건 `SwapSettles`를 쓴다. `SwapReturns`는 `Next`에서, `FlowSwapReturns`는 `FlowNext`에서 실제로 선택 가능한 저장 단계에만 공정성을 적용한다. `AdvanceSwap`을 정의만 남기거나 상위 전이에서 `Moved`에 자기 루프만 허용하면 이제 무한 대기가 검출된다. 내부의 `SwapStep`만 검사하면 두 번째 변형은 통과했다.
