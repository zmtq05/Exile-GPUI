# 로그와 시간 기록의 관측 범위

아래 Rust 시나리오는 합성한 로그와 고정된 시각을 사용한다. `Choose`는 각 시나리오의 초기 경로를 선택한다. 실제 로그에서 세 반례의 조건을 조사하려면 [로컬 분석 명령](LOCAL.md)으로 익명 JSON을 만든 뒤 [TLC에서 후보 구간별로 발신 세대와 종료 시점](REPLAY.md)을 바꿔 비교한다.

| Rust 호출과 관측값 | LogCampaignMap 액션과 상태 |
| --- | --- |
| `scan_startup`의 취소, EOF, 재시도 후 패치 읽기 | `ScanStartup`의 `reader.scan`. 완성된 패치 줄 하나가 있는 한 블록이다. |
| 두 블록에 걸친 `scan_startup`의 읽기 위치·양, 취소 확인 횟수, 반환값, 후속 줄의 로그인 인식 | `ReadSuffix`, `ReadFragment`, `FinishBlocks`, `ResumeSuffix`, `RevisitSource`. 블록 사이 취소, 부분 읽기 뒤 EOF·오류에서 다시 시작한다. 정상 읽기 뒤 파일 교체·축소 때는 이전 꼬리를 버린다. 27바이트를 읽고 처음 파일의 식별자로 `next_offset`을 다시 호출하면 교체 뒤에는 0, 축소 뒤에는 27, 같은 파일에 이어 썼을 때는 65,579가 나온다. |
| `TailState::on_bytes`의 초과 건수와 출력 길이 | `TailAppend`, `TailNewline`의 `reader.oversized`, `reader.emitted`. 65,536바이트와 초과한 두 바이트를 구분한다. |
| 파일 교체 뒤 `next_offset`, 줄 수와 `parse_line` 결과 | `ReadPrefix`, `ResetTail`, `ReadDelimiter`의 `reader.partial`, `reader.chunk`. 로그 세대는 플랫폼 소유여서 실행하지 않는다. |
| `CampaignTimer`의 시작, 완료, 누적 초, 분할 수 | `StartCampaign`, `CoreElapse`, `CampaignArea`의 `campaign.timer`, `coreSeconds`. PoE2 2막부터 6막까지 각 분할을 Rust에서 확인하고 마지막 막 진입을 한 전이로 묶는다. |
| `TailState::on_bytes`, `parse_line`, `MapTracker::on_log`, `snapshot` | `Generate`, `LeaveMap`, `EnterName`, `ConnectLogin`, `DieInMap`의 `map.run`, 지역 ID, `location`, `nameFrom`, `csv`. 생성 줄에서 읽은 시드 유무, 진입 알림으로 이름이 바뀌었는지와 바뀐 이름을 구분한다. |
| `sample`, `on_log_paused` | `SampleMap`, `PauseMap`. 최근 입력이 있는 1초 간격에서 전경 이탈·복귀와 일시정지 뒤의 변화 여부, 누적 초, 지역 활성 상태를 비교한다. |
| `finish_active` | `EndTracking`. 로그 종료로 마감한 뒤 같은 지역과 시드를 새 판으로 열 수 있다. |
| `parse_line`, `on_log`, `finish_active_generation` | `CacheVisit`, `CacheFinish`. 같은 지역의 시드 1~65를 차례로 열어 수동 종료한다. 입장 시 변화 여부, 현재 판의 세대·지역·레벨 및 완료 건수를 비교한다. |
| `finish_active_generation`, `take_run_changes` | `FinishRequest`, `FinishMap`, `FlushCsv`. 지난 판과 중복 요청은 거부한다. 마지막에 한 번만 비우므로 그 전의 완료 건수는 대기 행 수와 같다. |

`seed_cache_fifo`는 63개와 64개를 끝낸 뒤 첫 시드를 다른 레벨로 다시 조회한다. 차단한 조회는 순서를 바꾸지 않아야 한다. 65개를 끝낸 뒤 2~65는 모두 차단되고 1은 다시 열린다. `same_seed_other_area`는 같은 시드라도 지역이 다르면 입장할 수 있는지 확인한다. 캐시 내부는 공개 API로 읽을 수 없어 실제 재입장 결과로 검사한다.

## 반례 재생

[맵 시나리오](../../../crates/core/tests/formal_traces/log_campaign_map.rs)의 로그를 CRLF로 이어 붙인다. [줄 분리 검사](../../../crates/core/tests/formal_traces/log_campaign_map/stream.rs)는 전체 입력, 1바이트씩 나눈 입력, 모든 위치에서 두 조각으로 나눈 입력의 파싱 결과를 비교한다. 테스트가 지정한 종류와 필드에 맞는 이벤트가 순서대로 하나씩 나와야 한다. 이 비교를 마친 뒤 새 `TailState`로 한 줄씩 읽어 바로 맵에 반영한다. 수동 종료는 화면에 제공하는 스냅샷에서 판 번호를 꺼내 다음 줄을 읽기 전에 실행한다.

`EnterName`의 인수는 테스트가 가정한 발신 세대다. 실제 이벤트에는 이름만 있다. 관측값은 `on_log`의 반환값과 현재 판의 스냅샷이다. 스냅샷에서 이름이 아직 지역 ID면 0, 합성 이름인 절벽·점술·해변이면 각각 1·2·3으로 기록한다. 이름 대기가 없을 때도 알림을 전달하고, 모델 상태가 유지되는지 검사한다.

`DiagnosticWitnesses`는 [세 진단 규칙](AUDIT.md)의 위반이 지정된 시나리오에서 재현되는지 대조한다. `name_after_town`과 `name_after_login`은 이탈 원인을 분리한다. `name_after_third_map`은 세 세대의 순서를, `seedless_reentry`와 `malformed_seed_reentry`는 시드 누락과 파싱 실패를 구별한다. 지정한 사례가 사라지거나 대조군까지 위반하면 재생이 실패한다.

## 이벤트 전달 순서

[검증 스펙](LogCampaignMapTrace.tla)은 반례 5개와 대조군 11개에서 각 입력의 **위치**를 큐에 넣는다. 같은 지역·레벨의 생성 줄이 반복돼도 두 위치를 구분한다. 나머지 시나리오는 기존 방식으로 코어 전이를 바로 재생한다.

1. `Enqueue`는 읽을 줄을 리더 채널에 넣고 펌프가 맨 앞을 메뉴로 넘기는 시점을 독립적으로 선택한다. 앱이 보낸 수동 종료 명령이 메뉴에 들어가는 위치는 각 Rust 시나리오에서 정한다. `seedless_reentry`는 두 생성 사이, `seedless_before_finish`는 두 생성 뒤다. 어느 쪽이든 리더는 다음 줄을 미리 읽을 수 있다.
2. `StageCommands`는 `Inbox::wait`가 한 건을 받거나, `retain_commands`가 검사 시작 시점의 명령을 순서대로 남기는 경우다. `Consume`은 이미 받은 입력이 있으면 그 앞을, 없으면 메뉴의 앞을 꺼내 원본 액션과 대조한다.
3. `DeliveryOrder`는 매 단계에서 이미 받은 명령과 메뉴를 이은 순서, 리더 채널과 읽기 전 줄을 이은 순서가 각각 원본 입력의 해당 구간과 일치하는지 검사한다. `FinishTargetsOpenRun`은 대기 중인 수동 종료가 열린 판을 가리키는지 확인한다. `DeliveryCompletes`는 약한 공정성 아래에서 이 경로가 끝까지 재생되는지 검사한다.
4. `WrongNameRequiresLateInput`은 대기 세대를 참조하지 않고 이름 알림 앞의 생성 줄을 센다. 다른 판의 이름을 사용했다면 알림 앞에 이미 다음 판의 생성 줄이 있어야 한다. `ReopenRequiresFinishBetweenLines`는 시드 없는 두 방문을 대조해 중간에 수동 종료가 있을 때만 재개방 표시가 생기는지 확인한다.

검사 범위는 추적 중인 한 연결에서 허용된 입력 최대 6건이다. 리더 채널 한도는 1,024건이므로 이 실험에서 꽉 차지 않는다. 활성 창의 유효한 클릭을 가정하고, 관련 없는 명령과 처리 시간을 생략했다. `LeaveMap`에서 원본 모델이 가정하는 리그 알림은 비교 대상에서 뺐다. 완료 건수는 테스트가 마지막에 `take_run_changes`로 비울 때까지 누적한다. 앱은 더 일찍 저장 큐로 보낼 수 있다. 원본 모델은 별도로 일시정지와 마감 재생을 확인한다. Windows 스레드와 GPUI를 실행하지 않았으며, 파일 교체나 누락까지 포함해 실제 게임이 내보낸 사건의 출처를 판정할 수는 없다.

Java 21에서 로그 리플레이의 37개 시나리오, 434개 사건, 관측값 1,734개를 대조했다. 서로 다른 상태는 2,422개였다. 리더·메뉴 역순, 리더에서 한 건 유실, 이전 명령 앞에 새 명령 배치, 판을 열기 전 종료 전송, 지연 알림 판정 오류, 수동 종료 순서 반전의 일곱 변이를 각각 검출했다. 이미 받은 입력을 메뉴 앞에 되돌리는 동작을 허용하면 순서는 유지되지만 `DeliveryCompletes`가 무한 반복을 잡아낸다.
