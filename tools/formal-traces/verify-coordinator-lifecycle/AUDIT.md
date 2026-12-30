# 연결 수명과 자동 종료 코드 대조

`2150aa53`에서 종료 여부를 결정하는 호출과 보정·오버레이의 인계 순서를 정적으로 확인했다. `quit`은 자동 종료 경로만 표시한다.

| 소스 | 구현 경계와 모델 |
| --- | --- |
| `app/app/coordinator/lifecycle` | `run`은 연결 확인과 입력 처리 후 `should_quit`을 부른다. `auto_close_blocked`는 설정 저장소의 차단 상태도 읽는다. `AllBlockersCount`로 설정 창과 저장 상태를 분리하고 `DisabledTick`에 0분 샘플을 추가했다. `AutoCloseTick`은 조기 검사와 만료 시 최종 검사를 구분한다. |
| `app/app/pumps`, `app/app/coordinator/attachment`, `app/app/coordinator/settings_apply` | `hook_pump`는 중지 요청 없는 종료만 표시한다. `poll_attachment`의 `record_hook_exit`와 예산 소진은 `HookReconnectBlocked`에 대응한다. `apply_saved_settings`가 실행 파일 목록이나 단축키 충돌 해소 때문에 호출하는 `detach_game`에서도 대기 요청과 슬롯 선택을 정리한다. |
| `app/app/coordinator/menu/mod`, `app/app/coordinator/tray` | 게임 변경은 메뉴 대기열을 거쳐 `restart_for_game_switch`로 전달된다. `GameSwitchRestartFailed`는 재시작이 허용된 이후의 실패를 다룬다. 트레이 토글은 전경이면 즉시 열고 이미 대기 중이면 취소한다. |
| `app/app/settings_door`, `app/app/coordinator/calibration` | `finish_close`와 `SettingsCalibration::window`는 창 ID를 확인한다. 교체 창이나 저장 작업에 복원·시험 결과를 넘길 수 없다. `take_settings_for_activation`이 비활성 표시를 택하는 경우도 복원 대상에 포함된다. |
| `app/app/coordinator/menu/calibration`, `app/app/slots` | `request_settings_calibration`과 `begin_calibration`이 두 번 확인하는 슬롯 조건을 모두 넣었다. `guide_select_allowed`는 활성 보정 중 열기를 막는다. `handle_calibration_test`는 전경이나 캡처 문맥이 무효하면 결과를 보내지 않는다. `EndHandoff`에서 복원과 결과를 분리했다. |
| `app/app/coordinator/overlays`, `app/app/coordinator/menu/overlay_inputs`, `app/app/coordinator/panels` | `handle_foreground_gained`는 세대와 전경을 확인한다. `take_queued`는 창 열기 전에 대기를 지운다. `ConsumeOverlayOpen`은 열기 실패도 허용하며 `QueuedOpenConsumed`가 성공·실패 양쪽 경로를 요구한다. |
| `app/app/coordinator/hold_view`, `app/app/coordinator/qol`, `app/app/coordinator/map_tracker` | 길게 누른 알람은 전경을 잃으면 대기 요청을 취소한다. `sync_alarm_foreground`와 `sync_pending_map_tracker_open`이 소비하는 공통 대기 상태를 추적한다. 창별 동시 열기와 키 소유는 제외한다. |

종료 정책은 `app/ui/settings_window/exit`, `app/ui/settings_window/persistence`의 `blocks_exit` 호출과 `app/ui/notepad`에서도 확인했다. 슬롯 가져오기·저장 실패, 설정·검색·메모·알람의 저장 대기나 실패는 마지막 원인이 사라질 때까지 `unsettled`로 묶는다. 설정 창을 닫아도 그 비트는 남는다. 빠른 메모 입력만으로 자동 종료를 막지는 않는다.

## 활성 속성과 반례

- `TimerProgress`는 한 번 연결한 뒤 연결과 프로세스가 사라지고, 차단 원인이나 0분 설정이 새로 생기지 않으며, 타이머와 검사 간격 전이가 계속 처리되면 결국 종료되는지 검사한다. 만료 시 종료를 없애자 여섯 번째와 일곱 번째 상태에서 프로세스 검사만 반복했다.
- `HandoffProgress`는 기한이 있거나 취소된 보정의 복원 확인이 약하게 공정하게 실행되는 경우를 다룬다. 편집 창을 계속 쓰는 사용자를 강제로 종료하지 않는다. 연결 해제 후 `restore`의 정리만 빼면 여덟 번째 상태부터 정지한다.
- 설정 창을 닫으면서 미완료 저장까지 지우면 `AllBlockersCount`, 최초 슬롯 검사를 제거하면 `CheckSlotsAtRequest`, 복원과 시험 전송을 각각 생략하면 `RestorationMatchesOrigin`과 `ValidTestCanPublish`가 실패한다.

전체 설정에서 서로 다른 상태 10,019개를 탐색했다. 3초 검사 간격과 분 단위 시간은 경과 여부로 표현한다. 네이티브 전경 전환, HDR과 캡처 결과 원문, 실제 프로세스 실행은 검증 범위 밖이다.

## 2차 감사에서 확인한 재시작 횟수

[훅 펌프](../../../crates/app/src/app/pumps.rs#L540)는 입력 채널이 닫혀도 핸들이 남아 있고 중지 요청이 없을 때만 `exited_at`을 기록한다. [연결 확인](../../../crates/app/src/app/coordinator/attachment.rs#L311)은 현재 연결의 보고를 꺼내 그 시각으로 판정한 뒤 연결을 정리한다. 설치 도중 게임이 끝나면 임시 핸들을 멈춘다. 설치가 실패한 채 연결되면 훅 피드백도 없다. [설정 반영](../../../crates/app/src/app/coordinator/settings_apply.rs#L56)으로 먼저 연결이 끊어져도 다음 연결에 종료 보고가 전달되지 않는다.

[허용 여부](../../../crates/app/src/app/coordinator/attachment.rs#L153)는 직전 300초 미만에 기록된 횟수로, [저장](../../../crates/app/src/app/coordinator/attachment.rs#L247)은 최대 세 시각의 순서로 결정한다. `HookWindowPolicy`는 순서가 보장된 기록의 첫 시각만으로 경계를 다시 검사한다. 0·10·20초 기록이 있으면 299초의 종료는 차단하며 300초의 종료는 허용한다. 허용 시 10·20·300초를 남긴다. 한 번 차단한 뒤에는 추가 연결을 시도하지 않는다. 프로세스는 계속 확인한다.

별도 사본에서 판정에 처리 시각 사용, 300초 포함, 한 번 덜 허용, 잘못된 항목 밀어내기, 의도한 연결 해제 때 기록 초기화는 모두 전이 속성을 위반했다. 정상 훅을 설치하는 전이와 보고를 즉시 수신하는 전이를 각각 제거해도 이전에는 나머지 경로만 검사하고 통과했다. `HookState`는 이제 시작 단계에서 정상 설치, 훅 없는 연결, 설치 중 게임 종료가 모두 가능하고 보고 직후와 한 초 뒤의 수신도 가능한지 요구한다. 세 설치 분기 중 하나를 빼거나 훅 없는 연결의 종료 보고를 허용하면 실패한다. 보고를 가져간 다음 기록 단계만 막으면 `HookProgress`가 무한 대기를 검출했다.

시간 후보 일곱 개와 한 번에 0초 또는 1초의 처리 지연을 쓴다. 실제 타이머 해상도와 3초 검색 주기는 재현하지 않는다. 같은 회차에서 재연결하는 경우에도 정리와 새 게임 탐색을 별도 전이로 관찰한다. 보정과 설정 저장의 다른 조합은 기존 경로에서 계속 검사한다.
