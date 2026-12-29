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
| `core/state/store` | `recover_backup_if_missing`은 목적지가 없을 때 일반 파일인 백업만 복원한다. `save_atomic_if_matches`는 예상 원본이 없으면 배타적으로 생성하고 원본이 있으면 비교 후 게시한다. 복구가 기존 파일을 덮거나 생성이 복원본을 덮지 않는지 검사한다. |

## 반례와 한계

- 일반 설정에서 49,185개, 흐름에서 348개의 서로 다른 상태를 검사했다. 새 `CleanResidentHasCopy`는 실패 응답을 아직 한 번도 받지 않은 슬롯까지 검사한다. 변경 표시 누락, 취소한 토큰 유지, 현재 삭제 응답 무시, 종료 재시도 완료 누락을 각각 주입하면 검사가 실패한다.
- 캠페인 복구 누락과 이미 검증한 행의 중복 복구는 `UnwrittenCampaignRowsReachRecovery`가 검출한다. 기존 파일 위로 복원하거나 새 파일을 쓰는 변형은 각각 `BackupRespectsDestination`과 `ExclusiveCreation`에서 실패한다.
- 종료를 시작한 뒤 `Next` 또는 `FlowNext`가 계속 가능하면 진행한다는 약한 공정성을 적용한다. `JoinWorker`를 제거하거나 합류 뒤 결과 소비만 막으면 활성 속성이 실패한다. 후자는 일곱 번째 상태부터 멈춘다. 재시도 성공, 강제 종료 후의 저장, 평상시 타이머의 실제 주기는 보장하지 않는다.
- 슬롯 한 경로와 CSV 한 경로는 별도 시나리오다. 서로 다른 경로의 스케줄, 행과 메모가 섞인 묶음, 임의 바이트 손상, 복구 파일 자체의 쓰기 실패는 모델 밖이다. `StageBackup`은 중단 당시 파일 배치를 설정하는 단계로, 중단 가능한 모든 시스템 호출을 실행하지 않는다.
