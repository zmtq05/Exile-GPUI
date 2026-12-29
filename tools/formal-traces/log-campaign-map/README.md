# 로그와 시간 기록의 관측 범위

`Choose`는 각 시나리오의 초기 경로를 선택한다. 입력은 합성한 로그와 고정된 시각뿐이다.

| Rust 호출과 관측값 | LogCampaignMap 액션과 상태 |
| --- | --- |
| `scan_startup`의 취소, EOF, 재시도 후 패치 읽기 | `ScanStartup`의 `reader.scan`. 완성된 패치 줄 하나가 있는 한 블록이다. |
| `TailState::on_bytes`의 초과 건수와 출력 길이 | `TailAppend`, `TailNewline`의 `reader.oversized`, `reader.emitted`. 65,536바이트와 초과한 두 바이트를 구분한다. |
| 파일 교체 뒤 `next_offset`, 줄 수와 `parse_line` 결과 | `ReadPrefix`, `ResetTail`, `ReadDelimiter`의 `reader.partial`, `reader.chunk`. 로그 세대는 플랫폼 소유여서 실행하지 않는다. |
| `CampaignTimer`의 시작, 완료, 누적 초, 분할 수 | `StartCampaign`, `CoreElapse`, `CampaignArea`의 `campaign.timer`, `coreSeconds`. PoE2 2막부터 6막까지 각 분할을 Rust에서 확인하고 마지막 막 진입을 한 전이로 묶는다. |
| `parse_line`을 거친 `MapTracker::on_log`와 `snapshot` | `Generate`, `EnterName`, `ConnectLogin`, `DieInMap`의 `map.run`, 지역 ID, `location`, `nameFrom`, `csv`. 시드는 입력이고 새 판인지는 관측한 세대 번호로 판정한다. |
| `sample`, `on_log_paused` | `SampleMap`, `PauseMap`. 최근 입력이 있는 1초 간격에서 전경 이탈·복귀와 일시정지 뒤의 변화 여부, 누적 초, 지역 활성 상태를 비교한다. |
| `finish_active` | `EndTracking`. 로그 종료로 마감한 뒤 같은 지역과 시드를 새 판으로 열 수 있다. |
| `parse_line`, `on_log`, `finish_active_generation` | `CacheVisit`, `CacheFinish`. 같은 지역의 시드 1~65를 차례로 열어 수동 종료한다. 입장 시 변화 여부, 현재 판의 세대·지역·레벨 및 완료 건수를 비교한다. |
| `finish_active_generation`, `take_run_changes` | `FinishRequest`, `FinishMap`, `FlushCsv`. 지난 판과 중복 요청은 거부한다. 마지막에 한 번만 비우므로 그 전의 완료 건수는 대기 행 수와 같다. |

`seed_cache_fifo`는 63개와 64개를 끝낸 뒤 첫 시드를 다른 레벨로 다시 조회한다. 차단한 조회는 순서를 바꾸지 않아야 한다. 65개를 끝낸 뒤 2~65는 모두 차단되고 1은 다시 열린다. `same_seed_other_area`는 같은 시드라도 지역이 다르면 입장할 수 있는지 확인한다. 캐시 내부는 공개 API로 읽을 수 없어 실제 재입장 결과로 검사한다.

`name_after_login`, `name_after_third_map`, `seedless_reentry`는 [감사에서 재현한 한계](AUDIT.md)도 실행한다. 이름의 발신 세대는 테스트가 기록한 메타데이터다. 게임이 해당 정보를 제공하지 않는다.

앱의 로그인 사본, 명령 큐, 마감 재생은 원본 모델에서 검사한다. 이 리플레이는 파일 저장이나 게임의 실제 이름 전송 순서를 입증하지 않는다.
