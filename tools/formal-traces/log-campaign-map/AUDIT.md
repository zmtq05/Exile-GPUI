# 로그와 시간 기록 코드 대조

Rust 기준은 `2150aa53`이다. [실행한 core 전이](README.md)와 플랫폼·앱의 정적 대조를 구분한다. 원본 모델은 서로 독립인 시나리오를 사용한다.

| 소스 | 확인한 동작과 판정 |
| --- | --- |
| `core/log/tail`, `platform/log_reader` | `next_offset`과 `seek_tail`은 교체·잘림·검사 지점 불일치에서 부분 줄을 버린다. `read_chunk`는 줄 첫 바이트의 세대를 보존한다. `dispatch_chunk`가 멈춤 또는 세대 불일치 때 전송하지 않는지 `DispatchHonorsGeneration`으로 확인한다. 전송 직후 경쟁은 제외한다. |
| `core/log/parse`, `core/map_tracker` | `parse_line`의 지역 시드 유무와 이름만 있는 알림을 구분한다. `finish_active_generation`은 현재 판과 다르거나 이미 끝났으면 거부한다. `FinishRequest`에서 이때 맵, 기록 수, 완료 시드 목록이 변하지 않아야 한다. 로그 종료 시 `finish_active`는 수동 종료와 달리 시드를 넣지 않는다. |
| `core/timer`, `app/session/campaign`, `app/app/coordinator/tray` | `CampaignClock::sample`은 이전 표본이 전경일 때만 시간을 더한다. `MapClockFollowsPreviousFocus`와 `MapSamplePrimesNextInterval`이 전경 이탈과 복귀를 나누어 검사한다. `toggle_log_pause`는 멈추기 직전 한 번 정산하고 `sync_log_pause`가 리더를 갱신한다. |
| `app/app/coordinator/attachment`, `app/app/coordinator/map_tracker` | `LogCutoff::stop`은 읽기 종료 전후로 두 번 `replay`한다. 각각의 처리에서 늦은 지역 줄도 세션에 적용하되 분할 전에 종료 시각을 사용한다. 5초에 닫고 7초에 지역 줄이 온 경우를 `LateAreaSplitsAtCutoff`에 추가했다. |
| `app/app/coordinator/menu/logs`, `app/app/pumps` | `handle_session_log`와 `apply_sampled_log_event`에서 지역과 접속 줄의 시계 표본이 세션 반영보다 먼저다. 다른 연결의 로그는 표본 없이 전달한다. `campaignSampled`는 입력 시각을 넘겼다는 뜻이며 실제 시간 가산과 구별한다. |
| `app/app/mod`, `app/app/coordinator/settings_apply` | `Inbox::retain_commands`는 시작 시점의 개수까지만 검사한다. 로그 경로 변경 시 펌프를 버리고 `discard_log`와 `suspend_for_new_log`를 호출한다. `InspectNext`와 `ConnectLogin`은 순서와 보류를 따로 다룬다. |
| `app/session/guide`, `app/session/follow`, `app/session/mod`, `app/session/edits` | `apply_log`에서 이름에 따라 `follow_character`가 사본을 확정하거나 되돌린다. 활성 슬롯 삭제 시 `begin_login`, 수동 편집 시 `confirm_login`이다. `owns_character`는 미확정 캐릭터의 파티 사망을 구분하지 못한다. |
| `app/app/coordinator/mod`, `app/app/coordinator/lifecycle` | 세션 관찰자와 종료 경로의 `enqueue_campaign_runs`는 `take_campaign_runs`로 보류가 풀린 행만 큐에 넘긴다. `FinishedRunHasOneOutcome`은 행의 귀속을 검사한다. 디스크 반영은 별도 저장 모델의 범위다. |

## 활성 속성과 반례

`DrainProgress`는 상태 변화가 가능한 작업이 계속 남으면 언젠가 한 단계 진행한다는 약한 공정성 아래에서 완료된 로그 청크, 명령 검사, 종료 처리, 고정된 시간 재생이 비워지는지 검사한다. 대기 중 겹칠 수 있는 멈춤 전환과 새 명령에는 상한이 있다. 파일이 새 데이터를 보낸다거나 이름이 반드시 도착한다고 가정하지 않는다.

전체 모델에서 서로 다른 상태 9,218개를 방문했다. 전송 시 멈춤을 무시하거나, 과거 세대로 현재 판을 끝내거나, 전경 여부를 현재 표본만으로 계산하거나, 마감 뒤 시각을 그대로 쓰는 네 가지 변이를 모두 검출했다. `DepartureStep`을 제거하면 세 번째 상태에서 정지한다.

`MAX_FINISHED_SEEDED_INSTANCES`는 64다. `FinishCacheInOrder`는 연속한 시드를 종료한 건수에서 마지막 64개를 계산해 저장된 순서와 대조한다. `FinishCacheAtCapacity`는 보관 중인 시드가 막히고 밀려난 시드와 다른 지역의 같은 시드는 새 판을 열 수 있는지 검사한다. 용량을 63으로 줄이거나 가장 최근 항목을 버리면 각각 64번째와 65번째 종료에서 실패한다. 조회한 키를 맨 뒤로 옮기거나 지역을 무시하거나 보관 중인 두 번째 시드를 허용해도 실패한다. 로그 종료 시 완료 시드 집합에 추가하면 `LogCloseKeepsCache`가 실패한다. 이 경계 검사는 한 지역에서 차례로 수동 종료한 뒤 재진입을 시도하는 순서에 한정한다.

이름의 발신 세대와 시드 없는 지역의 동일성은 입력으로 판별할 수 없다. 별도 설정에서 기존 진단 규칙 `NameOriginAfterTown`, `NameOriginAfterThirdGeneration`, `FinishedUnseededInstanceNeverReopens`의 반례를 재현했다. 세 경우에 대응하는 합성 로그도 Rust와 TLC에서 같은 결과를 보인다. 실제 게임에서 이 순서가 발생한다는 증거는 없다. 원래 활성화된 안전 규칙은 모두 유지한다.
