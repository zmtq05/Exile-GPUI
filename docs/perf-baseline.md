# 성능 기준선과 재현 방법

[exile-core](#exile-core) · [도구 실행](#같은-입력으로-재실행하기) · [추출기와 Python 파이프라인](#추출기와-python-파이프라인) · [실험 이력](../worklog-tools-perf.tsv)

모든 명령은 저장소 루트에서 실행한다. 측정 환경은 Linux 6.18.64 x86-64 KVM, Xeon Platinum 8370C 2.80 GHz, 논리 CPU 5개(한도 4코어), 메모리 한도 16 GiB다. CPU를 고정하지 않았다.

## exile-core

2026-12-29 UTC · `512e95f7` · [측정 코드](../crates/core/examples/perf_bench.rs) · [고정 도구 체인](../rust-toolchain.toml) · release, thin LTO, codegen-units 1

```sh
cargo run -p exile-core --example perf_bench --release
cargo run -p exile-core --example perf_bench --release -- --detail --raw
cargo test -p exile-core --example perf_bench
```

작업마다 3회 예열 후 시간과 할당을 따로 재는 과정을 20회 반복한다. 시간은 첫 실행의 중앙값(10·11번째 평균)과 p95(19번째)다. 대괄호는 같은 바이너리로 5번 실행해 얻은 각 통계의 범위다.
입력 준비와 반환값 검증·해제는 제외한다. 할당 횟수와 누적 요청량은 모든 스레드를 합산하며 재할당은 목표 크기 전체를 센다.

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

### 기본 입력

| 작업 | 입력과 검증 조건 |
|---|---|
| `client_log` | 합성 `Client.txt` 10,000,000 B를 10개 청크로 공급해 80,000줄과 이벤트 50,000개 확인. 파일 감시와 디스크 읽기 제외 |
| `rune_ninja` | 200×52 합성 이미지와 고정 OCR 응답. 후보 234개에서 한 글자 오독을 교정하고 시세 합계 166 확인 |
| `datapack` | [미니 팩](../crates/core/tests/fixtures/datapack-mini)의 지역 37개, 젬 104개, 베이스 0개. 로컬 JSON 읽기와 해시 확인 포함 |
| `search_strings` | 템플릿 값 1~100, 젬 104개로 250자 이하 패턴 7개 생성. 정규식 컴파일과 게임 내 검색 제외 |
| `pob` | [코드](../crates/core/tests/fixtures/pob/urlsafe_unpadded.txt) 42,743 B를 [XML](../crates/core/tests/fixtures/pob/fixed_build.xml) 268,702 B로 복원. 스킬 세트 9개와 젬 170개 확인 |
| `item_map` | [한영 지도 문구](../crates/core/tests/fixtures/poe1-map-mod-lines.txt)로 만든 아이템 84개. 명시 속성 476줄, 규칙 일치 278건, 미인식 0줄 |

### 공개 팩 재현

[배포본](https://github.com/zmtq05/Exile-GPUI/releases/tag/datapack)의 ZIP 해시를 확인하고 아래 경로에 푼다. 경로 길이에 따라 할당량이 달라질 수 있다. 다운로드와 압축 해제는 측정에서 제외한다.

```sh
cargo run -p exile-core --example perf_bench --release -- --detail --raw --pack poe1 tools/extract/.cache/pack-poe1/datapack
cargo run -p exile-core --example perf_bench --release -- --detail --raw --pack poe2 tools/extract/.cache/pack-poe2/datapack-poe2
```

| 형식 3 ZIP | SHA-256 | 지역 / 젬 / 베이스 | 로드 시 읽는 JSON |
|---|---|---:|---:|
| `datapack-poe1-f3-3.30.0.9.2-51568492.zip` | `51568492d4a76f92acbe6334da43ce23b7a5bc621ad39782998679dd845644d8` | 165 / 706 / 4,541 | 12개, 2,122,267 B |
| `datapack-poe2-f3-1.0.1.2.2-1cc61719.zip` | `1cc61719ce0a17df2b127ac7922babec0bade601a278c7e2dc82e551f0652e73` | 558 / 1,494 / 2,940 | 5개, 2,204,701 B |

<details>
<summary>단계별 기준선과 프로파일링 명령</summary>

`--detail`은 작업을 단계별로 나눠 잰다. 각 열은 5번 실행해 얻은 통계의 중앙값이다. `--raw`는 반복별 시간(ns)과 할당 지표를 출력한다.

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

외부 CPU 프로파일러로 측정할 때는 `--profile`로 한 작업을 약 5초간 반복한다.

```sh
cargo run -p exile-core --example perf_bench --release -- --profile rune_ninja
```

</details>

## 추출기와 Python 파이프라인

2026-12-30 UTC · `72ec2e5c` · CPython 3.12.14 · Node 22.18.0 + npm 11.19.1 또는 Node 24.22.3

### 같은 입력으로 재실행하기

[재현 스크립트](../tools/extract/bench_pipelines.py)는 로컬 Git에서 `b2720be6`와 `72ec2e5c`을 임시 디렉터리에 풀고 두 버전의 실행 순서를 매회 바꾼다. Linux에서 Git과 tar가 필요하다. **측정할 작업의 변수만** 절대 경로로 `export`한다.

| 작업 | 입력 조건 |
|---|---|
| 표와 아이콘 | `CACHE` 아래 `3.30.0.9.2`와 `poe2/1.0.1.2.2`에 각각 `_.index.bin`과 번들을 둔다. `SCHEMA`는 [고정된 스키마](../tools/extract/schema/source.json)의 `schema.min.json` 파일이다. 두 사본에서 각각 `npm ci`를 실행한다. |
| 에센스 | `ESSENCES`는 수정하지 않은 [RePoE](https://github.com/repoe-fork/repoe-fork.github.io) `d106df28700db65c33d74306033763ca93114d7d`의 `data` 디렉터리다. |
| 지도 모드 | `MAPS`는 수정하지 않은 RePoE `3d39e5ceb9d593976afd17cf5354f940990d082a`의 `data` 디렉터리다. |
| 시세 | `PREVIOUS`는 `market-data`의 `dist`에서 보관한 `poe1.json`과 `poe2.json`이 있는 디렉터리다. 생성 시각은 2026-12-29 UTC 04:43:02와 04:43:07이다. 이 사본이 없으면 `PREVIOUS`를 생략한다. |

RePoE는 출처 표기까지 대조하므로 각 체크아웃의 `git log -1 --format=%h`가 `d106df2`와 `3d39e5c`여야 한다. 스키마와 번들 색인, 시세 파일은 실행 전에 SHA-256을 확인한다.

기본 명령은 선택한 작업만 실행한다. Python 작업만 선택하면 Node와 npm은 필요 없다.

```sh
python3 -B tools/extract/bench_pipelines.py
```

`--cold`는 `CACHE`와 `SCHEMA`로 추출한 뒤 [빈 캐시 재생](../tools/extract/bench_cache.mjs)을 이어서 실행한다. 각 명령은 해당 Node 버전을 선택한 셸에서 실행한다.

| 추출기 실행 환경 | 캐시를 채운 경우와 비운 경우를 모두 측정하는 명령 |
|---|---|
| Node 22 · [CI](../.github/workflows/datapack.yml)와 같은 npm 명령 | `DIRECT=0 python3 -B tools/extract/bench_pipelines.py --cold` |
| Node 24 · `node --import tsx` 직접 실행과 경로 추출 | `DIRECT=1 python3 -B tools/extract/bench_pipelines.py --cold` |

`work=`로 출력한 경로에 `samples.json`이 남는다. `--cold`를 쓰면 `cold.json`도 생긴다. 각 표본은 경과 시간(ms), 사용자·커널 CPU 시간의 합(ms), 최대 RSS(KiB) 순이다. MiB로 비교할 때는 KiB를 1,024로 나눈다.
기준선과 비교할 때는 `72ec2e5c` 행을 쓴다. 시세는 `market-1.log`부터 `market-3.log`까지의 표본을 모은 결과와 `market-workflow.log`에서 `current` 행을 읽는다. 검증 단계의 최대 RSS는 `market-workflow.log`의 `check_kib`다.

### 표와 아이콘

설치와 출력 대조를 제외하고 프로세스 시작부터 종료까지 잰다. 두 명령의 합계는 회차별로 시간을 더하고 최대 RSS는 큰 쪽을 택한다. 대괄호는 표본 범위, 최대 RSS는 실행별 최댓값의 중앙값이다. p95는 오름차순으로 정렬했을 때 `⌈0.95 × 표본 수⌉`번째 값이다.

- **채운 캐시**는 3회 예열 후 20회 측정한다. 두 게임의 출력 148개(223,138,888 B)를 경로와 해시로 대조하고 수집 시각 갱신을 확인한다.
- **빈 캐시**는 CDN 응답을 로컬에서 재생한다. Node 22는 표와 아이콘이 캐시를 공유하며 3회 예열 후 12회 측정한다. Node 24는 명령마다 캐시를 비우고 1회 예열 후 9회 측정한다. 두 조건 모두 p95는 최댓값이다.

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
<summary>캐시를 채운 상태의 명령별 기준선</summary>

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

### 에센스와 지도 모드

`python3 -B`와 `--output`으로 Git 출처 확인, 임시 파일 동기화와 교체까지 포함해 3회 예열 후 20회 측정한다. [에센스 149줄](../crates/core/data/essences-poe1.txt)과 [지도 모드 496줄](../crates/core/tests/fixtures/poe1-map-mod-lines.txt)은 출처까지 바이트 단위로 대조한다.

| 작업 | 중앙값 [범위] ms | p95 ms | CPU 중앙값 ms | 최대 RSS [범위] MiB |
|---|---:|---:|---:|---:|
| 에센스 | 789 [685–1,215] | 1,206 | 783 | 19 [19–19] |
| 지도 모드 | 1,226 [1,088–1,762] | 1,585 | 1,219 | 18 [18–19] |

### 시세 파일 생성과 배포 전 검증

두 게임의 리그 목록 2개와 시세 92개를 로컬에서 재생한다. 갱신은 24개, 복구는 94개 요청을 실패시킨다. 두 경우 모두 응답 68개, 1,715행, 출력 952,936 B를 확인한다.

[`bench_workflow.py`](../tools/market-mirror/bench_workflow.py)는 생성과 [배포 전 검증](../.github/workflows/market-mirror.yml)을 두 프로세스에서 차례로 실행한다. 3회 예열 후 40회 측정한다.

| 작업 | 전체 중앙값 [범위] ms | p95 ms | 검증 중앙값 ms | 최대 RSS KiB |
|---|---:|---:|---:|---:|
| 갱신 + 검증 | 263.6 [207.5–436.2] | 426.7 | 88.8 | 17,672 |
| 복구 + 검증 | 260.0 [198.2–492.1] | 375.4 | 94.3 | 17,416 |

[`bench_replay.py`](../tools/market-mirror/bench_replay.py)는 시작 비용과 외부 검증을 뺀다. 5회 평균을 한 표본으로 삼고 3표본 예열 후 20표본씩 세 번 측정해 60개를 합쳤다.

| 프로세스 내부 작업 | 중앙값 [범위] ms | p95 ms |
|---|---:|---:|
| 응답 검증만 | 14.87 [11.86–33.12] | 27.44 |
| 갱신 | 44.31 [30.70–86.68] | 60.56 |
| 오프라인 복구 | 43.78 [30.74–135.27] | 81.52 |

### 다른 시세 파일로 비교하기

다른 날짜의 시세는 `PREVIOUS`에 두 파일이 있는 디렉터리를 지정하고 현재 작업 트리에서 직접 측정한다. 두 명령 모두 `--baseline`에 비교할 `build_mirror.py`의 경로를 지정할 수 있다.

```sh
python3 -B tools/market-mirror/bench_workflow.py "$PREVIOUS" --raw
python3 -B tools/market-mirror/bench_replay.py "$PREVIOUS" --raw
```
