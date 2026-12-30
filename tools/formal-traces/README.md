# Rust 실행 결과를 TLC로 검증하기

저장소 루트에서 Java 21, Python 3.11 이상, Cargo로 실행한다. `TLA2TOOLS`가 없으면 러너가 `tools/check-formal-models.sh`에 고정된 JAR을 내려받는다. 두 경로 모두 같은 SHA-256으로 확인한다. 아래 세 명령은 차례로 전체 재생, 변조 검사를 포함한 전체 재생, 로그 모델만의 변조 포함 재생이다.

```sh
bash tools/formal-traces/run.sh
bash tools/formal-traces/run.sh --negative
bash tools/formal-traces/run.sh --negative log-campaign-map
```

기본 목록은 `.github/scripts/formal_coverage.toml`에서 `core` 경로가 있는 스킬을 읽어 정한다. 스킬 이름을 나열하면 해당 모델만 재생한다. 등록된 모델의 Rust 출력이나 검증 스펙이 사라지면 실패한다. `--negative`는 정상 재생 후 각 모델의 첫 시나리오에서 마지막 관측값 하나를 바꾼다. TLC가 의도한 시나리오와 입력 번호에서 교착을 보고해야 통과한다. 다른 지점의 교착, 구문 오류와 실행 실패는 실패로 처리한다.

`bash tools/formal-traces/run.sh --map-log "$report"`는 [로컬 분석기](log-campaign-map/LOCAL.md)가 만든 익명 JSON에서 [맵 반례 후보를 재생](log-campaign-map/REPLAY.md)한다. 이 모드는 Cargo를 실행하지 않으며 `TLA2TOOLS` 또는 `target/formal-checks/tla2tools.jar`에 준비된 로컬 JAR만 사용한다.

## 11개 모델의 감사 결과

`2150aa53`의 Rust 구현과 [검증 범위](../../.github/scripts/formal_coverage.toml)를 대조했다. 모델 이름은 소스별 판정과 반례로, 시나리오 수는 Rust 호출과 모델 전이의 대응표로 연결된다. 경로는 모델별 등록 건수로 합계 214건, 중복을 제외하면 128개 파일이다.

| 모델별 감사 | 경로 | 보강한 경계 | 활성 속성이 확인하는 동작 | TLC 상태 수 | Rust 시나리오 / 사건 |
| --- | ---: | --- | --- | ---: | ---: |
| [log-campaign-map](log-campaign-map/AUDIT.md) | 19 | 로그 세대·전달 순서, 전경 시간, 시드 64개 보관 | 읽은 청크와 마감 입력 처리 | 9,218 | [32 / 396](log-campaign-map/README.md) |
| [wheel-paste-acquire](wheel-paste-acquire/AUDIT.md) | 24 | 모드 취소, 휠 순환과 보상 소유권 | 취소한 작업을 포함한 대기열 비우기 | 171,301 + 212 | [46 / 109](wheel-paste-acquire/README.md) |
| [slot-persistence](slot-persistence/AUDIT.md) | 11 | 읽기 전용 원본 보존, 삭제 응답과 CSV 복구 | 저장 작업자 합류와 남은 응답 소비 | 49,222 + 385 | [23 / 60](slot-persistence/README.md) |
| [startup-datapack](startup-datapack/AUDIT.md) | 13 | 백업 복원, 커밋 뒤 닫기와 PID 재사용 | 설치 시도 종료와 닫기 처리 | 16,114 | [15 / 37](startup-datapack/README.md) |
| [lab-and-notices](lab-and-notices/AUDIT.md) | 18 | 방 재탐색, 사본 충돌과 늦은 응답 | 미궁·가이드·시세 응답 처리 | 27,962 | [18 / 58](lab-and-notices/README.md) |
| [verify-settings-persistence](verify-settings-persistence/AUDIT.md) | 39 | 동시 편집, 부분 저장과 예전 삭제 요청 | 종료 중 남은 설정 저장 처리 | 256,927 + 63 | [19 / 67](verify-settings-persistence/README.md) |
| [verify-win32-hook-capture](verify-win32-hook-capture/AUDIT.md) | 18 | 키 소유권, 겹친 창, 캡처 무효화 | 훅 이벤트 재전송과 캡처 종료 | 37,089 + 71 | [22 / 77](verify-win32-hook-capture/README.md) |
| [verify-omni-menu-paste](verify-omni-menu-paste/AUDIT.md) | 26 | 이전 요청 거부, 빠른 붙여넣기와 ESC 우선순위 | 복사·캡처 마무리와 전경 이탈 처리 | 11,745 + 10 | [18 / 75](verify-omni-menu-paste/README.md) |
| [clipboard-transactions](clipboard-transactions/AUDIT.md) | 8 | 지연 렌더링, 키 해제와 입력기 조합 | 붙여넣기·복원 작업 종료 | 192,983 + 2,973 | 소스 대조 |
| [overlay-pipeline](overlay-pipeline/AUDIT.md) | 22 | 첫 실측 실패, 지연 숨김과 툴팁 재시도 | 예약한 창 재측정과 배치 | 675 + 240 | 소스 대조 |
| [verify-coordinator-lifecycle](verify-coordinator-lifecycle/AUDIT.md) | 16 | 저장 중 종료 차단, 보정 결과의 수신 창 | 종료 타이머 진행과 보정 창 인계 | 2,808 | 소스 대조 |

Linux와 Java 21에서 기본 설정 11개와 흐름 설정 7개를 확인했다. 표의 상태 수는 각 설정에서 TLC가 구별한 상태다. 두 수가 있으면 기본 설정과 흐름 설정 순이며 두 집합은 겹칠 수 있다. 원래 활성화된 불변식·속성 400건을 유지하고 총 538건을 검사했다. 같은 규칙을 두 설정에서 쓰면 두 건으로 센다.

`exile-core`에 해당하는 8개 모델에서 시나리오 193개, 사건 879개와 관측 필드 3,161개를 재생했다. 고의로 결과를 바꾼 8개 트레이스는 각각 지정한 사건에서 거부됐다. 슬롯 보관 실패 한 건은 Linux에서만 실행한다. 앱과 플랫폼의 등록 경로는 소스를 읽고 원본 모델과 대조했다. 실제 Windows 창, 훅, 클립보드와 화면 캡처는 실행하지 않았다.

`Win32HookCapture` 재생은 `Parts`를 코어가 관측하는 `wheel`, `retry`, `hold`로 한정했다. 원본 기본 설정에서는 10개 부분을 모두 탐색한다. `SlotPersistence` 재생에서는 세대 수 상한을 불변식으로 검사하므로 상한을 넘은 입력은 실패한다.

활성 속성은 각 모델의 입력 상한과 약한 공정성을 전제로 한다. 모델마다 지정한 작업 묶음이 계속 실행 가능하면 그중 한 단계가 언젠가 진행한다고 가정한다. 실패와 취소도 처리 완료일 수 있다. 기본 설정에서 제외된 [로그 반례 세 건](log-campaign-map/AUDIT.md)을 별도로 재현했다. 한 연결의 전달 순서를 모델로 확인했다. 두 이름 반례에는 입력 자체의 지연이 필요하다. 시드가 없는 판은 수동 종료 뒤 다시 열리지만 같은 인스턴스에 돌아온 것인지 판정할 수 없다.

[작업 기록](../../worklog-tla-trace.tsv)에 검증 단계와 근거, 해당 커밋을 남겼다. 검증 범위와 원본 설정을 다시 확인하려면 다음 명령을 실행한다.

```sh
python3 .github/scripts/formal_coverage.py check
bash tools/check-formal-models.sh
```

## 트레이스 확인

```sh
out=$(mktemp -d)
EXILE_TRACE_DIR="$out" cargo test -p exile-core --test formal_traces
cat "$out/log-campaign-map.json"
```

Rust가 시나리오별로 동작 이름 `op`, 입력 `arg`, 공개 API로 관측한 결과 `after`를 순서대로 기록한다. 일부 동작은 외부 입력을 설정한다. 각 스킬의 표에서 실행 범위와 추상화 경계를 확인할 수 있다. 빈 시나리오, 중복 이름, 다섯 건 미만의 시나리오는 실패한다.

러너는 매번 새 디렉터리에서 JSON을 데이터 모듈 `RustEvents`로 변환한다. TLC는 시나리오마다 원본 초기 상태에서 시작한다. 각 단계는 해당 액션, 원본 전이 관계, 관측값의 동시 충족을 요구한다. 시나리오와 위치가 상태에 포함되므로 같은 관측이 반복돼도 단계를 생략할 수 없다. 일부 스킬은 입력 사이에 모델만으로 진행하는 환경 전이를 명시한다. 마지막 입력을 소비한 뒤에만 자기 루프를 허용한다. 러너는 TLC가 이때 출력하는 이름을 JSON과 대조해 초기 조건에서 누락된 시나리오도 검출한다. 실패하면 TLC 출력의 `traceName`과 1부터 시작하는 `traceIndex`로 사건을 찾는다.

### 대표 입력 찾기

모델 이름을 누르면 Rust 테스트가 열린다. 표의 이름은 위 명령으로 저장한 각 JSON의 키다. 창 배치와 채널 재전송처럼 앱이나 플랫폼이 맡는 일은 입력이나 환경 전이로 주고 코어가 돌려준 결과를 검사한다.

| 모델 | 정상 | 경계 | 취소·거부 | 재시도 | 오류·예외 |
| --- | --- | --- | --- | --- | --- |
| [log-campaign-map](../../crates/core/tests/formal_traces/log_campaign_map.rs) | `advance` | `seed_cache_fifo` | `stale_and_duplicate_finish` | `scan_retry` | `line_limit` |
| [wheel-paste-acquire](../../crates/core/tests/formal_traces/wheel_paste_acquire.rs) | `down` | `max_wrap` | `cancel` | `show_retry` | `skip_and_retry` |
| [slot-persistence](../../crates/core/tests/formal_traces/slot_persistence.rs) | `slot_writes` | `legacy_null` | `newer_before_update` | `retry_json` | `rename_failed` |
| [startup-datapack](../../crates/core/tests/formal_traces/startup_datapack.rs) | `first` | `same_version` | `cancel_activation` | `retry` | `unavailable` |
| [lab-and-notices](../../crates/core/tests/formal_traces/lab_and_notices.rs) | `room` | `next_trial_boundary` | `late_price` | `edit_retry` | `metadata_error` |
| [verify-settings-persistence](../../crates/core/tests/formal_traces/verify_settings_persistence.rs) | `ordinary` | `at_limit` | `withdraw` | `retry` | `list_conflict` |
| [verify-win32-hook-capture](../../crates/core/tests/formal_traces/verify_win32_hook_capture.rs) | `before_threshold` | `wrap` | `hold_open_cancel` | `retry` | `spurious` |
| [verify-omni-menu-paste](../../crates/core/tests/formal_traces/verify_omni_menu_paste.rs) | `item` | `covered_widget` | `search_reopened` | `deadline_retry` | `failed_watch` |

## 검사가 놓치는 입력을 찾는 방법

- `ModelStepAllowed`가 각 후보 전이를 원본의 `Next`로 검사한다. 환경 전이도 대상이다. 허용되지 않은 분기가 하나라도 있으면 반례를 남긴다. 원본의 값이 그대로인 입력도 사건 번호가 바뀌므로 검사를 통과해야 한다.
- 기본 실행에서도 `ObservationIsChecked`가 소비하는 사건과 순서를 다시 확인한다. 각 `after`의 가장 안쪽 값 하나만 바꾼 관측을 만든다. 불리언은 뒤집고 정수는 1만큼 바꾸며 문자열에는 접미사를 붙인다. 하나라도 같은 전이에서 받아들이면 실패한다. 다른 워커 결과가 허용하는 관측까지 거부하지 않도록 전이 전후 상태를 고정한다.
- `ReplayCompletes`는 재생 가능한 전이를 계속 미루지 않는다는 가정 아래 마지막 사건까지 소비하는지 검사한다. 환경 전이가 같은 입력 위치에서 무한히 반복돼도 실패한다. 별도로 모든 시나리오의 이름을 대조하는 이유는 초기 상태부터 제외된 경우에는 이 속성을 검사할 상태가 없기 때문이다.
- `--negative`는 필드 검사와 별도로 잘못된 전체 트레이스를 한 번 더 재생한다. 하나의 잘못된 관측이 가능한 모든 다음 상태에서 거절되는지 확인한다.

유한 입력의 재생 결과만으로 미관측 경로, 무제한 큐, 실제 워커 응답 시간이나 Windows의 동작을 보장할 수 없다.
