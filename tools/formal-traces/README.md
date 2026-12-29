# Rust 실행 결과를 TLC로 검증하기

저장소 루트에서 Java 21, Python 3.11 이상, Cargo로 실행한다. `TLA2TOOLS`가 없으면 러너가 `tools/check-formal-models.sh`에 고정된 JAR을 내려받는다. 두 경로 모두 같은 SHA-256으로 확인한다.

```sh
bash tools/formal-traces/run.sh
bash tools/formal-traces/run.sh --negative log-campaign-map
```

기본 목록은 `.github/scripts/formal_coverage.toml`에서 `core` 경로가 있는 스킬을 읽어 정한다. 스킬 이름을 나열하면 해당 모델만 재생한다. 등록된 모델의 Rust 출력이나 검증 스펙이 사라지면 실패한다. `--negative`는 정상 재생 후 각 모델의 첫 시나리오에서 마지막 관측값 하나를 바꾼다. TLC가 그 전이에서 교착을 보고해야 검사에 통과한다. 구문 오류나 실행 실패는 거부 증거가 될 수 없다.

## 트레이스 확인

```sh
out=$(mktemp -d)
EXILE_TRACE_DIR="$out" cargo test -p exile-core --test formal_traces
cat "$out/log-campaign-map.json"
```

Rust가 시나리오별로 동작 이름 `op`, 입력 `arg`, 공개 API로 관측한 결과 `after`를 순서대로 기록한다. 일부 동작은 외부 입력을 설정한다. 각 스킬의 표에서 실행 범위와 추상화 경계를 확인할 수 있다. 빈 시나리오, 중복 이름, 다섯 건 미만의 시나리오는 실패한다.

러너는 매번 새 디렉터리에서 JSON을 데이터 모듈 `RustEvents`로 변환한다. TLC는 시나리오마다 원본 초기 상태에서 시작한다. 각 단계는 해당 액션, 원본 전이 관계, 관측값의 동시 충족을 요구한다. 시나리오와 위치가 상태에 포함되므로 같은 관측이 반복돼도 단계를 생략할 수 없다. 일부 스킬은 입력 사이에 모델만으로 진행하는 환경 전이를 명시한다. 마지막 입력을 소비한 뒤에만 자기 루프를 허용한다. 러너는 TLC가 이때 출력하는 이름을 JSON과 대조해 초기 조건에서 누락된 시나리오도 검출한다. 실패하면 TLC 출력의 `traceName`과 1부터 시작하는 `traceIndex`로 사건을 찾는다.

유한 실행이 허용되는지 검사한다. 모든 입력에 대한 안전성과 활성 속성은 별도로 `bash tools/check-formal-models.sh`로 각 모델의 유한 범위에서 검사한다.
