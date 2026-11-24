# GPUI 고정 커밋·Rust 툴체인 갱신 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** GPUI 네 의존성을 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`로, Rust를 `1.100.0`으로 올리고 문서·점검 기록을 새 기준에 맞춘다.

**Architecture:** 코드 변경은 의존성 고정값과 깨진 API 이행뿐이다(설계 §5.3). 문서는 살아 있는 세 파일만 새 커밋 기준으로 다시 대조한다. 게임 점검(§10.4-3~9)은 소유자 몫으로 기록 칸만 마련한다.

**Tech Stack:** Rust 1.100.0, Cargo workspace, GPUI(Zed git), Windows.

**Spec:** [docs/designs/2026-11-25-gpui-upgrade.md](../designs/2026-11-25-gpui-upgrade.md)

## Global Constraints

- Zed 커밋은 `05c93905c57a70f4177a59281dd096ddcaf4a3fd` 하나로 고정한다. 실행 중 `main`이 나아가도 바꾸지 않는다. crates.io `gpui`·`gpui-pre`로 대체하지 않는다.
- `rust-toolchain.toml`은 `channel = "1.100.0"`, `components = ["rustfmt", "clippy"]`. Zed의 `profile`·추가 components·targets는 가져오지 않는다.
- `#[allow(deprecated)]`·`#[allow(unused_crate_dependencies)]` 등으로 경고를 덮지 않는다.
- 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`, `KakaoClient*.txt`, `docs/reviews/`, 이전 날짜의 `docs/plans/*`, `docs/phaseN-results.md`, `.superpowers/`, 루트의 추적되지 않는 파일(`PresentMon-x64.exe` 등).
- 실제 로그 원문·캐릭터명·계정·채팅 내용을 문서·커밋에 옮기지 않는다.
- 실행하지 않은 빌드·시험·게임 점검을 통과로 적지 않는다. 기록은 자동 검사 / 에이전트 대조 / 소유자 게임 보고로 나누고, 하지 않은 것은 `[미검증]` 또는 `대기`로 둔다.
- 푸시하지 않는다. 커밋은 각 Task의 마지막 단계에서만, 자기 파일을 경로로 지정해 만든다.
- `datapack-build`의 `wiki_map` `offline::` 시험 실패는 기존 환경 실패다(설계 §6). 실패 시험이 그것뿐이면 통과로 보지 말고 "기존 실패"로 기록한다. 다른 시험이 실패하면 멈추고 보고한다.

## Review Focus

이 변경의 위험은 대부분 자동 시험이 닿지 않는 Windows 실행 환경에 있다. 아래 다섯은 Task 3이 소유자 점검 항목으로 기록 표에 남긴다.

1. 상호작용 오버레이를 클릭해도 게임 전경이 유지되고 주입 Alt가 0개다(§10.4-4·5). 새 `gpui_windows`의 `activate`는 그대로지만 렌더러·DirectComposition 타깃이 바뀌었다.
2. 가이드 패널·검색 목록의 한국어 줄바꿈 위치가 바뀌어도(UAX #14, `#64624`) 문장이 잘리거나 창 밖으로 넘치지 않는다(§10.4-8).
3. 150% 배율에서 모니터를 옮기거나 해상도가 바뀌어도 패닉 없이 물리 사각형이 맞다(`#66855` 디스플레이 콜백 지연, §10.4-6·7).
4. 투명 오버레이의 반투명 바탕(`#161616`·0.92)과 1px 테두리 모서리가 이전과 같이 보인다(`#65571`·`#66972`).
5. 다시 그린 뒤 커서를 움직이지 않은 상태의 hover 표시(검색 목록 줄, 버튼)가 남거나 사라지는 방식이 어색하지 않다(`#55739`).

---

### Task 1: 의존성·툴체인 갱신과 API 이행

**Files:**
- Modify: `Cargo.toml:9-12` (네 rev)
- Modify: `rust-toolchain.toml:2`
- Modify: `Cargo.lock` (`cargo update`로만)
- Modify: `crates/app/src/ui/text_input.rs` (`TextElement`의 `impl IntoElement` 삭제)
- Modify: `crates/app/tests/settings_window.rs` (도우미 `key`의 인자 타입)
- Modify: `crates/app/tests/acquire_popup.rs`, `crates/app/tests/character_settings.rs`, `crates/app/tests/search_menu.rs` (`ScrollWheelEvent` 5곳)
- Modify: `crates/platform/src/hook/thread.rs` (`fetch_update` → `try_update`)
- Modify: `crates/core/Cargo.toml` (`log`, `unicode-normalization` 선언 삭제)

**Interfaces:**
- Produces: Task 3이 기록할 커밋 해시와 네 검사 결과(명령, 종료 코드, 실패 시험 이름).

참고 자료: 같은 수정을 버림용 체크아웃에 적용한 전체 diff가 `C:\Users\zmtq05\.omp\agent\sessions\--Z--projects-Exile-GPUI--\2026-11-24T15-15-24-203Z_01a20e20-3fab-752f-87e7-51d66be9b521\local\gpui-spike.patch`에 있다. 그대로 적용하지 말고 대조용으로만 쓴다(그 diff의 `Cargo.lock`은 줄바꿈 차이로 파일 전체가 바뀐 것처럼 보인다).

- [ ] **Step 1: 여유 공간 확인**

Run: `df -h Z:`
Expected: 여유 60G 이상. 아니면 멈추고 보고한다.

- [ ] **Step 2: 고정값 변경**

`Cargo.toml` 네 줄의 `rev`를 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`로, `rust-toolchain.toml`의 `channel`을 `"1.100.0"`으로 바꾼다.

- [ ] **Step 3: 잠금 파일 갱신**

Run: `cargo update -p gpui -p gpui_platform -p reqwest_client -p http_client`
Expected: exit 0. `Cargo.lock`의 `git+https://github.com/zed-industries/zed` 출처가 모두 `05c93905…` 하나다(`grep -c b54cc1d Cargo.lock` → 0). rustup의 부분 설치 오류가 나면 한 번 다시 실행한다.

- [ ] **Step 4: 실패 확인**

Run: `cargo build --workspace`
Expected: FAIL, `crates/app/src/ui/text_input.rs`에서 E0119(`IntoElement` 충돌).

- [ ] **Step 5: API 이행**

설계 §5.3 표의 다섯 수정을 한다. `ScrollEvent`는 기존 필드 값을 그대로 두고 `..Default::default()`로 `source`를 채운다. `try_update`는 이름만 바꾼다. `crates/core/Cargo.toml`에서 두 선언을 지우기 전에 `git grep -n -e "log::" -e "unicode_normalization" crates/core`로 사용처가 없는지 확인한다.

- [ ] **Step 6: 전체 검사**

Run, 각각:
`cargo build --workspace`
`cargo clippy --workspace --all-targets -- -D warnings`
`cargo fmt --all --check`
`cargo test --workspace --no-fail-fast`
Expected: 앞 셋 exit 0. 시험은 `wiki_map`의 `offline::` 시험을 뺀 나머지가 모두 통과한다(시험 빌드 기준 977 통과·12 무시). 각 명령의 종료 코드와 실패 시험 이름을 보고서에 그대로 적는다.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml Cargo.lock rust-toolchain.toml crates/app/src/ui/text_input.rs crates/app/tests/settings_window.rs crates/app/tests/acquire_popup.rs crates/app/tests/character_settings.rs crates/app/tests/search_menu.rs crates/platform/src/hook/thread.rs crates/core/Cargo.toml
git commit -m "build: GPUI를 Zed 05c9390으로, Rust를 1.100.0으로 갱신"
```

### Task 2: 가이드·작업 안내·설계의 기준 갱신

**Files:**
- Modify: `AGENTS.md:11`
- Modify: `docs/gpui-guide.md` (7행, 본문 주장, 링크 정의 213-293)
- Modify: `docs/designs/exile-gpui.md:1025`, `:1326` (1320은 확인만)

**Interfaces:**
- Consumes: 없음(Task 1과 파일이 겹치지 않아 동시에 진행 가능).
- Produces: 링크 분류표(보고서에만, 문서에는 넣지 않음).

- [ ] **Step 1: 링크 분류**

`docs/gpui-guide.md`의 Zed 링크 정의(`b54cc1d0…`를 포함하는 줄) 각각에 대해 `gh api "repos/zed-industries/zed/contents/<path>?ref=<sha>" --jq .content | base64 -d`로 두 커밋의 파일을 받아(경로마다 한 번) 다음 중 하나로 분류한다: 파일 없음/이동, 줄 범위의 코드 변경, 줄 번호만 이동, 그대로. 줄 범위가 없는 링크는 파일 존재만 본다. `component-*`, `oracle-*`, `win-*`는 대상이 아니다.

- [ ] **Step 2: 링크 갱신**

모든 Zed 링크의 커밋을 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`로 바꾸고, 줄 범위를 새 소스의 같은 코드로 옮긴다. 파일이 사라진 링크는 새 위치를 찾고, 없으면 링크를 지우고 그 링크를 쓰던 본문을 고친다.

- [ ] **Step 3: 본문 주장 갱신**

Step 1에서 "코드 변경"으로 분류된 링크를 쓰는 본문 주장을 새 소스로 다시 확인한다. 최소한 다음을 고친다: 7행의 툴체인(`1.100.0`)과 커밋, 본문에 직접 적힌 Zed 줄 번호(예: `app.rs:1363-1368`), 글꼴 등록(generation 기반 무효화), `canvas`/`PathBuilder` 권장에 `build`가 비제네릭 `Path`를 돌려준다는 점, 검증 절(181행 근처)의 `debug_selector` 기록 조건(`test` 또는 `debug_assertions`+`test-support`, release 시험에서는 기록 안 됨)과 `ScrollEvent`, 한국어 줄바꿈 검증 항목에 UAX #14 변경. 새 소스로 확인하지 못한 주장은 `[미검증]`으로 표시한다.

- [ ] **Step 4: AGENTS.md·설계 갱신**

`AGENTS.md:11`의 커밋을 바꾼다. `docs/designs/exile-gpui.md:1025`의 "GPUI 고정 커밋(`b54cc1d`)"을 새 커밋으로, `:1326`의 툴체인 서술을 `1.100.0`으로 바꾼다. 같은 절의 "Proposed Changes" 문맥이 당시 제안 기록이면 현재 값과 구분되도록 한 문장으로 적는다.

- [ ] **Step 5: 검사**

Run: `git grep -n b54cc1d -- AGENTS.md docs/gpui-guide.md docs/designs/exile-gpui.md`
Expected: 출력 없음, 또는 Step 4에서 남긴 "당시 기록" 문장만.
Run: 가이드의 모든 Zed 링크 경로에 `gh api "repos/zed-industries/zed/contents/<path>?ref=05c93905c57a70f4177a59281dd096ddcaf4a3fd" --silent`
Expected: 모두 exit 0.

- [ ] **Step 6: Commit**

```bash
git add AGENTS.md docs/gpui-guide.md docs/designs/exile-gpui.md
git commit -m "docs: GPUI 가이드와 기준 커밋을 Zed 05c9390에 맞춤"
```

### Task 3: §10.4 점검 기록

**Files:**
- Modify: `docs/ingame-checklist.md` ("GPUI 고정 커밋 갱신 점검표" 기록 표, 812-822행 근처)
- Modify: `docs/designs/2026-11-25-gpui-upgrade.md:4` (Status)

**Interfaces:**
- Consumes: Task 1의 커밋 해시와 네 검사 결과.

- [ ] **Step 1: 에이전트 항목 기록**

기록 표 1·2·10행에 날짜 `2026-11-25`와 결과를 적는다.
- 1: Task 1 커밋 해시, `Cargo.lock`의 Zed 출처가 새 커밋 하나, 네 검사의 종료 코드(`wiki_map` 기존 실패는 시험 이름과 함께).
- 2: 설계 `2026-11-25-gpui-upgrade.md` §5.3의 Win32 대조(변경 없음: PopUp 스타일, `activate`, `WM_MOUSEACTIVATE`, `WM_NCHITTEST` / 변경: `#66855`, `#55739`, `#66368`). 근거 구분은 "에이전트 대조"로 적는다.
- 10: 해당 없음. 근거: `git grep -n -e redraw_filter -e vsync_park -e d3d_threading -- crates` 결과 0건.

- [ ] **Step 2: 소유자 항목 준비**

3~9행 결과 칸은 `대기`로 둔다. 비고에 Review Focus의 다섯 항목을 해당 행에 붙인다(4·5행: 전경·주입 Alt, 6·7행: 모니터 이동·해상도 변경, 8행: UAX #14 줄바꿈과 반투명 바탕·테두리 모서리·hover). 9행 비고에는 측정 조건이 설계 §11 P0-1과 같다고 적는다.

- [ ] **Step 3: 설계 상태 갱신**

`docs/designs/2026-11-25-gpui-upgrade.md`의 Status를 `구현 반영, 소유자 게임 점검 대기`로 바꾼다.

- [ ] **Step 4: Commit**

```bash
git add docs/ingame-checklist.md docs/designs/2026-11-25-gpui-upgrade.md
git commit -m "docs: GPUI 갱신 점검표의 에이전트 항목 기록"
```
