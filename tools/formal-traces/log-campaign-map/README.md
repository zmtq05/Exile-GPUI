# 로그와 시간 기록의 관측 범위

`Choose`는 각 시나리오의 초기 경로를 선택한다. 입력은 합성한 로그와 고정된 시각뿐이다.

| Rust 호출과 관측값 | LogCampaignMap 액션과 상태 |
| --- | --- |
| `scan_startup`의 취소, EOF, 재시도 후 패치 읽기 | `ScanStartup`의 `reader.scan`. 완성된 패치 줄 하나가 있는 한 블록이다. |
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

[맵 시나리오](../../../crates/core/tests/formal_traces/log_campaign_map.rs)의 로그를 CRLF로 이어 붙인다. [줄 분리 검사](../../../crates/core/tests/formal_traces/log_campaign_map/stream.rs)는 전체 입력, 1바이트씩 나눈 입력, 모든 위치에서 두 조각으로 나눈 입력의 파싱 결과를 비교한다. 테스트가 지정한 종류와 필드에 맞는 이벤트가 순서대로 하나씩 나와야 한다. 수동 종료는 로그 줄과 별도로 삽입한다.

`EnterName`의 인수는 테스트가 가정한 발신 세대다. 실제 이벤트에는 이름만 있다. 관측값은 `on_log`의 반환값과 현재 판의 스냅샷이다. 스냅샷에서 이름이 아직 지역 ID면 0, 합성 이름인 절벽·점술·해변이면 각각 1·2·3으로 기록한다. 이름 대기가 없을 때도 알림을 전달하고, 모델 상태가 유지되는지 검사한다.

`DiagnosticWitnesses`는 [세 진단 규칙](AUDIT.md)의 위반이 지정된 시나리오에서 재현되는지 대조한다. `name_after_town`과 `name_after_login`은 이탈 원인을 분리한다. `name_after_third_map`은 세 세대의 순서를, `seedless_reentry`와 `malformed_seed_reentry`는 시드 누락과 파싱 실패를 구별한다. 지정한 사례가 사라지거나 대조군까지 위반하면 재생이 실패한다.

앱의 로그인 사본, 명령 큐, 마감 재생은 원본 모델에서 검사한다. 이 리플레이는 파일 저장이나 게임의 실제 이름 전송 순서를 입증하지 않는다.
