# Phase 4 결과

[설계의 진행 순서](designs/exile-gpui.md#진행-순서) 중 Phase 4의 판정 기록이다. 게임 점검의 원기록은 [게임 안 점검표의 Phase 4 절](ingame-checklist.md#phase-4-pob젬-획득-안내상인-정규식슬롯)에 있다. 소유자 보고, 에이전트의 파일 대조, 자동 검사 결과를 구분한다.

## 환경

| 항목 | 기록 |
| --- | --- |
| 소유자 보고일 | 2026-11-20 |
| 승인 배포 데이터 팩 | `3.29.3.4` (G9 대조 대상) |
| 해상도 / 배율 | 미기록 / 미기록 |
| 게임 패치 | 미기록 |

## 성공 기준별 결과

아래 G3·G7·G8·G11의 통과는 판정에 쓰는 필수 점검 범위에 한한다. P0-5와 G9는 자료 수집·배포에 관한 결과로, 게임 화면 확인이 아니다.

| 기준 | 판정 | 근거 위치 | 비고 |
| --- | --- | --- | --- |
| P0-5 Wiki 받기 | 통과(2026-11-18 소유자 승인 기준) | [Phase 0 결과의 P0-5](phase0-results.md#p0-5-wiki-받기) 3차 실행, 로컬 `build/wiki/3.29.3.4/report.json`(Phase 4 worktree) | 서버 COUNT 1308 = 수집 1308행, `vendor_rewards._ID` 중복 0, 고유 젬 457/458(99.78%, 기준 95% 이상). 미해결 보고서에 Arcane Link 2행을 유지했다. |
| G3 상인 정규식 | 통과(소유자 보고, 2026-11-20) | [필수 점검](ingame-checklist.md#필수-점검) 3단계 | 1막 상인 검색칸에서 구매 대상만 강조되고 채팅으로 전송되지 않는 기준이다. 이름·설명문 오탐을 따로 센 선택 점검은 미검증이다. |
| G7 젬 획득 안내 | 통과(소유자 보고, 2026-11-20) | [필수 점검](ingame-checklist.md#필수-점검) 2단계 | 첫 스킬 세트의 1막 가이드에 한국어 보상 선택 줄과 상인 구매 줄이 표시된다. |
| G8 PoB 가져오기 | 통과(소유자 보고, 2026-11-20) | [필수 점검](ingame-checklist.md#필수-점검) 1단계 | 코드·승인 pobb.in 링크는 새 슬롯으로 가져온다. 코드 가져오기 후 스킬 세트 9개가 보이고, 잘못된 링크는 오류를 알리며 슬롯을 만들지 않는다. |
| G9 상인 자료 분리·고지 | 일치(에이전트 파일 대조, 2026-11-20) | [G9 파일 대조](ingame-checklist.md#g9-파일-대조), 로컬 `build/phase4-g9-evidence.md` | vendor JSON·라이선스 쌍과 README 고지 일치. 최초 대조에서 빠진 `game/regex_ko.json`은 `tables` 재실행과 `pack` 재생성으로 포함했다. 재대조에서 해시 18/18 일치, zip 최상위 `datapack/` 아래 파일 19개, `check` 종료 0. |
| G11 슬롯 보존 | 통과(소유자 보고, 2026-11-20) | [필수 점검](ingame-checklist.md#필수-점검) 5단계 | 조건과 진행이 다른 두 슬롯을 번갈아 선택한 뒤 앱을 재시작해도 각 슬롯의 조건·진행이 유지된다. |

## 자동 검사

Phase 4 worktree의 `build/phase4-i1-final/summary.txt`에 기록된 최종 검사다. 실행 HEAD는 `c0e349d66c4728acbc9275615b099545c90387df`이며 당시 변경 경로는 0개였다. 아래 수치는 해당 실행에서 옮겼으며, 이 문서 작업에서 검사를 재실행하지 않았다. `—`는 시험 건수 집계가 없는 명령이다.

| 기록 ID | 명령 | 종료 코드 | 시험 묶음 | 통과 | 실패 | 무시 |
| --- | --- | --- | --- | --- | --- | --- |
| `01-build` | `cargo build --workspace` | 0 | — | — | — | — |
| `02-workspace-test` | `cargo test --workspace` | 0 | 68 | 801 | 0 | 12 |
| `03-core` | `cargo test -p exile-core --test pob_fixture --test pob_import --test slot_choices --test acquire --test regex_gen --test guide_view --test progress --test log_replay` | 0 | 8 | 155 | 0 | 1 |
| `04-datapack` | `cargo test -p datapack-build --test wiki_map --test tables --test pack` | 0 | 3 | 62 | 0 | 0 |
| `05-app` | `cargo test -p exile-app --test slots --test save_queue --test pobbin --test slot_screen --test regex_menu --test paste --test search_menu --test session --test watch` | 0 | 9 | 170 | 0 | 0 |
| `06-platform` | `cargo test -p exile-platform --test hook_dispatch --test hook_thread` | 0 | 2 | 27 | 0 | 5 |
| `07-clippy` | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | — | — | — | — |
| `08-fmt` | `cargo fmt --all --check` | 0 | — | — | — | — |
| `09-real-pack-ignored` | `cargo test -p exile-core --test acquire approved_pack -- --ignored` | 0 | 1 | 1 | 0 | 0 |

빌드와 Clippy 경고는 각각 0건이다. 별도로 실행한 승인 팩 시험도 게임 화면을 확인한 것은 아니다.

`main`은 `c0e349d`로 fast-forward 병합됐다(`main` reflog에서 확인). 이 결과 문서를 작성하기 전에 `git log --oneline c0e349d..HEAD`를 실행한 결과는 다음과 같다. 세 커밋의 변경 경로도 대조했으며 모두 `docs/` 아래에 있었다.

```text
eb218f0 docs: Phase 4 필수 점검 소유자 결과 기록(5단계 대기)
319042c docs: Phase 4 G9 파일 대조 결과
d6758c2 docs: Phase 4 게임 점검을 필수 7단계로 줄임
```

## 소유자 결정

| 날짜 | 결정 | 근거 위치 |
| --- | --- | --- |
| 2026-11-17 | Phase 2B·3 게임 판정을 유예하고 Phase 4에 착수한다. | [계획의 선행 관문](plans/2026-11-17-phase4-pob-acquire-regex.md#선행-관문), [설계의 진행 순서](designs/exile-gpui.md#진행-순서) |
| 2026-11-17 | UA는 연락처 없이 앱 식별(`Exile-GPUI/<버전>`)만 사용한다. | [계획의 선행 관문과 계획자 판단 목록](plans/2026-11-17-phase4-pob-acquire-regex.md#계획자-판단-목록) |
| 2026-11-18 | 동명 NPC는 같은 막이고 원시 `NPCs.ShopSet`이 null이 아닌 후보가 정확히 하나일 때 채택한다. 고정 1306행 대신 서버 COUNT와 수집 행 수의 일치 및 `vendor_rewards._ID` 중복 0을 요구한다. | [계획의 선행 관문](plans/2026-11-17-phase4-pob-acquire-regex.md#선행-관문), [P0-5](phase0-results.md#p0-5-wiki-받기) 3차 실행 |
| 2026-11-18 | Arcane Link 2행은 임의 매핑이나 예외 파일 변경 없이 미해결로 유지한다. | [P0-5](phase0-results.md#p0-5-wiki-받기) 3차 실행의 후속 결정 |
| 2026-11-20 | 보상 offer가 없는 판매 전용 퀘스트의 구매 줄은 `quest`가 같은 기존 가이드 단계의 하위 줄로 붙인다. 해당 단계가 여럿이면 첫 번째로 보이는 단계에 붙이며 새 단계나 가짜 보상 offer를 만들지 않는다. | [계획의 선행 관문](plans/2026-11-17-phase4-pob-acquire-regex.md#선행-관문) |
| 2026-11-20 | 게임 점검의 판정 범위를 필수 7단계로 줄인다. 선택 점검이 미검증이어도 판정을 막지 않는다. | [Phase 4 점검표](ingame-checklist.md#필수-점검), [설계의 진행 순서](designs/exile-gpui.md#진행-순서) |
| 2026-11-20 | `acquire/expected.json` 11행을 Exile-UI 로직·자료 교차 확인 일치로 승인한다. 상인 NPC는 Exile-UI 자료에 없어 대조하지 않았다. | `crates/core/tests/fixtures/acquire/oracle-notes.txt`의 Exile-UI 교차 확인 절 |

## 남은 미검증·알려진 문제

- 선택 점검 40행 중 39행 [미검증]. G3 소유자 검토 행만 Exile-UI 교차 확인으로 승인했다.
- `wiki_map` 루프백 시험에서 간헐적으로 발생한 OS 오류 10054의 원인은 미확정이다. 진단만 추가했다.
- M3(슬롯 삭제 시험의 실제 시계·좌표 의존)는 판정 뒤 해소했다(2026-11-20). `SlotScreen::with_clock`으로 시험용 시계를 주입하고 `debug_selector`로 행 위치를 찾는다. `cargo test -p exile-app --test slot_screen` 18개 통과. 실제 게임 입력은 확인하지 않았다.
- 실제 Win32 훅 재연결은 자동 시험하지 않았다.
- Phase 2B·3의 필수 점검은 2026-12-01에 통과했다([Phase 2 결과](phase2-results.md), [Phase 3 결과](phase3-results.md)). 선택·잔여 점검은 Phase 4 판정과 별도로 [미검증]으로 남는다.

## 판정

**Phase 4 통과(소유자 보고 기준, 2026-11-20)**. 2026-11-20 소유자가 판정 기준으로 정한 필수 점검 7단계가 모두 소유자 보고로 통과했다. 에이전트는 게임 화면을 직접 관찰하지 않았다. 자동 검사와 G9 파일 대조는 게임 점검의 증거로 대신 쓰지 않았으며, 선택 점검과 당시 선행 Phase 유예 항목은 [미검증]으로 남겼다(2026-12-01 선행 Phase 필수 점검 통과: [Phase 2 결과](phase2-results.md), [Phase 3 결과](phase3-results.md); 선택·잔여 점검은 [미검증]).
