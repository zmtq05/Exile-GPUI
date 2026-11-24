# GPUI 고정 커밋과 Rust 툴체인 갱신

*   **Author:** zmtq05
*   **Status:** 구현 반영, 소유자 게임 점검 대기
*   **Date:** 2026-11-25
*   **기준 문서:** [Exile-GPUI 설계](exile-gpui.md) §10.4 "GPUI 고정 커밋 갱신 점검표", [GPUI 실전 가이드](../gpui-guide.md), [게임 안 점검표](../ingame-checklist.md#gpui-고정-커밋-갱신-점검표).

## 1. 의도

갱신 전에는 GPUI가 Zed 저장소의 커밋 `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`(2026-09-22)에 고정되어 있었고, 최신 `main`보다 900커밋 넘게 뒤처졌다. 그 사이 Windows 쪽에 이 오버레이와 직접 관계된 수정이 들어왔다(디스플레이 변경 시 `RefCell` 이중 대여 크래시 `#66855`, 창 파괴 정리 지연 `#66181`, 투명 창 반투명 합성 `#65571`·`#66972`, 150% 배율의 1px 클리핑 누출 `#67130`). 렌더러도 크게 빨라졌다(`#66809`·`#66810`·`#66811`). 소유자는 UI 개편을 마친 지금 최신으로 따라가기로 했다(소유자, 2026-11-25).

## 2. 목표

*   **V1.** `gpui`, `gpui_platform`, `http_client`, `reqwest_client` 네 의존성을 Zed `05c93905c57a70f4177a59281dd096ddcaf4a3fd`(2026-11-24 `main`)로 올린다.
*   **V2.** Rust 툴체인을 Zed와 같은 `1.100.0`으로 올린다.
*   **V3.** 전체 검사 네 가지(`build`, `test`, `clippy -D warnings`, `fmt --check`)가 통과한다.
*   **V4.** 살아 있는 문서(`AGENTS.md`, `docs/gpui-guide.md`, `docs/designs/exile-gpui.md`)의 기준 커밋·툴체인·인용 링크·본문 주장이 새 소스와 맞는다.
*   **V5.** §10.4 점검표 1~10을 새 빌드로 기록한다. 1·2·10은 에이전트가, 3~9는 소유자가 게임에서 판정한다.

## 3. 범위 밖

*   **`gpui-pre`(crates.io 스냅샷) 전환.** 단일 개인 계정 공급망이고 커밋 단위 고정이 안 되며, 가이드의 "crates.io 소스로 대체하지 않는다" 규칙과 어긋난다(소유자, 2026-11-25, 방법 A 선택).
*   **새 GPUI 기능 채택.** `observe_displays`, `TimedTransformation`, hot-reload, hang 모니터 등은 이번에 쓰지 않는다. 갱신으로 바뀐 API에 맞추는 수정만 한다.
*   **Zed의 툴체인 부가 설정 복제.** Zed `rust-toolchain.toml`의 `profile = "minimal"`, `rust-analyzer`·`rust-src`, wasm·musl 대상은 가져오지 않는다. 프로젝트의 `components = ["rustfmt", "clippy"]`를 유지한다.
*   **과거 기록 수정.** `docs/plans/` 이전 계획, `docs/phaseN-results.md`, `docs/reviews/`, `concepts_brief*.md`, `research/`, `.superpowers/`의 옛 해시·툴체인 언급은 당시 기록이라 고치지 않는다.

## 4. 하지 말아야 할 것 (실패로 보는 경우)

*   오버레이가 게임 전경을 가져가거나 주입 Alt가 생긴다. 새 `gpui_windows`가 `PopUp` 스타일·`activate`·`WM_MOUSEACTIVATE`·`WM_NCHITTEST`·DirectComposition 타깃을 바꿨다면 `platform`의 HWND 후처리가 여전히 이기는지 확인해야 한다.
*   시험을 통과시키려고 기대값을 새 동작에 맞춰 바꾸면서 그 동작 변화가 사용자에게 보이는지 확인하지 않는다. 줄바꿈(UAX #14)·클립보드 줄바꿈 정규화처럼 사용자에게 보이는 변화는 문서에 기록하고 소유자 점검 항목으로 넘긴다.
*   `#[allow(deprecated)]`로 경고를 덮는다. 새 이름으로 옮긴다.
*   점검표 3~9의 게임 판정을 자동 시험이나 파일 대조로 대신 기록한다.

## 5. 결정 사항

### 5.1 대상 커밋과 툴체인

*   **Zed 커밋:** `05c93905c57a70f4177a59281dd096ddcaf4a3fd`. 계획 작성 시점의 `main` 끝이다. 실행 중 `main`이 더 나아가도 이 커밋으로 고정한다(빌더 결정: 조사·시험 빌드 결과가 이 커밋 기준이므로).
*   **툴체인:** `1.100.0`. 한 번에 GPUI와 툴체인을 함께 올린다(소유자, 2026-11-25). 문제가 생기면 원인 분리를 위해 툴체인만 `1.98.1`로 되돌려 GPUI 빌드가 되는지 먼저 본다(Zed `05c93905`가 1.100 전용 문법을 쓰면 되지 않으므로 이 분리는 참고용이다).
*   **잠금 파일:** `cargo update -p gpui -p gpui_platform -p http_client -p reqwest_client`로 Zed 쪽 git 소스만 옮긴다. 그 밖의 crates.io 의존성은 Zed가 끌어오는 범위 밖에서는 올리지 않는다.

### 5.2 코드 수정 원칙

*   깨진 API는 새 이름·새 타입으로 옮긴다(예: `ScrollWheelEvent` → `ScrollEvent`).
*   동작이 바뀌어 실패하는 시험은 원인을 Zed PR로 밝힌 뒤, 사용자에게 보이는 변화면 설계·점검표에 기록하고 기대값을 고친다. 그 기대값이 계약(예: 한국어 문장이 창 안에 다 들어감)이면 계약을 지키도록 코드를 고친다.
*   `crates/platform`의 Win32 처리는 새 `gpui_windows/src/window.rs`·`events.rs` 차이를 읽고 필요할 때만 고친다.

### 5.3 시험 빌드에서 확인한 수정 목록

버림용 체크아웃(`ovnfs` `gpui-spike`, 2026-11-25)에서 새 커밋·`1.100.0`으로 빌드해 찾은 수정이다. 이 수정을 넣은 상태에서 `build`·`clippy -D warnings`·`fmt --check`는 통과했고, `test --no-fail-fast`는 977 통과·1 실패(§6의 기존 `wiki_map` 실패)·12 무시였다.

| 위치 | 원인 | 수정 |
| --- | --- | --- |
| `crates/app/src/ui/text_input.rs` `TextElement`의 `impl IntoElement` | Zed `#64864`: `impl<T: Element> IntoElement for T`가 생겨 수동 구현과 충돌(E0119) | 수동 구현만 지운다 |
| `crates/app/tests/settings_window.rs` 시험 도우미 `key` | Zed `#65970`: `Keystroke::parse`가 `&'static str`을 받음(E0521) | 인자를 `&'static str`로 바꾼다 |
| `crates/app/tests/{acquire_popup,character_settings,search_menu}.rs`의 5곳 | Zed `#65805`: `ScrollWheelEvent`가 `#[deprecated]` 별칭 | `ScrollEvent`로 바꾼다. `source` 기본값은 `ScrollSource::Pointer` |
| `crates/platform/src/hook/thread.rs`의 `AtomicU64::fetch_update` | Rust 1.99부터 deprecated(`rust-lang/rust#148590`) | `try_update`로 이름만 바꾼다. 메모리 순서와 클로저는 그대로 |
| `crates/core/Cargo.toml`의 `log`, `unicode-normalization` | Cargo 1.100의 `unused_dependencies` 경고 | `exile-core`에서 쓰지 않는 두 선언을 지운다 |

Win32 가정 대조 결과, 두 커밋에서 `PopUp` 스타일(`gpui_windows/src/window.rs:494-517`), `activate`의 합성 `VK_MENU`(`:817-868`), `WM_MOUSEACTIVATE`의 `MA_ACTIVATE`(`events.rs:89-95`), `WM_NCHITTEST`(`events.rs:974-1040`)는 같다. `platform`의 HWND 후처리와 `WM_MOUSEACTIVATE` 래퍼를 바꿀 근거는 찾지 못했다. 바뀐 것은 디스플레이 콜백 지연(`#66855`), 같은 좌표 `WM_MOUSEMOVE` 거르기(`#55739`), DirectComposition 타깃의 자식 HWND 순서(`#66368`)이고, 오버레이는 자식 HWND를 붙이지 않는다. 실제 게임 전경·합성은 [미검증]이다.

### 5.4 문서 갱신

*   `AGENTS.md`, `docs/gpui-guide.md` 7행과 링크 정의, `docs/designs/exile-gpui.md`의 현재 기준 서술(§10.4 첫 문단 등)을 새 커밋·`1.100.0`으로 바꾼다.
*   가이드의 Zed 링크는 모두 새 커밋으로 바꾸고, 링크가 가리키는 줄 범위를 새 소스에서 다시 찾는다. 링크한 코드가 바뀐 곳은 본문 주장을 새 소스로 다시 확인한다. 이미 알려진 본문 수정: 툴체인, `debug_selector` 기록 조건(`test` 또는 `debug_assertions`), `ScrollEvent`, `PathBuilder::build`가 비제네릭 `Path`를 돌려줌, 글꼴 등록이 캐시를 generation으로 무효화함, UAX #14 줄바꿈 검증 항목.
*   §10.4 점검 결과는 `docs/ingame-checklist.md`의 "GPUI 고정 커밋 갱신 점검표" 기록 표에 적는다.

## 6. 검증

| 근거 | 항목 |
| --- | --- |
| 자동 검사 | `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`. `datapack-build`의 `wiki_map` 시험은 이 호스트에서 루프백 소켓 오류(10054/10060)로 실패하며, 갱신 전 `main`(`a816398`, Rust 1.98.1)에서도 직렬 실행(`--test-threads=1`)으로 2개가 실패했다(2026-11-25). 이 실패는 이번 범위가 아니며, 실패 시험 이름이 `wiki_map`의 `offline::` 시험뿐이면 기존 실패로 기록한다 |
| 에이전트 대조 | §10.4-1(빌드·잠금 파일·인용 표), §10.4-2(`gpui_windows` 차이 검토, §5.3), §10.4-10(채택한 성능 패치 없음: `redraw_filter`·`vsync_park`·`d3d_threading`이 코드에 없다), 가이드 링크·주장 대조 |
| 소유자 게임 보고 | §10.4-3~9(클릭 통과, 20회 클릭 뒤 전경, 주입 Alt 0, 10분 보이기/숨기기 재진입 패닉, 150% 물리 사각형, 한국어 견본, PresentMon 평균 0.5ms 이내), 줄바꿈 변화가 가이드·검색 목록에서 읽기에 문제없는지 |

## 7. 빌더에게 남긴 것

*   시험 빌드에서 드러나지 않은 경고나 실패의 세부 수정 방법.
*   가이드 문장의 세부 표현.
