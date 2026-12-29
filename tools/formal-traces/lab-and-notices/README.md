# 방 추적과 가이드 사본

| Rust 실행 | 모델 전이 | 관측값 |
| --- | --- | --- |
| `Compass::parse` 후 `Tracker::start` | `RebuildTracker` | `lab.current`, `lab.visits`의 첫 방 포함 여부와 `lab.entered`에 대응하는 이름 보관 여부 |
| `on_area`, `on_entered` | `GenerateRoom`, `EnterRoom`, `IgnoreName` | 생성 앞에 온 이름과 두 번째 이름은 위치를 바꾸지 않는다. |
| 추적기를 버리고 `Tracker::new` 생성 | `ResetLocation` | 위치, 방문과 대기 중이던 이름을 잊는다. 다시 시작할 때 이전 방으로 돌아가지 않는다. |
| `copy_act`, 원본 갱신, `stale_copies`, `reset_act_if_matches` | `CheckCopy`, `BackupCopy`, `RemoveMetadata` | 반환값, 원본 사본과 백업의 존재, 저장된 `GuideCopies.files`에서의 삭제 여부 |
| 알림 생성 뒤 편집, 이동, 재확인, 백업 충돌, 상위 버전 메타데이터 | `CheckCopy`, `RetryCopy`, `BackupConflict`, `RollbackCopy` | 사본 변경 시 작업을 취소하고 새 해시로만 재시도한다. 기존 백업과 실패 시 메타데이터는 바이트로도 대조한다. |
| 없는 폴더와 일반 파일을 폴더로 지정한 `resolve_all` | `ScanGuide` | `copy.scan`별 `continue`와 `ReadBlocked`, 오류 경로 |

방 하나와 한국어 이름 하나를 사용한다. 늦게 시작한 추적기의 입력인 지역과 이름만 환경 단계로 먼저 재생한다. 앱의 로그 경로 변경과 실제 창 동작은 실행하지 않는다. `tpl`과 가져오기 큐, 알림 UI는 전체 모델에서 검사한다.

파일은 새 임시 폴더에 만든다. `ResetCopy` 한 호출에서 잠금 안의 해시 검사와 백업 이동은 외부에서 분리 관측할 수 없어 해당 순서만 환경 전이로 허용한다. `copy.backup`은 이번 호출이 만든 백업을 가리킨다. 충돌 시에는 기존 백업이 남는다. 읽기 실패는 사본을 다른 경로로 옮긴 경우다. 메타데이터 저장 거부 후 복원 성공을 실행한다. 복원 자체 실패와 복원 뒤 백업 삭제 실패는 모델에서만 검사한다.
