# 실제 로그에서 맵 반례의 조건 확인하기

`datapack-build analyze-map-log`는 지정한 파일을 로컬에서 읽어 [세 반례](../../../.agents/skills/log-campaign-map/SKILL.md#known-limitations)의 순서와 일치하는 구간을 찾는다. **로그만으로는 어느 판의 진입 알림인지, 사용자가 종료를 눌렀는지, 시드 없이 같은 인스턴스에 돌아왔는지 확정할 수 없다.**

## 1. 분석 범위 정하기

원본 로그와 JSON은 저장소와 동기화 폴더 밖에 둔다. 내용이 바뀌지 않는 UTF-8 로그 한 개를 고른다. 조사할 구간 앞의 맵 생성부터 포함한다. `anonymize-log`로 먼저 처리하면 진입과 로그인 줄이 사라진다.

저장소 루트에서 의존성이 준비된 상태로 빌드한다. 분석 명령은 로그 경로를 자동 탐색하거나 서버에 접속하지 않는다.

```sh
cargo build --locked --offline -p datapack-build
```

Linux에서는 저장소의 합성 데모로 먼저 확인한다. 이벤트 4 뒤에 종료를 가정하면 이벤트 7에서 같은 지역과 시드로 재입장한다. 코어가 새 판을 열지 않아 `finish_probe.next_map.run`은 `null`이다.

```sh
out_dir=$(mktemp -d)
target/debug/datapack-build --game poe2 analyze-map-log tools/replay/poe2-maps.txt "$out_dir/demo.map-log.json" --finish-after 4
cat "$out_dir/demo.map-log.json"
```

Windows PowerShell에서 PoE2의 [기본 설치 경로](../../../docs/develop/app-files.md)로 실행하는 예다. 입력 프롬프트에 로그 경로를 따옴표 없이 넣는다.

```powershell
$tool = ".\target\debug\datapack-build.exe"
$game = "poe2"
$source = Read-Host "로컬 로그 파일 경로"
$names = Join-Path $env:APPDATA "Exile-GPUI\datapack-poe2\game\names.json"
$analysisOptions = @("--names", $names)
$out = Join-Path $env:TEMP "$([guid]::NewGuid()).map-log.json"
& $tool --game $game analyze-map-log $source $out @analysisOptions
if ($LASTEXITCODE -ne 0) { throw "로그 분석 실패" }
$r = Get-Content -Raw -Encoding UTF8 $out | ConvertFrom-Json
$r.order_matches | ConvertTo-Json -Depth 5
```

- PoE1은 `$game = "poe1"`과 `datapack\game\names.json`을 쓴다. `--game`은 명령 앞에 둔다. 기본값은 PoE1이다.
- 팩이 없으면 `$analysisOptions = @()`로 둔다. 이 경우 팩 이름과 비교할 수 없으며 팩에서만 알 수 있는 마을도 놓친다. PoE2의 `G_Endgame_Town`은 팩 없이도 인식한다.
- 범위를 좁히려면 `$analysisOptions += @("--from-line", "500", "--to-line", "800")`을 첫 실행 전에 추가한다. 물리 줄은 1부터 시작하고 양 끝과 빈 줄을 포함한다. 앞 구간의 판과 이름 대기는 이어받지 않는다. 대기가 남아 있었는지 비교하려면 앞의 생성과 이탈도 분석 범위에 넣고 [TLC 재생](REPLAY.md)에서 `--candidate`로 후보를 고른다.
- 출력은 새 파일만 허용한다. 로그 원문, 채팅, 캐릭터명, 시각, PID, 주소, 경로, 실제 지역·레벨·이름·시드와 번호 대응표는 저장하지 않는다. 순서와 반복 패턴은 남으므로 결과도 로컬에서 관리한다. `*.map-log.json`은 Git이 기본으로 무시한다.

## 2. 순서 후보 읽기

`order_matches[].events`의 각 번호를 `events[].n`에서 찾는다. `n`은 선택한 범위에서 생성·진입·로그인만 남기고 1부터 매긴 번호다. 다음 명령은 첫 후보의 이벤트를 보여 준다.

```powershell
if ($r.order_matches.Count) {
    $r.order_matches[0].events | ForEach-Object { $r.events[$_ - 1] }
}
```

`run`은 이벤트 직후 코어가 보유한 판 번호다. 마을이나 로그인에서 판이 중단돼도 번호는 남는다. A, B, C는 `zone = map`이고 `fresh = true`인 새 판이다. T는 마을 생성, L은 로그인 서버 연결, N은 이름만 있는 진입 알림이다.

| `rule` | 찾은 순서와 확인할 값 |
| --- | --- |
| `NameOriginAfterTown` | A → T → B → N 또는 A → L → B → N. `name`에서 N을 A와 B의 팩 이름과 비교한다. 이탈이 여러 번이면 첫 이탈을 가리킨다. 마을 바로 뒤의 알림은 팩에서 마을과 일치하고 A와 다를 때만 한 번 건너뛴다. |
| `NameOriginAfterThirdGeneration` | A → B → N₁ → C → N₂. N₁은 표시 이름을 바꾸지 않았다. `first_name`은 A·B와, `second_name`은 B·C와 비교한다. |
| `FinishedUnseededInstanceNeverReopens` | 두 맵 생성의 `seed_id`가 모두 `null`이고 `area_id`와 `level_id`가 같다. 사이에 다른 맵 생성은 없다. 3단계에서 종료 시점을 따로 가정한다. |

이름 비교에서 `earlier = true`와 `current = false`가 함께 나오면 앞 맵 이름만 일치한다. 둘 다 참이면 이름이 같고, `null`은 비교할 이름이 없다는 뜻이다. `renamed`는 그 알림으로 코어가 표시 이름을 바꿨는지 나타낸다. 예를 들어 첫 알림이 빠져 A → B → B 이름 → C → C 이름이 되면 두 번째 규칙과 순서는 같아도 두 이름 모두 현재 맵과 일치한다.

`area_id`, `level_id`, `seed_id`, `name_id`는 종류별로 한 번의 실행에서만 비교한다. 팩의 `expected_name_id`와 알림의 `name_id`는 같은 번호표를 쓴다. 시드 0도 번호를 받는다. 시드가 없거나 잘못됐거나 `u64` 범위를 넘으면 `seed_id`가 `null`이다. 두 `null`은 시드가 같다는 증거가 되지 않는다. 시드가 있을 때는 지역과 시드를 함께 비교한다.

## 3. 종료 시점 가정하기

첫 번째 시드 없는 쌍을 골라 첫 생성 직후 현재 판을 수동 종료했다고 가정한다. 첫 분석과 같은 파일, 게임, 이름 표, 줄 범위를 쓰고 결과는 새 파일에 쓴다. 맵 생성과 다음 방문 사이의 다른 이벤트 번호도 지정할 수 있다.

```powershell
$pair = $r.order_matches | Where-Object rule -eq "FinishedUnseededInstanceNeverReopens" | Select-Object -First 1
if ($pair) {
    $probe = Join-Path $env:TEMP "$([guid]::NewGuid()).map-log.json"
    $after = $pair.events[0]
    & $tool --game $game analyze-map-log $source $probe @analysisOptions --finish-after $after
    if ($LASTEXITCODE -ne 0) { throw "종료 가정 재생 실패" }
    (Get-Content -Raw -Encoding UTF8 $probe | ConvertFrom-Json).finish_probe
}
```

`--finish-after`에 원본 줄 번호를 넣지 않도록 주의한다. 지정한 `n`에 진행 중인 판이 없으면 파일을 만들지 않고 종료한다. `finish_probe`는 별도의 추적기에서만 계산한다. `finished_run`과 `next_map.run`을 비교한다. 다음 맵에서 새 번호가 생기면 새 판이 열렸다. `next_map.run = null`이면 해당 맵 생성 뒤 활성 판이 없고, `next_map = null`이면 다음 맵 생성이 없다. 원래 `events`와 `order_matches`에는 종료를 삽입하지 않는다.

## 4. 누락 가능성 확인하기

- `oversized_lines`는 줄바꿈 LF 앞에서 65,536바이트를 넘겨 버린 줄 수다. `trailing_partial`이 참이면 끝에 LF가 없는 줄을 보류했다. 파일을 열 때의 길이까지만 읽는다. 후보가 없으면 원본에서 빠지거나 다시 쓰인 줄도 고려한다.
- [분석기](../../../crates/datapack-build/src/map_log.rs)는 [코어 파서](../../../crates/core/src/log/parse.rs)가 인식하는 한국어 진입 알림을 사용한다. 파일 순서를 유지하며 시각으로 정렬하지 않는다. `run`과 `fresh`는 생성·진입·로그인만 [맵 추적기](../../../crates/core/src/map_tracker.rs)에 넘긴 결과다. 사망에 따른 PoE2 부활, 앱의 멈춤·연결 전환, 실제 클릭은 이 재생에서 빠진다.
- [판정 코드](../../../crates/datapack-build/src/map_log/evidence.rs)는 위 순서만 찾는다. `order_matches`에는 이름이 현재 맵과 일치하는 경우도 포함된다. 합성 로그로 명령을 점검하려면 `python3 tools/formal-traces/log-campaign-map/test_map_log.py -v`를 실행한다. 이제 `$out` 또는 `$probe` 하나로 [후보 구간을 TLC에서 재생](REPLAY.md)할 수 있다. 원본 로그나 이름 표를 다시 열지 않는다.
