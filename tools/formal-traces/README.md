# Rust 실행 결과를 TLC로 검증하기

저장소 루트에서 Java 21, Python 3.11 이상, Cargo로 실행한다. `TLA2TOOLS`가 없으면 러너가 `tools/check-formal-models.sh`에 고정된 JAR을 내려받는다. 두 경로 모두 같은 SHA-256으로 확인한다. 아래 세 명령은 차례로 전체 재생, 변조 검사를 포함한 전체 재생, 로그 모델만의 변조 포함 재생이다.

```sh
bash tools/formal-traces/run.sh
bash tools/formal-traces/run.sh --negative
bash tools/formal-traces/run.sh --negative log-campaign-map
```

Rust 재생 목록은 `.github/scripts/formal_coverage.toml`에서 `core` 경로가 있는 스킬을 읽어 정한다. 스킬 이름을 나열하면 해당 모델만 재생한다. 등록된 모델의 Rust 출력이나 검증 스펙이 사라지면 실패한다.

필수 Ubuntu CI와 Windows의 `tools/verify-pr.ps1`은 다음 명령을 실행한다.

```sh
bash tools/formal-traces/run.sh --check
```

`--check`는 모든 코어 모델을 `--negative`로 재생하고 합성 로그 분석, 익명 JSON 재생, 변조한 관측값을 한 분기에서만 허용하는 대조군을 검사한다. Python 테스트는 재생에 쓴 JAR을 공유한다. 실제 게임 로그는 읽지 않는다. `--check`에는 스킬 이름을 붙일 수 없다.

`--negative`는 정상 재생 후 각 모델의 첫 시나리오, 취소, 부분 실패, 재진입 경로에서 각각 한 사건의 관측값 하나만 바꿔 다시 재생한다. 로그 모델은 파일 교체와 길이 축소를 혼동한 두 경우도 검사한다. 먼저 각 대조군이 정상 재생의 어느 분기에서도 수용되지 않는지 검사한다. 이어서 TLC가 변조한 시나리오와 사건 번호에서 교착을 보고해야 통과한다. 종료 코드 11, 교착 메시지와 마지막 상태의 이름·번호가 모두 맞아야 한다.

`bash tools/formal-traces/run.sh --map-log "$report"`는 [로컬 분석기](log-campaign-map/LOCAL.md)가 만든 익명 JSON에서 [맵 반례 후보를 재생](log-campaign-map/REPLAY.md)한다. 이 모드는 Cargo를 실행하지 않으며 `TLA2TOOLS` 또는 `target/formal-checks/tla2tools.jar`에 준비된 로컬 JAR만 사용한다.

## 새 경계까지 실제로 도달하는지 확인하기

```sh
bash tools/formal-traces/run.sh --boundaries
bash tools/formal-traces/run.sh --boundaries log-campaign-map verify-coordinator-lifecycle
```

모델마다 [코디네이터 예시](verify-coordinator-lifecycle/mutations.toml)처럼 경계 조건 다섯 개를 `[boundaries]`에 적었다. 예를 들어 훅이 299초에 종료되고 300초에 보고를 처리하는 경우, 그리고 정확히 300초에 종료돼 가장 오래된 기록을 밀어낸 경우를 따로 찾는다.

러너는 기본 설정의 초기 조건, 전이, 상한, 불변식과 활성 속성을 유지한다. 임시 모듈이 원본을 `EXTENDS`하고 각 조건이 참인 상태에서 `PrintT`로 이름을 출력한다. 이 연산은 참을 반환하므로 가능한 상태를 줄이지 않는다. 원래 검사가 통과해도 이름이 하나라도 빠지면 실패한다. 11개 모델의 55개 조건은 각각 적어도 한 번 나타나야 한다. 이는 해당 상태에 이르는 경로가 있다는 뜻이다. 모든 실행이 그 상태를 지난다는 보장은 없다.

## 잘못된 모델도 검사가 잡아내는지 확인하기

```sh
bash tools/formal-traces/run.sh --mutations
bash tools/formal-traces/run.sh --mutations slot-persistence overlay-pipeline
```

`--mutations`는 매니페스트의 11개 모델을 대상으로 한다. Cargo를 실행하지 않으며, 선택한 모델마다 [슬롯의 예](slot-persistence/mutations.toml)처럼 같은 폴더의 `mutations.toml`에 적힌 오류를 하나씩 주입한다. `--negative`는 Rust에서 관측한 결과를 바꾸고, 이 명령은 원본 TLA+의 임시 사본에서 전이 하나를 바꾼다. 두 검사는 각각 실행한다.

1. `rule`의 이름과 종류가 기본 설정에서 활성화돼 있는지 확인한다. `target = "flow"`이면 흐름 설정에서 확인한다. `before`는 원본에서 정확히 한 번 나와야 하며 `after`와 달라야 한다.
2. `config`에 지정한 초기 조건, 전이, 상한으로 원본을 먼저 검사한다. 같은 설정을 공유하는 규칙은 함께 확인한다. 작은 경로에 오류를 격리하기 위한 설정이며 전체 모델 검사는 따로 실행한다.
3. 사본마다 한 규칙만 검사한다. TLC가 불변식 위반은 코드 12와 규칙 이름으로, 동작 속성 위반은 코드 13과 이름으로 보고해야 한다. 활성 속성은 코드 13과 시간 속성 위반 메시지를 함께 요구한다. TLC가 활성 위반 규칙의 이름을 출력하지 않기 때문에 검사 설정에 다른 규칙을 섞지 않는다. 구문 오류, 엉뚱한 진단, 정상 통과는 대조군 실패다.

2차 감사에서 불변식 위반 25건, 동작 속성 위반 28건, 활성 속성 위반 27건을 확인했다. 이 80개 변형에는 작업을 정의한 채 호출만 없애는 경우도 들어 있다. 예를 들어 설정 목록을 쓰는 도중 상위 `Next`에서 `TwoListNext` 호출을 막으면 작업 정의는 남아 있어도 저장이 끝나지 않는다. 하위 동작에만 공정성을 가정하면 이 정지를 검사 대상에서 제외할 수 있다. `ListSaveReturns`는 쓰기 단계에서 실제 `Next`가 허용하는 진행에만 약한 공정성을 적용하므로 무한 대기를 검출한다.

## 11개 모델의 2차 감사 결과

[검증 범위](../../.github/scripts/formal_coverage.toml)의 등록 경로는 모델별 합계 214건이며 중복을 빼면 128개 파일이다. 1차 대조 기준인 `2150aa53`부터 2차 감사 직전 `953c3aa9`까지 세 크레이트의 구현은 같다. 모델 이름은 소스별 근거와 반례로, 실행 건수는 Rust 호출과 전이의 대응표로 연결된다.

| 모델별 감사 | 경로 | 추가로 확인한 경계 | 활성 속성이 확인하는 동작 | TLC 상태 수 | Rust 시나리오 / 사건 |
| --- | ---: | --- | --- | ---: | ---: |
| [log-campaign-map](log-campaign-map/AUDIT.md) | 19 | 블록 사이 취소, 짧은 읽기, 파일 교체·축소 | 스캔마다 꼬리 인계 또는 오류 반환 | 9,231 | [37 / 434](log-campaign-map/README.md) |
| [wheel-paste-acquire](wheel-paste-acquire/AUDIT.md) | 24 | 재측정, 표시 취소, 입력 게시 뒤 편집 실패 | 표시 시도 마무리와 입력 회수 | 251,085 + 284 | [51 / 151](wheel-paste-acquire/README.md) |
| [slot-persistence](slot-persistence/AUDIT.md) | 11 | 조건부 교체 도중 중단, 외부 파일과 중복 메모 | 교체 시도 종료와 결과 반환 | 49,465 + 457 | [31 / 87](slot-persistence/README.md) |
| [startup-datapack](startup-datapack/AUDIT.md) | 13 | 앱 압축 일부 해제, 표시 충돌과 늦은 취소 | 검증·표시 성공 또는 실패 처리 | 16,606 | [22 / 85](startup-datapack/README.md) |
| [lab-and-notices](lab-and-notices/AUDIT.md) | 18 | 두 막 복원 도중 중단, 재시도 전 수동 복구 | 재검사 또는 선택 화면 복귀 | 27,992 | [26 / 94](lab-and-notices/README.md) |
| [verify-settings-persistence](verify-settings-persistence/AUDIT.md) | 39 | 두 목록 동시 충돌, 선택 취소와 외부 변경 | 충돌을 건너뛴 나머지 저장 처리 | 257,077 + 63 | [41 / 143](verify-settings-persistence/README.md) |
| [verify-win32-hook-capture](verify-win32-hook-capture/AUDIT.md) | 18 | 두 그림 키 동시 만료, 전송 거절과 다음 누름 | 밀린 닫기 이벤트의 순차 처리 | 38,088 + 71 | [28 / 122](verify-win32-hook-capture/README.md) |
| [verify-omni-menu-paste](verify-omni-menu-paste/AUDIT.md) | 26 | ESC 두 건 사이의 창 교체, 중복과 접수 거절 | 접수한 닫기 처리와 만료 요청 해제 | 27,120 + 10 | [30 / 157](verify-omni-menu-paste/README.md) |
| [clipboard-transactions](clipboard-transactions/AUDIT.md) | 8 | 채팅 키 일부 송신, 전경 이탈·복귀, 다른 복사 | 복원 재시도와 취소 처리 종료 | 219,740 + 29,730 | 소스 대조 |
| [overlay-pipeline](overlay-pipeline/AUDIT.md) | 22 | 알림 교체, 다섯 번째 실패와 배치 직후 전경 이탈 | 표시 시도 종료와 만료 시각에 창 정리 | 4,562 + 240 | 소스 대조 |
| [verify-coordinator-lifecycle](verify-coordinator-lifecycle/AUDIT.md) | 16 | 훅 종료 보고와 처리 시각 차이, 300초 경계 | 처리 중인 보고의 기록 또는 차단 | 10,019 | 소스 대조 |

Linux와 Java 21에서 기본 설정 11개와 흐름 설정 7개를 확인했다. 표는 각 설정에서 TLC가 구별한 상태 수다. 두 수가 있으면 기본 설정과 흐름 설정 순이며 두 집합은 겹칠 수 있다. 2차 감사에서는 1차 감사의 불변식·속성 538건을 유지하고 49건을 추가해 총 587건을 검사했다. 같은 규칙을 두 설정에서 쓰면 두 건으로 센다. 모델별로 설정 간 중복을 빼면 400개에서 439개로 늘었다. 새 규칙은 불변식 13개, 동작 속성 12개, 활성 속성 14개다. 39개 모두 그 규칙을 위반하는 대조군을 포함한다.

2차 감사에서 본문을 바꾼 기존 규칙은 다섯 개다. 클립보드와 앱 업데이트의 `TypeOK`에 새 상태를 추가했다. `QueueProgress`, `ServiceProgress`, `JoinProgress`에서는 공정성에 쓰는 작업과 `Next`의 교집합을 구한다. 상위 호출이 빠져 더 이상 진행할 수 없는 상태도 검사하기 위해서다.

`497dead0`을 병합하면서 `TimerButtonTargets`, `MenuCleanupRespectsOwner`, `NoteWheelDelivery`, `ModeTicketControlsWheel`, `PurchasePopupAvailable`도 포함했다. 두 브랜치의 설정을 합치면 검사 592건이고, 모델별로 중복을 빼면 규칙 444개다. 표의 상태 수는 병합 후 기준이다.

`exile-core`에 해당하는 8개 모델에 시나리오 73개를 추가해 총 266개를 검증했다. 사건은 879개에서 1,273개로, 관측 필드는 3,161개에서 5,760개로 늘었다. 고의로 결과를 바꾼 34개 트레이스는 각각 지정한 사건에서 거부됐다. 슬롯 보관 실패 한 건은 Linux에서만 실행한다. 앱과 플랫폼의 등록 경로는 소스를 읽고 원본 모델과 대조했다. 실제 Windows 창, 훅, 클립보드와 화면 캡처는 실행하지 않았다.

`953c3aa9`에서 출력한 193개 시나리오 중 191개는 JSON 내용이 그대로다. 나머지 `cancel`과 `show_retry`에는 창 경계와 입력 통과 여부를 더 기록하고 끝에 `FinishHide`를 추가했다. 이 두 경우도 원래 사건까지 `ShowPopup`의 두 번째 인수, `GrantDigits`의 첫 번째 인수와 창 관측의 첫 항목을 꺼내 비교하면 기존 입력과 결과가 모두 같다.

`Win32HookCapture` 재생은 `Parts`를 코어가 관측하는 `wheel`, `retry`, `hold`, `picture`로 한정했다. 원본 기본 설정에서는 12개 부분을 모두 탐색한다. `SlotPersistence` 재생에서는 세대 수 상한을 불변식으로 검사하므로 상한을 넘은 입력은 실패한다.

활성 속성은 각 모델의 입력 상한과 약한 공정성을 전제로 한다. 모델마다 지정한 작업 묶음이 계속 실행 가능하면 그중 한 단계가 언젠가 진행한다고 가정한다. 실패와 취소도 처리 완료일 수 있다. 기본 설정에서 제외된 [로그 반례 세 건](log-campaign-map/AUDIT.md)을 별도로 재현했다. 한 연결의 전달 순서를 모델로 확인했다. 두 이름 반례에는 입력 자체의 지연이 필요하다. 시드가 없는 판은 수동 종료 뒤 다시 열리지만 같은 인스턴스에 돌아온 것인지 판정할 수 없다.

작업 기록(`git show 013b951b:worklog-tla-trace.tsv`)에 검증 단계와 근거, 해당 커밋을 남겼다. 검증 범위와 원본 설정을 다시 확인하려면 다음 명령을 실행한다.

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

### 2차 감사에서 추가한 실행 경로

| 모델 | 취소·경합 | 부분 실패·재진입 |
| --- | --- | --- |
| 로그 | `scan_after_cancel` | `scan_after_eof`, `scan_after_error`, `scan_then_truncate` |
| 획득 창 | `cancel_before_publish` | `failed_edit_repick`, `hide_and_reshow` |
| 슬롯 | `publish_interrupt` | `publish_blocked`, `publish_new_arrival` |
| 앱 업데이트 | `app_cancel_during_marker` | `app_partial_unpack_retry`, `app_retry_cancel` |
| 가이드 사본 | `repair_partial_cancel` | `repair_partial_retry`, `repair_fixed_during_retry` |
| 설정 | `lists_dismiss`, `lists_changed_twice` | `lists_reopen`, `lists_other_changed` |
| 훅 | `pictures_cancel_waiting` | `pictures_timer_full`, `pictures_reverse_close` |
| 메뉴 | `delay_cancelled`, `delay_second_rejected` | `delay_duplicate`, `delay_first_stale` |

## 검사가 놓치는 입력을 찾는 방법

- `ModelStepAllowed`가 각 후보 전이를 원본의 `Next`로 검사한다. 환경 전이도 대상이다. 허용되지 않은 분기가 하나라도 있으면 반례를 남긴다. 원본의 값이 그대로인 입력도 사건 번호가 바뀌므로 검사를 통과해야 한다.
- 기본 실행에서도 `ObservationIsChecked`가 소비하는 사건과 순서를 다시 확인한다. 각 `after`의 가장 안쪽 값 하나만 바꾼 관측을 만든다. 불리언은 뒤집고 정수는 1만큼 바꾸며 문자열에는 접미사를 붙인다. 하나라도 같은 전이에서 받아들이면 실패한다. 다른 워커 결과가 허용하는 관측까지 거부하지 않도록 전이 전후 상태를 고정한다.
- `ReplayCompletes`는 재생 가능한 전이를 계속 미루지 않는다는 가정 아래 마지막 사건까지 소비하는지 검사한다. 환경 전이가 같은 입력 위치에서 무한히 반복돼도 실패한다. 별도로 모든 시나리오의 이름을 대조하는 이유는 초기 상태부터 제외된 경우에는 이 속성을 검사할 상태가 없기 때문이다.
- `--negative`는 필드 검사와 별도로 하나의 잘못된 관측이 가능한 모든 다음 상태에서 거절되는지 확인한다. [로그의 대조군](log-campaign-map/mutations.toml)처럼 `[observations]`의 키에 시나리오 이름을 적는다. `step`에 사건 번호, `op`에 동작 이름, `field`에 `after` 안의 위치를 적는다. 사건과 배열 번호는 1부터 센다. 예를 들어 `scan_after_cancel`의 세 번째 사건에서 반환 결과만 `cancelled`에서 `ready`로 바꾼다. `after` 자체가 단일 값이면 `field = []`를 쓴다. `RevisitSource`에서는 교체 뒤의 0을 축소 뒤의 27로, 축소 뒤의 27을 0으로 바꾼다. 타입이 다른 대체 값이나 같은 값은 검사를 시작하기 전에 거부한다.

교착 한 건으로 다른 분기까지 판정할 수는 없다. `--negative`의 임시 모듈 `TraceControls`는 원본 검증 스펙을 `EXTENDS`하고 `ControlsRejected`를 추가한다. 정상 재생 중 해당 사건 번호에 도달한 **모든 상태**에서 `ENABLED Observe`로 변조값을 받아들일 전이가 있는지 검사한다. 같은 전이만 비교하는 `ObservationIsChecked`와 달리 다음 상태를 고정하지 않는다.

[분기 회귀 테스트](log-campaign-map/test_trace_controls.py)는 임시 사본에서 `scan_after_cancel`의 초기 상태를 둘로 나눈다. 두 번째 분기에서만 세 번째 사건의 `cancelled` 대신 `ready`도 허용했다. 교착 위치만 비교하면 첫 번째 분기에서 멈춰 검사를 통과했다. `ControlsRejected`는 두 번째 분기가 잘못된 값을 받아들이는 지점을 세 번째 사건에서 검출했다. 실제 모델에는 이 분기를 넣지 않았다. `TLA2TOOLS` 또는 `target/formal-checks/tla2tools.jar`에 고정 JAR을 준비한 뒤 `python3 tools/formal-traces/log-campaign-map/test_trace_controls.py -v`로 재현할 수 있다.

유한 입력의 재생 결과만으로 미관측 경로, 무제한 큐, 실제 워커 응답 시간이나 Windows의 동작을 보장할 수 없다.
