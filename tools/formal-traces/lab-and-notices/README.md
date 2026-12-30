# 방 추적과 가이드 사본

| Rust 실행 | 모델 전이 | 관측값 |
| --- | --- | --- |
| `Compass::parse` 후 `Tracker::start` | `RebuildTracker` | `lab.current`, `lab.visits`의 첫 방 포함 여부와 `lab.entered`에 대응하는 이름 보관 여부 |
| `on_area`, `on_entered` | `GenerateRoom`, `EnterRoom`, `IgnoreName` | 생성 앞에 온 이름과 두 번째 이름은 위치를 바꾸지 않는다. |
| 추적기를 버리고 `Tracker::new` 생성 | `ResetLocation` | 위치, 방문과 대기 중이던 이름을 잊는다. 다시 시작할 때 이전 방으로 돌아가지 않는다. |
| `copy_act`, 원본 갱신, `stale_copies`, `reset_act_if_matches` | `CheckCopy`, `BackupCopy`, `RemoveMetadata` | 반환값, 원본 사본과 백업의 존재, 저장된 `GuideCopies.files`에서의 삭제 여부 |
| 알림 생성 뒤 편집, 이동, 재확인, 백업 충돌, 상위 버전 메타데이터 | `CheckCopy`, `RetryCopy`, `BackupConflict`, `RollbackCopy` | 사본 변경 시 작업을 취소하고 새 해시로만 재시도한다. 기존 백업과 실패 시 메타데이터는 바이트로도 대조한다. |
| 네 방의 `Tracker::start`, `on_area`, `on_entered`, `place` | `StartTrial`, `LostRoom`, `FindRoom`, `PlaceRoom`, `Backtrack`, `EnterPlaza` | 시작 시험의 출구, 현재 방과 방문 여부 네 개, 이름과 수동 지정 성공 여부. 방 번호는 모델에서 1부터 센다. |
| `keep_copy` 후 `stale_copies` 재실행 | `KeepCopy` | 성공 여부, 재알림, 백업 유무, 메타데이터 보존. 사용자 수정과 패치 정보도 확인한다. 원본이 없으면 먼저 돌려놓은 뒤 재확인한다. |
| `Requests::begin`, `cancel_pending`, `finish` | `StartPrice`, `CancelPrice`, `PriceReply` | 같은 리그를 다시 요청한 뒤 두 응답의 순서를 바꾼다. 수락 여부와 대기 요청 유무를 관찰한다. 앱의 실제 알림 렌더링은 모델에서만 다룬다. |
| 두 막에 걸친 `copy_act`, `load_guide`, `reset_act`, 메타데이터 재확인 | `InspectBroken`, `ReviewBroken`, `ResetAct`, `RecheckBatch`, `DismissBroken` | 오류 사본, 사용자 사본, 메타데이터와 백업에 남은 막, 복원 결과와 재검사 성공 여부 |
| 없는 폴더와 일반 파일을 폴더로 지정한 `resolve_all` | `ScanGuide` | `copy.scan`별 `continue`와 `ReadBlocked`, 오류 경로 |

로그 공백 시나리오는 방 하나를 사용한다. 시험 구간에서는 같은 이름의 두 방과 다른 두 시험을 쓴다. 늦게 시작한 추적기의 입력인 지역과 이름만 환경 단계로 먼저 재생한다. 앱의 로그 경로 변경과 실제 창 동작은 실행하지 않는다. `tpl`과 가져오기 큐, 알림 UI는 전체 모델에서 검사한다.

파일은 새 임시 폴더에 만든다. `ResetCopy` 한 호출에서 잠금 안의 해시 검사와 백업 이동은 외부에서 분리 관측할 수 없어 해당 순서만 환경 전이로 허용한다. `copy.backup`은 이번 호출이 만든 백업을 가리킨다. 충돌 시에는 기존 백업이 남는다. 읽기 실패는 사본을 다른 경로로 옮긴 경우다. 메타데이터 저장 거부 후 복원 성공을 실행한다. 복원 자체 실패와 복원 뒤 백업 삭제 실패는 모델에서만 검사한다.

두 막 복원에는 미니 데이터팩과 유효한 1·2막의 임시 사본을 쓴다. 첫 막을 보관한 뒤 둘째 막의 백업이 이미 있으면 작업을 닫거나 다른 시각표로 재시도한다. 각 성공한 백업의 내용은 원래 사본과 바이트 단위로 비교한다. 기존 백업 충돌 때는 선점 파일도 확인한다. `repair_latent`는 기본 1막을 다시 읽어야 드러나는 ID 중복, `repair_refused`는 두 사용자 사본끼리 충돌하는 경우다. 알림 선택과 닫기는 외부 입력이며 코어의 진단과 파일 결과만 관측한다.
