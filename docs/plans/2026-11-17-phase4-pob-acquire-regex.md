# Exile-GPUI Phase 4: PoB, 젬 획득 안내, 상인 정규식, 슬롯 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 시작 때 P0-5로 Wiki 상인 판매 원천을 판정하고, PoB 가져오기·젬별 획득 안내·상인 정규식·최대 9개 슬롯을 끝까지 연결해 성공 기준 3·7·8과 G9의 상인 데이터 분리·라이선스, G11을 판정할 수 있게 한다.

**Architecture:** `core`는 PoB 본문 해석과 영속 슬롯 타입, 획득 계획과 가이드 표시 목록, 정규식 생성만 맡는다. `datapack-build wiki`는 Wiki를 순차 수집해 별도 vendor 자료를 만들고, `app`은 GPUI HTTP 클라이언트·슬롯별 요청 세대·저장 대기열·비활성 슬롯/정규식 창을 연결한다. 기존 붙여넣기 작업자·휠 훅·가이드 다시 읽기·원자 저장을 넓히며, 트리 도식과 아이템 글 해석은 Phase 5에 남긴다.

**Tech Stack:** Rust 1.98.1, edition 2024. GPUI·gpui_platform·reqwest_client·http_client는 모두 Zed `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`. 기존 workspace의 `quick-xml` 0.42, `base64` 0.23, `flate2` 1.1, `regex` 1, `ureq` 3, `serde`·`serde_json`·`sha2`·`async-channel`·`clap`·`zip`을 쓴다. app의 AsyncRead·future 경주에 `futures` 0.3을 직접 의존으로 추가한다. crates.io의 GPUI 버전 번호로 고정 git 소스를 대체하지 않는다.

**Spec:** `docs/designs/exile-gpui.md` G3·G7·G8·G9·G11, §2.3~2.6(`:388-440`), §3.5(`:524-532`), §4 슬롯(`:695-717`), §7.1·7.3(`:793-825`), §9.1(`:848-856`), §11 P0-5(`:961`), §12(`:964-972`), §13 Phase 4(`:984`), 진행 순서(`:1187-1208`), 파일 20·29·30·31·32·38·50·53·55·61~63·70·75·76. 형식은 Phase 3 및 Phase 2B 계획을 따른다. 대조 자료는 `local://phase4-recon.md`, `local://phase4-ua.md`, `local://pob-fixture-check-v2.md`, `build/phase4-pob/v2/summary.txt`다. 이 초안 작성에서는 제품 구현·픽스처 반입·추가 검사를 하지 않는다.

## 선행 관문

**계획 전체 승인(소유자, 2026-11-17). 데이터 반입(Task 2)은 대기. UA는 연락처 없이 앱 식별만 사용**

1. **Phase 2B·3 게임 판정 결정:** 선택: **판정 유예 후 착수(소유자, 2026-11-17)**. 유예 범위는 다음과 같다.
   - [미검증] Phase 2B 게임 점검(`docs/ingame-checklist.md:190-366`) 전체.
   - [미검증] 2B Task 5 저장 화면 픽스처.
   - [미검증] Phase 3 게임 점검(`docs/ingame-checklist.md:370-457`).
   - [미검증] `docs/phase2-results.md`·`docs/phase3-results.md` 작성.
   위 항목들은 계속 [미검증]이며 통과로 고쳐 적지 않고, Phase 4 통과 판정과 따로 관리한다. Phase 4 구현 완료와 실기 통과도 구분한다.
2. **기준선:** 앞 조사 `cargo test --workspace`는 종료 101, 중단 전 473 통과·1 실패·5 무시였다. 실패는 `hdr_active_returns_without_error`, `Unsupported("모니터에 대응하는 DXGI 출력이 없습니다")`다(`build/phase4-recon-test.txt:877-903`). `cargo clippy --workspace --all-targets -- -D warnings`는 종료 0이었다(`build/phase4-recon-clippy.txt:103-105`). 이번 초안에서 재실행하지 않았다. 원인을 환경으로 단정하거나 시험을 ignore로 바꾸지 않는다. 마지막 전체 검사가 같은 실패로 끝나도 전체 통과가 아니며 별도 원인 조사·해소 뒤에만 Phase 종료를 판정한다.
3. **UA 결정(소유자, 2026-11-17):** 형식은 `Exile-GPUI/<버전>`이다. **소유자 결정: 연락처 없이 앱 식별 UA. MediaWiki·pobb.in 문서가 권하는 연락처는 생략함.** UA 연락처 대기는 해제했으며 P0-5 실제 Wiki 요청을 승인했다. Chrome UA나 UA 생략으로 대체하지 않는다. Task 2 이후는 P0-5 통과와 데이터 반입 승인을 모두 받은 뒤 시작한다.
   - **소유자 승인 2026-11-18:** 동명 NPC는 NpcId의 `/ActN/` 막과 행 act가 같고 원시 NPCs.ShopSet이 null이 아닌 후보로 좁힌다. 정확히 하나일 때만 채택하며 퀘스트 보상 NPC 교차는 폐기한다. 후보 하나·npc_alias 경로는 유지한다.
   - **소유자 승인 2026-11-18:** 고정 1306행 대신 수집 전 동일 tables/join_on의 COUNT 일치·vendor_rewards._ID 중복 0을 요구한다. 정렬 끝에 _ID를 추가하고 COUNT를 포함한 모든 요청 사이 1초 이상·자동 재시도 금지를 유지한다. 설계 문서 갱신은 Task 15에서 한다.
   - **소유자 승인 2026-11-20:** 팩에 보상 offer가 없는 퀘스트(예: `a6q4`)의 구매 줄은 가이드에서 `quest`가 그 퀘스트와 같은 기존 단계의 하위 줄로 붙이고, 여럿이면 가이드 순서의 첫 보이는 단계에 붙인다. 새 단계 Id와 가짜 보상 offer는 만들지 않는다. offer가 있는 퀘스트는 첫 보상 offer 아래에 두는 기존 규칙을 유지한다. 보상 offer 용량·선택, optional 숨김/건너뜀(`reward_offers` 기준만), 페이지 수, lookahead는 바뀌지 않으며, anchor 누락 진단은 보상 offer 단계도 quest 단계도 없을 때만 낸다. 이 계약의 게임 안 판정은 [미검증]이다(`docs/ingame-checklist.md`).
4. **데이터 변경 승인:** Task 2의 소유자 PoB 반입·정제·변형·시험 팩 보강 및 사람이 쓸 기대값을 승인받아야 한다. 소유자 링크 두 개를 `pobbin_links.txt`에 공개해도 되는지도 별도로 확인한다. `build/`에서 받은 자료가 있다는 사실은 저장소 반입 허가가 아니다.
5. **문서 시차:** 현재 `guide/`에는 1~10막 한국어화 커밋이 있지만 설계·점검표·GPUI 지도에는 “1막 초안 확인 대기” 문구가 남아 있다. `phase0-results.md:246,262`의 정규식 재확인 “Phase 3”도 현재 Phase 4 설계와 다르다. Task 15에서 구현 현황·소유자 확인·게임 판정을 분리해 정리한다. 과거 결과를 소급해 통과시키지 않는다.

## Global Constraints

- 작업 전 `AGENTS.md`, `docs/gpui-guide.md`와 이 계획의 Spec을 읽는다. 실행 직전 현재 구현과 다시 대조하되 제품 변경은 승인 범위 안에서만 한다.
- `core`는 GPUI·Win32·네트워크에 의존하지 않는다. `windows`는 `platform`만, GPUI는 `app`만 사용한다. 빌드 시 Wiki는 `datapack-build`, 사용자의 pobb.in 가져오기는 `app`만 요청한다.
- **창/전경:** `activate_window`, `cx.activate`, OS 전경 전환, 포커스 설정을 추가하지 않는다. 창은 `overlay::open_overlay`로 만들며 `focus: false`, 숨긴 채 생성·adopt·배치한다. 동기 Win32 메시지를 보내는 adopt/show/hide/set_mode/flush_deferred는 `cx.spawn` 전경 작업에서만 호출한다. render/update/App::defer 안에서 호출하지 않는다.
- **입력:** 우리 SendInput의 `INPUT_MARK`, 전경 재확인, 수정키 대기 500ms, 120ms 뒤 조건부 클립보드 복원, 개인정보 표시를 그대로 유지한다. 사용자 문자열과 PoB 본문을 프로그램 로그에 쓰지 않는다.
- **Enter:** 기존 Enter 없는 붙여넣기 순서를 재사용한다. 상인 정규식의 Enter 없는 검색·강조는 Phase 4 실기 관문에서 별도로 확인한다. 채팅 전송 위험이 있는 Enter를 추정으로 다시 넣거나 토글 설정을 만들지 않는다.
- **PoB 제한:** 입력/HTTP 본문 2MiB, zlib 해제 64MiB, 요청+본문 전체 10초. DTD와 사용자 정의 엔티티 확장 금지. 지원하지 않는 옛 SkillSet 없는 XML에는 명시적 오류를 낸다.
- **Wiki:** limit=500, 고정 정렬, 빈 페이지까지 순차 수집, 요청 사이 1초 이상, 자동 재시도 없음. HTTP 200이어도 HTML 봇 확인 화면이나 API error JSON이면 실패다. Chrome 위장/쿠키 우회/차단 페이지 자동 통과를 구현하지 않는다.
- **UA 근거:** 앞 비교에서 PoE Wiki는 Chrome UA에 200 HTML 봇 확인 화면을 줬다. [MediaWiki 지침](https://www.mediawiki.org/wiki/API:Etiquette#The_User-Agent_header)은 브라우저 UA 복사를 말리고, [pobb.in Public API](https://github.com/Dav1dde/pasteofexile#public-api)는 앱 식별·연락처를 요구한다. **소유자 결정(2026-11-17): 연락처 없이 앱 식별 UA(`Exile-GPUI/<버전>`). MediaWiki·pobb.in 문서가 권하는 연락처는 생략함.** 이는 문서 권고와 구분한 소유자 결정이며 PoE Wiki가 Wikimedia 정책 전체를 공식 채택했다고 단정하지 않는다.
- **가이드:** 한국어 이름은 팩에서, 조사는 기존 `particle::choose`/`render`에서 얻는다. 보상/구매 하위 줄을 위해 `guide/act-N.toml`, 기존 단계 Id, 조건·지역을 고치지 않는다. 구매 줄은 독립 VisibleStep이 아니며 수동 이동/lookahead 개수를 늘리지 않는다. 보상 offer가 없는 퀘스트의 구매 줄은 소유자 승인 2026-11-20에 따라 같은 `quest`의 기존 단계에 붙는다(승인 3항 참조).
- **영속 상태:** PoB 파생 해석 결과·BuildPlan은 JSON에 쓰지 않는다. 받은 raw·조건·선택·획득함·진행만 저장한다. 저장된 raw의 재해석에는 네트워크를 쓰지 않는다. 실패 시 원문·조건·진행을 보존하고 PoB 의존 안내만 중단한다.
- **저장:** 새 형식·읽기 불가 경로의 writable=false를 지키며 덮어쓰기·삭제도 금지한다. 같은 경로의 저장/삭제는 한 대기열로 직렬화한다. 종료 때 마지막 저장·진행 중 클립보드 복원을 기다리되 UI 스레드를 막지 않는다.
- **개인정보:** 실제 로그·캐릭터·계정 이름을 계획·시험·픽스처·보고서·로그에 넣지 않는다. 소유자 XML의 `<Import>` 요소와 `importLink` 값은 저장소에 반입하지 않는다. 합성 사용자 링크는 개인 계정이 아닌 `fixture-user` 같은 명시적 시험 값만 쓴다.
- 커밋은 승인된 실행에서만, 해당 태스크 파일만 경로로 지정해 스테이징하고 `-a`/`-A`는 쓰지 않는다. 푸시하지 않는다.
- exported symbol을 바꾸기 전 LSP references로 호출부를 찾는다. 사용할 수 없는 경우 그 사실을 기록하고 전체 호출부를 정적으로 대조한다. 옛 시그니처용 shim/alias를 남기지 않는다.
- 각 태스크의 `Expected`는 **앞으로 얻어야 하는 결과**다. 이번에 실행한 결과가 아니다. 실패를 통과로 표기하거나 범위를 줄여 숨기지 않는다.

## 설계와 다르게 정한 것(승인 대상)

아래는 기존 설계의 미정 부분을 구체화한 **계획자 판단**이다. 승인 전 합의된 제품 요구로 취급하지 않는다.

1. **픽스처 9세트 채택·데이터 반입:** 유지관리자가 새 2세트 빌드를 만드는 대신 소유자가 제공한 `https://pobb.in/6vplBhXTp6SQ`의 Witch/Elementalist 92, SkillSet 9·Spec 9를 쓴다. `<Import>`를 제거한 XML에서 모든 정상 코드 변형을 만든다. 소유자 일반 링크 `https://pobb.in/L2ZCWSyaCPpa`, `https://pobb.in/6vplBhXTp6SQ`를 `pobbin_links.txt`에 넣는 것과 시험 팩/기대값 보강은 **데이터 변경, 승인 대상**이다. 승인 전 반입하지 않는다.
2. **실행 중 경계:** `SlotState`는 영속 자료, `Pob`는 파생 해석, `BuildPlan`은 선택·팩에서 계산한 안내다. `plan(slot: &SlotState, pob: &Pob, pack: &DataPack) -> BuildPlan`으로 고정한다. 원문을 acquisition 함수 안에서 매번 해석하지 않는다.
3. **스킬 세트 선택:** `skill_set_selection[i]`는 **XML 파일의 SkillSet 등장 순서(0부터)**다. id나 제목 순서로 재정렬하지 않는다. 새 가져오기는 `activeSkillSet`의 id를 실제 등장 위치로 찾아 그 하나만 켜며, 유효한 active id가 없으면 첫 세트를 켜고 경고한다. 이번 픽스처의 id 순서는 `[6,7,8,4,5,1,3,2,9]`; active id=1은 **index 5**다. G3의 1막 시험은 별도로 index 0(id 6)을 선택한다.
4. **건너뛰기와 슬롯 형식:** GemChoice를 `Act(u8)`/`Skip` enum으로 바꾸고 JSON은 `{"act":2}`/`{"skip":true}`로 쓴다. act=0 같은 암묵 규칙을 만들지 않는다. 슬롯만 형식 2로 올리고 형식 1의 기존 act 객체를 명시적으로 변환한다. app/calibration/guide_copies 형식은 1 유지. 구버전 앱이 새 슬롯을 조용히 잘못 해석하지 않게 한다(Task 5).
5. **묶음과 젬 enabled:** 선택 세트·묶음·개별 Gem의 enabled가 **모두 true인 젬만** 대상으로 삼는다. 빈 묶음은 정상 빈 목록이다. nameSpec이 이름을 결정하고 XML gemId로 이름을 임의 조립하거나 무조건 덮어쓰지 않는다. 명칭 변경 사례는 Task 4 시험으로 고정한다.
6. **선택 충돌:** 한 퀘스트 보상 offer에서는 한 젬만 받는다. 후보는 막→quest 우선→offer/NPC/GemId 사전순으로 정렬한다. 같은 offer를 원하는 젬들이 겹치면 GemId 사전순 앞을 배정하고 나머지는 다음 합법 후보(판매 포함)로 보낸다. 사용자 막 선택은 그 막 안에서만 배정하며 실패하면 자동으로 다른 막으로 바꾸지 않고 획득처 미상을 보인다.
7. **저장·요청 수명:** 슬롯별 epoch와 import request 번호, 별도 화면 generation을 둔다. 슬롯 전환 자체로 다른 슬롯의 유효한 import를 버리지 않지만, 삭제/새 가져오기/확정 편집은 그 슬롯의 이전 import를 무효화한다. 붙여넣기/정규식·캡처는 전환 즉시 취소한다. 저장은 snapshot의 슬롯 번호로 경로를 계산하고 삭제도 같은 SaveQueue에 넣는다(Task 9).
8. **생성 정규식 소유권:** 휠 세션은 사용자 목록도 생성 정규식도 **선택 당시 Entry 스냅샷 하나를 소유**한다. 생성 목록을 `search_strings.toml`이나 가짜 list_id에 끼워 넣지 않는다. 사용자 목록 다시 읽기·슬롯/젬 선택 변경은 기존 메뉴·휠을 끝낸다(Task 13).
9. **외부 자료 전달:** Wiki에는 `_pageName=wiki_page` alias를 추가해 metadata_id 없는 젬의 제목 fallback·미해결 식별자를 확보한다. 한국어 검색 예외는 빌드 도구 전용 TOML을 앱이 읽는 대신, `game/regex_ko.json`(GemId 배열, 없으면 빈 목록)으로 팩에 전달한다. UA는 동일 core helper로 `Exile-GPUI/<버전>`만 만든다. **소유자 결정(2026-11-17): 연락처 없이 앱 식별 UA. MediaWiki·pobb.in 문서가 권하는 연락처는 생략함.** 연락처 환경변수는 쓰지 않으며 설계 문서 갱신은 Task 15에서 한다.

## 파일 책임 지도

| 파일 묶음 | 책임 | 소유 태스크 |
| --- | --- | --- |
| `datapack-build/src/wiki.rs`, `tests/wiki_map.rs` | Cargo 수집·맞춤·P0-5 보고·vendor 고지 | 1 |
| `core/tests/fixtures/pob/`, `fixtures/acquire/`, 기존 datapack-mini | 정제 빌드·코드 변형·사람 작성 oracle·시험 팩 | 2, 6 |
| `core/src/pob/{mod,link,decode,xml,gems}.rs` | 링크·제한 해제·순수 XML·젬 이름 해석 | 3, 4 |
| `core/src/state/slot.rs`, `state/{mod,store}.rs` | 슬롯 형식 2·변환·선택 규칙 | 5 |
| `core/src/acquire.rs`, `guide/view.rs` | 획득 계획·하위 줄 참조·숨김/건너뜀 | 6, 7 |
| `core/src/regex.rs`, `datapack/{load,mod}.rs`, builder tables | 정규식·한국어 예외 전달 | 8 |
| `app/src/slots.rs`, `session.rs`, `save_queue.rs` | 9슬롯 런타임·snapshot·세대·직렬 삭제 | 9 |
| `app/src/pobbin.rs` | GPUI HTTP·전체 타이머·background 해석 | 10 |
| `app/src/ui/slot_screen.rs`, `tray.rs`, `app.rs` | 슬롯 클릭 UI·새 창·이벤트 연결 | 11 |
| `platform/src/hook/{dispatch,thread,mod}.rs`, `app/src/omni.rs` | 지역별 omni 프로필과 길게 분기 | 12 |
| `app/src/{omni,paste}.rs`, `ui/regex_menu.rs`, `app.rs` | 스냅샷 휠·정규식 메뉴·같은 붙여넣기 경로 | 13 |
| `datapack-build/src/pack.rs`, README | G9 포장·고지 | 14 |
| 설계·점검표·GPUI 지도·결과 문서 | 승인된 계약·실기 관문·시차 정리 | 15 |

`app.rs`의 기존 모듈 구조를 유지하고 새로운 전체 프레임워크나 이벤트 버스를 만들지 않는다. 반복 수정되는 파일은 실행 순서대로 통합한다. Files의 crate manifest/lockfile 수정은 해당 의존을 처음 소비하는 태스크에만 포함한다.

## Review Focus

1. **슬롯 1 저장이 진행되는 중 슬롯 2로 전환·슬롯 1 삭제·재사용:** 이전 쓰기/HTTP 결과가 새 슬롯을 복구하거나 덮어쓰면 안 됨 → Task 9 `switch_during_save_uses_snapshot_slot`, `delete_after_inflight_write_does_not_resurrect_slot`, Task 10 `deleted_slot_rejects_late_import`.
2. **200 HTML 봇 화면과 본문만 지연되는 서버:** 정상 코드/JSON으로 오인하거나 10초 제한을 헤더 단계에만 적용하면 안 됨 → Task 1 `html_200_is_not_cargo_success`, Task 10 `body_stall_times_out_whole_request`.
3. **id와 순서가 다른 9세트·disabled 젬·빈 묶음:** 다른 세트/꺼진 젬을 구매 대상으로 넣으면 안 됨 → Task 4 `skill_set_ids_keep_document_order`, Task 5 `active_id_one_selects_index_five`, Task 6 `disabled_gem_and_empty_group_do_not_add_targets`.
4. **구매/획득함 변경 때문에 현재 optional 단계가 숨음:** 하위 줄 수가 페이지 수를 늘리거나 진행이 사라져 panic하면 안 됨 → Task 7 `acquisition_lines_do_not_create_steps`, `acquired_change_relocates_hidden_current_step`.
5. **정규식 휠 중 사용자 파일 다시 읽기·슬롯 변경·전경 상실:** 옛 Entry 인덱스로 새 목록을 찾거나 늦은 Done으로 휠이 되살아나면 안 됨 → Task 13 `regex_wheel_owns_generated_entry`, `reload_and_slot_switch_cancel_pending_wheel`, `stale_done_cannot_revive_regex_wheel`.

---

### Task 1: P0-5 — Wiki 수집·맞춤·보고서·라이선스

**Review:** per-task — external input, persisted data

**Files:**
- Create: `crates/datapack-build/src/wiki.rs`, `crates/datapack-build/tests/wiki_map.rs`, `crates/datapack-build/tests/fixtures/cargo_page.json`, `crates/core/src/http_identity.rs`, `crates/core/tests/http_identity.rs`
- Modify: `crates/datapack-build/src/main.rs`, `src/lib.rs`, `src/exceptions.rs`, `crates/datapack-build/Cargo.toml`(ureq), `crates/core/src/lib.rs`, `Cargo.lock`, `docs/phase0-results.md`
- 승인된 예외가 필요할 때만 Modify: `tools/datapack/exceptions.toml`(이유·확인 날짜 포함; 데이터 변경 승인 필요)

**Interfaces:**
- Consumes: `BuildConfig`, `Exceptions`, 기존 `Names`, `Gems`, `QuestRewards`, `VendorRewards`, `Classes`. 완성된 DataPack/guide 없이 staging의 `game/{names,gems,quest_rewards}.json`과 `<build-dir>/raw/<patch>/tables/English/NPCs.json`의 Id/ShopSet을 읽는다. 원시 파일이나 필수 열이 없으면 네트워크 수집 전에 명령을 실패시킨다. 데이터 팩 형식은 바꾸지 않는다(소유자 승인 2026-11-18).
- Produces(core): `http_identity::user_agent(version: &str) -> Result<String, IdentityError>`. 출력은 `Exile-GPUI/<버전>`이며 제품 두 호출부가 같은 helper를 쓴다. 빈 버전·제어 문자는 `InvalidVersion`으로 네트워크 호출 전에 거부한다. 연락처 인자·환경변수·누락 오류·`.invalid` 검사는 없다. **소유자 결정(2026-11-17): 연락처 없이 앱 식별 UA. MediaWiki·pobb.in 문서가 권하는 연락처는 생략함.**
- Produces(wiki): `CargoRow { row_id: u64, wiki_page: String, quest_id: Option<String>, quest: String, metadata_id: Option<String>, act: Option<u8>, class_ids: String, classes: String, npc: Option<String> }`; `_ID=row_id` alias와 `row id`·`quest id`·`metadata id`·`class ids` 키를 명시적으로 읽는다. null 처리 승인(2026-11-17): metadata_id는 제목 fallback, class 목록은 빈 값으로 읽되 모순은 unresolved, 필수 quest_id/npc/act는 사유와 함께 unresolved로 보존한다. 행 ID는 검증에 필수이므로 누락·null은 응답 실패다.
- `parse_page(text: &str) -> anyhow::Result<Vec<CargoRow>>`, `map_rows(rows: &[CargoRow], names: &Names, gems: &Gems, rewards: &QuestRewards, npc_shops: &BTreeMap<String,u8>, exceptions: &Exceptions, fetched_at: &str) -> WikiReport`. npc_shops는 raw NPCs의 ShopSet non-null 행에서 NpcId→ActN으로 한 번 구성한다.
- `WikiReport { vendor: VendorRewards, rows: usize, server_count: Option<usize>, duplicate_rows: usize, requests: usize, wiki_gems: usize, matched_gems: usize }`; 고유 젬 분모/분자 정의는 유지한다. 소유자 승인 2026-11-18: `passes_p05()`는 server_count=Some(rows) AND duplicate_rows=0 AND 빈 분모 아님 AND `matched_gems * 100 >= wiki_gems * 95`다. 순수 map 결과는 COUNT를 측정하지 않아 server_count=None이며 실제 수집 결과에서만 측정값을 채운다. COUNT 불일치·중복은 발행 전 실패해 이전 vendor 자료를 보존한다.
- `run(build_dir: &Path, repo: &Path, cfg: &BuildConfig) -> anyhow::Result<WikiReport>`; CLI `wiki`. 소유자 승인 2026-11-18: 같은 tables/join_on의 `fields=COUNT(*)=n`을 먼저 한 번 요청한다. 페이지에는 `_pageName=wiki_page`, `_ID=row_id`를 추가하고 limit 500·offset 0/500/1000/1500…·act/quest_id/_pageName/_ID 정렬로 빈 페이지까지 받는다. COUNT 응답 뒤에도 다음 요청 전 1초 이상 쉰다. 자동 재시도 없음.
- metadata_id 우선, 없을 때 제목 매칭. Class 코드와 영어 목록을 집합으로 비교하고 빈 class_ids는 All, 모순은 unresolved다. 소유자 승인 2026-11-18: NPC 동명은 행 act와 같은 `/ActN/`이며 raw ShopSet이 non-null인 후보로 좁혀 정확히 하나만 채택한다. 0개·여러 개는 각각 사유와 함께 unresolved이며 퀘스트 보상 NPC 교차·첫 후보/사전순 대체는 없다. 단일 후보와 npc_alias 경로는 유지한다. quest_rule.target_offer의 quest 환원 및 기존 skip 기록은 유지하고 예외를 하드코딩하지 않는다.
- 산출물 `<build-dir>/pack-staging/<patch>/vendor/{vendor_rewards.ko.json,LICENSE-vendor-data}`와 `<build-dir>/wiki/<patch>/report.json`. JSON에는 source/license/fetched_at/rewards/unresolved. 고지에는 CC BY-NC-SA 3.0 원문·Wiki Copyrights 링크·시각·변환 내역. 전체 수집·변환을 마친 뒤 완성한 vendor 디렉터리를 교체한다. 도중 실패 시 이전 완성 자료를 보존한다.

- [ ] **Step 1: 실패하는 시험 작성** — 기존 class/metadata/null/quest/보존 회귀를 유지하고 `npc_tie_uses_act_and_non_null_shop_set`, 0개·여러 개·단일 후보·alias 보존을 시험한다. Clarissa Town/Slums, Nessa Act1/Act6, Lilly Act6/Act10/Epilogue 고정 입력과 raw 파일/ShopSet 열 누락 실패를 포함한다. COUNT→1초 대기→고유 _ID 정렬 페이지 순서, COUNT 불일치·중복 ID 실패, 서버 COUNT 기반 P0-5·고유 젬 수·UA를 고정 입력/로컬 서버로 시험한다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test http_identity` 및 `cargo test -p datapack-build --test wiki_map`. Expected: 새 모듈/API 없음으로 실패.
- [ ] **Step 3: 구현** — 위 함수와 CLI를 연결한다. 순수 parse/map 시험에는 고정 입력, HTTP 순차/간격 시험에는 로컬 서버와 기록 시계를 사용한다. 이 주입점은 모듈 내부 함수로 한정하며 제품용 범용 HTTP trait를 만들지 않는다. API error 객체·HTML·비정상 HTTP는 명령 실패로 처리한다.
- [ ] **Step 4: 오프라인 확인** — 위 두 명령. Expected: PASS. `pagination_waits_one_second_and_stops_on_empty`, `request_failure_is_not_retried`에서 요청 순서·1초 간격·추가 요청 0을 확인한다.
- [ ] **Step 5: 실제 P0-5 실행** — **소유자 승인 2026-11-18:** 앱 식별 UA로 `cargo run -p datapack-build -- --patch 3.29.3.4 wiki`를 한 번 실행한다. 서버 COUNT·수집 행 수·_ID 중복 수·요청 수·고유 젬 분모/분자/비율·unresolved 건수/사유를 기록한다. 새 기준은 행 수 일치·중복 0·젬 95% 이상·미해결 보고서다. 미해결은 숨기지 않고 그대로 보고하며 예외 파일을 고치지 않은 채 소유자에게 질문한다. 실패 시 자동 재시도·우회는 없다.
- [ ] **Step 6: 결과 기록** — `docs/phase0-results.md`에 P0-5 날짜·팩 패치·앱 식별 UA 형식/소유자의 연락처 생략 결정·요청 수·행 수·고유 젬 수/비율·미해결 파일 경로·판정·예외 적용·실패 분기를 추가한다. 공개 기록에는 원문 요청/개인정보가 아닌 집계와 미해결 게임 자료만 쓴다. HTML이면 실패로 남기고 우회하지 않는다. Task 2 이후는 P0-5 통과 기록과 데이터 반입 승인 뒤에 시작한다.
- [ ] **Step 7: 커밋** — 제목 `feat(datapack): Wiki 상인 판매와 P0-5 판정`; 승인된 실행에서 해당 태스크 파일만 경로로 지정해 스테이징하고 `-a`/`-A`는 쓰지 않는다. 푸시하지 않는다. build 산출물은 커밋하지 않는다.

### Task 2: 승인된 PoB 픽스처 정제·변형·독립 oracle 준비

**Review:** per-task — privacy, fixture provenance

**Files:**
- Create: `crates/core/tests/fixtures/pob/fixed_build.xml`, `urlsafe_padded.txt`, `urlsafe_unpadded.txt`, `standard_padded.txt`, `standard_unpadded.txt`, `with_whitespace.txt`, `corrupt_base64.txt`, `corrupt_zlib.txt`, `pobbin_links.txt`, `manifest.json`, `crates/core/tests/pob_fixture.rs`
- Create: `crates/core/tests/fixtures/acquire/expected.json`, `oracle-notes.txt`
- Modify: `crates/core/tests/fixtures/datapack-mini/game/{names,gems,quest_rewards}.json`, `meta.json`; Create: `crates/core/tests/fixtures/datapack-mini/vendor/vendor_rewards.ko.json`, `vendor/LICENSE-vendor-data`
- Modify: `crates/core/Cargo.toml`(시험용 dev-dependencies quick-xml/base64/flate2, 후속 태스크에서 일반 의존으로 이동), `Cargo.lock`

**Interfaces:**
- 입력은 이미 받은 `build/phase4-pob/v2/fixed_build.xml`이다. XML 전체를 콘솔에 출력하지 않는다. 조사 당시 원본 해시는 `4ba63828eec897dc8ea1dcced28b91fade58ed719bc3086a021b4fa778e53bf6`이며 **Import 제거 전** 값이다. 반입한 정제본의 해시로 재사용하지 않는다.
- 출력은 `<Import>` 요소 전체를 제거한 `pob/fixed_build.xml`이다. 다른 실제 계정·캐릭터 식별 요소가 발견되면 값을 기록하지 않고 반입을 멈춘다. 게임의 직업·스킬·장비 이름과 개인 이름을 구분한다.
- manifest.json은 `{source_id, sanitized_sha256, class, ascendancy, level, skill_set_ids, active_skill_set, spec_count}`다. source_id는 공개 승인 때만 `6vplBhXTp6SQ`를 쓰고, 아니면 일반적인 출처 표지를 쓴다. 값은 Witch/Elementalist/92, ids `[6,7,8,4,5,1,3,2,9]`, active id=1, Spec 9다.
- 정상 코드 4종은 **동일한 정제 fixed_build.xml 바이트**를 zlib→base64로 표현한다. with_whitespace는 urlsafe_unpadded 앞뒤에 ASCII 공백/CR/LF/TAB을 더한다. 손상 2종은 불법 base64 문자 위치가 정해진 것과 올바른 base64지만 zlib이 아닌 것이다.
- 시험 팩은 현재 게임 표와 Task 1의 승인된 vendor 결과에서 필요한 행을 잘라 만든다. 전체 9세트의 알려진 젬·동명이름 판정용 행, Witch/Elementalist, 필요한 NPC/Quest/Offer를 포함한다. 없는 젬을 가짜 실데이터로 추가하지 않고 모르는 젬 경고의 기대값으로 남긴다.
- expected.json은 설계 32번의 `[{gem,source,act,offer,npc,availability}]`이며 source는 `quest|vendor|unknown`, 없는 값은 null이다. **첫 세트(index 0/id 6) 선택, acquired 없음, 선택 덮어쓰기 없음**을 기준으로 한다. 사람이 XML·표에서 대상 GemId와 기대값을 대조하고 표/Id 근거를 oracle-notes.txt에 쓴다. 시험 대상 decoder/acquire 출력으로 만들지 않는다. Phase 5의 tree expected_sets는 지금 만들지 않는다.

- [ ] **Step 1: 데이터 변경 승인 확인** — 9세트 고정 빌드, Import 제거, mini 팩 보강, 기대값, 링크 두 개 공개 여부를 기록한다. 승인 전에는 반입하지 않는다. 링크 공개가 거절되면 합성 일반 링크와 합성 `fixture-user` 사용자 링크로 문법을 시험하고 실제 URL 연결 시험은 소스 관리 밖에서만 한다.
- [ ] **Step 2: 실패하는 계약 시험 작성** — `fixture_has_no_import_element_or_import_link`, `fixture_is_witch_elementalist_92_with_nine_sets_and_specs`, `fixture_ids_and_active_id_are_hand_checked`, `all_four_encodings_have_identical_xml_bytes`, `whitespace_variant_changes_only_outer_ascii_space`, `fixture_hash_matches_sanitized_bytes`. 시험 대상 PoB decoder가 아니라 base64/zlib 라이브러리와 최소 XML 검사로 바이트 등가성을 확인한다.
- [ ] **Step 3: 실패 확인** — Run: `cargo test -p exile-core --test pob_fixture` / Expected: 픽스처가 없어 실패.
- [ ] **Step 4: 승인 데이터 배치** — Import 제거 뒤 해시를 구하고 변형 파일·manifest·시험 팩을 만든다. 사람이 기대값과 offer당 보상 하나, 미해결/제외 젬을 대조한다. nameSpec/Id의 명칭 변경 사례를 그대로 남긴다. 원본 raw·Import·계정 값은 반입하지 않는다.
- [ ] **Step 5: 확인** — Run: `cargo test -p exile-core --test pob_fixture --test datapack_load` / Expected: PASS. 사람이 출처·동봉 라이선스를 리뷰한다. mini 팩 보강에 따른 기존 기대 건수 변경은 원래 시험의 의미와 검증 강도를 보존한다.
- [ ] **Step 6: 커밋** — `test(core): 승인된 PoB 고정 자료와 독립 기대값`. 소스 관리 밖 raw·조사 스크립트는 선택하지 않는다.

### Task 3: PoB 링크와 제한 있는 코드 풀기

**Review:** per-task — untrusted compressed input

**Files:**
- Create: `crates/core/src/pob/mod.rs`, `decode.rs`, `link.rs`, `crates/core/tests/pob_import.rs`
- Modify: `crates/core/src/lib.rs`, `crates/core/Cargo.toml`(base64/flate2를 일반 의존으로 옮기고 dev 중복 제거)

**Interfaces:**
- `PobError { Empty, InvalidLink, Network(NetworkFailure), NotFound, TooLarge { limit: usize }, Base64 { offset: usize }, Zlib, Xml { line: u32, column: u32, message: String }, NoSkillSet }`; `NetworkFailure { Timeout, Transport, Http(u16) }`. 오류 표시에 raw/XML 조각/개인 URL을 포함하지 않는다.
- `PobbinRef { user: Option<String>, id: String }`; `link::parse_pobbin(text: &str) -> Option<PobbinRef>`, `raw_url(reference: &PobbinRef) -> String`. 설계의 완전 일치 패턴으로 일반/사용자 링크·끝 slash·http/https 입력을 받아 https raw를 만든다. username은 한 경로 segment로 인코딩하고 query/fragment를 섞지 않는다.
- `decode::decode(input: &str) -> Result<Vec<u8>, PobError>`. trim 전 입력 바이트 수 2MiB 이하, 앞뒤 ASCII 공백만 제거한다. 원시 XML은 UTF-8 바이트 그대로, 코드는 URL-safe/표준과 패딩 유무를 모두 받는다. zlib은 64MiB+1까지만 읽고 초과 시 TooLarge다. Base64 위치는 원래 입력의 바이트 offset이다. NoSkillSet에는 설계의 옛 형식 오류 문구를 쓴다.

- [ ] **Step 1: 실패하는 시험 작성** — `urlsafe_and_standard_padding_variants_decode_identically`, `outer_ascii_whitespace_is_accepted`, `raw_xml_is_accepted`, `empty_input_is_explicit`, `corrupt_base64_reports_original_offset`, `corrupt_zlib_is_explicit`, `input_above_two_mib_is_rejected_before_decode`, `inflate_above_sixty_four_mib_is_stopped`, `pobbin_general_and_user_links`, `non_pobbin_host_or_query_is_rejected`, `username_is_encoded_as_one_path_segment`. 정상 4변형을 Task 2의 같은 XML 바이트와 비교한다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test pob_import` / Expected: 미구현으로 실패.
- [ ] **Step 3: 구현** — 완전 일치 링크 파서와 제한 있는 decoder를 만든다. app이 가져오기 전에 링크를 분류하며 decode 자체는 네트워크를 요청하지 않는다.
- [ ] **Step 4: 확인** — Run: `cargo test -p exile-core --test pob_import` / Expected: PASS. 2MiB/64MiB의 정확한 경계와 +1을 각각 시험한다.
- [ ] **Step 5: 커밋** — `feat(core): PoB 링크와 제한 있는 코드 풀기`.

### Task 4: XML·젬 이름 해석과 9세트 픽스처

**Review:** per-task — XML security

**Files:**
- Create: `crates/core/src/pob/xml.rs`, `gems.rs`
- Modify: `crates/core/src/pob/mod.rs`, `crates/core/Cargo.toml`(quick-xml을 일반 의존으로 이동), `crates/core/tests/pob_import.rs`

**Interfaces:**
- `pob::parse(raw: &str, pack: &DataPack) -> Result<Pob, PobError>` = decode→XML→팩 이름 맞춤. `xml::parse_xml(xml: &[u8], pack: &DataPack) -> Result<Pob, PobError>`.
- `Pob { class: ClassId, ascendancy: Option<AscendancyId>, bandit: Bandit, active_skill_set: Option<u32>, skill_sets: Vec<SkillSet>, active_spec: Option<usize>, specs: Vec<TreeSpec>, warnings: Vec<PobWarning> }`.
- `SkillSet { id: u32, title: String, groups: Vec<SkillGroup> }`; `SkillGroup { enabled: bool, label: String, slot: Option<String>, gems: Vec<PobGem> }`; `PobGem { name_spec: String, xml_gem_id: Option<String>, gem: Option<GemId>, enabled: bool }`.
- `TreeSpec { title: String, tree_version: String, nodes: BTreeSet<u32>, mastery_effects: BTreeMap<u32,u32>, class_id: u32, ascendancy_id: u32 }`. activeSpec은 PoB의 1기반 값을 검사해 0기반 위치로 읽는다. 트리 배치·태그 받기는 구현하지 않는다.
- `PobWarning { name_spec: String }`에는 모르는 젬 이름만 넣는다. 직업·전직은 Names의 영어 이름과 소속을 검사하고 모르면 위치 있는 Xml 오류다. 전직은 Build 값을 사용하며 마지막 Spec의 다른 전직으로 덮어쓰지 않는다.
- `gems::resolve(name_spec: &str, pack: &DataPack) -> Option<GemId>`: 이름 정확 일치 → `nameSpec + " Support"` 순으로 찾는다. Royale 제외 후 보상/판매 포함 여부 → 낮은 요구 레벨 → Id 사전순으로 고른다. XML gemId로 이 규칙을 우회하지 않는다.
- DTD·사용자 정의 entity 참조는 거부하고 기본 XML escape는 허용한다. 필요한 필드만 스트리밍으로 읽고 Import/Items/Notes 하위 트리는 건너뛴다. enabled 누락은 true로 해석한다(계획자 판단). 중복 SkillSet id는 위치 있는 Xml 오류로 거부한다.

- [ ] **Step 1: 실패하는 시험 작성** — `fixed_build_has_nine_sets_and_nine_specs`, `skill_set_ids_keep_document_order`(정확히 `[6,7,8,4,5,1,3,2,9]`), `last_spec_ascendancy_does_not_override_build`, `disabled_gem_is_preserved_as_disabled`, `empty_skill_group_is_valid`, `old_skills_without_sets_is_rejected`, `doctype_and_custom_entities_are_rejected`, `xml_error_has_line_and_column`, `unknown_gems_warn_without_aborting`, `duplicate_names_use_reward_level_id_order`, `royale_candidates_are_excluded`.
  - 이름 대응 시험 `momentum_maps_to_support_gem_onslaught`, `inspiration_maps_to_support_gem_reduced_mana`, `infused_channelling_maps_to_storm_barrier`, `zealotry_maps_to_spell_damage_aura`: 사람이 확인한 Names를 넣고 각각 `Metadata/Items/Gems/SupportGemOnslaught`, `Metadata/Items/Gems/SupportGemReducedMana`, `Metadata/Items/Gems/SupportGemStormBarrier`, `Metadata/Items/Gems/SkillGemSpellDamageAura`를 기대한다. 이름에 prefix를 붙여 Id를 추정하는 시험이 아니다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test pob_import` / Expected: 새 XML 해석 시험 실패.
- [ ] **Step 3: 구현** — 위 타입·함수를 만든다. SkillSet/Gem을 id·이름으로 재정렬하지 않는다. 빈 Skill을 제거해 위치를 당기지 않으며 disabled를 보존한다. Import 값은 해석 결과에 저장하지 않는다.
- [ ] **Step 4: 확인** — Run: `cargo test -p exile-core --test pob_import --test pob_fixture` / Expected: PASS. 코드 4변형도 같은 Pob로 해석된다.
- [ ] **Step 5: 커밋** — `feat(core): PoB XML과 젬 이름 해석`.

### Task 5: 슬롯 형식 2·건너뛰기·세트 선택 계약

**Review:** per-task — persisted format, migration

**Files:**
- Modify: `crates/core/src/state/slot.rs`, `state/mod.rs`, `state/store.rs`, `crates/core/tests/state_store.rs`
- Create: `crates/core/tests/slot_choices.rs`

**Interfaces:**
- `Versioned`에 `const SUPPORTED_FORMAT: u32 = STATE_FORMAT`을 추가하고 store가 `T::SUPPORTED_FORMAT`을 검사하게 한다. 기존 상태 형식은 1, SlotState의 `SLOT_FORMAT`과 trait 값만 2다.
- 공개 enum `GemChoice { Act(u8), Skip }`를 쓴다. 형식 2 JSON은 `{"act":2}`(1~10) 또는 `{"skip":true}` 중 하나다. 두 키 동시 사용·skip=false·범위 밖 act는 거부한다. 키가 없으면 자동 선택이다.
- SlotState 역직렬화는 형식 1의 act 객체를 Act로 바꾸고 다른 값은 보존해 메모리 형식 2로 만든다. 읽는 동안 파일을 쓰지 않으며 정상 저장 때 2로 기록한다. 슬롯 형식 3 이상은 원문을 보존하고 저장하지 않는다. 다른 상태 파일에 형식 2를 허용하지 않는다.
- `initial_skill_selection(pob: &Pob) -> Vec<bool>`은 active id의 문서 위치 하나만 켠다. `validate_skill_selection(selection: &[bool], pob: &Pob) -> Result<(), String>`은 길이 일치만 요구하며 전부 false도 허용한다. 길이 오류는 raw·저장 배열을 지우지 않고 알린 뒤 PoB 의존 계획만 중단한다. 새 가져오기는 올바른 길이를 만든다.

- [ ] **Step 1: 실패하는 시험 작성** — `v1_slot_migrates_without_losing_raw_progress_choices`, `gem_choice_skip_roundtrips_explicitly`, `act_and_skip_together_are_rejected`, `invalid_act_is_not_a_skip_sentinel`, `newer_slot_is_untouched`, `other_state_formats_remain_one`, `active_id_one_selects_index_five`, `selection_is_document_order_not_id_minus_one`, `all_false_selection_is_valid`, `wrong_selection_length_keeps_saved_values`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test slot_choices --test state_store` / Expected: enum·형식·선택 함수가 없어 실패.
- [ ] **Step 3: 구현** — 명시적 변환·선택 함수를 구현하고 기존 GemChoice 생성부를 모두 enum으로 이행한다. 공개 호환 별칭이나 다른 상태 파일의 일괄 버전 변경은 하지 않는다.
- [ ] **Step 4: 확인** — 위 명령 및 `cargo test -p exile-app --test session` / Expected: PASS. 기존 “형식 2면 새 버전” 시험은 슬롯에 한해 3으로 바꾸며 파일 보존 검증은 유지한다.
- [ ] **Step 5: 커밋** — `feat(core): 슬롯 건너뛰기와 형식 2 변환`.

### Task 6: 직업별 젬 획득 계획과 독립 기대값 대조

**Review:** per-task — fixture provenance

**Files:**
- Create: `crates/core/src/acquire.rs`, `crates/core/tests/acquire.rs`
- Modify: `crates/core/src/lib.rs`, 승인된 `crates/core/tests/fixtures/acquire/{expected.json,oracle-notes.txt}`(사람 대조가 완료된 값만)

**Interfaces:**
- `plan(slot: &SlotState, pob: &Pob, pack: &DataPack) -> BuildPlan`.
- `Availability { Yes, No, Unknown }`; `Source { Quest, Vendor, Unknown }`.
- `Candidate { source: Source, act: u8, offer: Option<OfferId>, quest: QuestId, npc: NpcId }`.
- `GemPlan { gem: GemId, candidates: Vec<Candidate>, selected: Option<Candidate>, availability: Availability, skipped: bool, acquired: bool }`.
- `BuildPlan { gems: BTreeMap<GemId,GemPlan>, lines_by_offer: BTreeMap<OfferId,Vec<AcquireLine>>, lines_by_quest: BTreeMap<QuestId,Vec<AcquireLine>> }`(소유자 승인 2026-11-20: offer 없는 퀘스트의 판매 줄은 `lines_by_quest`); `AcquireLine { gem: GemId, source: Source, npc: NpcId }`. `vendor_targets(&self, act: u8) -> Vec<GemId>`은 그 막에서 사기로 한 미획득·비Skip 젬을 중복 없이 반환한다.
- 선택 세트·묶음·젬 enabled를 모두 검사한다. 젬은 있지만 직업 후보가 없으면 No, 양쪽 데이터가 없거나 대응하는 unresolved면 Unknown이다. 모르는 nameSpec은 Pob 경고다. 관계없는 미해결 행 때문에 모든 젬을 Unknown으로 만들지 않는다. `missing_vendor_is_not_false_no`는 양쪽 원천에 해당 젬이 없는 입력으로 Unknown을 기대한다.
- 기본 선택과 offer 충돌은 승인 대상 6의 정렬·용량 규칙을 따른다. Quest 후보 NPC가 여럿이면 Id 사전순 첫 NPC다. vendor와 같은 quest의 보상 offer 중 Id 사전순 첫 offer를 구매 안내 anchor로 쓴다. **owner approval 2026-11-20 (소유자 승인 2026-11-20):** vendor와 같은 quest에 팩의 보상 offer가 없으면(예: `a6q4`) 가짜 offer나 새 단계 Id를 만들지 않고, 가이드에서 `quest`가 그 quest와 같은 기존 단계를 anchor로 쓴다(여럿이면 가이드 순서의 첫 보이는 단계). 이 경우에도 보상 offer 용량·선택은 바뀌지 않는다. 가이드에 보상 offer 단계도 quest 단계도 없을 때만 Task 7에서 진단하며 조용히 안내를 누락하지 않는다.
- acquired/Skip 젬은 체크 해제와 UI 복귀를 위해 GemPlan에 남기되 lines/regex에서 제외한다. 없는 막 선택은 selected=None과 Unknown 진단을 낸다. 후보가 없는데 기본 획득처를 꾸며내지 않는다.

- [ ] **Step 1: 실패하는 시험 작성** — `fixed_first_set_matches_human_expected`, `earliest_act_then_quest_wins`, `reward_offer_grants_only_one_choice`, `offer_conflict_uses_vendor_fallback`, `explicit_act_never_falls_back_to_another_act`, `skip_and_acquired_remove_lines_and_vendor_targets`, `unchecking_acquired_restores_target`, `disabled_gem_and_empty_group_do_not_add_targets`, `same_gem_across_groups_is_counted_once`, `disabled_group_excludes_enabled_gems`, `no_class_candidate_differs_from_unknown`, `unresolved_entry_is_unknown`, `missing_vendor_is_not_false_no`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test acquire` / Expected: 미구현으로 실패.
- [ ] **Step 3: 구현** — 집합·색인은 한 번의 plan 안에서 재사용하며 같은 젬을 중복 검색하지 않는다. 고정 기대값은 사람이 쓴 자료이고 대상 함수 출력으로 덮어쓰지 않는다.
- [ ] **Step 4: 확인** — Run: `cargo test -p exile-core --test acquire --test slot_choices` / Expected: PASS. 사람이 expected.json 전체를 고정 직업과 게임/Wiki 행에 대조한다.
- [ ] **Step 5: 커밋** — `feat(core): 직업별 젬 획득 계획`.

### Task 7: BuildPlan을 가이드 하위 줄·숨김·건너뜀에 적용

**Files:**
- Modify: `crates/core/src/guide/view.rs`, `guide/check.rs`(16조건 검사 호출), `guide/mod.rs`, `crates/core/src/replay.rs`, `crates/core/tests/guide_view.rs`, `tests/progress.rs`, `tests/log_replay.rs`, `tests/acquire.rs`
- Modify: `crates/app/src/session.rs`, `crates/app/tests/session.rs`, `crates/app/src/ui/guide_panel.rs`
- Modify: 위 시그니처의 다른 호출부·VisibleStep 생성부 전부(먼저 LSP references로 실제 목록 확정)

**Interfaces:**
- `visible_steps<'a>(guide: &'a Guide, conditions: &Conditions, build: Option<&'a BuildPlan>) -> Vec<VisibleStep<'a>>`.
- `VisibleStep<'a>`의 act/section_id/step/skipped와 Copy 성질을 유지하고 `quest_anchor: bool`(offer 없는 퀘스트의 판매 줄을 받는 첫 보이는 quest 단계, 소유자 승인 2026-11-20)과 `build: Option<&'a BuildPlan>` 참조를 더한다. `acquisition_lines(&self) -> impl Iterator<Item = &'a AcquireLine>`은 step.reward_offers를 lines_by_offer에 대응시켜 순서대로 순회한 뒤, `quest_anchor`이면 lines_by_quest의 해당 퀘스트 줄을 잇는다. 단계별 Vec나 새 StepId를 할당하지 않는다.
- build=None이면 기존 16조건 목록과 같다. Some일 때 reward_offers의 안내가 전혀 없으면 optional은 숨기고 나머지는 skipped=true다. 보상과 무관한 일반 단계는 숨기지 않는다. 숨김/건너뜀 판정은 `reward_offers` 기준만 쓰며, quest 단계에 붙은 구매 줄(소유자 승인 2026-11-20)은 이 판정·페이지 수·lookahead에 영향을 주지 않는다.
- Session은 파생 Pob/BuildPlan을 런타임에만 보유한다. 계획 변경·다시 읽기 뒤 같은 view로 progress.relocate한다. 저장 raw 재해석 실패는 build=None이지만 저장 값을 초기화하지 않는다.
- DisplayedLine에 skipped:bool을 추가하고 기존 sub 뒤에 동적 줄을 붙인다. Quest는 `보상 선택: <한국어 젬>`, Vendor는 `{npc}에게서 {gem:을} 구매`를 기존 이름·조사로 채운다. 판매 출처도 함께 표시한다. Unknown/No는 슬롯 화면에서 보인다.
- `validate_acquire_anchors(guide: &Guide, build: &BuildPlan) -> Vec<String>`은 선택 획득처에 대해 가이드에 보상 offer 단계도 `quest`가 같은 단계도 없을 때만 게임 Id만 담은 진단을 낸다. 누락을 성공으로 취급하지 않는다. **owner approval 2026-11-20 (소유자 승인 2026-11-20):** 보상 offer가 없는 quest(예: `a6q4`)의 구매 줄은 `quest`가 같은 기존 단계(여럿이면 가이드 순서의 첫 보이는 단계)의 하위 줄로 `acquisition_lines`에 포함된다. offer가 있는 quest는 첫 보상 offer 아래 줄을 유지하며 가짜 reward offer·새 StepId는 없다.

- [ ] **Step 1: 실패하는 시험 작성** — `acquisition_lines_do_not_create_steps`, `optional_reward_without_targets_is_hidden`, `nonoptional_reward_without_targets_is_skipped`, `non_reward_optional_step_is_not_hidden`, `purchase_line_does_not_change_page_or_lookahead_count`, `acquired_change_relocates_hidden_current_step`, `reload_recomputes_plan_and_rejects_empty_visible_guide`, `no_pob_preserves_old_view`, `purchase_line_uses_korean_particle_and_wiki_credit`, `missing_guide_anchor_is_reported`. 소유자 승인 2026-11-20 규칙의 시험은 이름을 구현자가 정하되 다음을 포함한다: offer 없는 퀘스트의 구매 줄이 같은 quest 단계에 붙음, 같은 quest 단계가 여럿이면 가이드 순서 첫 보이는 단계, 새 단계·가짜 offer 없음과 페이지 수·lookahead 불변, quest 단계도 offer 단계도 없을 때만 anchor 진단.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test guide_view --test acquire` 및 `cargo test -p exile-app --test session` / Expected: 새 서명·렌더 시험 실패.
- [ ] **Step 3: 구현** — 검사기·PoB 없는 재생기는 None을 넘기고 Session의 new/reload/action/log/display는 같은 build/view를 사용한다. 기존 진행 검증을 삭제하거나 완화하지 않는다.
- [ ] **Step 4: 확인** — Run: `cargo test -p exile-core --test guide_view --test guide_check --test progress --test log_replay --test acquire` 및 `cargo test -p exile-app --test session` / Expected: PASS.
- [ ] **Step 5: 커밋** — `feat: PoB 획득 안내를 가이드 하위 줄로 표시`.

### Task 8: 상인 정규식 생성·한국어 검색 예외 전달

**Review:** per-task — datapack format

**Files:**
- Create: `crates/core/src/regex.rs`, `crates/core/tests/regex_gen.rs`
- Modify: `crates/core/src/lib.rs`, `datapack/{load,mod}.rs`, `crates/core/tests/datapack_load.rs`, `crates/datapack-build/src/tables.rs`, `crates/datapack-build/tests/tables.rs`
- Create(승인된 데이터): `crates/core/tests/fixtures/datapack-mini/game/regex_ko.json`

**Interfaces:**
- `vendor_regex(gems: &[GemId], pack: &DataPack) -> Result<Vec<String>, RegexError>`; `RegexError { MissingGem(GemId), NameTooLong(GemId) }`.
- DataPack에 `regex_ko: BTreeSet<GemId>`를 추가한다. optional `game/regex_ko.json`은 GemId 배열이고 없으면 빈 집합이다. tables는 Exceptions.korean_search_gem의 Id를 이 파일로 전달한다. 앱은 저장소 tools 파일을 읽지 않는다.
- GemId·동일 영어 이름을 중복 제거하고 액티브 → 보조, 각 그룹 영어 이름 대소문자 무시 사전순 → 동률 Id순으로 정렬한다. `::regex::escape` 뒤 ` support`를 대소문자 무시 `.*t`로, 나머지 공백을 `.`로 바꾼다. 한국어 예외는 한국어 escape만 하고 공백을 유지한다.
- 본문은 문자 수 246 이하에서 나눠 `^(...)$`로 감싸 전체 250 이하로 만든다. 빈 입력은 빈 Vec이며 `^()$`를 만들지 않는다. 한 이름이 246을 넘으면 오류다.

- [ ] **Step 1: 실패하는 시험 작성** — `fixed_first_act_vendor_names_all_match`, `other_datapack_gem_names_never_match`, `support_suffix_is_case_insensitive`, `special_characters_are_escaped_before_replacement`, `patterns_split_before_246_and_stay_under_250`, `single_name_too_long_errors`, `active_before_support_and_casefolded_name_order`, `same_id_and_same_english_name_are_deduplicated`, `korean_override_preserves_spaces_without_support_abbreviation`, `regex_ko_list_roundtrips_from_exceptions`, `absent_regex_ko_keeps_old_pack_loadable`. 획득함/disabled 제외는 BuildPlan.vendor_targets와 결합해 검사.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-core --test regex_gen --test datapack_load` 및 `cargo test -p datapack-build --test tables` / Expected: 새 API·자료 전달 시험 실패.
- [ ] **Step 3: 구현** — 규칙은 한곳에 둔다. matcher는 case-insensitive로 대상 전부 포함·다른 이름 비일치를 확인한다. 오탐을 허용 목록으로 숨기지 말고 규칙·자료를 대조한다.
- [ ] **Step 4: 확인** — 위 두 명령 / Expected: PASS. 한국어 대체는 합성 특수문자 자료로도 시험하지만 실제 게임 통과는 별도다.
- [ ] **Step 5: 커밋** — `feat(core): 상인 정규식과 한국어 검색 예외`.

### Task 9: 9슬롯 런타임·저장 목적지·요청 세대·삭제 직렬화

**Review:** per-task — concurrency, destructive operation

**Files:**
- Create: `crates/app/src/slots.rs`, `crates/app/tests/slots.rs`
- Modify: `crates/app/src/{lib,session,app,save_queue}.rs`, `crates/app/tests/{session,save_queue}.rs`, `crates/app/src/watch.rs`(필요한 Session 호출 이행)

**Interfaces:**
- `RuntimeSlot { state: SlotState, writable: bool, pob: Option<Pob>, build: Option<BuildPlan>, progress: Progress, dirty: bool }`은 app 전용이다. `SlotBank { entries: BTreeMap<u8,RuntimeSlot>, active: u8 }`가 단일 소유자이며 Session의 옛 단일 slot/progress는 제거한다. epoch·최신 import 번호·예약은 SlotBank의 번호별 수명 표에 둔다.
- `SlotBank::new(loaded: BTreeMap<u8,Loaded<SlotState>>, active: u8, pack: &DataPack, guide: &Guide) -> Result<SlotBank,String>`. app이 기존 파일만 읽어 전달하고 네트워크 없이 복원한다. 모두 없으면 1을 만들고 새 형식 파일은 빈 번호로 보지 않는다. `Session::new(pack: Arc<DataPack>, guide: Guide, bank: SlotBank, settings: &Settings) -> Result<Session,UiNotice>`로 호출부를 이행한다.
- Session 변경 API는 `active_slot(&self) -> u8`, `select_slot(&mut self, slot: u8) -> Result<(),UiNotice>`, `set_conditions(&mut self, conditions: Conditions) -> Result<(),UiNotice>`, `set_skill_selected(&mut self, index: usize, selected: bool) -> Result<(),UiNotice>`, `set_gem_choice(&mut self, gem: &GemId, choice: Option<GemChoice>) -> Result<(),UiNotice>`, `set_acquired(&mut self, gem: &GemId, acquired: bool) -> Result<(),UiNotice>`다.
- 조건 변경은 확인 뒤 진행을 초기화한다. 세트·획득함·막 변경은 재계산하고 사라진 위치만 relocate한다. 확정 편집은 대상 슬롯의 진행 중 import를 무효화한다. 새 PoB는 bandit을 가져오고 league_start/library는 보존하며 선택을 initial로, gem_choices/acquired를 비우고 진행을 초기화한다. 실패하면 이전 값 그대로다.
- `SlotSnapshot { slot: u8, epoch: u64, bytes: Vec<u8> }`; `Session::take_slot_saves() -> Vec<SlotSnapshot>`은 변경된 슬롯, `final_slot_saves() -> Vec<SlotSnapshot>`은 종료 때 모든 writable 슬롯의 스냅샷을 내보낸다. observer는 snapshot.slot로 그때 `slot_path`를 계산하고 **시작 slot_file 캡처를 제거**한다(`app.rs:835-843`).
- `ImportTarget { Current, New }`; `ImportToken { slot: u8, epoch: u64, request: u64, is_new: bool }`. `Session::begin_import(&mut self, target: ImportTarget) -> Result<ImportToken,UiNotice>`에서 New는 빈 번호 중 최저를 예약하고 성공 전 파일을 만들지 않는다. 9개가 차면 오류다. `Session::finish_import(&mut self, token: ImportToken, result: Result<ImportedPob,PobError>, stamp: &str) -> bool`; `ImportedPob { raw: String, pob: Pob }`. 대상 epoch·최신 request가 같을 때만 적용하며 실패 시 예약 해제·기존 값 보존. 성공해도 현재 active를 강제로 바꾸지 않으며 New는 생성된 행을 사용자가 선택한다. 슬롯 선택만 바뀌었다고 다른 슬롯의 정상 결과를 버리지 않는다.
- `Session::cancel_import(&mut self, token: ImportToken)`은 일치하는 request만 무효화하고 New 예약을 해제한다. 오래된 token의 취소가 새 request를 취소하지 않는다. 화면 닫기·연결 끊김·확정 편집·앱 종료 시 Task 취소와 함께 호출한다.
- `Session::delete_slot(slot: u8) -> Result<(),UiNotice>`은 epoch 증가·예약 취소·대기 스냅샷 취소를 먼저 한다. 마지막 슬롯을 삭제하면 새 빈 슬롯 1로 돌아간다. 새 형식·읽기 전용 경로는 삭제하지 않는다.
- SaveQueue에 `remove(path: PathBuf) -> u64`를 추가한다. pending은 경로별 write/delete 중 최신 작업으로 바꾸고, 진행 중 write→delete→같은 번호 재생성 write 순서를 한 worker로 보장한다. 기존 SaveDone의 path/generation을 유지한다. app은 최신 generation과 slot epoch를 대조하며 오래된 완료로 새 슬롯 표시를 바꾸지 않는다. 별도 view_generation은 전환/확정 편집/가이드 다시 읽기에 증가해 옛 메뉴·붙여넣기를 무효화한다.

- [ ] **Step 1: 실패하는 시험 작성** — `switch_during_save_uses_snapshot_slot`, `save_completions_are_checked_by_path_and_generation`, `delete_after_inflight_write_does_not_resurrect_slot`, `delete_then_recreate_rejects_old_import_epoch`, `nine_slots_roundtrip_raw_conditions_progress_and_acquired`, `tenth_slot_is_rejected`, `failed_import_creates_no_new_slot`, `switch_does_not_cancel_other_slots_latest_import`, `newer_format_slot_cannot_be_deleted_or_overwritten`, `delete_last_slot_creates_clean_slot_one`, `stored_raw_reparse_failure_preserves_saved_state`, `condition_confirmation_resets_only_target_progress`, `confirmed_edit_rejects_late_import`, `cancelled_new_import_releases_reservation`, `old_cancel_does_not_cancel_new_request`, `new_import_does_not_steal_active_slot`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test slots --test save_queue --test session` / Expected: 새 bank·삭제·세대 시험 실패.
- [ ] **Step 3: 구현** — 단일 소유권으로 이행하고 기존 SaveQueue를 확장한다. 별도 삭제 스레드를 만들지 않는다. observer·종료 저장·active_slot·디버그·다시 읽기를 모두 이행한다. 오류는 알리고 메모리 내용을 유지한다.
- [ ] **Step 4: 확인** — 위 명령 및 `cargo test -p exile-app --test watch` / Expected: PASS. 임시 home에서 번호별 바이트·재시작 복원을 확인하고 기존 동시 저장 장벽 시험을 유지한다.
- [ ] **Step 5: 커밋** — `feat(app): 슬롯 전환과 목적지별 직렬 저장`.

### Task 10: pobb.in 받기와 슬롯별 최신 가져오기

**Review:** per-task — network input, concurrency

**Files:**
- Create: `crates/app/src/pobbin.rs`, `crates/app/tests/pobbin.rs`
- Modify: `crates/app/src/{lib,app}.rs`, `crates/app/Cargo.toml`(reqwest_client/http_client/futures), `Cargo.toml`(futures 0.3), `Cargo.lock`

**Interfaces:**
- `pub async fn fetch_raw(client: Arc<dyn http_client::HttpClient>, reference: &PobbinRef, executor: &gpui::BackgroundExecutor) -> Result<String,PobError>`.
- `pub async fn import_text(text: String, pack: Arc<DataPack>, client: Arc<dyn http_client::HttpClient>, executor: gpui::BackgroundExecutor) -> Result<ImportedPob,PobError>`. 링크면 fetch_raw, 아니면 직접 배경 parse한다. URL처럼 시작하지만 pobb.in 완전 일치가 아니면 InvalidLink이며 다른 호스트를 요청하지 않는다.
- app 시작에서 고정 소스 ReqwestClient를 `http_identity::user_agent(version)`의 앱 식별 UA로 등록하고 cx.http_client()를 전달한다. 연락처 인자·환경변수·연락처 누락 관문은 없다. **소유자 결정(2026-11-17): 연락처 없이 앱 식별 UA. MediaWiki·pobb.in 문서가 권하는 연락처는 생략함.** 등록 생성자·AsyncBody 사용은 Spec의 고정 SHA 소스와 대조하며 최신 API로 대체하지 않는다.
- fetch_raw는 요청 전송+본문 읽기를 한 future로 묶어 `executor.timer(Duration::from_secs(10))`와 경주시킨다. AsyncBody는 futures::AsyncRead로 2MiB+1까지만 읽는다. 헤더 한정 timeout이나 직접 reqwest 의존은 쓰지 않는다. 404/비2xx/연결/시간 초과는 Task 3 오류로 바꾸고 받은 본문만 raw에 저장한다.
- Task 10은 독립 fetch/import 함수와 HTTP 등록을 구현한다. Task 11에서 `ImportJob { token: ImportToken, task: Task<()> }`를 화면 소유 `BTreeMap<u8,ImportJob>`에 연결한다. 새 가져오기는 같은 슬롯 작업을 교체하며 명시적 닫기·연결 끊김·종료는 cancel_import와 Task 취소를 함께 수행한다. Alt+Tab 숨김은 유지한다. 결과는 token으로만 적용하고 동기 parse는 배경 executor에서 실행한다.
- 저장 raw 재해석은 이 네트워크 함수를 통하지 않는다. 네트워크 실패에는 `링크에서 코드를 받지 못함, 코드를 직접 붙여넣어 주세요`를 붙인다. URL·계정 이름은 로그에 쓰지 않는다.

- [ ] **Step 1: 실패하는 시험 작성** — `normal_and_user_raw_url_use_registered_client`, `not_found_network_and_status_errors_are_distinct`, `body_stall_times_out_whole_request`, `exact_two_mib_allowed_plus_one_rejected`, `timeout_drops_pending_request`, `newer_import_wins_on_same_slot`, `deleted_slot_rejects_late_import`, `other_slot_selection_does_not_retarget_result`, `stored_raw_is_reparsed_without_network`, `direct_code_import_needs_no_contact`, `invalid_link_never_requests_another_host`. 로컬 fake HttpClient·수동 타이머로 재현하며 외부 네트워크는 쓰지 않는다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test pobbin` / Expected: 미구현으로 실패.
- [ ] **Step 3: 구현** — 10초 경주와 제한 읽기를 구현한다. 새/현재 슬롯 반영은 Task 9 token 경로를 사용한다. 배경 해석을 보유 Task에서 기다리고 옛 결과는 적용하지 않는다.
- [ ] **Step 4: 확인** — Run: `cargo test -p exile-app --test pobbin --test slots` / Expected: PASS. 실제 없는 ID의 404·연결 끊김은 Task 15의 실기 점검이며 fake 성공으로 대체하지 않는다.
- [ ] **Step 5: 커밋** — `feat(app): 제한 있는 pobb.in 가져오기`.

### Task 11: 클릭 전용 슬롯 화면·트레이·창 수명

**Review:** per-task — destructive UI, task lifetime

**Files:**
- Create: `crates/app/src/ui/slot_screen.rs`, `crates/app/tests/slot_screen.rs`
- Modify: `crates/app/src/ui/mod.rs`, `crates/app/src/{tray,app,session}.rs`

**Interfaces:**
- `SlotScreen::new(model: Entity<SessionModel>, cx: &mut Context<Self>) -> Self`; `SlotScreenEvent { Select(u8), Delete(u8), Import(ImportTarget), ConfirmConditions(Conditions), SkillSet { index: usize, selected: bool }, GemChoice { gem: GemId, choice: Option<GemChoice> }, Acquired { gem: GemId, acquired: bool }, Close }`를 emit한다. Session 읽기 API는 `slot_summaries(&self) -> Vec<SlotSummary>`, `active_state(&self) -> &SlotState`, `active_pob(&self) -> Option<&Pob>`, `active_plan(&self) -> Option<&BuildPlan>`다. SlotSummary는 number:u8/label:String/occupied:bool/writable:bool이며 1~9 행을 항상 반환한다. 빈/예약 행은 선택·삭제할 수 없고 New 가져오기로 만든다. label은 UI 전용, 로그 금지다.
- SlotScreenState는 `begin_delete(&mut self, slot: u8, now: u32)`, `end_delete(&mut self, now: u32) -> Option<u8>`, `cancel_delete(&mut self)`를 제공한다. 오른쪽 버튼을 같은 대상에서 500ms 이상 유지한 뒤 놓을 때 한 번 삭제한다. 이탈·전경 상실·슬롯 변경은 취소하고 누르는 동안 안내를 보인다.
- 조건을 누르면 초기화 확인을 보이고 승인 뒤에만 ConfirmConditions를 emit한다. 취소하면 진행·조건 모두 그대로다. 스킬 세트는 문서 순서, 젬은 자동/유효 후보 막/Skip/acquired 체크를 보인다. Unknown은 `획득처 미상`, No는 `해당 직업 획득 불가`, 판매 옆에는 `출처: PoE Wiki (CC BY-NC-SA 3.0)`를 표시한다.
- `TrayCommand::OpenSlots`, 메뉴 `슬롯`을 추가한다. 기존 5개 뒤 index 5에 slot HWND를 두고 이 태스크에서는 `[Hwnd;6]`, `panel_visibility -> [bool;6]`로 옮긴다. Task 13에서 실제 regex 창을 index 6에 더해 7개로 늘린다. 미구현 빈 창이나 stub을 만들지 않는다.
- slot은 attached&&foreground&&slots_open일 때 표시한다. 연결 끊김은 네트워크 Task 취소, Alt+Tab은 숨김만 한다. 검색/정규식/보정 화면과 동시 조작하지 않으며 슬롯 화면을 열 때 옛 검색·paste·capture를 취소한다. 생성·표시·좌표는 기존 overlay·geometry 경로를 쓴다.
- 가져오기 클릭 즉시 begin_import로 대상을 고정한 뒤 기존 `exile_platform::clipboard::read_text()`를 배경 작업에서 부른다. 개인정보 표시·빈 클립보드는 원문 없이 알리고 cancel_import로 예약을 해제한다. 대기 중 다른 슬롯을 골라도 대상은 바꾸지 않는다. 명시적 닫기 때 ImportJob들을 취소·해제한다.

- [ ] **Step 1: 실패하는 시험 작성** — `slot_rows_are_one_to_nine_in_order`, `empty_or_reserved_slot_cannot_be_selected`, `delete_requires_right_button_500ms_and_same_target`, `delete_cancelled_on_leave_or_foreground_loss`, `condition_cancel_keeps_progress`, `skill_toggle_uses_document_index`, `unknown_and_no_availability_are_distinct_rows`, `readonly_slot_disables_replace_and_delete`, `slot_visibility_requires_attachment_and_foreground`, `opening_slots_cancels_search_work`, `closing_slots_cancels_job_and_reservation`, `private_or_empty_clipboard_releases_reservation`, `tray_opens_slots`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test slot_screen` / Expected: 새 화면·상태가 없어 실패.
- [ ] **Step 3: 구현** — UI 이벤트를 Task 9/10의 처리 경로에 연결한다. 삭제·저장·HTTP를 render/update에서 동기 실행하지 않는다. 모델 갱신에 cx.notify를 포함한다.
- [ ] **Step 4: 확인** — Run: `cargo test -p exile-app --test slot_screen --test slots --test pobbin` 및 `cargo test -p exile-app --lib` / Expected: PASS. 실제 클릭 뒤 게임 전경·DPI는 Task 15에서 별도 판정한다.
- [ ] **Step 5: 커밋** — `feat(app): 클릭 전용 슬롯 화면과 트레이`.

### Task 12: 지역별 omni Immediate/ShortLong 프로필

**Review:** per-task — hook concurrency

**Files:**
- Modify: `crates/core/src/input/{bindings,mod}.rs`, `crates/platform/src/hook/{dispatch,thread,mod}.rs`, `crates/platform/tests/{hook_dispatch,hook_thread}.rs`, `crates/app/src/omni.rs`, `crates/app/tests/search_menu.rs`

**Interfaces:**
- `core::input::OmniProfile { Immediate, ShortLong }`; `HookHandle::set_omni_profile(&self, profile: OmniProfile)`은 AtomicU8을 갱신한다. `Dispatcher::on_key(&mut self, ev: KeyEvent, game_foreground: bool, mode: Mode, profile: OmniProfile) -> Option<Verdict>`로 이행하며 새 누름 때만 BindingKind를 고정한다. omni KeyMachine은 처음에 한 개 미리 만들고 콜백에서 할당하지 않는다.
- `omni_profile(area: Option<&AreaId>, names: &Names) -> OmniProfile`은 is_town/Id에 Hideout 포함/정확히 `1_3_17_1`이면 ShortLong, 그 외나 없음이면 Immediate다. **표시 단계 지역이 아니라 마지막 로그 지역**이 입력이다.
- ShortLong은 settings.timing.omni_long_press_ms(기본 200)를 쓴다. 199ms 뗌은 Short 한 번, 200ms 도달은 Long 한 번이다. Immediate는 Press 한 번이며 뒤늦은 Long이 없다. Universal은 즉시이고 휠 중 omni는 종료만 한다.
- 이 태스크는 훅 API·지역 판정 함수까지 완성한다. app의 실제 프로필 활성화·Long 라우팅은 실제 메뉴가 생기는 Task 13에서 함께 연결한다. 그전 앱 프로필은 기존 Immediate이며, 동작 없는 OpenRegex 분기나 임시 메뉴를 만들지 않는다.

- [ ] **Step 1: 실패하는 시험 작성** — `town_hideout_library_use_short_long`, `unknown_and_field_area_are_immediate`, `short_before_200_long_at_200_only_once`, `profile_changes_mid_press_are_latched`, `immediate_omni_has_no_delayed_long`, `omni_machine_is_preallocated_without_shortlong_binding`, `wheel_exit_cancels_pending_omni_long`, `universal_remains_immediate`, `last_logged_area_not_displayed_act_controls_profile`. app 연결·화면 차단 시험은 Task 13에서 실행한다.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-platform --test hook_dispatch --test hook_thread` 및 `cargo test -p exile-app --test search_menu` / Expected: 새 프로필 시험 실패. HDR capture 실패를 이 태스크 결과와 혼동하지 않는다.
- [ ] **Step 3: 구현** — 기존 latched binding·KeyMachine으로 on_deadline/reset/전경 상실 시 같은 누름의 상태를 마무리한다. 누름을 막은 키는 뗌도 계속 막는다.
- [ ] **Step 4: 확인** — 같은 두 명령 / Expected: PASS. 자동 반복·u32 시계 순환·전경 복귀의 기존 시험도 유지한다.
- [ ] **Step 5: 커밋** — `feat: 지역별 omni 짧게·길게 프로필`.

### Task 13: 생성 정규식 메뉴·스냅샷 휠 세션

**Review:** per-task — concurrent input lifetime

**Files:**
- Create: `crates/app/src/ui/regex_menu.rs`, `crates/app/tests/regex_menu.rs`
- Modify: `crates/app/src/{omni,paste,app}.rs`, `crates/app/src/ui/mod.rs`, `crates/app/tests/{paste,search_menu}.rs`

**Interfaces:**
- `PasteSelection { label: String, entry: Entry }`; `WheelSession { selection: Arc<PasteSelection>, cursor: Cursor }`; `step(&mut self, up: bool) -> Option<Result<String,TooLong>>`. 기존 list_id/entry_index 참조를 제거한다. 사용자 선택 때 Entry를 한 번 복제하고 생성 Vec<String>은 EntryBody::Strings로 이동한다. pending/wheel이 Arc 하나를 공유하며 휠마다 목록 전체를 복제하지 않는다.
- `PasteState::pick(&mut self, search: &SearchStrings, list_id: &str, entry_index: usize) -> Option<Result<PasteRequest,UiNotice>>`는 사용자 목록 선택 입구로 유지하고 내부에서 스냅샷으로 바꾼다. `pick_generated(&mut self, label: String, strings: Vec<String>) -> Option<Result<PasteRequest,UiNotice>>`, `step(&mut self, up: bool) -> Option<Result<PasteRequest,UiNotice>>`, `outcome(&mut self, outcome: PasteOutcome) -> Option<UiNotice>`를 사용한다. pending id에 view_generation을 연결해 clear 뒤 옛 Done을 무시한다.
- `RegexMenuState { act: u8, gems: Vec<GemId>, patterns: Vec<String>, generation: u64 }`; `for_plan(act: u8, build: &BuildPlan, pack: &DataPack, generation: u64) -> Result<RegexMenuState,RegexError>`. **현재 표시 페이지의 act**를 쓴다. 대상 한국어 젬·건수·문자열 개수와 붙여넣기/닫기, Wiki 출처를 표시한다. 빈 목록은 설명과 비활성 버튼을 보이며 선택 전 자동 붙여넣지 않는다.
- `RegexMenuEvent { Paste { generation: u64 }, Close }`. 선택하면 첫 문자열을 기존 PasteWorker에 제출한다. Done 성공이고 문자열이 여럿일 때만 Mode::Wheel에 들어간다. 300ms 제한·양끝·위치 알림·10초·Esc/클릭/전경 상실 종료를 재사용한다.
- Task 11의 6창을 7창으로 늘린다. regex는 attached&&foreground&&regex_open, 커서 근처 360×480 물리 픽셀을 client 안에 맞춘다. 슬롯·조건·세트·표시 act·acquired 변경, 가이드/검색 다시 읽기, 전경 상실·연결 끊김은 메뉴·pending/wheel을 지우고 hook을 Default로 돌린다. 생성 자료를 사용자 검색 설정에 쓰지 않는다.
- Task 12의 profile API를 log_pump의 지역 변경과 게임 연결 직후 저장 last_area에 연결한다. `MenuEffect::OpenRegex`를 추가해 Press/Short는 기존 감지, Long은 완성된 RegexMenu로 보낸다. slot/보정 중은 차단한다. on_action·모든 effect match를 같은 태스크에서 이행해 미구현 분기를 남기지 않는다.

- [ ] **Step 1: 실패하는 시험 작성** — `regex_menu_uses_displayed_act_not_last_area`, `regex_wheel_owns_generated_entry`, `single_pattern_does_not_start_wheel`, `many_patterns_step_without_reading_search_lists`, `reload_and_slot_switch_cancel_pending_wheel`, `stale_done_cannot_revive_regex_wheel`, `acquired_change_invalidates_open_regex_menu`, `empty_vendor_targets_never_submit_paste`, `generated_patterns_use_same_clipboard_restore_worker`, `seven_window_visibility_is_complete`, `calibration_and_slots_block_omni`, `long_opens_regex_without_capture`, `reconnect_restores_profile_from_last_logged_area`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p exile-app --test regex_menu --test paste --test search_menu` / Expected: 새 스냅샷 API·정규식 UI가 없어 실패.
- [ ] **Step 3: 구현** — 옛 WheelSession의 사용자 목록 역참조를 없애고 기존 검색도 같은 스냅샷 경로로 이행한다. 생성 문자열 길이를 확인한 뒤 제출하며 로그에는 라벨 외 원문을 남기지 않는다.
- [ ] **Step 4: 확인** — 같은 명령 및 `cargo test -p exile-app --lib` / Expected: PASS. 기존 숫자 template·단일/비활성·전경 취소·조건부 복원 시험도 유지한다.
- [ ] **Step 5: 커밋** — `feat(app): 상인 정규식 메뉴와 공통 스냅샷 휠`.

### Task 14: G9 — vendor 포장·라이선스·README 비상업 고지

**Review:** per-task — data distribution

**Files:**
- Modify: `crates/datapack-build/src/pack.rs`, `crates/datapack-build/tests/pack.rs`, `README.md`

**Interfaces:**
- `pack::run(build_dir: &Path, repo: &Path, cfg: &BuildConfig) -> anyhow::Result<PathBuf>`를 유지한다. vendor가 있으면 JSON과 LICENSE를 함께 검사·복사하며 한쪽만 있으면 실패다. 시각·source·CC BY-NC-SA 3.0·원문/출처 링크를 대조한다. vendor 없는 기존 가이드 팩도 허용한다.
- meta.wiki_fetched_at은 vendor.fetched_at, meta.files에는 두 vendor 파일과 존재하는 regex_ko.json을 넣는다. zip의 datapack/ 최상위와 결정적 파일 순서를 유지한다. 게임·Wiki 자료를 실행파일에 include_str로 넣지 않는다.
- README에 팩 포함 배포판의 비상업 조건, 상업적 코드 사용 시 판매 자료 제외 필요, GGG 권리와 코드 라이선스의 구분을 적는다. 실제 빌드 명령 순서는 **tables → wiki → pack**이며 이 계획의 Task 번호는 구현 순서다.

- [ ] **Step 1: 실패하는 시험 작성** — `vendor_json_and_license_are_both_packaged`, `vendor_without_license_fails_pack`, `license_without_vendor_json_fails_pack`, `vendor_timestamp_reaches_meta`, `vendor_and_regex_override_hashes_are_in_meta`, `pack_without_vendor_still_works`, `same_inputs_produce_identical_vendor_zip`.
- [ ] **Step 2: 실패 확인** — Run: `cargo test -p datapack-build --test pack` / Expected: vendor 복사·메타 시험 실패.
- [ ] **Step 3: 구현** — 기존 검사·실패 출력 정리 안에 추가한다. 실패한 팩·build-cache·원본 PoB를 배포하지 않는다. 원천 고지와 설계 라이선스가 다르면 임의 변경하지 않고 소유자 판정 전 배포를 멈춘다.
- [ ] **Step 4: 확인** — Run: `cargo test -p datapack-build --test pack --test wiki_map --test tables` / Expected: PASS. 승인된 staging에서 `cargo run -p datapack-build -- --patch 3.29.3.4 pack`, 이어 `cargo run -p datapack-build -- check --pack dist/exile-gpui-data-3.29.3.4` / Expected: exit 0·오류 0. 현재 dist의 존재만으로 이 결과를 대신하지 않는다.
- [ ] **Step 5: 커밋** — `feat(datapack): 상인 자료 포장과 라이선스 고지`.

### Task 15: 설계 갱신·시차 정리·Phase 4 게임 점검표·최종 검증

**Files:**
- Modify: `docs/designs/exile-gpui.md`, `docs/ingame-checklist.md`, `docs/gpui-guide.md`, `docs/phase0-results.md`, `README.md`
- Create: `docs/phase4-results.md`(실기·종료 판정 시 작성하며 미실시를 통과 문서로 만들지 않음)

**Interfaces:**
- 설계 갱신: optional regex_ko, wiki_page alias·P0-5, 개별 Gem enabled·offer 충돌, 슬롯 형식 2·Skip·선택 인덱스·요청 수명, profile과 소유자 결정의 연락처 없는 앱 식별 UA, §13의 platform 몫과 파일 20·29~32·50·53·55·61~63·70·75·76의 실제 파일·서명을 반영한다. 미승인 계약을 구현 사실로 쓰지 않는다.
- 시차 정리: G5·§13·진행 순서·GPUI 지도·점검표의 1막 초안 문구를 “1~10막 파일 한국어화 반영, 소유자 확인·게임 판정 별도”로 구분한다. 확인 근거가 없으면 대기는 유지한다. phase0-results의 P0-6 “Phase 3”은 4로, P0-3 결정 요약은 앞의 기록과 맞춘다. 과거 측정값은 바꾸지 않는다.
- 점검표에 `Phase 4: PoB·젬 획득 안내·상인 정규식·슬롯`을 더한다. 모든 행은 [미검증]과 날짜·커밋·팩/게임 패치·배율·권한·결과·비고 표로 시작한다. 별도 시험 home·승인 팩을 쓰고 실제 계정/캐릭터·Import 본문·로그는 기록하지 않는다.

- [ ] **Step 1: 문서 계약 대조** — 승인 기록·구현 인터페이스와 위 항목을 대조해 설계·지도·사용법을 갱신한다. 선행 Phase의 판정 유예를 통과로 바꾸지 않는다.
- [ ] **Step 2: 실기 점검표 작성** — 다음 행을 추가한다. 소유자 결정(2026-11-20)으로 점검표는 필수 7단계, G9 파일 대조, 선택 점검으로 줄었으며 아래 항목 중 필수 7단계 밖은 선택 점검 행이다.
  - P0-5: 소유자 승인 기준(2026-11-18)은 사전 COUNT와 수집 행 수 일치, `vendor_rewards._ID` 중복 0, 고유 젬 95% 이상 맞춤, 미해결 보고서 생성이다. 고정 1306행은 과거 기준의 참고값일 뿐 현재 판정에는 쓰지 않는다. vendor 분리·고지·zip/meta도 대조한다. 근거는 phase0-results다.
  - 클립보드 코드/XML·pobb.in으로 현재/새 슬롯 가져오기. 슬롯 화면에서는 스킬 세트 9개와 active id 1인 여섯째 세트의 기본 선택을 확인한다. 트리 Spec 9개는 슬롯 화면이 아니라 고정 픽스처와 파서 시험(`pob_fixture`, `pob_import`)에서 확인한다. 1막 시험은 첫 세트 id 6을 선택한다. 성공 시 대상 슬롯만 초기화한다.
  - 실제 없는 ID의 404, 네트워크 차단의 연결 실패를 각각 확인한다. 10초·본문 초과 시험은 시험 서버 사용 여부를 밝힌다. 직접 코드 안내·UI 응답·실패 시 raw/진행 보존을 확인하며 fake 시험과 구분한다.
  - 요청 중 슬롯 선택·재가져오기·삭제/재사용·화면 닫기·종료. 늦은 결과의 대상/최신 request, 취소 뒤 New 예약 해제를 확인한다.
  - 퀘스트 보상/구매 줄·한국어 이름/조사·Unknown/No, disabled·빈 묶음·중복 제외. 획득함·막·Skip·세트 선택 뒤 재계산과 optional 숨김/건너뜀, 빠른 F3/F4 페이지 수를 확인한다. 소유자 승인 2026-11-20 규칙에 따라 Witch `a6q4` 구매 젬이 라이온아이 초소(`2_6_town`, Lioneye's Watch)의 `a6q4` 완료 보고 단계 아래에 하위 줄로 나오고 anchor 누락 안내가 없으며 페이지 수가 변하지 않는지 확인한다(판정 전까지 [미검증]).
  - 마을/은신처/도서관의 짧게 감지·길게 정규식, 나머지 즉시 감지. 누르는 중 지역 변경, Universal, 휠 종료 규칙을 확인한다.
  - **G3:** 고정 첫 세트의 1막 구매 젬 전부를 한국어 상인 검색칸에서 대조한다. 전부 강조되고 다른 젬 이름·설명 오탐은 0이어야 한다. 여러 문자열은 휠로 모두 대조한다. 자동 matcher만으로 대신하지 않는다.
  - **Enter 관문:** 일반/채팅 열림/Ctrl+F 포커스 실패마다 Enter 없이 검색·강조, 채팅 전송 없음, 이전 클립보드 오전송 없음을 확인한다. 재현 못 한 상태는 미확인이다. 검색이 안 되면 소유자 범위 판정 전 Phase 통과 금지다.
  - 휠 300ms·양끝·위치·Esc/omni/Universal/마우스/Alt+Tab/10초 종료. 조건부 복원·개인정보 표시·직후 사용자 복사 보존, 다시 읽기/전환 뒤 옛 Done 재진입 없음을 확인한다.
  - **G11:** 슬롯 1~9에 서로 다른 PoB·조건·선택·막·Skip·획득함·진행을 두고 왕복·종료/재시작한다. 열째 슬롯 거부·오른쪽 500ms 삭제/취소·마지막 슬롯 초기화·새 형식/읽기 전용 보존도 확인한다.
  - 각 새 창 클릭 20회 뒤 게임 전경, 주입 Alt 0, 100%/150%·모니터 이동·연결 끊김 때 숨김을 확인한다. Alt+Tab은 슬롯 화면의 복귀 시 복원·진행 중인 가져오기 요청 유지와, 정규식 메뉴의 전경 상실 시 닫힘·복귀 후 다시 열기·늦은 옛 `Done` 차단을 별도 행으로 확인한다. 하지 않은 전경·성능 검증은 [미검증]이다.
- [ ] **Step 3: 소유자 실기** — 별도 `EXILE_GPUI_HOME`에서 `cargo run -p exile-app --release`를 실행하고 표를 소유자가 채운다. 클릭/표시 구간에는 다른 터미널에서 `cargo run -p exile-platform --example hook_check`를 함께 실행하고 표준 입력 `stats`, `q`로 집계·종료한다(`hook_check.rs:3,133-146`). 계정·캐릭터 이름 대신 슬롯 번호만 기록한다. 못 한 항목은 [미검증]이다.
- [ ] **Step 4: Phase 끝 자동 검사** — 아래 명령을 각각 실행하고 종료 코드·실패 이름·무시 수를 기록한다. 앞 실패로 뒤 검사가 생략되는 것을 막기 위해 &&로 한 번에 묶지 않는다.
  - `cargo build --workspace`
  - `cargo test --workspace`
  - `cargo test -p exile-core --test pob_fixture --test pob_import --test slot_choices --test acquire --test regex_gen --test guide_view --test progress --test log_replay`
  - `cargo test -p datapack-build --test wiki_map --test tables --test pack`
  - `cargo test -p exile-app --test slots --test save_queue --test pobbin --test slot_screen --test regex_menu --test paste --test search_menu --test session --test watch`
  - `cargo test -p exile-platform --test hook_dispatch --test hook_thread`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo fmt --all --check`
  Expected: 모두 exit 0. 기존 HDR 실패가 남으면 그대로 실패로 기록하며 ignore 처리나 좁은 시험 성공으로 전체 통과를 대신하지 않는다. 자동 검사로 증명되지 않는 실기 결과를 섞지 않는다.
- [ ] **Step 5: 종료 판정 기록** — `docs/phase4-results.md`에 P0-5·성공 기준 3/7/8·G9/G11의 판정, 실행 환경·근거·미검증·알려진 실패를 쓴다. 필수 점검 7단계의 증거와 전체 자동 검사 통과가 있을 때만 Phase 4 통과다(선택 점검은 [미검증]이어도 막지 않는다). 선행 Phase 판정은 별도로 관리한다.
- [ ] **Step 6: 커밋** — `docs: Phase 4 설계·사용법·게임 점검표와 결과`. 하지 않은 실기를 커밋 본문에 통과로 쓰지 않는다.

---

## 실행 순서

1. **선행 선택·앱 식별 UA·데이터/계약 승인 → Task 1(P0-5)**. 연락처 대기는 소유자 결정(2026-11-17)으로 해제했다. 실측을 통과하지 못하면 여기서 대기하며 Task 2 데이터 반입도 별도 승인 대상이다. Chrome UA로 자동 대체하지 않는다.
2. Task 1 통과 → Task 2 → Task 3 → Task 4 → Task 5 → Task 6 → Task 7.
3. Task 8은 6 뒤, Task 9는 7 뒤, Task 10은 3·4·9 뒤, Task 11은 9·10 뒤다. Task 12의 준비 API를 끝낸 뒤 Task 13이 8·11·12를 통합해 프로필·메뉴를 함께 활성화한다.
4. Task 14는 1·8의 자료 계약 뒤, Task 15는 모두 뒤다. 독립 파일만 병렬화하고 app.rs/session.rs/manifest 통합 담당은 한 명으로 둔다.
5. 실행 제안은 per-task review가 있는 **subagent-driven-development**다. 구현 브랜치·작업공간·커밋 허용은 승인 후 정한다. 이 초안만으로 브랜치·구현·데이터 반입을 시작하지 않는다.

## 계획자 판단 목록

1. 선행 게임 판정은 **판정 유예 후 착수(소유자, 2026-11-17)**로 결정했다. 위 유예 범위는 계속 [미검증]이며 Phase 4 통과 판정과 따로 관리한다. **계획 전체 승인(소유자, 2026-11-17). 데이터 반입(Task 2)은 대기.** **소유자 결정: 연락처 없이 앱 식별 UA(`Exile-GPUI/<버전>`). MediaWiki·pobb.in 문서가 권하는 연락처는 생략함.** UA 연락처 대기는 해제하고 P0-5 실제 요청은 승인했다. 설계 문서 갱신은 Task 15에서 한다.
2. 소유자의 9세트/9Spec 빌드로 2세트 요구를 대체하고 Import를 지운다. 픽스처·시험 팩·사람 기대값 반입과 소유자 링크 두 개 공개는 **데이터 변경, 별도 승인 대상**이다.
3. SlotState/parsed Pob/BuildPlan을 나누고 `plan(&SlotState,&Pob,&DataPack)`으로 고정한다. 렌더마다 raw를 재해석하지 않는다.
4. 선택은 **문서 순서 0기반**이며 active id를 위치로 대응한다. 이번 active id 1은 index 5, 1막 실기는 index 0이다.
5. 건너뛰기는 `{"skip":true}`, 슬롯만 형식 2로 올리고 형식 1을 변환한다. 다른 상태 형식 1·새 형식 보존은 유지한다.
6. 세트·묶음·개별 Gem enabled를 모두 검사하고 빈 묶음은 허용한다. 중복 젬은 하나이며 nameSpec 우선, gemId로 이름을 추정하지 않는다.
7. offer당 보상 하나를 고정 GemId 순서로 배정하고 충돌은 다음 합법 후보로 보낸다. 막 선택 실패를 다른 막으로 몰래 바꾸지 않는다.
8. 슬롯 epoch/request와 화면 generation을 나눈다. 번호별 snapshot·직렬 삭제, 취소 시 예약 해제, 비활성 슬롯의 유효한 결과는 원래 대상 반영으로 정한다.
9. 사용자·정규식 휠은 Entry 스냅샷과 기존 작업자를 공유한다. 전환/다시 읽기는 취소한다. 창은 슬롯 때 6개·정규식 때 7개, 프로필은 실제 메뉴와 함께 활성화한다.
10. Wiki fallback용 wiki_page alias·한국어 검색용 optional regex_ko.json을 더한다. 팩 계약·vendor 라이선스/비상업 고지·문서 시차를 구현·승인과 함께 갱신한다.
