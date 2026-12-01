# 에이전트 작업 안내

## 문서 위치

- 구현·구조·경로·시그니처의 유일한 기준(SSoT)은 `crates/` 코드와 `Cargo.toml`·`Cargo.lock`이다.
- 현행 문서: [docs/gpui-guide.md](docs/gpui-guide.md)(전역 GPUI·Win32 불변 규칙과 고정 커밋 계약), [docs/owner-checks-todo.md](docs/owner-checks-todo.md)(남은 필수 게임 점검), [docs/guide-glossary.md](docs/guide-glossary.md)(한국어 용어집), [docs/designs/2026-12-01-poe2.md](docs/designs/2026-12-01-poe2.md)(PoE2 2단계 대기 할 일).
- 완료된 설계서·계획서·결과 기록은 워킹 트리에 남기지 않고 git 이력으로 보존한다. `docs/reviews/`(당시 리뷰 기록)는 원본 보존 대상이며 `.rgignore`로 검색에서 제외한다.
- 문서끼리 가리킬 때는 줄 번호 대신 절 번호나 절 제목을 쓴다.
- Rust workspace: `crates/core`·`platform`·`app`·`datapack-build`.

## GPUI

- GPUI·Win32 창·입력을 건드리는 작업은 [GPUI 실전 가이드](docs/gpui-guide.md) §1 "반드시 지킬 규칙"과 §3·§4의 해당 레시피를 따른다. 창 정책이나 GPUI 고정 커밋을 바꿀 때는 전체를 읽는다. 기준은 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`이며 crates.io의 같은 버전이나 최신 문서로 대체하지 않는다.
- 창·입력 정책이나 GPUI 계약·금지 규칙을 바꿀 때만 같은 변경에서 가이드를 고친다(가이드 §8). 파일·심볼 목록은 문서에 두지 않는다.
- API에서 확인된 사실, 외부 사용례, 프로젝트 설계 요구를 구분한다. 리뷰 중인 구현이나 외부 프로그램의 동작을 검증 없이 모범 사례로 삼지 않는다.
- v1 오버레이는 게임의 전경을 가져오지 않는다. 일반 GPUI 예제의 창 활성화·포커스 설정을 복사하지 않는다. Win32 창 처리는 `platform`, GPUI는 `app`의 책임이다.

## 보존

- 요청 없이 커밋·푸시하지 않는다. 예외: 계획서가 단계별 커밋을 명시한 작업은 오케스트레이터가 단계마다 검사를 통과한 뒤 커밋한다. 푸시는 요청 없이 하지 않고, 서브에이전트는 커밋하지 않는다. 제품 코드·의존성·사용자 변경·스테이징 상태를 보존한다.
- 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`(AHK 참조본), `KakaoClient*.txt`(실제 게임 로그), `docs/reviews/`(당시 리뷰 기록). 루트의 추적되지 않는 측정 CSV·도구도 소유자가 남긴 파일이다.
- 실제 로그 원문·캐릭터명·계정·채팅 내용을 문서·픽스처·커밋에 옮기지 않는다.

## 단순성

- 새 기능·수정은 요청된 요구를 만족하는 가장 단순한 형태로 구현한다. 이미 동작하는 과잉 구현(`core::settings`의 수동 TOML 패처 등)은 필요 없이 확장하지 않는다.
- 단위 테스트를 끼워 넣기 위해 제품 코드에 단일 구현 trait·래퍼나 대형 OS 모의 객체를 늘리지 않는다. `core` 순수 로직과 핵심 흐름 위주로 테스트한다.
- 문서는 변경과 직접 관련된 항목만 최소한으로 갱신한다(`gpui-guide.md` §8 규칙은 유지). 완료된 작업의 구현 계획서·아키텍처 스펙 문서를 워킹 트리에 누적하지 않으며, 구현 세부 대신 "왜(Why)"만 해당 코드의 `//!`/`///` 주석에 둔다. 작은 작업에 새 계획서나 설계서·점검표 일괄 동기화를 요구하지 않는다.

## 검증 기록

- 근거를 자동 검사, 에이전트 대조, 소유자 게임 보고로 나눠 적는다. 자동 시험·파일 대조는 게임 화면의 증거가 아니다.
- 실행하지 않은 빌드·시험·UI·IME·게임 점검은 통과로 적지 않고 [미검증]으로 둔다.
- 전체 검사: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`, `pwsh -NoProfile -File tools/check-docs.ps1`.
- `target/`은 수십 GB까지 커진다. 전체 빌드 전에 Z: 여유 공간을 확인한다.
- 빌드·시험 전에 `exile-gpui.exe`가 실행 중이면(`target\debug\exile-gpui.exe` 잠금으로 링크가 실패한다) 묻지 않고 종료한다(소유자 지시, 2026-12-01). 별도 `CARGO_TARGET_DIR`로 우회하지 않는다.

## 서브에이전트 위임

- 서브에이전트는 이 파일을 받지 않는다. 위 규칙 중 그 작업에 해당하는 것(가이드 기준 커밋, 코드 기준 원칙, 고치지 않는 원본, 개인정보, 커밋·푸시 금지, 미실행 검증 기록 금지)을 `context`에 직접 적어 보낸다. GPUI·Win32 창·입력 작업이면 가이드 §1 "반드시 지킬 규칙"도 그대로 옮긴다.
