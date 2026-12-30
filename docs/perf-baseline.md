# exile-core 성능 기준선

2026-12-29 UTC · 커밋 `512e95f7` · [측정 코드](../crates/core/examples/perf_bench.rs)

먼저 **로그를 줄마다 복사하는 비용**과 **룬 보상의 후보마다 획 거리를 계산하는 비용**을 줄일 만하다.
10 MB 로그에서 줄 분리만으로 17.31 MB를 요청했다. 보상 한 줄에서 오독 한 글자가 있으면 정확한 표기보다 할당이 235회 늘었다.
앱 시작 시간을 개선하려면 공개 팩으로 확인해야 한다. 미니 팩은 베이스 아이템이 없어 실제 팩의 색인 비용을 재현하지 못한다.

## 실행과 판독

저장소 루트에서 다음 명령으로 실행한다. 예제는 표준 라이브러리와 `exile_core`의 공개 API만 사용한다.
기본 실행에는 저장소 안의 테스트 자료만 필요하다.

```sh
cargo run -p exile-core --example perf_bench --release
cargo run -p exile-core --example perf_bench --release -- --detail --raw
cargo test -p exile-core --example perf_bench
```

- 각 경로를 3회 예열하고 **시간 1회와 할당 1회를 한 쌍으로 20회** 반복했다. `Instant`로 재는 동안 원자 카운터의 덧셈을 끈다. 할당 여부를 확인하는 분기는 남는다. `black_box`로 입력과 결과를 보존한다.
- 통계의 단위는 아래에 정의한 작업 한 묶음이다. 시간에는 함수 내부의 임시 객체 해제와 로그의 최종 오프셋 확인이 들어간다. 입력 준비와 반환값 검증·해제, 출력은 구간 밖이다. 파일 캐시와 최초 사용 시 만드는 정적 자료는 예열한 상태다.
- 중앙값은 오름차순 10·11번째의 평균, p95는 19번째다. 첫 두 시간 열은 커밋 후 **첫 실행 20회**다. 범위 열은 같은 바이너리로 처음 5회 독립 실행한 각 통계의 최솟값과 최댓값이다. 시간 단위는 모두 µs다.
- `#[global_allocator]`가 `System`에 위임한 성공한 `alloc`, `alloc_zeroed`, `realloc`을 합산한다. 재할당은 목표 크기 전체를 B에 더한다. B는 누적 요청량이다. 해제량과 상주 메모리는 재지 않는다. 전역 집계에 PoE2의 작업 스레드도 포함한다. 시작할 때 16 + 64 + 128 B가 3회, 그중 재할당 1회로 잡히는지 확인한다.
- `--raw`의 `sample` 행에는 순서, ns, 요청 횟수, B, 재할당 횟수가 있다. 대조군과 두 공개 팩을 포함한 21개 작업 × 20쌍 × 5회 = 2,100쌍을 Python 표준 라이브러리로 재정렬했다. 중앙값, p95, 범위가 출력과 맞았다. 모든 쌍에서 같은 입력의 할당 지표가 같아 할당의 중앙값과 p95는 한 번만 적었다.

| 작업 | 중앙값 | p95 | 중앙값 범위 | p95 범위 | 요청 횟수 | 요청 B | 그중 재할당 |
|---|---:|---:|---:|---:|---:|---:|---:|
| `client_log` | 30,220.908 | 70,607.376 | 28,928.5–30,220.9 | 31,114.1–70,607.4 | 130,133 | 17,761,029 | 122 |
| `rune_ninja` | 482.454 | 705.656 | 472.6–609.2 | 667.8–903.8 | 349 | 606,862 | 39 |
| `datapack` | 362.538 | 529.962 | 335.9–370.1 | 416.8–664.4 | 2,860 | 308,595 | 83 |
| `search_strings` | 31.427 | 94.305 | 29.8–31.4 | 34.9–94.3 | 246 | 19,012 | 20 |
| `pob` | 1,733.044 | 2,066.241 | 1,625.8–1,898.5 | 1,919.2–2,431.2 | 3,644 | 1,427,181 | 464 |
| `item_map` | 708.421 | 1,145.045 | 677.3–718.5 | 836.4–1,145.0 | 1,686 | 545,617 | 653 |
| PoE1 공개 팩 | 10,165.706 | 11,745.741 | 10,165.7–10,881.2 | 11,745.7–19,497.6 | 77,863 | 8,189,287 | 887 |
| PoE2 공개 팩 | 9,112.675 | 12,733.524 | 8,576.4–10,966.4 | 11,170.3–13,794.8 | 72,236 | 7,759,819 | 186 |

### 같은 바이너리로 다시 측정한 변동 폭

**앞 표의 범위 상한을 회귀 판정 기준으로 쓰면 변경이 없어도 경보가 뜬다.**
약 92분 뒤 같은 입력과 실행 순서로 5회 더 측정했다. 기본 6개 경로와 공개 팩 로드 2개에서 얻은 40개 중앙값 중 8개가 앞 표의 상한을 넘었고 14개는 하한보다 작았다. p95는 40개 중 7개가 상한을 넘고 8개가 하한보다 작았다.

추가 측정 첫 회의 `rune_ninja` 중앙값은 497.447 µs였지만 p95는 10,783.386 µs, 최댓값은 29,388.762 µs였다. 이어진 4회의 p95는 536.170~810.135 µs였다. 20개 중 두 번째로 큰 값이 p95이므로 두 번의 지연도 결과에 크게 영향을 준다. 지연 원인은 이 측정만으로 구분할 수 없다.

두 차례의 원시 표본 **4,200쌍**을 다시 계산했을 때 각 작업의 할당 횟수·요청량·재할당 횟수는 모두 일정했다. 같은 빌드 환경의 최적화 실험에서는 먼저 출력과 할당량을 대조하고, 기준과 변경본을 번갈아 실행해 시간 차이가 반복되는지 확인한다.

## 입력과 검증 조건

- **`client_log`**는 합성 `Client.txt` 10,000,000 B를 최대 1 MiB(`MAX_READ`)씩 10번에 나눠 `TailState::on_bytes`에 공급한다. 1,000 B마다 CRLF 8줄이 있고 청크 사이에서 줄이 갈라진다. `parse_log_time`과 `parse_line`을 호출해 총 80,000줄, 유효 시각 80,000개, 이벤트 50,000개와 끝 오프셋을 확인한다. 파일 감시와 디스크 읽기는 제외했다.
- **`rune_ninja`**는 720p 컨트롤러 화면의 200×52 픽셀 합성 영역과 보상 목록 232개, 한영 별칭이 있는 시세 1건을 쓴다. `PriceIndex`를 미리 만들고 `scan_rows`로 글자 이미지를 처리한다. OCR 콜백만 `lx 상위 쥬일러 오브`로 고정한다. 두 번 읽어 `상위 쥬얼러 오브`로 복원하고 `evaluate_rows`에서 합계 166이 나와야 한다. `rune_exact`는 오독만 없앴고 `rune_price`는 이미 읽은 줄을 가격으로 바꾼다.
- **`datapack`**은 매번 `DataPack::load`로 로컬 디렉터리를 읽고 패치, 지역, 젬, 베이스 수를 확인한다. 기본 [미니 팩](../crates/core/tests/fixtures/datapack-mini)은 형식 1, 패치 `3.29.3.4`, 지역 37개, 젬 104개, 베이스 0개다. `pack_reindex`는 가변 접근으로 기존 색인을 해제하고 영어 젬 이름 하나를 조회해 색인을 다시 만든다. ID 복제와 이전 색인 해제도 포함한다.
- **`search_strings`**는 `Entry::wheel`과 `Entry::render`로 한국어 템플릿의 1~100을 순회한다. 출력 합계는 5,692 B다. `vendor_regex`는 젬 ID 104개로 시작과 끝을 고정한 패턴 7개를 만든다. 250자 제한과 결과 전체를 비교한다. 정규식 컴파일과 게임 내 검색은 제외했다.
- **`pob`**에서는 [URL 안전 Base64 코드](../crates/core/tests/fixtures/pob/urlsafe_unpadded.txt) 42,743 B를 압축 해제한 결과가 [고정 XML](../crates/core/tests/fixtures/pob/fixed_build.xml) 268,702 B와 일치한다. `pob::parse`의 전체 결과를 직접 XML을 읽은 결과와 비교한다. 스킬 세트 9개, 트리 9개, 젬 170개, 경고 0건이다.
- **`item_map`**은 [한영 지도 문구](../crates/core/tests/fixtures/poe1-map-mod-lines.txt)를 언어별 247줄씩 최대 6줄로 묶어 한국어 머리말이 있는 CRLF 아이템 84개를 만든다. `item_text::parse`와 `map_info::parse_map`을 차례로 호출한다. 모두 16등급, 수량 +72%다. T17 보상 18줄을 제외해 명시 속성 476줄, 규칙 일치 278건, 미인식 0줄이다. 같은 규칙에 해당하는 줄은 지도 안에서 합쳐진다.

### 공개 팩 재현

[공개 배포본](https://github.com/zmtq05/Exile-GPUI/releases/tag/datapack)의 ZIP과 `meta.json` 및 내부 987개 파일의 해시를 확인했다.
아래 경로에 각각 압축을 풀어 원본 그대로 측정했다. 다른 경로를 사용하면 경로 문자열의 할당량이 달라질 수 있다.

```sh
cargo run -p exile-core --example perf_bench --release -- --detail --raw --pack poe1 tools/extract/.cache/pack-poe1/datapack
cargo run -p exile-core --example perf_bench --release -- --detail --raw --pack poe2 tools/extract/.cache/pack-poe2/datapack-poe2
```

| 형식 3 ZIP | SHA-256 | 지역 / 젬 / 베이스 | 로드 시 읽는 JSON |
|---|---|---:|---:|
| `datapack-poe1-f3-3.30.0.9.2-51568492.zip` | `51568492d4a76f92acbe6334da43ce23b7a5bc621ad39782998679dd845644d8` | 165 / 706 / 4,541 | 12개, 2,122,267 B |
| `datapack-poe2-f3-1.0.1.2.2-1cc61719.zip` | `1cc61719ce0a17df2b127ac7922babec0bade601a278c7e2dc82e551f0652e73` | 558 / 1,494 / 2,940 | 5개, 2,204,701 B |

로드 중 읽는 파일은 `meta.json`과 로더가 선택하는 실제 JSON 파일을 합산했다. 미니 팩은 6개, 92,856 B다.
그림과 개별 패시브 트리, 가이드 TOML 파싱, ZIP 압축 해제와 네트워크 전송은 측정에 들어가지 않는다.

## 대조군

`--detail`로 같은 자료에서 한 단계만 실행했다. 시간은 최초 5회에서 실행별 중앙값과 p95를 구한 뒤 **각 열의 중앙값**을 썼다.
로그, 검색, PoB, 아이템의 두 단계별 요청 수와 B를 더하면 각각 전체와 일치한다.
단계를 따로 재면 캐시 상태와 실행 순서가 다르므로 시간은 더해서 해석하지 않는다.

| 작업 | 중앙값 µs | p95 µs | 요청 횟수 | 요청 B | 그중 재할당 |
|---|---:|---:|---:|---:|---:|
| `tail_only` | 16,290.985 | 18,246.785 | 80,133 | 17,311,029 | 122 |
| `parse_only` | 13,005.507 | 14,853.117 | 50,000 | 450,000 | 0 |
| `rune_exact` | 166.821 | 317.222 | 114 | 588,871 | 39 |
| `rune_price` | 1.042 | 1.106 | 14 | 580 | 0 |
| `pack_reindex` | 57.372 | 67.941 | 604 | 56,826 | 0 |
| `template_only` | 6.573 | 6.734 | 100 | 5,692 | 0 |
| `vendor_only` | 22.402 | 22.861 | 146 | 13,320 | 20 |
| `decode_only` | 211.395 | 293.127 | 17 | 1,128,154 | 14 |
| `xml_only` | 1,436.989 | 1,983.963 | 3,627 | 299,027 | 450 |
| `item_only` | 149.899 | 302.256 | 336 | 7,224 | 0 |
| `map_only` | 423.567 | 635.296 | 1,350 | 538,393 | 653 |
| `pack_reindex` PoE1 | 3,464.065 | 4,330.432 | 32,146 | 2,732,085 | 242 |
| `pack_reindex` PoE2 | 3,165.251 | 4,810.910 | 26,123 | 2,330,868 | 151 |

## 다음 최적화 순서

현재 작업량과 호출 단위를 기준으로 정한 실험 순서다. 실제 사용 빈도나 최적화 후의 속도는 측정하지 않았다.

1. **로그를 읽을 때 완성된 줄을 빌려서 파싱한다.**
   [log/tail.rs](../crates/core/src/log/tail.rs)의 `TailState::on_bytes`가 청크별 `Vec<String>`을 만들고 `push_line`이 `from_utf8_lossy(...).into_owned()`로 80,000줄을 복사한다. CRLF를 빼면 문자열 자체가 9,840,000 B다. 이 환경에서 24 B짜리 `String` 슬롯이 청크마다 4개부터 두 배씩 늘어나는 비용은 총 7,470,144 B다. 부분 줄 버퍼에 해당하는 나머지 885 B까지 합치면 `tail_only`의 17,311,029 B와 맞는다. 전체 요청량의 97.5%다.
   [log/parse.rs](../crates/core/src/log/parse.rs)의 `parse_area`, `parse_notice`, `parse_npc_dialogue`가 소유하는 이름은 별도로 50,000회, 450,000 B다.
   CPU 표본 339개 중 `on_bytes`에 92개, `Utf8Chunks::next`에 83개가 잡혔다. 완성된 줄을 콜백으로 전달하고 경계에 걸친 줄에만 임시 버퍼를 쓰는 방식을 먼저 비교한다. CRLF, 잘린 UTF-8, 초과 길이와 회전 처리는 기존 결과를 유지해야 한다.

2. **룬 검색은 후보별 거리 계산과 이미지 버퍼를 따로 개선한다.**
   [rune_ninja/reading.rs](../crates/core/src/rune_ninja/reading.rs)의 `Readings::add`에서 오독은 `Distances::measure`로 간다. 같은 획을 두 번째 읽을 때는 캐시를 쓴다. [PriceIndex::build](../crates/core/src/rune_ninja.rs)가 목록 232개에 보정 이름과 가격 키를 합치고 중복을 제거하면 후보가 234개다.
   `Strokes::distance`의 `f32` 작업 행은 후보별 획 수에 1을 더한 길이다. 이 입력에서 합계 4,223칸, 16,892 B다. 점수 벡터 936 B를 합치면 관측한 순증가 17,991 B 중 17,828 B를 설명한다. 행을 한 번 확보해 재사용하고, 최선과 차선의 거리 및 동점 판정을 보존하며 계산량을 줄일 수 있는지 시험한다.
   CPU 표본 433개 중 거리에 267개, [rune_ninja/ink.rs](../crates/core/src/rune_ninja/ink.rs)의 `Ink::draw`에 95개가 잡혔다. 정확한 표기도 전체 B의 97.0%를 요청한다. `Ink::new`의 밝기·진하기 배열과 `draw`의 가로 보간 배열 및 BGRA 버퍼를 같은 스캔 안에서 재사용하는 실험이 적합하다. 이미 읽은 한 줄의 가격 평가만 하면 580 B다.

3. **팩 로드에서는 이름과 ID 복제부터 줄인다.**
   [datapack/load.rs](../crates/core/src/datapack/load.rs)의 `DataPack::load`는 `read_text`로 파일 문자열을 만들고 `read_json`에서 메타데이터에 기록된 해시를 확인한 뒤 `parse`로 소유 문자열과 맵을 만든다. 이어 `Indexes::build`가 `base_by_ko`, `bases_by_class`, 젬 색인에 이름과 ID를 복제한다. 공개 팩에서 `pack_reindex`는 전체 요청 수의 41.3%와 36.2%, B의 33.4%와 30.0% 규모다. PoE1과 PoE2 순이다.
   공개 팩의 CPU 표본에서는 SHA-256 처리가 57/276개와 78/332개, UTF-8 변환이 37/276개와 47/332개였다. 미니 팩은 메타데이터에 해시가 있는 파일이 3 B뿐이다. 무결성 검사를 유지하고 원본 레코드의 위치를 공유하는 색인과 크기를 미리 잡은 맵을 공개 팩에서 비교한다. 동명 베이스 판정과 가변 접근 후 색인 재생성도 검증한다.

4. **PoB의 처리 시간은 XML에서, 요청 바이트는 압축 해제에서 먼저 본다.**
   [pob/xml.rs](../crates/core/src/pob/xml.rs)의 `parse_xml`과 `Document::element`가 CPU 표본 402개 중 각각 147개, 47개다. 특히 문서 전체의 허용 문자를 검사하는 61행에 96개가 대응한다. `xml_only`는 전체 3,644회 중 3,627회를 쓴다. 허용 문자를 검사하는 ASCII 구간을 묶어 처리해도 비정상 문자의 첫 오프셋과 속성 검증 결과가 같은지 본다.
   [pob/decode.rs](../crates/core/src/pob/decode.rs)의 `decode`는 Base64 버퍼를 만든 뒤 빈 `Vec`을 `read_to_end`로 키운다. `decode_only`의 14회 재할당을 포함한 요청량은 전체 B의 79.0%다. 압축 입력 크기로 제한된 초기 용량을 추정하는 실험은 작은 빌드에서도 확인하고 XML 64 MiB 상한과 초과 감지를 유지한다.

5. **지도마다 만드는 빈 규칙 슬롯을 줄인다.**
   [map_info.rs](../crates/core/src/map_info.rs)의 `parse`는 `vec![None; rules.len()]`을 만든다. 이 빌드에서 `Option<MatchedMod>`는 64 B다. 84 × 77 × 64 = 413,952 B로 `map_only`의 76.9%다. 줄 목록, 정규화 버퍼와 일치한 원문 복제도 남는다. [item_text.rs](../crates/core/src/item_text.rs)의 `without_unusable_banner`와 `parse`를 합친 `item_only`는 7,224 B다.
   CPU 표본 378개 중 `map_info::parse` 81개, `item_text::parse` 63개, 겹치는 패턴 탐색 57개였다. 규칙마다 작은 인덱스만 두고 일치한 항목을 따로 모으는 방식을 비교한다. 같은 위험도의 규칙 순서와 여러 원문 줄을 보존해야 한다.

6. **상인 정규식은 반복해서 만드는 경우에만 캐시를 검토한다.**
   [search_strings.rs](../crates/core/src/search_strings.rs)의 `Entry::render`는 결과 길이에 맞춰 한 번씩 할당했다. [regex.rs](../crates/core/src/regex.rs)의 `vendor_regex`와 `anchored_patterns`는 ID와 정렬 대상 벡터, 영문 중복 확인용 집합, 이스케이프한 토큰과 패턴을 만든다. CPU 표본 332개 중 `vendor_regex`에 147개, `escape_into`에 43개, `render`에 24개가 대응했다. 반복 호출이 확인되면 팩과 젬 ID별 토큰 재사용부터 비교한다. 250자 제한, 한영 선택과 보조 젬 접미사 처리를 그대로 검사한다.

## 환경과 CPU 측정 방법

Linux 6.18.64 x86-64 KVM, Xeon Platinum 8370C 2.80 GHz, `nproc` 5, CPU 한도 4코어, 메모리 한도 16 GiB.
측정한 커밋의 [rust-toolchain.toml](../rust-toolchain.toml)에 고정된 rustc(`0ef1bc386`)와 Cargo(`3acc79c0c`), LLVM 23.1.5를 사용했다. 워크스페이스 release 설정은 thin LTO, codegen-units 1, line-tables-only다.
1분 부하 평균은 최초 5회에서 1.58→1.43, 추가 5회에서 0.91→0.96이었다. 각 측정 구간에 cgroup의 `nr_throttled` 증가는 없었다. CPU 고정은 하지 않았다.
두 구간의 실행 파일 SHA-256은 `6fcd4199c5cfc89a08499e4cc4588ab2039f7da1310a05eff3ebce65ba398e3c`로 같았다.
Windows의 실제 OCR, 클립보드, 프레임 지연으로 이 수치를 환산할 수는 없다.

CPU는 GNU/Linux에서 별도 바이너리를 링크해 사례별로 약 5초씩 측정했다. 다음은 룬 검색의 예다.

```sh
cargo rustc -p exile-core --example perf_bench --release -- -C link-arg=-pg
bench="$PWD/target/release/examples/perf_bench"
profile_dir=$(mktemp -d)
(cd "$profile_dir" && "$bench" --profile rune_ninja)
gprof --demangle=rust -b -p "$bench" "$profile_dir/gmon.out"
cargo run -p exile-core --example perf_bench --release
```

`--profile`에는 표의 작업 이름을 넣는다. 공개 팩은 `--profile datapack`과 `--pack`을 함께 쓴다.
GNU gprof 2.44의 100 Hz 히스토그램에서 값이 있는 4 B 구간의 중앙 주소를 `nm -n -S --demangle=rust`의 함수 범위와 `addr2line -f -i --demangle=rust`의 소스 행에 대조했다.
지도 파서처럼 인접한 함수에 집계된 경우에는 주소 범위를 따랐다.
표본 수는 실행 파일 안에서 관측된 명령의 분포다. 함수 호출 횟수나 경과 시간의 비율로 해석할 수 없다.
프로필에는 예열, 준비 및 반환값 해제도 들어가고 공유 라이브러리와 커널 시간은 충분히 나타나지 않는다. CPU 진단 후 일반 release 바이너리의 해시가 원래와 같고 여섯 경로의 결과가 모두 검증되는지 확인했다.
