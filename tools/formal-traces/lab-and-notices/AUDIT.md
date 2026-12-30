# 미궁과 알림 코드 대조

`2150aa53`에서 지정한 18개 경로와 시세 요청의 코어 구현을 읽었다. [Rust 리플레이](README.md)는 실제 방 추적, 가이드 파일과 시세 요청의 결과를 비교한다. 클립보드, 창, 워커 순서는 정적 대조 범위다.

| 소스 | 구현과 검증 범위 |
| --- | --- |
| `app/app/lab_import` | `watch`의 복귀 시 마지막 읽기와 재시도 4회, 승인 후 `lock_for_import`의 토큰 확인을 대조했다. 잠금 뒤 취소는 이미 승인한 쓰기를 막지 못한다. `publish`는 PNG를 마지막에 옮긴다. `FailPublish`는 원복 성공까지, `RecoverPair`는 그림 교체 전 중단 후 `read_snapshot`이 이전 나침반을 복원하거나 추적 자료를 숨기는 경우를 검사한다. |
| `app/app/coordinator/lab`, `app/ui/lab` | `import_update`의 `SaveFailed`는 토큰과 캐시를 버린다. `Snapshot::pending`은 방 표시를 숨기고 `sync`는 버전과 UTC 날짜를 비교한다. 모델은 날짜가 고정된 성공 갱신과 경합 없는 재로드를 다룬다. |
| `app/app/coordinator/settings_apply`, `app/app/coordinator/tray`, `app/app/coordinator/attachment`, `app/session/guide` | `apply_log_path`의 동일 경로는 그대로 둔다. 경로 변경이나 `sync_log_pause`의 재개는 `reset_location`을 호출한다. `start_log_reader`의 로그 상태와 `area_for_layout`이 새 지역을 기다리는 조건을 대조했다. 진행 중인 가져오기에서 연결을 끊으면 자료도 비운다. |
| `core/lab` | `Tracker::on_entered`는 이름을 한 번만 소비한다. 위치를 잃은 뒤 마지막 시험에서 다음 시험 전까지 도달 가능한 미방문 후보가 하나일 때 복원한다. `place`는 이름이 맞는 방만 허용하고 이전 선택을 해제한다. 네 방 그래프에서 후보 0·1·2개, 같은 시드로 재진입, 광장 초기화를 검사했다. |
| `app/ui/toast`, `app/app/coordinator/menu/mod`, `app/app/coordinator/mod` | `notice_choice`가 전경과 세대를 확인한 후 `choose`는 막별 선택을 숨긴다. `reconcile_copies`는 진행 중인 선택을 재검사로 풀지 않는다. 가이드를 꺼도 완료 결과를 처리하며 다시 켜면 재검사한다. 무제한 채널의 수신자가 살아 있는 경우를 가정한다. |
| `app/app/pumps`, `core/guide/sources` | `copy_notice_pump`는 실패도 완료로 보낸다. `reset_act_if_matches`는 잠금 안에서 다시 확인하고 복구 시 덮어쓰지 않는다. `keep_copy`는 팩 원본 해시만 바꾼다. `resolve_all`에서 폴더·항목 탐색의 `NotFound`와 다른 오류를 구분한다. |
| `app/app/coordinator/prices`, `core/stash_ninja/view` | `cancel_unused_prices`는 모든 소비자가 꺼질 때 요청과 진행 알림을 지운다. `Requests::finish`가 취소한 요청을 거부하고 `handle_fetched_prices`는 현재 탭 실패만 알린다. 실제 새 시세가 온 때만 이전 오류를 지운다. 한 묶음의 두 요청과 늦은 응답을 검사한다. 자동 리그 검색과 여러 묶음의 동시 만료는 제외한다. |
| `app/watch`, `app/ui/settings_window/persistence`, `app/app/coordinator/menu/search`, `app/omni/search` | `Debounce`의 마지막 변경 후 300ms, `write_search_strings`의 저장 성공 시각, `reload_search`의 오류 후 동일 내용 복구, `TemplateStore`의 잠금 순서와 `TemplateRevision::apply`를 대조했다. 검색 실패 때 템플릿을 읽지 않는다. |

## 활성 조건과 남은 범위

`ResultProgress`는 `Next`가 계속 가능하면 상태가 진행한다는 약한 공정성 아래 저장·사본·시세·검색·템플릿의 결과 처리가 끝나는지 검사한다. 클립보드 복사나 사용자 승인은 기다릴 수 있다. 일반 알림 키의 중복 검사와 가이드 켜기·끄기는 별도 초기 상태다. 1차 감사에서는 열 개의 시작 상태에서 27,962개의 서로 다른 상태를 확인했다. 두 막 복원을 추가한 뒤에는 27,992개다.

- 복구 실패 시 새 추적 자료 노출, 실패 후 캐시 유지, 모호한 위치의 첫 후보 자동 선택, 이름 불일치 수동 지정, 꺼진 가이드 선택지 표시, 원본 없는 사본 유지 성공 처리를 각각 주입해 반례를 확인했다.
- 취소한 시세 응답 수락, 숨은 창의 새 오류 생성, 취소 뒤 진행 알림 유지도 검출했다. `CompleteCopy`를 제거하면 선택 직후 네 번째 상태부터 정지한다.
- `SearchSaved`를 나중에 처리하면 저장보다 늦게 읽은 외부 변경도 저장한 값으로 덮을 수 있다. 이는 `menu/mod`의 현재 전달 순서를 반영한다. 최신 파일 내용과의 최종 일치는 보장하지 않는다. 동시 외부 편집, 여러 감시 세대, 임의 시점에 반복되는 전원 차단은 범위 밖이다.

## 2차 대조에서 확인한 복원 중단과 재시도

[복원 요청](../../../crates/app/src/app/pumps.rs#L197)은 [가이드를 다시 읽고](../../../crates/core/src/guide/sources.rs#L108) [사용자 사본의 오류](../../../crates/app/src/app/pumps.rs#L164)를 막 번호순으로 모은다. 두 사용자 사본이 서로 충돌하면 한쪽을 임의로 고르지 않는다. 첫 막을 백업한 다음 둘째 막에서 실패하면 이미 옮긴 막은 백업에 남는다. [알림 닫기](../../../crates/app/src/app/coordinator/menu/mod.rs#L869)는 파일을 바꾸지 않는다. 다시 누르면 그사이에 사용자가 고친 사본도 대상에서 빠진다.

[막 하나를 되돌리는 함수](../../../crates/core/src/guide/sources.rs#L288)는 백업 경로 충돌 시 사본과 메타데이터를 유지한다. 성공한 뒤에도 [다시 로드](../../../crates/app/src/app/pumps.rs#L257)해야 오류가 끝났는지 알 수 있다. 두 막의 작업이 계속 가능하면 성공하거나 다시 선택할 수 있는 상태가 된다는 조건을 검사했다. 사용자의 추가 요청은 강제하지 않는다. 다른 막 기록을 삭제하거나 높은 막 번호를 먼저 고르거나 마지막 재검사를 차단하면 각각 별도 규칙이 실패한다.

`BatchStep`이 재검사를 정의해도 `Next`가 `recheck`에서 정지하면 복원을 끝낼 수 없다. 내부 동작에만 공정성을 둔 경우에는 이 정지를 놓쳤다. `BatchReturns`는 `Next`에서 복원과 재검사 단계가 계속 가능할 때 진행을 가정한다. 재검사 호출을 막은 사본에서 TLC가 다섯 번째 단계에서 정지를 보고했다.
