# 에이전트 작업 안내

## 문서 위치

- 설계: [docs/designs/exile-gpui.md](docs/designs/exile-gpui.md). Phase 범위는 §13 "Phase별 구성", 끝내는 조건은 "진행 순서" 표에 있다. 아직 구현되지 않은 Phase의 경로·시그니처는 계획이며, 구현 전에 `Cargo.toml`·`Cargo.lock`과 현재 코드부터 대조한다.
- 계획 `docs/plans/`, Phase 판정 `docs/phaseN-results.md`, 게임 안 점검 `docs/ingame-checklist.md`, 지난 리뷰 기록 `docs/reviews/`.
- 문서끼리 가리킬 때는 줄 번호 대신 절 번호나 절 제목을 쓴다.
- Rust workspace: `crates/core`·`platform`·`app`·`datapack-build`.

## GPUI

- GPUI·Win32 창·입력을 건드리는 작업은 [GPUI 실전 가이드](docs/gpui-guide.md) §1 "반드시 지킬 규칙"을 따르고, §2에서 해당 작업 행을 찾아 그 레시피와 §3을 읽는다. 창 정책이나 GPUI 고정 커밋을 바꿀 때는 전체를 읽는다. 기준은 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`이며 crates.io의 같은 버전이나 최신 문서로 대체하지 않는다.
- 작업이 가이드 §2의 파일·심볼이나 창·입력 정책을 바꾸면 같은 변경에서 가이드도 고친다(가이드 §8).
- API에서 확인된 사실, 외부 사용례, 프로젝트 설계 요구를 구분한다. 리뷰 중인 구현이나 외부 프로그램의 동작을 검증 없이 모범 사례로 삼지 않는다.
- v1 오버레이는 게임의 전경을 가져오지 않는다. 일반 GPUI 예제의 창 활성화·포커스 설정을 복사하지 않는다. Win32 창 처리는 `platform`, GPUI는 `app`의 책임이다.

## 보존

- 요청 없이 커밋·푸시하지 않는다. 제품 코드·의존성·사용자 변경·스테이징 상태를 보존한다.
- 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`(AHK 참조본), `KakaoClient*.txt`(실제 게임 로그), `docs/reviews/`(당시 리뷰 기록). 루트의 추적되지 않는 측정 CSV·도구도 소유자가 남긴 파일이다.
- 실제 로그 원문·캐릭터명·계정·채팅 내용을 문서·픽스처·커밋에 옮기지 않는다.

## 검증 기록

- 근거를 자동 검사, 에이전트 대조, 소유자 게임 보고로 나눠 적는다. 자동 시험·파일 대조는 게임 화면의 증거가 아니다.
- 실행하지 않은 빌드·시험·UI·IME·게임 점검은 통과로 적지 않고 [미검증]으로 둔다.
- 전체 검사: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`.
- `target/`은 수십 GB까지 커진다. 전체 빌드 전에 Z: 여유 공간을 확인한다.

## 서브에이전트 위임

- 서브에이전트는 이 파일을 받지 않는다. 위 규칙 중 그 작업에 해당하는 것(가이드 기준 커밋, 구현된 경로와 계획 경로의 구분, 고치지 않는 원본, 개인정보, 커밋·푸시 금지, 미실행 검증 기록 금지)을 `context`에 직접 적어 보낸다. GPUI·Win32 창·입력 작업이면 가이드 §1 "반드시 지킬 규칙"도 그대로 옮긴다.
