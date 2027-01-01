# 익명 JSON의 맵 반례 후보를 TLC로 재생하기

[분석기](LOCAL.md)가 만든 v1 JSON 한 파일을 쓴다. **로그에는 이름 알림의 발신 세대와 수동 종료 클릭이 없다.** 같은 구간을 다른 가정으로 재생해 [세 진단 규칙](../../../.agents/skills/log-campaign-map/SKILL.md#known-limitations)이 각각 언제 깨지는지 확인한다.

## 실행

저장소 루트에서 Python 3.11 이상과 Java 21을 사용한다. `TLA2TOOLS`에 로컬 JAR 경로를 지정한다. 지정하지 않으면 `target/formal-checks/tla2tools.jar`를 찾는다. JAR의 SHA-256은 [모델 검사에 쓰는 값](../../tlc/tla2tools.pin)과 일치해야 한다. 재생 중에는 다운로드하거나 Cargo를 실행하지 않는다. 원본 로그와 팩의 이름 표도 필요 없다.

세 규칙을 모두 포함한 [합성 JSON](synthetic-v1.json)으로 먼저 실행한다. 다른 보고서는 `report`에 그 경로를 지정한다.

```sh
report=tools/formal-traces/log-campaign-map/synthetic-v1.json
bash tools/formal-traces/run.sh --map-log "$report"
```

Windows PowerShell에서는 [분석 단계](LOCAL.md)에서 만든 `$out`을 쓴다. Rust에서 수동 종료를 가정한 결과까지 대조하려면 그때 만든 `$probe`를 대신 넣는다.

```powershell
python tools/formal-traces/log-campaign-map/replay_map_log.py $out
```

결과 JSON은 표준 출력으로만 보낸다. 입력 파일로 출력을 돌리지 않는다. 임시 폴더에서 TLC를 실행하고 끝나면 지운다. 결과에도 방문 순서와 반복 패턴이 남으므로 로컬에서 관리한다.

## 결과 읽기

- `order_match_count`는 입력 전체에서 찾은 후보 수다. `results[].candidate`는 `order_matches`에서 1부터 센 순번이다. `observed.events`는 구간의 주요 이벤트 번호다. 두 끝 사이의 **모든** 이벤트를 순서대로 소비한다. `length`는 양 끝을 포함한 개수다.
- `observed`에는 클릭을 넣지 않은 Rust 재생의 판 번호(`first_run`, `last_run`), 새 판 여부(`first_fresh`), 해당 맵 알림 번호(`notice_events`)와 표시 이름 변경 여부(`renamed`)가 있다. 같은 이름을 받아들이면 표시가 바뀌지 않을 수 있다.
- `hypotheses[].assumed.origin_runs`는 알림 순서대로 가정한 판 번호다. `origin_matches_pack`은 각 판의 팩 이름과 일치하면 `true`, 다르면 `false`, 비교할 이름이 없으면 `null`이다. 이름이 같거나 달라도 발신 세대를 확정하지 않고 모든 가지를 남긴다.
- `assumed.finish_after`는 해당 이벤트 `n` 직후에 현재 판의 유효한 종료 요청을 처리한다는 가정이다. `null`이면 종료하지 않는다. `n`은 원본 줄 번호나 시각과 다르다.
- `active_run`은 마지막 모델 상태에 남은 판 번호다. `model_name_from`은 모델이 채택한 이름의 가상 발신 세대다. 해당 값이 없으면 `null`이다. **`violated: true`는 이 가정에서 해당 `rule`이 깨졌다는 뜻이다.** 실제 클릭이나 게임 버그를 입증하지 않는다. `false`도 다른 규칙까지 보장하지 않는다.
- `tlc_trials`는 대기를 복원하고 끝까지 재생한 가정 수다. `isolated_trials`는 별도로 실행한 구간 단독 대조군 수다. `results: []`와 `tlc_trials: 0`이면 검사할 구간이 없어 TLC를 실행하지 않았다. 누락 가능성은 `oversized_lines`와 `trailing_partial`도 참고한다.

### 같은 입력에서 바꾸는 가정

A·B·C는 새 판, N은 이름 알림, U는 시드가 없는 맵 생성이다. 아래 판 번호는 구간에 맞춰 읽는다.

| 진단 규칙과 관측 순서 | TLC가 비교하는 가정과 결과 |
| --- | --- |
| `NameOriginAfterTown` · A → 마을 또는 로그인 → B → N | 이탈 직전에 A의 이름을 기다렸고 N의 발신을 A로 가정할 때만 위반한다. B에서 보냈다면 통과한다. 이탈이 여러 번이면 `departure`는 첫 이탈이다. 팩으로 구분한 마을 알림은 맵 알림에 넣지 않는다. |
| `NameOriginAfterThirdGeneration` · A → B → N₁ → C → N₂ | 원본 모델이 허용하는 서로 다른 발신 세대 (A, B), (A, C), (B, A), (B, C) 중 (A, B)만 이 규칙을 위반한다. N₁은 B의 표시 이름을 바꾸지 않았다. |
| `FinishedUnseededInstanceNeverReopens` · U₁ → … → U₂ | 같은 지역·레벨이고 두 시드가 모두 없다. 종료 없음, U₁ 직후, U₂ 직후를 대조한다. 두 생성 사이에 종료하면 새 판이 열린다. 실제로 같은 인스턴스인지는 알 수 없다. |

### 선행 이벤트를 포함한 판정 비교하기

[대기 복원 예제](synthetic-prefix-v1.json)의 첫 후보는 이벤트 3부터 시작한다. `--candidate`를 써도 러너는 JSON의 첫 이벤트부터 대기를 복원한다.

```sh
bash tools/formal-traces/run.sh --map-log tools/formal-traces/log-campaign-map/synthetic-prefix-v1.json --candidate 1
```

예제의 순서는 X 생성, Y 생성, A 생성, 로그인, B 생성, A와 이름이 같은 알림이다. X에서 시작된 대기를 Y와 A가 유지한다. 로그인에서 대기가 지워지고 B가 새로 대기한다.

- `restored.armed_at`은 대기를 처음 등록한 이벤트 번호다. `awaiting_before`와 `awaiting_after_first`는 후보의 첫 생성 직전과 직후에 어느 판의 이름을 기다렸는지 나타낸다. 이 예제에서는 세 값 모두 1이다. 대기가 없으면 해당 값은 `null`이다. `prior_notice_pending`은 첫 생성 직전 대기 유무다.
- `restored`는 JSON에 남은 순서와 [코어의 대기 규칙](../../../crates/core/src/map_tracker.rs#L1181)으로 계산한다. 알림이 어느 판에서 왔는지는 계속 `assumed.origin_runs`에서 가정한다.
- 두 이름 규칙에서 `violated`는 복원한 결과, `isolated_violated`는 같은 후보를 대기 없이 시작한 결과다. `verdict_changed`는 두 판정이 다를 때만 참이다. 이미 대기가 비어 있으면 같은 TLC 결과를 함께 쓴다.

| 알림 발신 가정 | 복원한 판정 | 단독 판정 | 판정 변화 |
| --- | --- | --- | --- |
| A, 3번 판 | 통과 | 위반 | 있음 |
| B, 4번 판 | 통과 | 통과 | 없음 |

로그인 직전까지 X의 대기가 남았으므로 A의 대기가 지워졌다는 조건은 성립하지 않는다. A에서 보낸 알림이라고 가정하면 B는 여전히 A의 이름을 채택한다. 따라서 진단 통과만으로 이름이 올바르다고 결론 내릴 수 없다.

예제의 2번 후보에서는 A를 생성하기 전에 알림이 와서 이름을 바꾸지 않고 대기를 소비한다. 3번 후보는 로그인으로 대기를 지운 뒤 시작한다. 두 후보 모두 복원한 판정과 단독 판정이 같다.

### 종료 위치를 더 비교하기

[세 규칙을 담은 예제](synthetic-v1.json)는 이벤트 23건, 후보 4개, 가정 12개다. [합성 검사](test_replay_map_log.py)는 `mixed` 로그에서 분석기가 같은 JSON을 내는지 확인한다. 4번 후보(20~23)에 로그인 직후인 22를 추가한다.

```sh
report=tools/formal-traces/log-campaign-map/synthetic-v1.json
python3 tools/formal-traces/log-campaign-map/replay_map_log.py "$report" --candidate 4 --finish-after 22
```

| 종료를 가정한 위치(이벤트 직후) | 마지막 판 | `violated` | `checked_probe` |
| --- | --- | --- | --- |
| 없음 | 8 | false | false |
| 20 | 9 | true | false |
| 21 | 9 | true | true |
| 22 | 9 | true | false |
| 23 | 없음 | false | false |

`--candidate`만 쓰면 한 후보를 고른다. `--finish-after`를 추가할 때는 시드 없는 쌍을 고르고 두 끝을 포함한 범위 안에서 `n`을 지정한다. 겹치는 시점은 한 번만 검사한다.

입력의 `finish_probe`는 **별도 Rust 추적기에 종료를 넣어 본 결과**다. 출력에서는 `counterfactual_probe`로 구분한다. 두 맵의 키가 같고 첫 생성부터 두 번째 생성 직전까지의 지정 위치와 다음 맵 번호가 맞는 가지에서만 TLC가 `next_map.run`과 대조한다. 이때만 `checked_probe`가 참이다. 위 예제에서는 분석기에 21을 지정했다. 재생기에 22를 지정해도 21의 비교는 남는다.

[로컬 분석 안내](LOCAL.md)의 Linux 데모(`$out_dir/demo.map-log.json`)는 같은 지역과 시드가 있는 재입장이다. 전체 재생에서는 해당 종료 가정이 있으면 `candidate: null`인 대조군 `FinishedSeededMapNeverReopens`도 검사한다. 데모의 이벤트 4 뒤에 종료하면 7에서 새 판을 열지 않는다.

## 검증 범위

[입력 검사](map_log_windows.py)는 이벤트에서 후보 목록을 다시 계산한다. [재생 스펙](MapLogTrace.tla)은 [원본 모델](../../../.agents/skills/log-campaign-map/spec/LogCampaignMap.tla)을 확장한다. `ModelStepAllowed`는 전이가 원본에서 허용되는지, `AssumptionsApplied`는 정한 발신 세대와 종료 위치를 실제로 사용했는지, `ReplayCompletes`는 약한 공정성 아래 끝에 도달하는지 검사한다. [러너](replay_map_log.py)는 최대 64개 구간씩 실행하고 가정별 종료 결과가 하나라도 빠지면 실패한다. 입력 검사에서 모순을 찾거나 TLC가 실패하면 성공 JSON을 내보내지 않는다.

새 맵을 연속으로 생성하면 가장 먼저 등록한 대기가 남는다. 재입장, 맵 외 지역 생성, 로그인, 진입 알림은 대기를 지운다. 빈 알림이나 같은 이름도 대기를 소비한다. 분석기의 `--from-line`으로 제외한 이벤트는 복원할 수 없다. 별도 종료 가정인 `finish_probe`는 대기 복원에 쓰지 않는다.

모델은 이름 구간의 최대 세 판을 1~3으로 다시 매긴다. 그보다 앞서 등록한 대기는 원래 판 번호를 음수로 바꿔 구별한다. `LatchRestored`는 대기 시작 이벤트와 판 번호의 관계, 첫 생성 전후의 대기를 검사한다. 재입장으로 시작하는 쌍은 보유한 키로 시작한다. 시드 비교 경로에서는 이름 알림과 부가 지역을 판 식별에 영향을 주지 않는 단계로 처리한다.

복원 범위는 후보 시작 시점의 이름 대기와 재입장에 필요한 키다. 이전 판의 발신을 가정할 때도 후보 안의 판만 고른다. 익명 번호로는 원래 지역 문자열이나 팩 이름의 공백, 성역 접두사를 복원할 수 없다. 전체 로그의 실행 경로나 [앱의 전달 순서](LogCampaignMapTrace.tla)는 별도 검증 대상이다.

합성 로그에서 JSON을 만드는 검사는 오프라인 빌드가 가능한 Cargo 환경에서 실행한다. 재생 검사는 원본과 이름 표를 지우고 발신 세대·클릭 시점 대조군, 변조한 관측값과 누락된 가정을 확인한다.

```sh
python3 tools/formal-traces/log-campaign-map/test_map_log.py -v
python3 tools/formal-traces/log-campaign-map/test_replay_map_log.py -v
```
