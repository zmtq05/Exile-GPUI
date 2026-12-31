# 성능 측정

[← 개발 문서 목록](../README.md)

모든 명령은 저장소 루트에서 실행한다. 시간은 실행 환경에 따라 달라지므로 **비교할 두 버전을 같은 기계에서 잰다.** 2026-12-29~30에 잰 값은 `git show 013b951b:docs/perf-baseline.md`에 있다.

## exile-core

```sh
cargo run -p exile-core --example perf_bench --release
cargo run -p exile-core --example perf_bench --release -- --detail --raw
cargo test -p exile-core --example perf_bench
```

작업마다 3회 예열 후 시간과 할당을 따로 재는 과정을 20회 반복한다. 입력 준비와 반환값 검증·해제는 제외한다. 할당은 모든 스레드를 합산하며 재할당은 목표 크기 전체를 센다. `--detail`은 작업을 단계별로 나누고 `--raw`는 반복별 시간(ns)과 할당 지표를 출력한다.

외부 CPU 프로파일러로 측정할 때는 `--profile`로 한 작업을 약 5초간 반복한다.

```sh
cargo run -p exile-core --example perf_bench --release -- --profile rune_ninja
```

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

## 추출기와 Python 파이프라인

CPython 3.12, Node 22 또는 24가 필요하다.

### 같은 입력으로 재실행하기

[재현 스크립트](../../tools/extract/bench_pipelines.py)는 로컬 Git에서 `b2720be6`와 `72ec2e5c`을 임시 디렉터리에 풀고 두 버전의 실행 순서를 매회 바꾼다. Linux에서 Git과 tar가 필요하다. **측정할 작업의 변수만** 절대 경로로 `export`한다.

| 작업 | 입력 조건 |
|---|---|
| 표와 아이콘 | `CACHE` 아래 `3.30.0.9.2`와 `poe2/1.0.1.2.2`에 각각 `_.index.bin`과 번들을 둔다. `SCHEMA`는 [고정된 스키마](../../tools/extract/schema/source.json)의 `schema.min.json` 파일이다. 두 사본에서 각각 `npm ci`를 실행한다. |
| 에센스 | `ESSENCES`는 수정하지 않은 [RePoE](https://github.com/repoe-fork/repoe-fork.github.io) `d106df28700db65c33d74306033763ca93114d7d`의 `data` 디렉터리다. |
| 지도 모드 | `MAPS`는 수정하지 않은 RePoE `3d39e5ceb9d593976afd17cf5354f940990d082a`의 `data` 디렉터리다. |
| 시세 | `PREVIOUS`는 `market-data`의 `dist`에서 보관한 `poe1.json`과 `poe2.json`이 있는 디렉터리다. 생성 시각은 2026-12-29 UTC 04:43:02와 04:43:07이다. 이 사본이 없으면 `PREVIOUS`를 생략한다. |

RePoE는 출처 표기까지 대조하므로 각 체크아웃의 `git log -1 --format=%h`가 `d106df2`와 `3d39e5c`여야 한다. 스키마와 번들 색인, 시세 파일은 실행 전에 SHA-256을 확인한다.

기본 명령은 선택한 작업만 실행한다. Python 작업만 선택하면 Node와 npm은 필요 없다.

```sh
python3 -B tools/extract/bench_pipelines.py
```

`--cold`는 `CACHE`와 `SCHEMA`로 추출한 뒤 [빈 캐시 재생](../../tools/extract/bench_cache.mjs)을 이어서 실행한다. 각 명령은 해당 Node 버전을 선택한 셸에서 실행한다.

| 추출기 실행 환경 | 캐시를 채운 경우와 비운 경우를 모두 측정하는 명령 |
|---|---|
| Node 22 · [CI](../../.github/workflows/datapack.yml)와 같은 npm 명령 | `DIRECT=0 python3 -B tools/extract/bench_pipelines.py --cold` |
| Node 24 · `node --import tsx` 직접 실행과 경로 추출 | `DIRECT=1 python3 -B tools/extract/bench_pipelines.py --cold` |

`work=`로 출력한 경로에 `samples.json`이 남는다. `--cold`를 쓰면 `cold.json`도 생긴다. 각 표본은 경과 시간(ms), 사용자·커널 CPU 시간의 합(ms), 최대 RSS(KiB) 순이다. MiB로 비교할 때는 KiB를 1,024로 나눈다.
시세는 `market-1.log`부터 `market-3.log`까지의 표본을 모은 결과와 `market-workflow.log`에서 `current` 행을 읽는다. 검증 단계의 최대 RSS는 `market-workflow.log`의 `check_kib`다.

### 다른 시세 파일로 비교하기

다른 날짜의 시세는 `PREVIOUS`에 두 파일이 있는 디렉터리를 지정하고 현재 작업 트리에서 직접 측정한다. 두 명령 모두 `--baseline`에 비교할 `build_mirror.py`의 경로를 지정할 수 있다.

```sh
python3 -B tools/market-mirror/bench_workflow.py "$PREVIOUS" --raw
python3 -B tools/market-mirror/bench_replay.py "$PREVIOUS" --raw
```
