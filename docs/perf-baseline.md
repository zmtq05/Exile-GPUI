# 성능 기준선과 재현 방법

[exile-core](#exile-core) · [추출기와 Python 파이프라인](#추출기와-python-파이프라인) · [도구 재현 절차](#같은-입력으로-재실행하기)

모든 명령은 저장소 루트에서 실행한다. 회귀를 확인할 때는 같은 입력으로 출력과 메모리 사용량을 먼저 대조한 뒤, 두 버전을 번갈아 실행한다. 한 번의 p95나 관측 범위의 상한만으로 회귀를 판정하기 어렵다.

- **측정 환경**은 Linux 6.18.64 x86-64 KVM, Xeon Platinum 8370C 2.80 GHz, 논리 CPU 5개, CPU 한도 4코어, 메모리 한도 16 GiB다. CPU를 고정하지 않았다.
- **전후 수치와 채택·제외 근거**는 [작업 로그](../worklog-tools-perf.tsv)의 `cycle`로 찾는다. Rust는 `RS01`–`RS03`, 도구별 실험은 `OPT01`–`OPT14`, 전체 비교와 재현은 `OPT16`–`OPT17`에 있다. `OPT19 보충`은 각 실험에 옮겨 적은 상세 기록이다.

## exile-core

2026-12-29 UTC · `512e95f7` · [측정 코드](../crates/core/examples/perf_bench.rs) · [고정 도구 체인](../rust-toolchain.toml)

첫 명령은 저장소의 테스트 자료로 여섯 작업을 측정한다. `--detail`은 단계별 대조군을, `--raw`는 반복별 시간(ns)과 할당 통계를 추가한다.

```sh
cargo run -p exile-core --example perf_bench --release
cargo run -p exile-core --example perf_bench --release -- --detail --raw
cargo test -p exile-core --example perf_bench
```

| 작업 | 중앙값 µs [5회 범위] | p95 µs [5회 범위] | 할당 횟수 | 요청 B | 그중 재할당 횟수 |
|---|---:|---:|---:|---:|---:|
| `client_log` | 30,220.908 [28,928.5–30,220.9] | 70,607.376 [31,114.1–70,607.4] | 130,133 | 17,761,029 | 122 |
| `rune_ninja` | 482.454 [472.6–609.2] | 705.656 [667.8–903.8] | 349 | 606,862 | 39 |
| `datapack` | 362.538 [335.9–370.1] | 529.962 [416.8–664.4] | 2,860 | 308,595 | 83 |
| `search_strings` | 31.427 [29.8–31.4] | 94.305 [34.9–94.3] | 246 | 19,012 | 20 |
| `pob` | 1,733.044 [1,625.8–1,898.5] | 2,066.241 [1,919.2–2,431.2] | 3,644 | 1,427,181 | 464 |
| `item_map` | 708.421 [677.3–718.5] | 1,145.045 [836.4–1,145.0] | 1,686 | 545,617 | 653 |
| PoE1 공개 팩 | 10,165.706 [10,165.7–10,881.2] | 11,745.741 [11,745.7–19,497.6] | 77,863 | 8,189,287 | 887 |
| PoE2 공개 팩 | 9,112.675 [8,576.4–10,966.4] | 12,733.524 [11,170.3–13,794.8] | 72,236 | 7,759,819 | 186 |

- 작업마다 3회 예열한 뒤 **시간 1회와 할당 1회를 한 쌍으로 20회** 반복한다. 표는 첫 실행에서 시간을 정렬해 구한 중앙값(10·11번째 평균)과 p95(19번째)다. 대괄호는 같은 바이너리로 5번 실행해 얻은 각 통계의 최솟값과 최댓값이다.
- `Instant`로 잴 때 카운터 덧셈을 끈다. 입력 준비, 반환값 검증·해제와 출력은 측정에서 뺀다. 함수 안에서 만든 임시 객체 해제는 포함한다.
- 전역 할당기는 모든 스레드의 성공한 `alloc`, `alloc_zeroed`, `realloc`을 센다. 요청 B는 누적 요청량이며 재할당마다 목표 크기 전체를 더한다. 세 할당 지표는 반복마다 같았다. 시작할 때 할당 3회(재할당 1회 포함), 208 B가 잡히는지 확인한다.

### 입력과 최적화 우선순위

1. **로그** — 합성 `Client.txt` 10,000,000 B를 열 번에 나눠 80,000줄과 이벤트 50,000개를 파싱한다. 파일 감시와 디스크 읽기는 제외한다. [`TailState::on_bytes`와 `push_line`](../crates/core/src/log/tail.rs)의 줄 복사와 버퍼 확장에 17,311,029 B(97.5%)가 든다. 청크 경계의 줄만 복사하는 방식을 먼저 비교한다.
2. **룬 시세** — 200×52 합성 이미지에서 OCR 응답만 고정한다. 후보 234개를 비교해 오독 한 글자를 고치고 시세 합계 166을 확인한다. 정확한 표기보다 할당이 235회 늘며, [`Strokes::distance`의 작업 행과 `Distances::measure`의 점수 벡터](../crates/core/src/rune_ninja/reading.rs)가 증가분 17,991 B 중 17,828 B를 차지한다. 후보 간 작업 행을 재사용해 본다.
3. **팩 로드** — `DataPack::load`로 로컬 JSON을 읽고 해시를 확인한다. [미니 팩](../crates/core/tests/fixtures/datapack-mini)은 지역 37개, 젬 104개, 베이스 0개다. 공개 팩의 색인 재생성 요청량은 전체 로드의 PoE1 33.4%, PoE2 30.0%다. [`Indexes::build`](../crates/core/src/datapack/load.rs)에서 이름과 ID 복제량을 줄이는 실험에는 공개 팩을 쓴다.
4. **PoB** — [코드](../crates/core/tests/fixtures/pob/urlsafe_unpadded.txt) 42,743 B를 [XML](../crates/core/tests/fixtures/pob/fixed_build.xml) 268,702 B로 풀고 스킬 세트 9개, 젬 170개를 확인한다. [`parse_xml`](../crates/core/src/pob/xml.rs) 단계에 할당 3,627회가 집중된다. [`decode`](../crates/core/src/pob/decode.rs)는 `read_to_end`로 버퍼를 키우는 비용을 포함해 1,128,154 B를 요청한다. XML 크기 상한을 유지하며 초기 용량을 조정해 본다.
5. **아이템과 지도** — [한영 문구](../crates/core/tests/fixtures/poe1-map-mod-lines.txt)로 만든 아이템 84개에서 명시 속성 476줄, 규칙 일치 278건, 미인식 0줄을 확인한다. [`map_info::parse`](../crates/core/src/map_info.rs)의 빈 규칙 슬롯만 84 × 77 × 64 = 413,952 B다. 규칙 순서를 유지하며 일치 항목만 보관해 본다.
6. **검색식** — [`Entry::render`](../crates/core/src/search_strings.rs)로 값 1~100을 순회하고 젬 104개로 250자 이하 패턴 7개를 만든다. 컴파일과 검색은 제외한다. [`vendor_regex`](../crates/core/src/regex.rs)가 정렬·중복 검사·이스케이프와 패턴 생성에 13,320 B를 쓴다. 반복 호출이 많으면 젬별 토큰 재사용을 검토한다.

### 공개 팩 재현

[배포본](https://github.com/zmtq05/Exile-GPUI/releases/tag/datapack)의 ZIP 해시를 확인하고 아래 경로에 푼다. 경로 길이에 따라 할당량이 달라질 수 있다.
측정에는 로더가 고른 JSON과 `meta.json`만 포함한다. 다운로드, 압축 해제, 그림과 가이드 로드는 제외한다.

```sh
cargo run -p exile-core --example perf_bench --release -- --detail --raw --pack poe1 tools/extract/.cache/pack-poe1/datapack
cargo run -p exile-core --example perf_bench --release -- --detail --raw --pack poe2 tools/extract/.cache/pack-poe2/datapack-poe2
```

| 형식 3 ZIP | SHA-256 | 지역 / 젬 / 베이스 | 로드 시 읽는 JSON |
|---|---|---:|---:|
| `datapack-poe1-f3-3.30.0.9.2-51568492.zip` | `51568492d4a76f92acbe6334da43ce23b7a5bc621ad39782998679dd845644d8` | 165 / 706 / 4,541 | 12개, 2,122,267 B |
| `datapack-poe2-f3-1.0.1.2.2-1cc61719.zip` | `1cc61719ce0a17df2b127ac7922babec0bade601a278c7e2dc82e551f0652e73` | 558 / 1,494 / 2,940 | 5개, 2,204,701 B |

<details>
<summary>단계별 대조군과 CPU 프로필 재현</summary>

`--detail`은 같은 입력에서 각 단계의 비용을 따로 잰다. 5번의 실행에서 얻은 중앙값과 p95의 중앙값을 각각 표시했다.
단계마다 실행 순서와 캐시 상태가 달라 시간을 더해도 전체 시간과 일치하지 않는다. `pack_reindex`에는 기존 색인 해제와 젬 ID 복제도 포함한다.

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

빌드는 rustc `0ef1bc386`, Cargo `3acc79c0c`, LLVM 23.1.5, thin LTO, codegen-units 1, line-tables-only를 사용했다.
GNU/Linux에서 별도 바이너리를 링크해 `--profile` 뒤의 작업을 약 5초간 실행한다. 공개 팩은 `--profile datapack`에 `--pack`을 함께 쓴다.

```sh
cargo rustc -p exile-core --example perf_bench --release -- -C link-arg=-pg
bench="$PWD/target/release/examples/perf_bench"
profile_dir=$(mktemp -d)
(cd "$profile_dir" && "$bench" --profile rune_ninja)
gprof --demangle=rust -b -p "$bench" "$profile_dir/gmon.out"
cargo run -p exile-core --example perf_bench --release
```

GNU gprof 2.44의 100 Hz 표본은 실행 파일 안의 명령 분포를 보여 준다. 예열과 반환값 해제도 포함하며 공유 라이브러리와 커널 시간은 일부만 잡힌다.
인접 함수의 경계는 `nm -n -S --demangle=rust`와 `addr2line -f -i --demangle=rust`로 확인한다.

</details>

## 추출기와 Python 파이프라인

2026-12-30 UTC · `72ec2e5c` · Node 22.18.0 + npm 11.19.1 또는 Node 24.22.3 · CPython 3.12.14

추출기와 RePoE는 `e74b12c1`에서 측정했다. 해당 실행 코드는 기준 커밋 `72ec2e5c`과 같다.
명령별 시간은 새 프로세스를 띄우기 직전부터 Linux `wait4`가 반환될 때까지 잰다. CPU 시간은 사용자 시간과 커널 시간의 합이다.
대괄호는 개별 표본의 최솟값과 최댓값이다. 최대 RSS는 실행 중 가장 큰 상주 메모리의 중앙값이다.
명령 두 개의 합계는 **회차별로 시간을 더하고 최대 RSS는 큰 쪽을 택한 뒤** 통계를 구한다. 설치와 결과 대조는 제외한다.

### 표와 아이콘

Node 22에서는 [CI](../.github/workflows/datapack.yml)처럼 `npm run`으로 표 다음에 아이콘을 추출한다. Node 24에서는 `node --import tsx`로 직접 실행한다. 실행 방식과 캐시 조건이 같은 행끼리 비교한다.

- **캐시를 채운 경우**는 3회 예열 후 20회씩 잰다. p95는 19번째 값이다.
- **빈 캐시**에서는 CDN 응답을 로컬에서 재생한다. 파일 동기화와 교체를 포함하고 인터넷 지연은 제외한다. Node 22는 두 명령이 캐시를 공유하며 3회 예열 후 12회, Node 24는 명령마다 캐시를 비우고 1회 예열 후 9회 측정한다. 두 조건 모두 p95는 최댓값이다.

| 실행 | 번들 캐시 | 작업 | 중앙값 [범위] ms | p95 ms | 최대 RSS MiB |
|---|---|---|---:|---:|---:|
| Node 22 · PoE1 | 채움 | 표 + 아이콘 | 6,969 [5,796–9,648] | 7,873 | 222 |
| Node 22 · PoE2 | 채움 | 표 + 아이콘 | 5,348 [4,242–7,443] | 6,924 | 251 |
| Node 24 · PoE1 | 채움 | 표 + 아이콘 | 5,231 [3,603–6,060] | 5,746 | 205 |
| Node 24 · PoE2 | 채움 | 표 + 아이콘 | 3,447 [2,457–4,423] | 3,989 | 208 |
| Node 22 · PoE1 | 비움 | 표 + 아이콘 | 7,852 [6,647–9,898] | 9,898 | 217 |
| Node 22 · PoE2 | 비움 | 표 + 아이콘 | 6,841 [6,264–9,469] | 9,469 | 275 |
| Node 24 · PoE1 | 비움 | 표 | 6,405 [5,250–9,262] | 9,262 | 237 |
| Node 24 · PoE1 | 비움 | 아이콘 | 2,387 [1,661–4,134] | 4,134 | 225 |
| Node 24 · PoE2 | 비움 | 표 | 4,075 [3,118–6,722] | 6,722 | 239 |
| Node 24 · PoE2 | 비움 | 아이콘 | 3,591 [2,622–4,183] | 4,183 | 332 |

<details>
<summary>캐시를 채운 상태의 명령별 시간과 메모리</summary>

| 작업 | 중앙값 [범위] ms | p95 ms | CPU 중앙값 ms | 최대 RSS [범위] MiB |
|---|---:|---:|---:|---:|
| Node 22 · PoE1 표 | 5,007 [4,161–7,330] | 5,559 | 5,998 | 222 [199–231] |
| Node 22 · PoE1 아이콘 | 1,898 [1,470–2,318] | 2,314 | 2,424 | 217 [209–225] |
| Node 22 · PoE2 표 | 3,124 [2,349–4,724] | 4,457 | 3,948 | 197 [186–208] |
| Node 22 · PoE2 아이콘 | 2,040 [1,683–2,719] | 2,632 | 2,608 | 251 [244–257] |
| Node 24 · PoE1 표 | 4,167 [2,782–4,735] | 4,580 | 4,917 | 205 [192–244] |
| Node 24 · PoE1 아이콘 | 1,085 [673–1,403] | 1,380 | 1,505 | 177 [175–181] |
| Node 24 · PoE2 표 | 2,288 [1,450–2,713] | 2,602 | 2,714 | 153 [146–160] |
| Node 24 · PoE2 아이콘 | 1,315 [904–1,710] | 1,522 | 1,618 | 208 [206–215] |
| Node 24 · 경로 | 436 [317–509] | 498 | 511 | 67 [65–68] |

</details>

두 게임의 표·설명·아이콘·매니페스트 148개(223,138,888 B)를 경로와 해시로 확인한다. 캐시를 채운 경우 표 메타데이터의 수집 시각이 매번 바뀌는지도 검사한다.
PoE1 표는 [`writeTable`의 JSON 직렬화](../tools/extract/src/table_data.ts), PoE2 표와 두 게임 아이콘은 [`readIndex`](../tools/extract/src/bundles.ts)를 먼저 살펴본다.

### 에센스와 지도 모드

`python3 -B`와 `--output`으로 Git 출처 확인, 임시 파일 동기화와 교체까지 포함해 3회 예열 후 20회씩 잰다.
[에센스 149줄](../crates/core/data/essences-poe1.txt)과 [지도 모드 496줄](../crates/core/tests/fixtures/poe1-map-mod-lines.txt)은 출처까지 바이트 단위로 대조한다.
파싱 비용은 [`repoe_tables.py`](../tools/essences/repoe_tables.py)의 `JSONDecoder.raw_decode`와 중복 키를 검사하는 `checked_object`에서 확인한다.

| 작업 | 중앙값 [범위] ms | p95 ms | CPU 중앙값 ms | 최대 RSS [범위] MiB |
|---|---:|---:|---:|---:|
| 에센스 | 789 [685–1,215] | 1,206 | 783 | 19 [19–19] |
| 지도 모드 | 1,226 [1,088–1,762] | 1,585 | 1,219 | 18 [18–19] |

### 시세 파일 생성과 배포 전 검증

시세 생성과 [배포 전 검증](../.github/workflows/market-mirror.yml)을 별도 프로세스로 차례로 실행한 값이다. [`bench_workflow.py`](../tools/market-mirror/bench_workflow.py)로 두 단계를 재현한다.
3회 예열 후 40회 측정하고 38번째 값을 p95로 쓴다. 시작 비용, 입력 읽기, 쓰기와 동기화, 두 파일을 다시 여는 비용이 포함된다.

| 작업 | 전체 중앙값 [범위] ms | p95 ms | 검증 중앙값 ms | 최대 RSS KiB |
|---|---:|---:|---:|---:|
| 갱신 + 검증 | 263.6 [207.5–436.2] | 426.7 | 88.8 | 17,672 |
| 복구 + 검증 | 260.0 [198.2–492.1] | 375.4 | 94.3 | 17,416 |

두 게임의 리그 목록 2개와 게임별 네 리그의 시세 92개를 로컬에서 재생한다. 갱신에서는 24개, 복구에서는 94개 요청을 실패시킨다.
두 경우 모두 응답 68개, 1,715행을 처리하고 수집 시각을 포함한 출력 952,936 B를 확인한다. HTTP 대기와 배포는 제외한다.

[`bench_replay.py`](../tools/market-mirror/bench_replay.py)는 프로세스 시작과 외부 검증을 제외한다. 5회 평균을 한 표본으로 삼고, 세 번의 실행에서 각각 3표본 예열 후 20표본을 모았다. p95는 총 60개 중 57번째 값이다.
`main`은 파일 동기화까지 포함한다. 복구 p95는 재측정마다 변동이 커 개선 여부를 판단하기 어렵다.

| 프로세스 내부 작업 | 중앙값 [범위] ms | p95 ms |
|---|---:|---:|
| 응답 검증만 | 14.87 [11.86–33.12] | 27.44 |
| 갱신 | 44.31 [30.70–86.68] | 60.56 |
| 오프라인 복구 | 43.78 [30.74–135.27] | 81.52 |

### 다른 시세 파일로 비교하기

`PREVIOUS`에 `poe1.json`과 `poe2.json`이 있는 디렉터리를 지정한다. 아래 명령은 현재 작업 트리와 `b2720be6`를 비교한다.
입력 날짜나 응답 수가 달라지면 같은 파일로 실행한 두 결과끼리 비교한다.

```sh
old=$(mktemp -d)
git show b2720be6:tools/market-mirror/build_mirror.py > "$old/build_mirror.py"
python3 -B tools/market-mirror/bench_workflow.py "$PREVIOUS" --baseline "$old/build_mirror.py" --raw
python3 -B tools/market-mirror/bench_replay.py "$PREVIOUS" --baseline "$old/build_mirror.py" --raw
```

### 같은 입력으로 재실행하기

Linux의 Bash에서 **측정할 작업의 변수만** 절대 경로로 `export`한다. 첫 스크립트는 `git archive`로 `b2720be6`와 `72ec2e5c`을 따로 풀어 실행 순서를 매회 바꾼다.
두 커밋이 모두 로컬에 있어야 한다. 첫 스크립트의 `72ec2e5c` 행과 시세 로그의 `current` 행을 기준선과 비교한다. 출력의 RSS는 KiB이므로 MiB 표와 비교할 때는 1,024로 나눈다.

| 작업 | 필요한 입력 |
|---|---|
| 표와 아이콘 | `CACHE` 아래 `3.30.0.9.2`와 `poe2/1.0.1.2.2`에 각각 `_.index.bin`과 번들을 둔다. `SCHEMA`는 [고정한 스키마](../tools/extract/schema/source.json)의 `schema.min.json` 파일이다. |
| 에센스 | `ESSENCES`는 [RePoE](https://github.com/repoe-fork/repoe-fork.github.io) `d106df28700db65c33d74306033763ca93114d7d`의 `data` 디렉터리다. |
| 지도 모드 | `MAPS`는 RePoE `3d39e5ceb9d593976afd17cf5354f940990d082a`의 `data` 디렉터리다. |
| 시세 | `PREVIOUS`는 `market-data` 브랜치의 `dist`에서 보관한 `poe1.json`과 `poe2.json`이 있는 디렉터리다. 2026-12-29 UTC 기준 생성 시각은 각각 04:43:02와 04:43:07이다. |

- 추출기만 재려면 `unset ESSENCES MAPS PREVIOUS`를 실행한다. Node 22는 `unset DIRECT`, Node 24는 `export DIRECT=1`을 사용한다. 후자는 경로 추출도 측정한다.
- RePoE만 재려면 `unset CACHE SCHEMA PREVIOUS`를 실행한다. Node와 npm은 필요 없다. 수정하지 않은 Git 체크아웃에서 `git log -1 --format=%h`가 각각 `d106df2`, `3d39e5c`인지 확인한다.
- 시세 브랜치는 배포마다 교체된다. 당시 파일이 없으면 `unset PREVIOUS`로 건너뛰고 [다른 시세 파일](#다른-시세-파일로-비교하기)로 따로 잰다.

<details>
<summary>1. 선택한 입력 검증과 측정 스크립트</summary>

처음 출력한 임시 경로(`work`)에 작업 사본과 `samples.json`을 남긴다. 추출기를 선택하면 각 사본에서 `npm ci`를 실행한다.
아래 해시와 RePoE 커밋, 비교 버전별 결과 파일을 대조한다.

| 입력 | SHA-256 |
|---|---|
| 스키마 | `6f25e6da3117e96baa476754546331263607fbd37a42a84478ca1733282c32eb` |
| PoE1 색인 | `acba52398aed46282a643b6478a3d74cc82d52de31330ca78ee89dae3997a61e` |
| PoE2 색인 | `54e351e41af084d7a425dd2566285ece5ff8f0ceed04c5207e1c4e489e69e59f` |
| `poe1.json` | `acedb6e32fa4c28f36ca785a8ffec01b7c5f93888cfdf2f1a0957f3519c294ad` |
| `poe2.json` | `4cda1639e87287476758c41b8e43e89e143b1b15776964321ed883f15444c4bd` |

출력 순서는 시간(ms), CPU(ms), 최대 RSS(KiB)다. 각 항목은 중앙값·p95·최솟값·최댓값 순이고 `lower`는 값이 줄어든 쌍의 수다.
`tables + assets`가 두 명령의 합계다. 시세를 선택하면 `market-1.log`부터 `market-3.log`와 `market-workflow.log`를 남긴다.
간이 검사 `check`에는 부모 프로세스 메모리가 섞일 수 있어 검증 단계의 RSS는 `market-workflow.log`에서 읽는다.

```bash
set -euo pipefail
if [[ -n ${CACHE:-} || -n ${SCHEMA:-} ]]; then
  : "${CACHE:?CACHE is required}" "${SCHEMA:?SCHEMA is required}"
  sha256sum -c - <<PINS
6f25e6da3117e96baa476754546331263607fbd37a42a84478ca1733282c32eb  $SCHEMA
acba52398aed46282a643b6478a3d74cc82d52de31330ca78ee89dae3997a61e  $CACHE/3.30.0.9.2/_.index.bin
54e351e41af084d7a425dd2566285ece5ff8f0ceed04c5207e1c4e489e69e59f  $CACHE/poe2/1.0.1.2.2/_.index.bin
PINS
fi
if [[ -n ${PREVIOUS:-} ]]; then
  sha256sum -c - <<PINS
acedb6e32fa4c28f36ca785a8ffec01b7c5f93888cfdf2f1a0957f3519c294ad  $PREVIOUS/poe1.json
4cda1639e87287476758c41b8e43e89e143b1b15776964321ed883f15444c4bd  $PREVIOUS/poe2.json
PINS
fi
if [[ -z "${CACHE:-}${ESSENCES:-}${MAPS:-}${PREVIOUS:-}" ]]; then
  echo "No input selected" >&2
  exit 2
fi
work=$(mktemp -d)
work=$(cd "$work" && pwd)
echo "$work"
for rev in b2720be6 72ec2e5c; do
  mkdir "$work/$rev"
  git archive "$rev" tools/extract tools/essences tools/map-mods tools/market-mirror \
    crates/core/data/essences-poe1.txt crates/core/tests/fixtures/poe1-map-mod-lines.txt | tar -x -C "$work/$rev"
  if [[ -z ${CACHE:-} ]]; then continue; fi
  t="$work/$rev/tools/extract"
  npm ci --prefix "$t" --no-audit --no-fund
  cp "$SCHEMA" "$t/schema/schema.min.json"
  mkdir -p "$t/.cache/poe2"
  cp -R "$CACHE/3.30.0.9.2" "$t/.cache/"
  cp -R "$CACHE/poe2/1.0.1.2.2" "$t/.cache/poe2/"
done
python3 - "$work" "${CACHE:-}" "${ESSENCES:-}" "${MAPS:-}" "${PREVIOUS:-}" <<'PY'
from pathlib import Path
from statistics import median
import hashlib, json, math, os, subprocess, sys, time

if not __debug__:
    raise RuntimeError('verification requires assertions')

base = Path(sys.argv[1])
cache, essences, maps, previous = sys.argv[2:]
revs = ["b2720be6", "72ec2e5c"]
patches = {"poe1": "3.30.0.9.2", "poe2": "1.0.1.2.2"} if cache else {}
jobs = [(g, p, a) for g, p in patches.items() for a in ("tables", "assets")]
for folder, data, script, commit in [
    ("essences", essences, "poe1.py", "d106df28700db65c33d74306033763ca93114d7d"),
    ("map-mods", maps, "poe1_lines.py", "3d39e5ceb9d593976afd17cf5354f940990d082a"),
]:
    if data:
        head = subprocess.check_output(["git", "-C", data, "rev-parse", "HEAD"], text=True)
        assert head.strip() == commit, (folder, head)
        jobs.append((folder, Path(data), script))
if previous:
    jobs.append(("market-mirror", Path(previous), "check"))
if cache and os.getenv("DIRECT") == "1":
    jobs.append(("poe1", None, "routes"))

print("jobs", [(g, a) for g, _, a in jobs], flush=True)

check = """
import json, sys
from pathlib import Path
from build_mirror import FETCH_TYPES, check_groups, check_size
count = 0
for game in FETCH_TYPES:
    path = Path(sys.argv[1]) / (game + ".json")
    check_size(game, path.stat().st_size)
    groups = json.loads(path.read_bytes())["leagues"]
    check_groups(game, groups)
    count += sum(map(len, groups.values()))
print(count)
"""

def digest(path):
    with path.open("rb") as raw:
        return hashlib.file_digest(raw, "sha256").digest()

samples, expected, fetched = {}, {}, {}
trees = {
    ("poe1", "routes"): "c772a75941c8d712b91648aa2637bd9fe10c8c351d2195494f5998998dbd82c6",
    ("poe1", "tables"): "283644d998500834bb95bb23f7520785d3b6701f67fe5b25e9a8c3b4e50dba37",
    ("poe1", "assets"): "0d2dc1e0dcb5a914e158b1898e29ae89a5867b4a235a119ae3dee37fb60f7bde",
    ("poe2", "tables"): "d15b5a237fdee9b7f9dcf28f04738050e401678a28933af10d8610afdc1722f2",
    ("poe2", "assets"): "bd872cd5adf070a693fc7d023f0f50fbb9dfda012fc21b61830cec01244fac73",
}
for i in range(-2, 21):
    for game, source, task in jobs:
        for rev in (revs if i % 2 else revs[::-1]):
            root = base / rev
            tools = root / "tools"
            log = base / "cli.log"
            if task == "check":
                cwd = tools / game
                cmd = [sys.executable, "-B", "-c", check, source]
            elif task.endswith(".py"):
                cwd, dest = "/tmp", root / (task + ".txt")
                cmd = [sys.executable, "-B", tools / game / task, source, "--output", dest]
                marker = dest
            elif task == "routes":
                cwd, dest = tools / "extract", root / "build/routes"
                cmd = ["node", "--import", "tsx", "src/routes.ts"]
                dest.mkdir(parents=True, exist_ok=True)
                marker = dest / ".must-publish"
            else:
                cwd = root
                raw = root / "build" / ("poe2" if game == "poe2" else "") / "raw" / source
                dest = raw / ("icons" if task == "assets" else "tables")
                options = ["--game", game, "--patch", source]
                cmd = ["npm", "run", "--prefix", "tools/extract", task, "--", *options]
                if os.getenv("DIRECT") == "1":
                    cwd = tools / "extract"
                    cmd = ["node", "--import", "tsx", f"src/{task}.ts", *options]
                dest.mkdir(parents=True, exist_ok=True)
                marker = dest / ".must-publish"
            if task != "check":
                marker.write_bytes(b"FAIL")
            with log.open("wb") as out:
                start = time.monotonic_ns()
                proc = subprocess.Popen(cmd, cwd=cwd, stdout=out, stderr=subprocess.STDOUT)
                _, status, usage = os.wait4(proc.pid, 0)
                ms = (time.monotonic_ns() - start) / 1e6
                proc.returncode = os.waitstatus_to_exitcode(status)
            assert proc.returncode == 0 and "받는 중" not in log.read_text(), log
            if task == "check":
                assert log.read_text().strip() == "68"
            elif task.endswith(".py"):
                fixture = "data/essences-poe1.txt" if game == "essences" else "tests/fixtures/poe1-map-mod-lines.txt"
                assert digest(dest) == digest(root / "crates/core" / fixture)
            else:
                assert not marker.exists()
                tree = hashlib.sha256()
                for p in sorted(p for p in dest.rglob("*") if p.is_file()):
                    tree.update(f"{p.relative_to(dest)} {digest(p).hex()}\n".encode())
                assert tree.hexdigest() == trees[game, task]
                if task == "tables":
                    meta = json.loads((raw / "extract-meta.json").read_bytes())
                    stamp = meta.pop("fetched_at")
                    assert stamp.endswith("Z") and stamp != fetched.get((game, rev))
                    fetched[game, rev] = stamp
                    assert meta == expected.setdefault(game, meta)
            if i > 0:
                cpu = (usage.ru_utime + usage.ru_stime) * 1000
                samples.setdefault((game, task, rev), []).append((ms, cpu, usage.ru_maxrss))
    print(f"round={i} load={os.getloadavg()[0]:.2f}", flush=True)
(base / "samples.json").write_text(json.dumps({" ".join(k): v for k, v in samples.items()}))
for game in patches:
    for rev in revs:
        pairs = zip(samples[game, "tables", rev], samples[game, "assets", rev], strict=True)
        samples[game, "tables + assets", rev] = [
            (t[0] + a[0], t[1] + a[1], max(t[2], a[2])) for t, a in pairs
        ]
for name, rows in sorted(samples.items()):
    print(name, [(median(v), sorted(v)[math.ceil(0.95 * len(v)) - 1], min(v), max(v)) for v in zip(*rows)])
    if name[-1] == revs[1]:
        prior = samples[name[:2] + (revs[0],)]
        print("lower", [sum(b[k] < a[k] for a, b in zip(prior, rows)) for k in range(3)])
PY
if [[ -n ${PREVIOUS:-} ]]; then
  for run in 1 2 3; do
    python3 -B "$work/72ec2e5c/tools/market-mirror/bench_replay.py" "$PREVIOUS" \
      --baseline "$work/b2720be6/tools/market-mirror/build_mirror.py" --raw | tee "$work/market-$run.log"
  done
  python3 -B "$work/72ec2e5c/tools/market-mirror/bench_workflow.py" "$PREVIOUS" \
    --baseline "$work/b2720be6/tools/market-mirror/build_mirror.py" --raw | tee "$work/market-workflow.log"
fi
```

CPU 진단은 기준 시간 측정과 분리한다. Node 24 직접 실행 시 `node` 뒤에 `--cpu-prof --cpu-prof-dir="$work"`를, RePoE는 `python3 -B` 뒤에 `-m cProfile -o "$work/sample.prof"`를 붙인다.

</details>

<details>
<summary>2. 추출기만 빈 캐시로 다시 측정하는 스크립트</summary>

첫 스크립트에서 추출기를 선택하고 같은 `DIRECT` 설정을 유지한다. 새 셸에서 실행한다면 `work`에 앞서 출력한 임시 경로를 지정한다.
`fetch` 요청을 보관한 원본에서 읽고 요청 순서, 캐시와 출력 해시를 대조한다. `cold.json`에는 시간(ms), CPU(ms), 최대 RSS(KiB)가 담긴다.

```bash
set -euo pipefail
cat >"$work/cache.mjs" <<'JS'
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";

const { GAME, PATCH, SOURCE } = process.env;
const prefix = `https://${GAME === "poe1" ? "patch" : "patch-poe2"}.poecdn.com/${PATCH}/Bundles2/`;
const seen = new Set();
globalThis.fetch = async url => {
  assert(typeof url === "string" && url.startsWith(prefix), url);
  const file = url.slice(prefix.length).replaceAll("@", "%40").replaceAll("/", "@");
  assert(file.endsWith(".bin") && !file.includes("\\") && !seen.has(file), file);
  seen.add(file);
  return { ok: true, status: 200, async arrayBuffer() {
    const bytes = await readFile(path.join(SOURCE, file));
    assert.equal(bytes.byteLength, bytes.buffer.byteLength);
    return bytes.buffer;
  }};
};
JS
python3 - "$work" <<'PY'
import hashlib, json, os, shutil, subprocess, sys, tempfile, time
from pathlib import Path
from statistics import median

if not __debug__:
    raise RuntimeError("verification requires assertions")
base = Path(sys.argv[1]).resolve()
direct = os.getenv("DIRECT") == "1"
jobs = [("tables",), ("assets",)] if direct else [("tables", "assets")]
revs = ["b2720be6", "72ec2e5c"]
samples, requests = {}, {}

def hashes(root):
    result = {}
    for p in root.rglob("*"):
        if p.is_file():
            with p.open("rb") as f:
                result[p.relative_to(root)] = hashlib.file_digest(f, "sha256").digest()
    assert result
    return result

def measure(tmp, rev, game, patch, stages):
    origin = base / rev
    src = origin / "tools/extract"
    dst = tmp / "tools/extract"
    for part in ["src", "vendor", "schema"]:
        shutil.copytree(src / part, dst / part)
    for name in ["package.json", "tsconfig.json", "package-lock.json"]:
        shutil.copyfile(src / name, dst / name)
    (dst / "node_modules").symlink_to(src / "node_modules", target_is_directory=True)
    sub = "" if game == "poe1" else game
    source = src / ".cache" / sub / patch
    raw = Path("build") / sub / "raw" / patch
    hook = (base / "cache.mjs").as_uri()
    env = dict(os.environ, GAME=game, PATCH=patch, SOURCE=str(source))
    calls, urls = [], []
    for action in stages:
        args = ["--game", game, "--patch", patch]
        if direct:
            cmd = ["node", "--import", "tsx", "--import", hook, f"src/{action}.ts", *args]
        else:
            cmd = ["npm", "run", "--prefix", "tools/extract", action, "--", *args]
            env["NODE_OPTIONS"] = "--import " + hook
        with (base / "cold.log").open("wb") as out:
            start = time.monotonic_ns()
            proc = subprocess.Popen(cmd, cwd=dst if direct else tmp, env=env, stdout=out, stderr=out)
            _, status, usage = os.wait4(proc.pid, 0)
            elapsed = (time.monotonic_ns() - start) / 1e6
            proc.returncode = os.waitstatus_to_exitcode(status)
        log = (base / "cold.log").read_text()
        assert proc.returncode == 0 and "다시 받는다" not in log, log
        urls.extend(line.removeprefix("받는 중: ") for line in log.splitlines() if line.startswith("받는 중: "))
        calls.append((elapsed, (usage.ru_stime + usage.ru_utime) * 1000, usage.ru_maxrss))
    cached = hashes(dst / ".cache" / sub / patch)
    tables, icons = (27, 15) if game == "poe1" else (30, 46)
    expected = (tables if stages[0] == "tables" else icons) if direct else tables + icons - 1
    assert len(set(urls)) == len(urls) == len(cached) == expected
    assert urls == requests.setdefault((game, stages), urls)
    for key, sha in cached.items():
        with (source / key).open("rb") as f:
            assert hashlib.file_digest(f, "sha256").digest() == sha
    for action in stages:
        folder = raw / ("tables" if action == "tables" else "icons")
        assert hashes(tmp / folder) == hashes(origin / folder)
    if "tables" in stages:
        def metadata(root):
            meta = json.loads((root / raw / "extract-meta.json").read_bytes())
            assert meta.pop("fetched_at").endswith("Z")
            return meta
        assert metadata(tmp) == metadata(origin)
    return sum(c[0] for c in calls), sum(c[1] for c in calls), max(c[2] for c in calls)

for i in (range(10) if direct else range(-2, 13)):
    for game, patch in [("poe1", "3.30.0.9.2"), ("poe2", "1.0.1.2.2")]:
        for stages in jobs:
            for rev in (revs if i % 2 else revs[::-1]):
                with tempfile.TemporaryDirectory(dir=base) as tmp:
                    row = measure(Path(tmp), rev, game, patch, stages)
                if i > 0:
                    samples.setdefault(" ".join((game, *stages, rev)), []).append(row)
    print("round", i, flush=True)
(base / "cold.json").write_text(json.dumps(samples))
for key, rows in samples.items():
    print(key, [(median(x), min(x), max(x)) for x in zip(*rows)])
PY
```

</details>
