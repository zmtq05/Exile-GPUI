# 슬롯과 메모 저장의 관측 범위

| Rust 실행 | 모델의 전이와 관측값 |
| --- | --- |
| `load_or_default::<SlotState>` | `ReadSlotFile`에서 쓰기 허용, 안내 수, 레벨, 경로와 백업 유무를 비교한다. 옛 형식의 `null` 진행과 BOM도 허용한다. 백업은 이름 대신 원본 바이트를 대조한다. |
| 더 새 형식으로 교체한 뒤 `update_atomic::<SlotState>` 호출 | `ReplaceSlotFile`과 `UpdateSlotFile`. 갱신 콜백 실행 여부, 저장 결과, 실제 바이트 보존과 백업 유무를 확인한다. |
| 직렬화할 수 없는 `GemChoice::Act(0)`을 넣은 뒤 정상 값으로 재시도 | `UpdateSlotFile(TRUE)`는 원본을 보존해야 한다. `UpdateSlotFile(FALSE)`는 새 파일을 다시 읽어 반환값과 비교한다. |
| `SlotState::last_level`을 바꾸고 `save_atomic` 후 `load_or_default`로 다시 읽기 | `Edit`의 `slot.value`와 `FinishOperation`의 기록 성공 및 `queue.disk`. 성공한 저장마다 슬롯 전체가 같은지 Rust에서 확인한다. |
| 키 두 개로 `apply_map_run_notes` 실행 | `QueueNotes`와 `ReadCsvNotes`의 `edits`에 남은 키와 편집 결과 유무. 7열, 9열, 중복, UTF-8 손상, 없는 행을 포함한다. |
| 메모를 읽은 뒤 같은 키를 한 번 더 기록 | `ExternalDuplicate` 뒤 첫 저장은 충돌한다. `ReadCsvNotes`를 다시 수행해 대상 메모가 남지 않고 두 행 모두 그대로인지 검사한다. |
| `save_atomic_if_matches(path, Some(expected), ...)` | `StageSwap`, `CompareSource`, `Displace`, `VerifyDisplaced`, `InstallSwap`, `RetrySwap` 순서에서 반환값과 대상·백업 양쪽의 실제 바이트를 비교한다. |
| 메모 게시 전 외부에서 한 행 추가 | `ExternalAppend`로 `rows`와 `base`가 달라진다. |
| `save_atomic_if_matches` 후 실제 파일 다시 읽기 | `PublishNotes`에서 성공, 충돌, 입출력 오류를 구별한다. `saved`와 외부 행의 빈 메모를 확인한다. 백업 이름으로 임시 디렉터리를 만들어 교체에 실패하게 한다. |
| `recover_backup_if_missing`과 `save_atomic_if_matches(path, None, ...)` | `StageBackup`으로 실제 시험의 원본과 백업 종류를 넣고 `RecoverDisplaced`와 `CreateIfAbsent`에서 반환값과 파일을 다시 읽은 값을 함께 확인한다. 백업만 남은 경우, 원본 교체, 잘못된 디렉터리, 새 경로를 구별한다. |

`Load`는 코어 저장 API만 실행한다. Linux에서는 파일명 250바이트에 보관용 접미사를 붙여 파일시스템의 255바이트 제한을 넘기는 방법으로 이름 변경 실패를 유도한다. 이 경우와 디렉터리 읽기 실패, 상위 버전 모두 쓰기를 막아야 한다. 앱은 `SlotBank::snapshots`에서 `writable`을 사용한다. 앱의 저장 큐가 `update_atomic`을 사용하거나 외부 교체를 다시 검사한다고 가정하지 않는다.

슬롯 큐 인계와 저장 응답, 종료 재시도 일정은 원본 액션으로만 진행한다. 재시도는 첫 읽기에서 살아남은 메모만 사용한다. 파일은 테스트별 임시 디렉터리에 둔다. 실제 사용자 데이터나 앱 작업자에 접근하지 않는다.

`publish_interrupt`와 `publish_new_arrival`은 시험이 직접 원본을 백업으로 이동해 게시 직전의 중단을 재현한다. 이후 호출에서 코어가 원본을 복원해 저장하는 경우와 새로 생긴 대상 파일을 지키는 경우를 나눴다. `publish_blocked`는 백업 경로의 디렉터리를 치운 뒤 재시도한다. `publish_reread`는 외부 파일로 교체된 경우 충돌을 받고 그 바이트를 새 비교값으로 사용한다. 코어 함수 내부의 개별 시스템 호출은 관측하지 않는다.
