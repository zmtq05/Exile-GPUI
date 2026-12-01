# Exile-GPUI: 카카오 PoE1 클라이언트용 Rust + GPUI 오버레이

*   **Author:** zmtq05
*   **Status:** 계속 갱신하는 기준 설계. Phase별 구현·판정 상태는 [진행 순서](#진행-순서) 표에 적는다.
*   **Date:** 2026-11-07
*   **기준 문서:** [concepts_brief.md](../../concepts_brief.md) (용어, 설계 원칙 1~4, 결정 D1~D25, 성공 기준 1~8, 위험 R1~R11). 이 문서의 "설계 원칙 N"은 브리프의 "설계 원칙" 절을 가리킨다. 검토 이력은 [concepts_brief.history.md](../../concepts_brief.history.md). 조사 보고서 인용(`research/…`)은 저장소 루트의 [research/](../../research/) 폴더를 가리킨다.
*   **UI 개편 반영:** [UI 개편 설계](2026-11-20-ui-redesign.md)(Phase 4와 5 사이의 별도 단계)가 바꾼 결정과 파일 항목을 이 문서에 반영했다(2026-11-21). 개편 설계의 "기존 설계에서 바뀌는 것"(§6)을 점검표로 삼았고, 바뀌기 전의 서술이 필요한 곳은 "Phase 4 당시" 표기로 남겼다. 구현 확인과 소유자 게임 판정은 구분한다. Phase 2B·3의 필수 점검과 Phase 5의 G6 점검은 2026-12-01에 통과했고, UI 개편 소유자 점검 등 남은 게임 점검은 [미검증]이다.

인용 표기는 브리프의 "인용 규칙"을 따른다. 접두사 없는 `파일:줄`은 Exile-UI(커밋 `67d1a36`)의 동작 근거다. `el:`는 웹 기반 캠페인 가이드 `HeartofPhos/exile-leveling`이고, `copilot:`는 Rust와 Tauri로 만든 PoE1 캠페인 오버레이 `andrewli8/poe-campaign-copilot`이다. `oracle:`, `el:`, `copilot:`의 저장소와 고정 커밋은 브리프의 "인용 규칙" 표를 따르며 `zed:`의 저장소도 같은 표를 따른다. `zed:` 인용은 브리프 표의 당시 커밋이 아니라 현재 GPUI 고정 커밋(§10.4, `05c93905`)을 기준으로 한다. `oracle:…`은 `oracle:crates/poe2-oracle/src`를 줄인 표기다. 그 밖의 저장소(Path of Building, pasteofexile)는 인용하는 곳에 저장소 이름과 커밋을 함께 적는다. 직접 확인하지 않은 주장은 `[미검증]`으로 표시한다.

--------------------------------------------------------------------------------

## Overview

Exile-GPUI는 Path of Exile 1 한국(카카오) 클라이언트 위에 뜨는 Windows 오버레이다. Rust와 GPUI로 새로 만든다. v1(Phase 0~5)이 제공하는 기능은 셋이다.

`omni-key`는 상황에 따라 검색 목록이나 트리 도식을 여는 다목적 단축키다. 기본키는 `CapsLock`이다. 이름 사전은 게임 표의 `Id`에 영어·한국어 이름을 붙인 모음이다. 보정은 화면 감지용 기준 이미지를 잘라 저장하는 작업이고, 수동 이동은 F3/F4로 가이드 단계를 옮기는 동작이다.

1.  **Act-Tracker.** 1~10막 캠페인 가이드. `KakaoClient.txt`의 지역 ID로 단계를 자동으로 넘기고, F3/F4로 손으로 옮긴다. PoB 빌드를 읽어 젬 획득처(퀘스트 보상, 상인 판매)를 보여 주고, 마을에서 omni-key를 길게 누르면 상인 검색용 정규식을 바로 붙여넣고 획득함 팝업으로 산 젬을 체크하며, 패시브 트리 변화를 도식으로 그린다.
2.  **Search-Strings.** omni-key를 누르면 화면을 찍어 지금 열린 창(상인, 창고 등)을 알아내고, 그 창에 맞는 검색 문자열을 검색칸에 붙여넣는다.
3.  **한국어 표시.** 가이드 문장은 한국어로 직접 쓴다. 지역, 퀘스트, NPC, 젬, 몬스터 이름은 자리표시를 데이터 팩의 이름으로 채우고 이름에 맞는 조사를 붙인다. 한국어 이름이 비어 있으면 원본 이름을 쓴다(§2.2).

프로그램은 세 구성 요소로 나뉜다.

*   **실행 파일.** 오버레이, 입력 처리, 로그 읽기, 가이드 진행. 게임 데이터를 담지 않는다.
*   **데이터 팩.** 프로젝트가 빌드 도구로 만들어 실행 파일과 따로 배포하는 파일 묶음. 이름 사전, 퀘스트 보상, 상인 판매(별도 라이선스 파일), 트리 데이터, 가이드, 게임 그림 PNG와 기본 글꼴(UI 개편)이 들어 있다(D20, D21). 새 패치가 나오면 데이터 팩만 바꾼다.
*   **빌드 도구.** 국제판 패치 CDN과 PoE Wiki에서 데이터를 받아 데이터 팩을 만든다. 사용자는 돌리지 않는다.

유지관리자는 빌드 도구를 돌리고 저장소의 가이드와 데이터 팩을 관리하는 사람이다. Windows 관리자 권한과는 다른 뜻이다.

v1 이후 [Phase 6 통합 설정](2026-11-26-phase6-settings.md)과 [아이템 링크 메뉴](2026-11-26-phase6-context-menu.md)를 구현했다. 현재 설정 창은 `일반`·`클라이언트`·`단축키`·`화면 감지`·`가이드`로 나뉜다(§4). 게임 중 ESC를 길게 눌러 메뉴를 열 수 있다([ESC 메뉴와 설정 창](2026-12-01-exile-ui-feel.md)). 한국어 아이템 위에서는 poedb 등을 여는 링크 메뉴를 쓸 수 있다(§7.1). 앱 내 가이드 편집기는 두지 않는다(외부 편집기와 다시 읽기로 대신한다).

## The Problem

Exile-UI는 AHK로 만든 PoE 오버레이다. 사용자는 캠페인에서 Exile-UI의 Act-Tracker와 Search-Strings를 가장 많이 쓴다. 카카오 클라이언트에서는 네 가지가 문제다.

1.  **가이드가 진행되지 않는다.** 카카오 게임은 이벤트를 `logs\KakaoClient.txt`에 쓴다. Exile-UI는 `LatestClient.txt`가 있으면 그 파일을 읽는데, 카카오의 `LatestClient.txt`에는 시작 직후 4줄만 있다. 그래서 지역을 옮겨도 가이드가 넘어가지 않는다(브리프 R6).
2.  **F3/F4 입력이 누락된다.** 마우스 클릭은 실패하지 않는다. 원본 코드를 읽어 찾은 원인 후보는 다섯 개다(재현은 하지 않았다, 브리프 R2). (1) 다시 그리는 동안 가이드 창 핸들이 아직 보이지 않는 새 창을 가리켜 단축키 조건이 거짓이 된다(`modules/leveling tracker.ahk:2012`, `:146`). (2) 길게 누르기 판정을 기다리는 동안 같은 키의 다음 누름이 버려진다(`:403-405`, `:467-469`). (3) 다시 그리기 중복 방지 가드가 키에 따른 다시 그리기를 건너뛴다(`:3164-3167`). (4) 페이드 기능이 켜져 있으면 숨은 창이라 단축키 조건이 거짓이 된다(`:591-600`, 기본값은 꺼짐). (5) 50ms마다 도는 주 루프가 `Critical`로 돌아 조건 검사가 `#IfTimeout`을 넘길 수 있다(`Exile UI.ahk:102`, `:811`).
3.  **장비 위 poedb modifiers 버튼이 없다.** 한국어 데이터가 있는 Exile-UI 16503판에서 언어는 `unknown`이 아니다. 영문 이름만 있는 베이스 DB에서 한국어 베이스의 종류를 찾지 못해 poedb 항목이 만들어지지 않고, Wiki·Craft of Exile 항목은 영어 클라이언트 전용이라 빈 메뉴가 사라진다. [아이템 링크 메뉴 설계 §1.1](2026-11-26-phase6-context-menu.md#11-원본이-한국어에서-동작하지-않은-이유정적-확인)의 정적 확인이며 게임 안 확인은 [미검증]이다.
4.  **설정 화면 개선.** v1은 일반 설정 창에 `화면`·`캐릭터`만 두고 나머지는 텍스트로 고치는 방식이었다. [Phase 6 통합 설정](2026-11-26-phase6-settings.md)은 `입력`·`고급`에서 단축키·경로·`[timing]` 등 나머지 값을 고치고 재시작으로 적용하는 방식으로 구현했다(§4).

1~3은 Exile-UI를 MIT 포크해 고쳐도 해결된다. 원작자가 코드 기여를 받지 않는 문제도 포크로 해결되므로 재작성의 근거는 아니다. 재작성의 실제 근거는 "직접 만들고 싶다"이며(D2), 이 문서는 이를 목표로 받아들인다. 재작성에서는 오버레이 창, 입력 훅, 화면 감지, 데이터 파이프라인까지 새로 만들어야 한다. 이 비용을 줄이려고 두 가지를 지킨다.

*   **Exile-UI의 구조 전체를 옮기지 않는다.** 효율적인 개별 로직은 그대로 옮길 수 있고, 원본 로직과 자료는 기대값 교차 확인에도 쓴다. 실행 중에 Exile-UI를 읽지는 않는다.
*   **허용적 라이선스 코드는 고지와 함께 가져다 쓴다**(D22). 오버레이 창 처리는 poe2-oracle(MIT OR Apache-2.0)에 코드가 있다.

## Goals

v1 = Phase 0~5. G1~G8은 브리프 성공 기준 1~8을 옮긴 것이고, G9~G11은 이 설계 단계에서 더한 목표다(G11은 슬롯 결정, 대안 J). 각 목표의 서술이 통과 기준이다. 본문은 G1~G8을 "성공 기준 N"으로 부른다.

*   **G1. 가이드 자동 진행(성공 기준 1).**
    *   오프라인: 밴딧·리그 시작·도서관·선택 항목의 조건 조합마다 보이는 페이지의 `area`로 이동 경로를 만들어 기본 경로, 마을 왕복, 같은 지역 재진입을 재생한다. 표시 페이지와 지역의 어긋남이 **0회**여야 한다. 마을 왕복 변형에서 마을과 이미 지난 지역으로의 복귀는 우회라서 표시가 그대로여도 어긋남으로 세지 않는다.
    *   실제 게임: 기본 조건(밴딧 없음, 리그 시작)으로 가이드를 따라 1~10막을 진행할 때, 자동 진행이 따라오지 못해 손으로 옮긴 횟수가 **막당 1회 이하**. 플레이어가 가이드와 다른 경로로 간 경우는 세지 않는다(C10).
*   **G2. 단축키 누락 0(성공 기준 2).**
    *   (a) 단위 시험: 누름/뗌 시각 열을 입력 상태 기계에 재생하면 1초 미만 누름 N번은 페이지(§3.8) N개 이동(조건으로 숨은 단계는 세지 않음), 1초 이상 누름 1번은 길게 누르기 1번.
    *   (b) 실제 게임: 게임 로그 읽기를 멈추고 F4를 **50번** 누른다. 각 누름은 100ms 미만이고 누름 시작 간격은 150~250ms다. 입력 기록(§6.3)으로 간격을 확인하며, 누름 수와 진행 이동 수가 같아야 한다. "강제 다시 그리기" 디버그 스위치를 켜도 같다.
    *   (c) 빨리 넘기기(F4 길게) 대상이 남은 가이드에 없으면 진행은 그대로이고 알림만 뜬다.
*   **G3. 상인 정규식(성공 기준 3).** 고정 PoB 픽스처(직업 1개)로 1막의 구매 안내에 해당하는 젬으로 만든 정규식을 한국어 상인 검색칸에 넣으면 구매 대상 젬이 **모두** 강조되고 다른 젬은 강조되지 않는다. 문자열이 여럿이면 마우스 휠로 넘긴다. 고정 픽스처는 소유자가 제공한 Witch/Elementalist 92 빌드(스킬 세트 9, 트리 스펙 9)에서 `<Import>`를 제거한 것이고, 이 시험은 첫 세트(문서 위치 0, id 6)를 고른다. 이 기준은 게임 안 확인이며 영어 이름 정규식을 다른 젬 영어 이름과 대조하는 자동 시험(`regex_gen`)이나 합성 한국어 대체 자료로 대신하지 않는다.
*   **G4. Search-Strings 자동 감지(성공 기준 4).** 보정된 창이 열린 상태에서 omni-key를 누르면 그 창의 목록이 뜨고, 고르면 검색칸에 붙여넣어지고, 이전 클립보드가 복원된다. 맞는 창이 없으면 아무것도 붙여넣지 않고 "감지 실패" 알림과 직접 고르는 목록을 띄운다.
*   **G5. 한국어 표시(성공 기준 5).** 가이드 문장은 한국어로 쓰고, 지역·퀘스트·NPC·젬·몬스터 이름은 데이터 팩의 한국어 이름(비어 있으면 원본 이름)과 그 이름에 맞는 조사로 보인다. 현재 `guide/act-1.toml`~`act-10.toml`에 한국어 문장이 반영되어 있고 용어는 `docs/guide-glossary.md`를 따른다. 용어·말투의 소유자 확인과 실제 게임 판정은 별개이며 대기다.
*   **G6. PoB 트리 도식(성공 기준 6).**
    *   고정 픽스처의 연속된 두 트리 스펙(`Spec`)에서 그려진 노드 집합이 유지(이전∩현재), 새로 찍을(현재−이전), 뺄(이전−현재)과 정확히 같다.
    *   클러스터 주얼 노드는 본 화면에서 빼고, 전직 노드는 전직 화면에 따로 그린다.
    *   도식 창은 오른쪽 끌기나 `Ctrl`+휠 확대로 게임 클라이언트 밖에 놓일 수 있고, 커서 위치와 무관하게 가운데 버튼으로 클라이언트 가운데와 기본 배율(100%)로 되돌릴 수 있다.
    *   150% 배율에서 끌어 옮긴 위치가 저장값과 같다.
    *   도식이 열려 있는 동안만 지정 키가 막힌다. 닫힘 이벤트를 처리한 뒤 다음 키 이벤트부터 기본 대응표를 쓴다. 이미 누름을 막은 키의 뗌은 계속 막는다(§6.1).
*   **G7. 젬 획득 안내(성공 기준 7).** 고정 픽스처와 직업에 대해 획득 계획 대상 PoB 젬의 퀘스트 보상(게임 표)은 해당 단계 줄 끝에, 상인 판매(Wiki)는 막별 구매 안내와 획득함 팝업에 나온다(대상 정의는 §3.5, 구매는 §12). 데이터가 없는 대상 젬은 `획득처 미상`이다.
*   **G8. PoB 가져오기(성공 기준 8).** 픽스처 목록(URL-safe base64, 패딩 유무, 공백 포함, 손상된 코드, 여러 스킬 세트와 트리 스펙, pobb.in 일반 링크와 사용자 링크, 없는 pobb.in 링크, 네트워크 끊김)을 모두 예상대로 해석하거나, 어디가 잘못됐는지 알려 주는 오류를 낸다.
*   **G9. 데이터 팩 분리.** 실행 파일에 게임 데이터와 Wiki 데이터가 없다(예외는 승인된 것뿐: 젬 획득 계획의 제외 목록(D21 예외, §0·§3.5), 그리고 아이템 링크 메뉴의 군단 지도자 한국어→영어 대응표와 원본 베이스 DB의 장비 종류 목록([아이템 링크 메뉴 설계](2026-11-26-phase6-context-menu.md) §7.4·§11)). 데이터 팩의 리그 버전이 로그 `Web root`의 리그 버전과 다르면 경고한다. 상인 판매 데이터는 별도 파일과 CC BY-NC-SA 3.0 고지를 가진다(D20, D21). `pack`은 상인 판매 JSON과 고지가 둘 다 있고 출처·라이선스·시각이 서로 맞을 때만 둘을 함께 포장하며, 한쪽만 있거나 맞지 않으면 배포물을 만들지 않는다. 둘 다 없는 가이드 전용 팩은 허용한다(§2.3, 75번). 데이터 팩의 게임 그림 PNG·글꼴·아이템 이름 및 종류는 같은 패치의 게임 데이터에서 뽑는다(§2.3). Wiki 판매 출처는 화면이 아니라 `vendor/LICENSE-vendor-data`와 README의 `데이터 출처` 절에 둔다(§2.4).
*   **G10. 외부 편집 후 다시 읽기.** 가이드와 `search_strings.toml`을 외부 편집기로 고치면 프로그램이 다시 읽는다. 가이드는 데이터 팩 빌드 때와 같은 검사기를 쓴다. 가이드와 검색 목록 모두 오류가 나면 파일·줄 번호를 알리고 직전 정상 내용을 유지한다(§3.7).
*   **G11. 슬롯.** 슬롯은 최대 9개다. 슬롯을 바꿔도 각 슬롯의 PoB, 조건(밴딧, 리그 시작, 도서관), 스킬 세트·트리 선택, 젬별 막 선택·Skip, 진행 위치, "획득함" 체크가 그대로 남는다. 요청 중 슬롯 선택·삭제·재가져오기가 다른 슬롯이나 새로 재사용한 번호를 덮어쓰지 않는다(§4). 슬롯 고르기와 PoB 가져오기는 설정 창의 `가이드` 항목과 게임 중 가이드 선택 창에서 하고, 삭제는 설정 창에서만 한다(61번).

일회성 메시지는 "알림", 계속 보이는 패치 경고는 "경고 띠", 가이드 본문에 붙는 줄은 "안내"라고 부른다.

## Non-Goals

*   **PoE2(변경).** 소유자 결정(2026-12-01)으로 범위에 넣었다. 범위와 단계는 [PoE2 지원](2026-12-01-poe2.md)을 따른다.
*   **경험치 패널티 표시, 장비 추적**(D3, D4). 가이드에 붙인 고정 그림 힌트, 캠페인 타이머, Act-Decoder 중 지역 배치 그림 보기는 범위에 넣었다(§3.9–3.11). 원본의 배치 그림 고르기(선택 모드)와 하위 그림은 하지 않는다.
*   **플러그인 구조, 기계 번역 API 연동**(D5).
*   **OCR.** 화면 감지는 템플릿 비교만 쓴다.
*   **독점 전체 화면.** 테두리 없는 전체 화면만 지원한다(D1).
*   **실행 파일에 게임 데이터나 Wiki 데이터를 넣는 것**(D21, 예외는 G9에 적은 승인된 것뿐, §0·§3.5).
*   **Exile-UI 형식 호환과 Exile-UI 코드 수정**(D14). Exile-UI 언어 팩, 설정, 가이드 형식을 읽지 않는다.
*   **Exile-UI와의 동시 실행.** 지원하지 않고 감지나 경고도 하지 않는다(D24). F3 초기화 되돌리기도 두지 않는다.
*   **v1 이후 기능.** [Phase 6 통합 설정](2026-11-26-phase6-settings.md), [아이템 링크 메뉴](2026-11-26-phase6-context-menu.md), [ESC 메뉴와 설정 창 재구성](2026-12-01-exile-ui-feel.md)은 v1 이후에 구현했다. 설정 창에서 단축키·경로·`[timing]` 등을 고치되 해당 값은 실행 중에 적용하지 않으며, 외부에서 고친 `settings.toml`도 감시하지 않는다(§4). 앱 내 가이드 편집기는 범위 밖이다(외부 편집기와 다시 읽기로 대신한다).
*   **게임 중 오버레이의 글자 입력.** PoB는 클립보드에서 읽고(D25), 가이드와 검색 목록은 외부 편집기로 고친다(D7, D23). 한 줄 한글 IME 입력 칸(예: `일반`의 글꼴 이름, `클라이언트`의 경로)은 일반 설정 창에만 둔다(§10.2의 9, 61번). 게임 중 오버레이에는 글자 입력 칸이 없다. 화면 목록은 §10.1에 있다. 보정 화면은 사각형 끌기와 저장 버튼을 쓴다(§8).

## Open Questions

설계 단계 결정(브리프 "열린 결정(설계 단계)")은 [§0 결정 기록](#0-결정-기록)으로 옮겼다. 그중 소유자가 고른 것은 Q1, Q3, Q6, Q8 번호를 붙였다. 아래는 아직 남은 항목이다. 답이 나오면 이 목록에서 지운다.

**Q9 답:** [P0-1](../phase0-results.md#p0-1-오버레이)이 통과해 GPUI `app` 방식을 채택했다. 실패 시 검토하기로 한 Win32 레이어드 창 + Direct2D/DirectWrite 대안은 시험 계획 이력으로 §11에 남긴다.

**Q10 답(소유자, 2026-11-11):** Windows.Graphics.Capture(WGC)를 채택했다. 상인·패시브 트리 × HDR 끔·켬 네 조합을 측정했고, 창 단위라 다른 창이 게임을 덮어도 영향을 받지 않으며 OBS·Discord 공유에서 오버레이가 유지된다. 근거와 미확인 항목은 [Phase 0 결과 P0-3](../phase0-results.md#p0-3-캡처-4방식)을 따른다. Q10은 아래 열린 질문 목록에서 제거했다.

**Q16 답:** [P0-1](../phase0-results.md#p0-1-오버레이)의 3840×2160·150%, 테두리 없는 전체 화면·DX12 환경에서 오버레이가 보이는 동안 독립 플립이 DWM 합성으로 바뀌고, 숨기면 약 1초 안에 독립 플립으로 돌아왔다. 평균 프레임 시간은 오버레이를 표시·숨김한 측정에서 0.005ms, 표시된 프레임만 보면 0.033ms 늘었다. 표시된 동안의 평균 표시 지연은 약 6.1ms 늘었다. 다른 환경으로 일반화하지 않는다.

**Q19 답:** 3.29.3.4의 보스 이름용 열은 `MonsterVarieties.Name`, 지역별 보스 참조 열은 `WorldAreas.Bosses_MonsterVarietiesKeys`다(`crates/datapack-build/src/tables.rs`).

**Q22 답:** PoB는 동적 클러스터 노드 번호를 `65536` 이상으로 만든다([PoB `5606cc6`](https://github.com/PathOfBuildingCommunity/PathOfBuilding/commit/5606cc6)). 원본 Exile-UI가 제외하는 GGG 자료의 `expansionJewel.parent`도 확인했다(`modules/leveling tracker.ahk:2968`). v1은 번호가 `>= 65536`이거나 `expansionJewel.parent`가 있는 노드를 클러스터로 제외한다(§9.3).

**공개 전 또는 Phase 0에서 확인할 것(설계로 풀 수 없음)**

*   **Q11. GGG 이용약관에 따른 게임 데이터 재배포**(D21) `[미검증]`.
*   **Q12. GGG skilltree-export 재배포.** 트리 저장소의 `3.30.0`·`3.29.1` 태그에 LICENSE 파일이 없다(2026-11-25 확인). D21은 트리 데이터를 데이터 팩에 넣기로 했으므로 Q11과 함께 확인한다. 재배포 권리 [미검증].
*   **Q13. 카카오 접속 주소(`poe.gdn.gamecdn.net`)와 국제판 CDN이 같은 데이터인지.** [P0-4](../phase0-results.md#p0-4-표-추출)에서 국제판 CDN 3.29.3.4의 1막 한국어 지역 이름 17개가 카카오 로그와 모두 일치했다. 두 CDN의 데이터 전체가 같은지는 [미검증]이다.
*   **Q14. 사용자 환경에서 게임이 관리자 권한으로 도는지.** [P0-2](../phase0-results.md#p0-2-키-훅) 시험 환경에서는 게임과 앱이 모두 일반 권한으로 실행됐다. 다른 사용자 환경의 권한은 [미검증]이다.
*   **Q15. 카카오 이용약관의 입력 자동화 규정** `[미검증]`. 설계는 "키 한 번에 동작 한 번"을 넘지 않게 한다.

Q11·Q12·Q15에서 현재 계획이 허용되지 않거나 허용 여부를 확인하지 못하면, 결과가 나온 뒤 소유자가 공개 여부와 기능 범위를 다시 정한다. 그 결정 전에는 해당 계획으로 공개하지 않는다. 사용자 PC 빌드나 복사 전용 모드 같은 대체 경로는 미리 만들지 않는다.

*   **Q23. 카카오 다섯 자리 패치 번호와 국제판 번호의 대응** `[미검증]`. 세 로그의 `Web root` 번호는 `3.29.3.1.4`, `3.28.0.14.3`처럼 다섯 자리이고, 국제판 CDN은 `3.29.3.4`처럼 네 자리다. P0-4의 1막 지역 이름 대조(Q13)로는 이 대응을 확인하지 못했다. `x.y`만 비교하므로 그 뒤 자리의 대응 여부는 경고에 영향을 주지 않는다(§2.5).
*   **Q17. 프로젝트 코드 라이선스.** 가져오는 코드는 MIT 또는 MIT OR Apache-2.0이다. 이 저장소의 코드 라이선스(MIT, Apache-2.0, 둘 다)는 소유자가 공개 전에 정한다. 데이터 라이선스와는 섞지 않는다(R4).

**구현 중 확인할 것**

*   **Q20. 카카오 게임 창의 창 클래스와 제목** `[미검증]`. 설계는 프로세스 이름(`PathOfExile_KG.exe`, `PathOfExile_x64_KG.exe`)으로 찾으므로 창 클래스와 제목에 기대지 않는다.
*   **Q21. 은신처 판별 열.** 설계는 "`Id`에 `Hideout`이 들어가면 은신처"로 판정한다(RePoE 데이터에서 146개가 맞음, 예: `PersonalHideout`, `HideoutBaths`). `WorldAreas`에 은신처 표시 열이 있으면 그 열로 바꾼다 `[미검증]`.
*   **Q24. 네 창 단축키 기본값.** 소유자가 나중에 정한다. 그전까지 빈 문자열(끔)이다. 정할 때 게임 기능 키(F5 은신처 등)와 채팅 명령용으로 비워 둔 F6·F9를 피한다(§4, 개편 설계 §5.15) `[미검증]`.
*   **Q25. UI 개편의 실환경 [미확인].** (a) 단축키로 설정 창을 열 때 훅이 소비한 키가 `SetForegroundWindow` 허용 조건의 '마지막 입력'으로 인정되는지. (b) 같은 이름의 글꼴이 Windows 설치와 앱 등록 양쪽에 있을 때 DirectWrite가 고르는 쪽(제품은 한쪽만 쓰므로 피한다). (c) PoE 실게임 위에서 비활성 팝업의 창 밖 드래그와 비활성 창 휠 수신(PoE 없이 Win32 단독 실측은 했다). (d) 3.30.0.4 이외 패치의 DDS 코덱(빌더는 BC7만 지원하고 다르면 실패한다). 확인된 것은 Spoqa TTF의 family가 `Spoqa Han Sans Neo`라는 것, 3.30.0.4 아이콘 시트가 DX10 `BC7_UNORM`이라는 것, 원본 화살표 그림이 오른쪽(90°)을 향한다는 것이다.

## Critical User Journeys (CUJs)

### CUJ 1: 캠페인을 가이드와 함께 진행한다

*   **Given**: 카카오 클라이언트가 테두리 없는 전체 화면으로 돌고, 데이터 팩과 가이드가 있으며, 설정의 조건(밴딧, 리그 시작, 도서관)이 정해져 있다.
*   **When**: 플레이어가 새 지역에 들어가 `KakaoClient.txt`에 `Generating level N area "<지역 ID>"` 줄이 써진다.
*   **Then**: 가이드 패널이 지역의 페이지(그곳에서 할 일과 다음 지역으로 가는 줄)를 보인다. 자동 진행은 `lookahead_steps`(기본 3)와 §3.8의 규칙(다음 페이지, 우회 지역 유지, 앞보기 따라잡기, 마을)을 따른다. 이름은 데이터 팩에서 읽고 게임 전경은 유지한다.

### CUJ 2: F3/F4로 가이드를 손으로 옮긴다

*   **Given**: 게임이 전경에 있고 가이드 패널이 보인다.
*   **When**: 플레이어가 F4를 여러 번 짧게 누르거나, F4를 1초 이상 누르거나, F3를 1초 이상 누른다.
*   **Then**: 짧게 누른 횟수만큼 보이는 페이지가 넘어간다. F4 길게는 남은 가이드에서 현재 지역의 페이지로 빨리 넘기고(없으면 알림만), F3 길게는 진행을 처음으로 되돌린다. 입력 기록의 누름 수와 이동 수가 같다.

### CUJ 3: 열린 창에 맞는 검색 문자열을 붙여넣는다

*   **Given**: 상인 창이나 창고가 열려 있고, 그 창의 기준 이미지가 현재 캡처 방식, HDR 상태, 해상도, 배율로 보정되어 있다.
*   **When**: 플레이어가 omni-key를 누르고 목록에서 문자열을 고른다.
*   **Then**: 검색칸에 문자열이 들어가고 이전 클립보드가 복원된다. 감지에 실패하면 아무것도 붙여넣지 않고 "감지 실패" 알림과 직접 고르는 목록이 뜬다.

### CUJ 4: PoB 빌드를 가져와 젬 안내와 상인 정규식을 쓴다

*   **Given**: 플레이어가 PoB 코드나 pobb.in 링크를 클립보드에 복사했다.
*   **When**: 플레이어가 설정 창의 `가이드` 항목(또는 가이드 선택 창의 `PoB 가져오기`)에서 가져오기를 누르고 스킬 세트와 트리를 고른 뒤, 마을에서 omni-key를 200ms 이상 누른다.
*   **Then**: 퀘스트 단계 줄 끝에 보상 젬(` → 젬`)이 붙고 `젬 구매 [키] 길게` 안내 한 줄이 나오며, 원하는 보상이 없는 퀘스트 단계는 숨거나 건너뜀 표시가 붙는다. 정규식 메뉴 없이 구매 문자열이 상인 검색칸에 바로 들어가고(문자열이 여럿이면 휠로 넘긴다) 대상 젬이 획득함 팝업에 뜬다. 팝업에서 산 젬을 체크해 획득함에 기록하고 못 산 젬은 다음 막으로 이월된다. 해석에 실패하면 어느 부분이 잘못됐는지 알려 준다.

### CUJ 5: 패시브 트리 변화를 도식으로 본다

*   **Given**: PoB 빌드가 두 개 이상의 트리 스펙을 가지고, 게임 패시브 트리 창이 열려 있다.
*   **When**: 플레이어가 omni-key를 누른다.
*   **Then**: 사용자가 둔 위치에 도식 창이 뜨고 유지(흰색), 새로 찍을(초록), 뺄(빨강) 노드가 보인다. Q/E로 설정 창 `가이드` 항목에서 체크한 이전·다음 트리 스펙으로 바꾼다. 1~4, Q/E와 오른쪽/가운데 버튼은 도식이 열린 동안만 막힌다. omni-key, ESC, 패시브 트리 키, 게임의 전경 상실 중 하나가 일어나면 도식이 닫힌다. 다음 키 이벤트부터 기본 대응표를 쓴다. 이미 누름을 막은 키의 뗌은 계속 막는다(§6.1).

### CUJ 6: 새 리그에서 데이터 팩을 바꾼다

*   **Given**: 게임이 새 리그로 바뀌어 로그 `Web root`의 리그가 데이터 팩의 리그와 다르다.
*   **When**: 프로그램이 시작되거나 로그에서 `Web root` 줄을 읽는다.
*   **Then**: 다른 리그 팩 경고 띠가 뜬다. 플레이어가 새 리그의 데이터 팩으로 바꾸면 실행 파일을 바꾸지 않고도 경고가 사라진다. 같은 리그에서 핫픽스만 다르면 경고나 알림이 없다.

### CUJ 7: 가이드나 검색 목록을 외부 편집기로 고친다

*   **Given**: 프로그램이 돌고 있고, 사용자가 `exile-gpui guide copy 3`으로 3막 가이드 사본을 만들었거나 유지관리자가 `guide_dir`로 저장소 `guide/`를 가리키고 있다.
*   **When**: 사용자가 외부 편집기로 파일을 고쳐 저장한다.
*   **Then**: 변경이 300ms 동안 멎으면 작업 스레드가 다시 읽고 검사한다. 가이드는 알 수 없는 `Id`나 빠진 조건 갈래 등을 파일·줄 번호와 함께 알린다. 오류가 있으면 이전 내용을 유지하고, 정상 검색 목록은 다음 omni-key·범용 키에 반영한다. 게임 전경·실제 편집기 저장 방식은 소유자 점검 대상이다.

### CUJ 8: 캐릭터(슬롯)를 바꿔 다른 캐릭터를 이어서 진행한다

*   **Given**: 슬롯 1에는 리그 시작 캐릭터(PoB와 4막 진행), 슬롯 2에는 두 번째 캐릭터(다른 PoB와 2막 진행)가 있다.
*   **When**: 플레이어가 가이드 선택 창(해안의 omni-key, `toggle_guide_select`, 전체 검색 목록의 `가이드 선택` 줄, ESC 메뉴의 `가이드` 길게 누르기) 또는 설정 창의 `가이드` 항목에서 슬롯 2의 줄을 누른다.
*   **Then**: 가이드 패널이 슬롯 2의 표시 위치, 조건, 젬 안내로 바뀐다. 슬롯 1의 상태는 바뀌지 않는다. 가이드 선택 창은 캐릭터를 고르면 닫힌다. 로그에 슬롯 캐릭터가 아닌 캐릭터의 레벨업이 나오면 알림만 띄우고, 슬롯은 저절로 바꾸지 않는다.

### CUJ 9: 단축키로 창을 열고 닫는다

*   **Given**: `settings.toml`의 `[hotkeys]`에 `toggle_guide`, `toggle_guide_select`, `toggle_settings`, `toggle_debug` 중 일부를 지정하고 프로그램을 다시 켰다. 게임이 전경이다.
*   **When**: 플레이어가 그 키를 누른다.
*   **Then**: 해당 창(가이드, 가이드 선택 창, 설정 창, 디버그 패널)이 열리고, 같은 키를 다시 누르면 닫힌다. 그 키는 게임에 전달되지 않는다. 설정 창이 활성인 동안에는 창 자신이 같은 키를 받아 닫고 연결된 게임을 다시 활성화하려 한다(§10.2의 9). 가이드를 닫아도 로그 읽기와 자동 진행은 계속되고 다시 켜면 가이드가 보인다. 획득함 팝업이 떠 있는 동안 같은 숫자 키는 팝업이 먼저 가져간다.

## Technical Plan (Architecture)

### 0. 결정 기록

브리프 결정(D1~D25)은 아래에서 바꾼 사항을 제외하고 따른다.

| 항목 | 결정 | 결정 주체·근거 |
| --- | --- | --- |
| Q1 빌드 도구 | Node(`tools/extract`)는 원본 표 추출(`pathofexile-dat`)과 exile-leveling 경로 해석만 한다. 조인, 이름 사전, Wiki, 가이드 변환, 검사, 포장은 Rust `crates/datapack-build`가 실행 파일과 같은 타입으로 한다. | 소유자 선택 |
| Q3 가이드 형식 | TOML | 소유자 선택 |
| Q6 설정/상태 | 사람이 고치는 파일은 TOML, 프로그램이 쓰는 상태는 형식 버전이 있는 JSON. 위치는 `%APPDATA%\Exile-GPUI`. 프로그램은 사람이 고치는 파일에 쓰지 않는다. 없는 설정 파일의 최초 생성은 제외한다. **UI 개편 예외:** 설정 창이 바꾼 `[ui]` 값만 원자적으로 쓴다(§4). 처음에는 글꼴·글자 크기 두 값만 썼고 이후 가이드 자동 숨김 두 값을 더했다. | 소유자 선택(R11 제안). 예외는 소유자, 2026-11-20, 예외 확대는 소유자, 2026-11-25 |
| 가이드 수정 보존 | 가이드는 데이터 팩 안에 둔다. 기본 가이드를 따르고, 고치려면 파일 전체를 사용자 사본으로 복사한다. 원본 파일이 바뀌면 알린다. 병합하지 않는다. 유지관리자는 `guide_dir`로 저장소를 가리킨다. | 소유자 선택 |
| 슬롯 | 최대 9개. 슬롯마다 PoB, 조건, 진행, 젬 선택, "획득함" 체크를 둔다. 가이드 본문은 슬롯에 넣지 않는다. 슬롯 화면은 UI 개편에서 설정 창 `캐릭터` 항목과 가이드 선택 창으로 나뉘었다. | 소유자 선택 |
| Q8 크레이트 | `core`(순수 로직) / `platform`(Win32) / `app`(GPUI) + `datapack-build`, 그리고 Node `tools/extract` | 소유자 선택 |
| 데이터 팩 직렬화 | 사람이 읽을 수 있는 JSON 파일 폴더. 릴리스 첨부는 zip. | 설계자. 브리프 예시(`vendor_rewards.ko.json`)와 같고, CC BY-NC-SA 파일은 받은 사람이 그대로 읽고 다시 쓸 수 있어야 한다. |
| 길게 누르기 임계값 | F3/F4 1000ms(D12), omni-key 200ms(R7). 둘 다 설정값. | 원본 동작 |
| `treeVersion` 대응 | 데이터 팩의 대응표(`tree/index.json`)로 `3_29` → 그 리그 버전(`x.y`)의 최신 GGG 태그. 변형 트리(ruthless, alternate)는 v1에서 오류로 알린다. | 설계자 |
| 전경 규칙 | 게임 중 오버레이(가이드, 알림, 검색 목록, 보정, 가이드 선택 창, 획득함 팝업, 디버그)는 게임의 전경을 가져가지 않는다. 클릭을 받는 오버레이는 `WS_EX_NOACTIVATE`와 `MA_NOACTIVATE`를 유지하고 GPUI 창 활성화를 부르지 않는다. **UI 개편 예외:** 일반 설정 창만 활성화·포커스·글자 입력(한글 IME)을 받는다. 활성화는 `platform`의 설정 창 전용 Win32 함수 한 곳에서만 하고 `clippy.toml`의 GPUI 활성화 금지는 예외 없이 둔다(§10.2). 이전 결정은 "어떤 창도 전경을 가져가지 않는다, v1에는 글자 입력이 없다"였다. | 설계자(v1). 설정 창 예외는 소유자, 2026-11-20 |
| 가이드 문장 | 가이드 문장은 한국어로 직접 쓴다. 번역 파일·원문 해시·미번역/갱신 필요 표시 없음. | 소유자, 2026-11-17 |
| 요청 식별(UA) | pobb.in과 Wiki 요청의 `User-Agent`는 앱 식별 `Exile-GPUI/<버전>`만 쓴다. 연락처 인자와 환경 변수는 두지 않고 `core::http_identity::user_agent` 한 곳에서 만든다. Chrome UA 대체나 UA 생략은 하지 않는다. | 소유자, 2026-11-17. MediaWiki Etiquette와 pasteofexile Public API 문서는 연락처를 권하지만 소유자가 생략하기로 한 선택이며 문서 권고와 구분한다. |
| Wiki 수집·P0-5 기준 | 같은 `tables`/`join_on`에 `fields=COUNT(*)=n`을 먼저 한 번 요청한다. 수집 행 수가 COUNT와 같고 `vendor_rewards._ID` 중복이 0, 고유 젬 맞춤 95% 이상, 미해결 보고서 생성이 통과 기준이다. 정렬 끝에 `_ID`를 더하고 COUNT를 포함한 모든 요청 사이를 1초 이상 두며 자동 재시도는 없다. 과거의 고정 1306행은 당시 기준이었고 현재 기준이 아니다. 실측은 [Phase 0 결과 P0-5](../phase0-results.md#p0-5-wiki-받기)의 3차 실행에 있다. | 소유자 승인, 2026-11-18 |
| Wiki 동명 NPC | 후보가 하나이거나 `npc_alias`가 있으면 그대로 쓴다. 이름이 여럿에 맞으면 `NpcId`의 `/ActN/` 막이 행의 `act`와 같고 원시 `NPCs.ShopSet`이 null이 아닌 후보로 좁혀 정확히 하나일 때만 채택하고, 아니면 `unresolved`다. 퀘스트 보상 NPC와의 교차 규칙은 폐기했다. | 소유자 승인, 2026-11-18 |
| Arcane Link 두 행 | 임의 매핑이나 예외 파일 변경 없이 미해결로 유지한다. unresolved 0을 뜻하지 않는다. | 소유자 결정, 2026-11-18 |
| Phase 2B·3 게임 판정 | Phase 2B는 필수 6단계, Phase 3은 필수 4단계로 게임 판정 범위를 줄인다. 선택 점검의 [미검증]은 판정을 막지 않으며 소유자가 Phase 5 계획 전에 필수 점검을 실행한다. 실행 전에는 [미검증]이다. | 소유자 결정, 2026-11-20. Phase 4 착수 당시에는 게임 판정을 유예했다(소유자 승인, 2026-11-17). |
| 슬롯 형식 2와 선택 | 슬롯과 보정은 형식 2, `app.json`과 `guide_copies.json`은 형식 1이다. 젬 선택은 `{"act":N}` 또는 `{"skip":true}`이고 `skill_set_selection[i]`는 XML SkillSet 등장 순서의 위치다. | 슬롯: 소유자, 2026-11-17. 보정: UI 개편, §4 |
| 젬 enabled·offer 충돌 | 슬롯에서 선택한 스킬 세트의 활성 묶음에 든 활성 젬만 대상이다. 한 퀘스트 보상 offer는 젬 하나만 받고 겹치면 `GemId` 사전순으로 배정하며 나머지는 다음 후보로 보낸다. | 계획 승인(소유자, 2026-11-17), §3.5 |
| 젬 획득 계획 제외(D21 예외) | PoB 직업의 시작 젬 2개와 직업 무관 `Empower Support`·`Enhance Support`·`Enlighten Support`는 계획에서 항상 뺀다(§3.5). 이 제외 목록만 실행 파일에 둘 수 있도록 D21의 예외로 승인했다. 데이터 팩 형식은 바꾸지 않는다. | 소유자, 2026-11-25 |
| 퀘스트 보상 offer 없는 구매 anchor | Phase 4 당시에는 `quest`가 같은 첫 보이는 단계의 하위 줄로 붙였다. UI 개편 뒤에는 막별 구매 안내의 위치를 찾는 기준으로 쓴다. 가짜 offer와 새 단계 `Id`는 만들지 않는다(§3.5). | 소유자 승인, 2026-11-20. 표시 변경은 UI 개편 |
| 요청 수명·저장 | 슬롯 번호별 epoch·import request·예약, 별도 view generation, 스냅샷의 슬롯 번호로 정하는 저장 경로, 같은 대기열로 직렬화하는 삭제. | 계획 승인(소유자, 2026-11-17), §4 |
| 생성 정규식 소유권과 한국어 예외 | 휠은 선택 당시의 `Entry` 스냅샷 하나를 소유하고 합성 검색 목록을 만들지 않는다. 한국어 검색 예외는 선택적 팩 파일 `game/regex_ko.json`으로 전달하며 앱은 저장소의 예외 파일을 읽지 않는다. | 계획 승인(소유자, 2026-11-17), §12 |
| UI 개편 단계 | Phase 4와 5 사이에 별도 단계로 진행한다. Phase 2B 필수 6단계와 Phase 3 필수 4단계 소유자 점검을 새 UI로 한 번에 하기 위해서다. 설계는 [UI 개편](2026-11-20-ui-redesign.md)이고 끝내는 조건은 그 §7이다. | 소유자, 2026-11-20 |
| 가이드 아이콘 | 게임 패치 CDN의 그림을 같은 패치에서 뽑아 PNG로 바꿔 데이터 팩 `icons/`에 둔다. 실행 파일에는 그림이 없다. 브리프 "가이드 아이콘"(벡터로 새로 그림)을 바꾼다. Exile-UI 이미지를 쓰지 않는다는 점은 그대로다. 처치 그림은 임시이며 소유자가 실제 오버레이에서 다시 정한다. | 소유자, 2026-11-20 |
| 가이드 창 | 클릭 통과(`Passive`), 버튼·스크롤 없음, 너비 물리 640px, 높이는 내용에 맞추고 아랫변을 고정한다(기본은 클라이언트 아랫변에서 높이의 2% 위). 한 페이지의 가이드 줄은 최대 8줄(빌드 오류, 앱 경고). | 소유자, 2026-11-20 |
| 기본 글꼴과 글자 크기 | 기본은 게임 글꼴 `Spoqa Han Sans Neo`(데이터 팩 `fonts/`를 앱이 등록, 같은 이름이 설치되어 있으면 설치된 것을 씀)이고 팩에 없거나 등록에 실패하면 `Malgun Gothic`이다. `[ui] font_family`·`font_size`(8~48, 기본 14)를 설정 창에서 바꿔 바로 적용하고 저장한다. | 소유자, 2026-11-20. 설치 우선·대체는 빌더 결정 |
| 가이드 자동 숨김 | 기본은 꺼짐이다. 켜면 마지막 보임 계기 뒤 지정 시간(1~60초, 기본 5초)이 지났을 때 표시만 즉시 숨기며 진행은 계속한다. 유지 조건 중에는 보이고 시간이 흐르지 않는다. `toggle_guide`로 닫은 상태가 우선한다(§3.8, §4). | 소유자, 2026-11-25. 유지 조건이 끝나면 시간을 새로 세는 것은 빌더 결정 |
| 데이터 팩 형식 2 | `DATAPACK_FORMAT = 2`: `icons/`, `fonts/`, `gems.json`의 젬 색. 팩 로더는 형식 1과 2를 읽는다. 가이드 형식은 별개로 §3.1을 따른다. | 빌더 결정, 2026-11-20 |
| 데이터 팩 형식 3 | `DATAPACK_FORMAT = 3`: `game/items.json`을 추가한다. 로더는 구형 팩의 아이템 표를 비워 읽는다(§2.3). | [아이템 링크 메뉴 설계 §7.3](2026-11-26-phase6-context-menu.md#73-데이터-팩-형식-3) |
| 가이드 형식 2 | `GUIDE_FORMAT = 2`: 모든 가이드 아이콘은 관련 문구 바로 앞 `{@이름}`이다. 단계 `icons` 필드와 아이콘 추론을 없애고 형식 1 가이드는 거부한다(§3.1, §3.3). | 소유자 |
| 가이드 형식 3 | `GUIDE_FORMAT = 3`: 구간 아래 `[[section.page]]`(`area`)와 그 아래 `[[section.page.step]]`를 둔다. 단계 `target_area`·`passing`은 없애고 형식 2 이하는 거부한다. 진행은 페이지 `area`로 판정하는 혼합 방식이다(§3.1, §3.8). | 소유자 결정, 2026-12-01 |
| PoE1 기본 가이드 출처 | Exile-UI v1.66.2 기본 가이드와 페이지 1:1로 전환한다. 경로·막 경계·조건 분기는 원본을 따르고, 한국어 문구와 젬 보상 연결은 프로젝트 형식으로 유지한다(§3.6). | 소유자 결정, 2026-12-01 |
| 지역 배치 그림(Act-Decoder) | 원본 Act-Decoder 중 지역 배치 그림 보기만 범위에 넣는다. 그림 힌트 키를 길게 누르는 동안 현재 지역의 그림을 게임 창 왼쪽에 띄우고 `[ui] zone_layouts`(기본 켬)로 끈다. 그림은 Exile-UI `layouts` 브랜치에서 받아 팩의 `layouts/`에 넣는다(§3.11). | 소유자, 2026-12-01 |
| Wiki 판매 출처 표시 | 오버레이와 설정 창에서 빼고 데이터 팩의 `vendor/LICENSE-vendor-data`와 README `데이터 출처` 절에 둔다(§2.4). | 소유자, 2026-11-20 |
| 구매·획득함 | 정규식 메뉴를 없애고 omni-key 길게로 구매 문자열을 바로 붙여넣은 뒤 획득함 팝업을 띄운다. 구매 대상은 고른 막이 표시 중인 막인 젬과, 표시 중인 막에 상인 후보가 있는 이월 젬이다. 1막은 빈 체크, 2막부터 모두 체크로 뜨며 체크가 곧 획득함 기록이다. 숫자 키 `1`~`9`로 바꾸고 훅이 가로챈다. 앞으로 지난 퀘스트 보상은 자동으로 획득함에 기록한다. | 소유자, 2026-11-20 |
| 캐릭터 화면 | 슬롯 화면을 없애고 설정 창의 `캐릭터` 항목(초안 배치)과 게임 중 가이드 선택 창으로 나눈다. 새 PoB는 모든 스킬 세트와 트리를 체크하고 `tree_selection`을 둔다. 내부 이름 `slot`은 유지한다. | 소유자, 2026-11-20 |
| 알림 | 버튼이 없는 짧은 알림(커서 바로 위, 클릭 통과, 안내 2초·오류 4초)과 버튼이 있는 선택 알림(오른쪽 위쪽 22% 자리, `✕` 없음)으로 나눈다. 오른쪽 아래 고정 알림 창은 없앴다. | 소유자, 2026-11-20 |
| 보정 | 대상을 먼저 고르고(`필요` 표시) 멈춘 화면을 검정 55% 막으로 덮어(선택 영역 제외) 원본에서 잘라 저장하며, 맥락(캡처 방식·HDR·크기·배율)마다 따로 저장한다(`calibration.json` 형식 2). 이 흐름은 바뀔 가능성이 높다. | 소유자, 2026-11-20 |
| 디버그 패널 | 네 묶음 두 열 표, 제목·스크롤 없음, 최근 입력 20줄, 키 이름과 로컬 시각. 마지막 키 입력 시각과 재연결 횟수는 보이지 않는다. 순수 함수 `debug_sections`가 줄을 만든다. | 소유자, 2026-11-20 |
| 창 여닫기 단축키 | `[hotkeys]`의 `toggle_guide`, `toggle_guide_select`, `toggle_settings`, `toggle_debug`. 기본값은 빈 문자열(끔)이며 소유자가 나중에 정한다. 기본 대응표의 공통 항목이라 게임 전경에서 누르면 게임에 넘기지 않고 토글한다. 활성 설정 창은 자체 키 처리로 같은 키에 닫힌다. 가이드 닫힘은 저장하지 않는다. | 소유자, 2026-11-20. 이름과 세부는 빌더 결정 |
| Phase 5 계획 관문 유예 | UI 개편 소유자 게임 점검, 소유자 게임과 같은 패치의 완성 데이터 팩, 새 UI로 하는 Phase 2B 필수 6단계·Phase 3 필수 4단계 점검을 마치기 전에 Phase 5 계획을 쓰고 착수하기로 했다. 이 유예는 앞 단계의 판정을 대신하지 않는다. Phase 2B·3 필수 점검은 2026-12-01에 통과했다([Phase 2 결과](../phase2-results.md#판정), [Phase 3 결과](../phase3-results.md#판정)). UI 개편 소유자 점검과 소유자 게임과 같은 패치의 완성 데이터 팩은 [미검증]이다. | 소유자 결정, 2026-11-25 |
| 젬 링크 여는 조건(Phase 5) | Exile-UI처럼 젬 위에서 omni를 `omni_long_press_ms`(기본 200ms) 이상 누르고 있을 때만 젬 링크 안내를 연다. 이때 마을 길게의 구매 붙여넣기는 하지 않는다. 짧게 누르면 Phase 5에서는 화면 분기로 갔으나 Phase 6부터는 [아이템 링크 메뉴](2026-11-26-phase6-context-menu.md#71-omni-분기)로 간다. 젬 링크 안내는 omni를 놓아도 유지하고 다음 omni·전경 상실에 닫는다(64번). | 소유자, 2026-11-26. Phase 6 변경은 아이템 링크 메뉴 설계 |

**브리프와 다르게 정한 것(소유자 확정, 2026-11-07)**

| 번호 | 브리프 | 이 문서 | 위치 |
| --- | --- | --- | --- |
| C1 | 단계 필드 `conditions`, `parts`(조각 목록) | `when`, `text` + `refs`(자리표시 문장), `quest`, `reward_offers`, `[[section]]`와 `[[section.page]]`(형식 3) | §3.1 |
| C2 | 설정에 `character_name` | 슬롯 상태 JSON의 `character_name` | §4 |
| C3 | 번역은 `%APPDATA%`의 사람 파일 | 번역 층 삭제(소유자, 2026-11-17). 한국어 문장 자체를 가이드에 쓰고, 사용자 사본만 `%APPDATA%`에 둔다. | §3.4, §3.7 |
| C4 | Wiki 젬은 문서 제목으로 맞춤 | `items.metadata_id` 먼저, 제목은 조인이 비었을 때만 | §2.6 |
| C5 | 패치 번호가 다르면 경고 | 리그 버전(`x.y`)이 다르면 경고 띠, 핫픽스만 다르면 경고·알림 없음(소유자, 2026-11-30) | §2.5 |
| C6 | `ui/text_area.rs`를 가져옴 | 가져오지 않음(앱 내 가이드 편집기 기각) | §10.3 |
| C7 | 마우스 훅은 도식이 열린 동안만 | 휠 넘기기 모드에서도 건다 | §6.4 |
| C8 | R4 추출 표에 `GemTags`, `ClientStrings2` 포함, 정규식은 속성별로 묶음 | 읽는 곳이 없는 표는 뽑지 않음. 정규식 안 순서는 이름순 | §2.2, §12 |
| C9 | Phase 0에서 캡처 4방식 비교와 Wiki 받기까지 확인 | Phase 0은 구조를 바꾸는 시험(P0-1, P0-2, P0-4, P0-6)만. 캡처 비교(P0-3)는 Phase 2 시작, Wiki 받기(P0-5)는 Phase 4 시작 | §11, Detailed Implementation Plan 진행 순서 |
| C10 | 성공 기준 1 오프라인 판정은 사용자 로그 세 개를 재생해 "표시 단계 ≠ 현재 지역" 횟수를 막당 1회 이하로 | 가이드에서 만든 경로를 재생해 어긋남 0회. 예전 로그는 판정에 쓰지 않는다. 가이드와 다르게 가는 것은 문제로 보지 않는다. 다른 경로로 뒤 단계 지역에 먼저 가서 자동으로 넘어가지 않으면 F4 길게로 맞춘다 | G1, §3.8, §5 |

### 1. 전체 구조

```mermaid
flowchart TB
  subgraph build["데이터 팩 빌드 시점: 유지관리자 PC"]
    NODE["tools/extract (Node 22)<br/>pathofexile-dat, exile-leveling 해석기"]
    DPB["crates/datapack-build (Rust)"]
    NODE -->|"원본 표 JSON, 경로 중간 JSON"| DPB
  end
  subgraph run["실행 시점: 사용자 PC"]
    APP["crates/app<br/>GPUI 화면, 창 배치"]
    PLAT["crates/platform<br/>창 스타일, 훅, 클립보드, SendInput, 캡처, 권한, 게임 찾기"]
    CORE["crates/core<br/>데이터 팩, 가이드, 진행, 로그 해석, 입력 판정, PoB, 트리, 정규식, 화면 비교"]
  end
  PACK[("데이터 팩 폴더")]
  DPB -->|"같은 타입과 검사기"| CORE
  DPB -->|"만듦"| PACK
  APP --> CORE
  APP --> PLAT
  PLAT --> CORE
  CORE -.->|"읽음"| PACK
```

*   **`core`는 `windows`와 `gpui`에 의존하지 않는다.** 게임 없이 하는 시험 7종(R11)은 모두 `core`에서 돌고, Windows가 아니어도 돈다.
*   **`platform`만 `windows` 크레이트를 쓴다.** `app`은 Win32 API를 직접 부르지 않고, `platform`에 HWND 값을 넘긴다.
*   **`app`만 `gpui`를 쓴다.** P0-1의 결과로 GPUI를 채택했다(§11).
*   **`datapack-build`는 `core`의 타입과 검사기를 쓴다.** 데이터 팩 형식의 정의는 `core` 한 곳에만 있다.

**실행 중 스레드**

```mermaid
flowchart LR
  HOOK["훅 스레드<br/>WH_KEYBOARD_LL, WH_MOUSE_LL,<br/>전경 감시(SetWinEventHook),<br/>키별 상태 기계, 마감 타이머, 메시지 루프"]
  UI["UI 스레드(GPUI)<br/>진행 갱신, 다시 그리기,<br/>창 토글·획득함 처리"]
  LOG["로그 스레드<br/>250ms마다 읽기"]
  CAP["캡처 작업자"]
  HOOK -->|"훅 이벤트(용량 1024 채널): 동작(짧게, 길게, 누름, 뗌), 획득함 숫자, 전경 바뀜, 마우스, 입력 기록"| UI
  LOG -->|"지역 생성, 레벨업, 패치 번호"| UI
  UI -->|"입력 모드(원자 변수), 마우스 훅 걸기/떼기(스레드 메시지)"| HOOK
  UI -->|"캡처 요청"| CAP
  CAP -->|"이미지"| UI
```

클립보드 대기·복사와 붙여넣기의 `SendInput` 순서·동기 캡처·상태 파일 쓰기는 UI와 훅 스레드에서 실행하지 않는다. 전용 작업자가 필요한 소유 데이터를 받아 실행하고 결과를 채널로 UI에 보낸다. 작업 중 UI 상태나 GPUI 핸들을 대여하지 않는다. 훅 스레드는 완료를 기다리지 않는다. 단, 짧은 ESC 재생의 `SendInput`은 훅 콜백 밖의 훅 스레드 메시지 루프에서 보낸다(§6.4). pobb.in 받기는 GPUI 비동기 HTTP 요청을 await하고, PoB 코드 해석은 GPUI `background_executor`에서 한다(62번).

### 2. 빌드 파이프라인과 데이터 팩(Q1)

#### 2.1 흐름

```mermaid
flowchart LR
  CDN["국제판 패치 CDN<br/>3.29.3.4"] --> EXT["tools/extract tables"]
  EL["exile-leveling 경로 원문 사본<br/>tools/extract/vendor/exile-leveling/common/data/routes/"] --> EXR["tools/extract routes"]
  EXT -->|"build/raw/(패치)/"| T["datapack-build tables"]
  WIKI["PoE Wiki Cargo"] --> W["datapack-build wiki"]
  GGG["GGG skilltree-export 태그"] --> TR["datapack-build tree"]
  EXR -->|"build/routes/act-N.json"| CV["datapack-build convert-route"]
  CV --> REF["tools/datapack/converted/ (별도 참고 출력)"]
  EUI["Exile-UI v1.66.2 기본 가이드"] -->|"페이지 1:1로 한국어 작성"| REPO["저장소 guide/"]
  T --> P["datapack-build pack"]
  W --> P
  TR --> P
  REPO --> P
  P --> OUT[("데이터 팩 폴더 + zip")]
```

1.  **`tools/extract tables --patch <패치>`**(Node 22 이상, `pathofexile-dat@16.0.1` 고정). 영어와 한국어 표를 `build/raw/<patch>/tables/{English,Korean}/<표>.json`으로 뽑는다. 출력은 행 객체의 JSON 배열이다. 열 이름은 고정 스키마 이름이고 `_index`는 추출 안의 0부터 시작하는 행 번호다. 참조는 대상 표의 행 번호, 여러 참조는 배열로 쓴다. 없는 참조는 `null`, 빈 배열은 `[]`, 큰 정수는 10진 문자열로 쓴다. 함께 `extract-meta.json`(패치, 도구 버전, 스키마 해시, 색인 해시, 받은 시각)을 쓴다.
    *   **스키마 고정.** 스키마는 `tools/extract/schema/schema.min.json`으로 고정한다. `pathofexile-dat@16.0.1`의 `readDatFile`·`readColumn`에 고정 스키마의 열 정의를 적용한다([`research/korean_data_research.md:16-26`](../../research/korean_data_research.md)). CLI 최신 스키마 경로는 쓰지 않는다.
    *   **조용한 영어 대체 막기.** 한국어 결과에 확인용 값 세 개(`화염구`, `아이템 종류`, `라이온아이 초소`)가 없으면 실패로 끝낸다.
    *   **색인 해시.** `https://patch.poecdn.com/<patch>/Bundles2/_.index.bin`의 SHA-256이다. 3.29.3.4 기준 20,826,488바이트이고 가상 경로 1,245,702개를 담는다([`research/vendor_data_alternatives.md:47-49`](../../research/vendor_data_alternatives.md)).

`exile-leveling` 경로는 영어 문장에 `{enter|지역 Id}` 같은 조각을 끼운 텍스트다. 조각은 지역 이동이나 퀘스트 같은 뜻을 담는다. `#section`은 구간을 시작한다. `#ifdef 조건`부터 `#endif`까지는 그 조건이 참일 때만 읽고, `#ifndef`는 조건이 거짓일 때만 읽는다.

2.  **`tools/extract routes`(참고용, 팩 빌드에 불필요).** exile-leveling 해석기(`el:common/src/route-processing/`, TypeScript 7개 파일), 입력 JSON 8개(`el:common/src/data.ts:1-20`), 경로 원문 `common/data/routes/act-1.txt` … `act-10.txt`를 같은 고정 커밋에서 MIT 고지와 함께 `tools/extract/vendor/exile-leveling/`에 둔다. 이 사본과 변환 결과는 배포 가이드의 원본이 아니다(§3.6).
    *   해석기를 조건 조합 16개(`LEAGUE_START`, `LIBRARY` 있음/없음 × 밴딧 넷)마다 돌리고, 원문 줄 번호별로 결과를 모은다. 원본 해석기가 이 정보를 내주지 않아 사본 `index.ts`의 `push`가 단계와 하위 단계에 `sourceLine`(0부터 세는 원문 줄 번호)과 `areaAfter`(그 줄을 해석한 직후의 `state.currentAreaId`)를 기록하도록 수정했다. 변경 내역은 사본의 `NOTICE.md`에 있다.
    *   출력 `build/routes/act-N.json`은 `{ act, commit, lines: [ { line, kind: "step" | "sub", cond, parts, area_after } ] }`다. `cond`는 그 줄에 걸린 맨 위 조건 지시문 하나(`{ symbol, negate }` 또는 `null`), `parts`는 해석기가 낸 조각 목록(글자와 조각 객체) 그대로, `area_after`는 그 줄의 조각을 다 평가한 뒤의 현재 지역 `Id`다.
    *   `parts`는 원문 순서의 배열이다. 글자는 JSON 문자열이다. 조각은 `type`으로 구별한다. `kill`, `arena`, `quest_text`, `generic`은 `value: string`, `area`, `enter`, `logout`은 `areaId: string`, `waypoint_use`는 `srcAreaId`와 `dstAreaId`, `portal_use`는 `dstAreaId`, `quest`는 `questId`와 `rewardOffers: string[]`, `ascend`는 `version: string`, `crafting`은 `crafting_recipes: string[]`, `dir`은 `dirIndex: 0..7`을 가진다. `waypoint`, `waypoint_get`, `portal_set`, `trial`에는 추가 필드가 없다. 모든 지역 ID 필드는 문자열이다. 계약의 출처는 고정 커밋 `el:common/src/types.d.ts`의 `Fragments`와 `el:common/src/route-processing/fragment/index.ts`다. §3.6에서 지원하지 않는 `reward_quest`, `reward_vendor`, `copy`가 나오면 변환을 실패시킨다.
    *   한 줄이 여러 조합에서 평가되면 `parts`와 `area_after`가 모두 같아야 한다. 다르거나, 어떤 조합에서도 평가되지 않는 줄이 있으면 실패로 끝낸다.
3.  **`datapack-build`**(Rust, `core` 사용). 하위 명령은 다음과 같다.
    *   `tables`: 원본 표 조인, 이름 사전, 역색인 검사
    *   `wiki`: Cargo 받기와 맞추기(§2.6)
    *   `assets`(UI 개편): `build/raw/<패치>/icons/`·`fonts/`의 추출물에서 `icons/`의 PNG 18개와 글꼴을 staging에 만든다(66번).
    *   `tree`: GGG 태그 받기(§2.7)
    *   `convert-route`: exile-leveling 중간 JSON을 참고용 `tools/datapack/converted/act-N.toml`로 변환한다. 저장소 `guide/`는 고치지 않는다(§3.6).
    *   `check`: 가이드 검사(실행 파일과 같은 `core` 검사기)
    *   `replay`: 가이드에서 만든 이동 경로를 진행 모델에 재생해 어긋남을 출력(§5, 성공 기준 1). 개발용이라 실행 파일이 아니라 여기에 둔다.
    *   `anonymize-log`: 시험 로그 익명화(§5)
    *   `pack`: 전부 검사한 뒤 데이터 팩 폴더와 zip을 만든다.
    *   `diff <OLD> <NEW>`: 설정 없이 두 팩 폴더의 내용 ID와 추가·삭제·변경 파일을 비교한다(75번).

유지관리자는 경로 변경이 있을 때 Exile-UI 기본 가이드와 맞춰 `guide/`를 직접 갱신한다(§3.6). 팩 빌드는 가이드 변환과 별개다. Node 추출과 Rust 명령은 서로를 자동 실행하지 않는다.

1.  `npm ci --prefix tools/extract` 뒤 같은 패치로 `npm run --prefix tools/extract tables -- --patch <패치>`와 `npm run --prefix tools/extract assets -- --patch <패치>`를 실행한다.
2.  `cargo run -p datapack-build -- --patch <패치> tables` 뒤 같은 패치의 `assets` → `wiki` → `tree`를 실행한다. `wiki`는 `tables`의 staging 자료와 추출한 `NPCs.json`을 읽는다. 지역 배치 그림을 넣으려면 `pack` 전에 `layouts`로 캐시를 준비한다(§3.11).
3.  같은 패치의 `pack`으로 검사·포장한 뒤 배포 폴더를 `check`와 `replay`로 확인한다(§5).

`assets`가 실패하면 staging의 `.assets-incomplete` 표지 때문에 `pack`이 거절한다. 그림 번들을 CDN에서 받을 수 없으면 `assets --from <이전패치>`로 보관한 `build/raw/<이전패치>/icons/`와 `fonts/`를 재사용한다. `pack`은 아이콘·글꼴 추출 패치를 `NOTICE-GGG.txt`에 별도로 적는다.

#### 2.2 추출할 표

브리프 R4의 표 가운데 이 설계가 읽는 것만 뽑는다: `BaseItemTypes`, `SkillGems`, `WorldAreas`, `Quest`, `QuestRewards`, `QuestRewardOffers`, `NPCs`, `NPCTalk`, `Characters`, `Ascendancy`, `ItemClasses`, `ClientStrings`, `MonsterVarieties`. `GemTags`, `ClientStrings2`, `GemEffects`, `GrantedEffects`는 뽑지 않는다. 표시용 젬 색은 `SkillGems.GemColour`에서 읽으며 정규식 순서에는 쓰지 않는다(§12).

아이템 링크용 `game/items.json`에는 `ArmourTypes`와 `Words`도 추출한다. `BaseItemTypes.ItemClassesKey`로 이미 추출하는 `ItemClasses`와 연결한다([아이템 링크 메뉴 설계 §8 확인 결과](2026-11-26-phase6-context-menu.md#확인-결과)).

조사에서 실제로 본 행 수: `BaseItemTypes` 5,461, `SkillGems` 847, `WorldAreas` 1,935, `Quest` 212, `NPCs` 820, `ItemClasses` 103, `ClientStrings` 8,497([`research/korean_data_research.md:179-189`](../../research/korean_data_research.md)), `QuestRewards` 1,356, `QuestRewardOffers` 140, `NPCTalk` 3,994, `Characters` 7, `Ascendancy` 21([`research/gem_reward_tables.md:49-60`](../../research/gem_reward_tables.md)).

**조인 규칙**

*   `QuestRewards.RewardOffer → QuestRewardOffers → Quest`, `QuestRewards.Characters[] → Characters`, `QuestRewards.Reward → BaseItemTypes`. 보상은 `SkillGems.BaseItemTypesKey`에 있는 것만 남긴다.
*   보상 NPC는 그 보상 묶음을 가리키는 `NPCTalk` 행을 **모두** 찾아 `NPCKey`로 푼다. NPC가 여럿일 수 있다([`research/gem_reward_tables.md:76-108`](../../research/gem_reward_tables.md)).
*   행 번호(`_index`)는 같은 추출 안에서만 쓴다. 저장은 `Id`로 한다.
*   이름으로 `Id`를 찾는 곳이 있는 표만 "같은 이름" 규칙을 둔다. 표별 규칙은 §2.3 `names.json` 표에 있다. 지역, 퀘스트, 몬스터는 가이드가 `Id`로 직접 가리키므로 같은 이름이 있어도 검사하지 않는다(3.29 기준 캠페인 지역에 같은 한국어 이름이 35개, 70행 있다. 1막과 6막 마을이 둘 다 "라이온아이 초소"인 식이다).
*   넣은 행의 한국어 이름이 비어 있으면 원본(영어) 이름을 쓰고, 원본 이름으로 채운 행은 `tables` 보고서에 적는다(소유자, 2026-11-23). 한국어 추출 전체가 영어로 바뀌는 것은 확인용 값 세 개의 검사로 막는다.

#### 2.3 데이터 팩 구조

```text
datapack/
  meta.json
  NOTICE-GGG.txt
  NOTICE-exile-leveling.txt
  NOTICE-Exile-UI.txt
  NOTICE-Exile-UI-hints.txt
  NOTICE-Exile-UI-layouts.txt   지역 배치 그림이 있을 때만
  game/
    names.json            표별 { Id: { en, ko, 필요한 열 } }
    quest_rewards.json
    gems.json
    items.json           베이스의 영·한 이름·종류·방어 속성, 고유 아이템의 영·한 이름
    regex_ko.json         선택. 한국어로 검색할 젬 Id 배열
  icons/
    quest.png, quest_item.png, … crafting.png   종류별 게임 그림 PNG 10개
    dir_0.png … dir_7.png      방향 화살표 8개
  hints/
    <이름>.jpg            가이드 그림 힌트
  layouts/
    <지역 ID> <변형>.jpg  지역 배치 그림. 선택(받은 경우에만)
  fonts/
    spoqahansansneo-regular-poe.ttf   게임 한국어 기본 글꼴
  tree/
    index.json            PoB treeVersion → GGG 태그, 파일
    orbits.json           16칸, 40칸 궤도 각도
    3.30.0/data.json      GGG 원본 그대로
    3.29.1/data.json
  vendor/
    vendor_rewards.ko.json
    LICENSE-vendor-data
  guide/
    act-1.toml … act-10.toml
```

릴리스 zip의 이름은 `exile-gpui-data-<리그>-<내용ID>.zip`이고 안의 최상위 폴더는 항상 `datapack/`이다. 기본 설치는 zip을 실행 파일 폴더에 풀어 기존 `datapack/`을 통째로 바꾸는 방식이다. 실행 파일 옆에 둘 수 없으면 `%APPDATA%\Exile-GPUI\`에 푼다. `datapack/` 아래에 버전 폴더를 한 겹 더 두지 않는다.

**`meta.json` 스키마**

```json
{
  "format_version": 3,
  "patch": "3.29.3.4",
  "tool_version": "datapack-build <버전> (<저장소 커밋>)",
  "extractor": "pathofexile-dat@16.0.1",
  "schema_hash": "sha256:<hex>",
  "index_hash": "sha256:<hex>",
  "wiki_fetched_at": "<RFC 3339 시각>",
  "tree_tags": ["3.30.0", "3.29.1"],
  "guide_source": { "exile_leveling": "<커밋>", "repo": "<커밋>" },
  "files": { "game/names.json": "sha256:<hex>", "game/items.json": "sha256:<hex>" }
}
```

*   `files`에는 `meta.json` 자체를 제외한 팩 파일 목록과 SHA-256 해시가 들어간다. 배포 산출물 대조와 `pack` 시험에 쓰며, 프로그램 시작이나 `datapack-build check`에서 해시를 검사하지 않는다. JSON/TOML 읽기 오류는 해시 검사와 별개이고, 서명이 없는 해시는 의도적 변경을 막지 못한다. 가이드 사용자 사본의 원본 변경 알림(§3.7)은 `files`를 쓰지 않고 팩의 가이드 파일 바이트에서 SHA-256을 직접 계산해 `base_hash`와 비교한다.
*   `wiki_fetched_at`은 vendor 자료가 있으면 vendor JSON의 `fetched_at`과 같고 없으면 `null`이다. `files`에는 vendor 두 파일과 `game/regex_ko.json`(있을 때)도 들어간다.
*   `format_version`이 실행 파일이 아는 것보다 새로우면 데이터 팩을 읽지 않고 알린다. 상태 JSON과 같은 규칙이다(§4).
*   **형식 3(아이템 링크 메뉴).** `game/items.json`을 필수로 읽고, 포장할 때 `meta.json`의 `files`에도 목록과 해시를 넣는다. 형식 2도 읽되 아이템 표는 비운다. 형식 2 팩에는 희귀도 값·미확인 라벨도 없어 판정할 수 없는 조건의 메뉴 항목은 숨으므로 아이템 링크 메뉴는 거의 항상 빈다([아이템 링크 메뉴 설계](2026-11-26-phase6-context-menu.md) §7.3). 기존 형식 1 읽기도 유지된다. 가이드 형식은 별개이며 2만 읽는다(§3.1).
*   **형식 2부터의 에셋(UI 개편).** 배포 팩에는 `icons/`의 종류별 PNG 10개와 `dir_0.png`~`dir_7.png`, `fonts/spoqahansansneo-regular-poe.ttf`가 필요하다. 방향 PNG는 빌드 도구가 45도씩 미리 돌린 것이며, 변환 가이드의 방향 글자는 별도로 렌더링한다(§3.6). 처치 그림은 임시다. 에셋은 기본적으로 팩과 같은 패치에서 뽑되, `assets --from <이전패치>`로 이전 추출분을 쓸 수 있다(§2.1).

**`game/names.json` 스키마**

모양은 `{ 표: { Id: { en, ko, 추가 열 } } }`이다. 읽는 곳이 있는 행과 열만 넣는다.

| 표 | 넣을 행 | 추가 열 | 읽는 곳 | 이름으로 찾을 때의 규칙 |
| --- | --- | --- | --- | --- |
| `WorldAreas` | 캠페인 지역(`^[12]_\d+_`)과 `[[extra_area]]`에 지정한 지역 | `act`, `is_town` | 가이드 이름, 마을 규칙(§3.8), `guide_walk`의 막별 마을(§5), omni-key 마을 판정(§7.1) | 이름으로 찾지 않음 |
| `Quest` | 1~10막 퀘스트 | `act` | 가이드 `refs`, 보상 표시 | 이름으로 찾지 않음 |
| `NPCs` | 전체(820행) | 없음 | 가이드 `refs`, 보상 NPC 표시 | 빌드 때 Wiki 영어 이름 맞추기(§2.6)에서만 |
| `BaseItemTypes` | 젬만: `SkillGems`가 가리키고 `Id`에 `Royale`이 없는 것(3.29 기준 693행) | 없음(젬 속성은 `gems.json`) | 젬 이름, PoB 젬 맞추기(영어, §9.1), 클립보드 젬 이름(한국어, §7.4) | 여럿이면 §9.1 순서로 고른다(퀘스트/상인 데이터에 있는 것 → 요구 레벨이 낮은 것 → `Id` 사전순). 3.29 기준 4쌍(위상 질주, 한기의 방어구, 소집, 덩굴 번개). 빌드는 목록만 출력하고 실패하지 않는다 |
| `ItemClasses` | 한국어 이름이 비어 있지 않은 것 | 없음 | 클립보드 "아이템 종류" 줄(§7.4) | 젬 종류의 한국어 이름은 유일해야 하고 아니면 빌드 실패. 나머지 중복("지도", "인큐베이터")은 허용 |
| `Characters` | 전체(7행) | 없음 | 슬롯 이름, 보상 직업 표시, PoB `className` 맞추기(영어) | 영어 이름 유일, 아니면 빌드 실패 |
| `Ascendancy` | 전체(21행) | `character`(`Characters Id`) | 슬롯 이름, PoB `ascendClassName` 맞추기(영어) | 영어 이름 유일, 아니면 빌드 실패 |
| `MonsterVarieties` | 캠페인 지역의 보스 목록이 가리키는 몬스터(3.29 기준 157개, Q19). 가이드가 다른 몬스터를 쓰면 예외 파일에 `Id`를 더한다 | 없음 | 가이드 `refs`의 `monster:` | 빌드 때 경로 변환(§3.6)에서만: 영어 이름이 여럿에 맞으면 그 단계가 속한 페이지 `area`의 보스 목록에 든 것, 그래도 여럿이면 예외 파일 |
| `ClientStrings` | 데이터 팩 형식 2까지: `ItemDisplayStringClass`, `ItemDisplayStringRarity` 두 개. 형식 3(아이템 링크 메뉴)부터: 이 둘에 희귀도 값·미확인·아이템 레벨·이름 템플릿·지도 보상·고유 속성·삿된 고유 라벨을 더한 `tools/datapack/build.toml`의 `client_strings`([아이템 링크 메뉴 설계](2026-11-26-phase6-context-menu.md) §8 ClientStrings) | 없음 | 클립보드 "아이템 종류:", "아이템 희귀도:" 줄(§7.4)과 아이템 링크 메뉴의 아이템 글 해석 | 이름으로 찾지 않음 |

```json
{
  "WorldAreas": { "1_1_town": { "en": "Lioneye's Watch", "ko": "라이온아이 초소", "act": 1, "is_town": true } },
  "BaseItemTypes": { "Metadata/Items/Gems/SkillGemFireball": { "en": "Fireball", "ko": "화염구" } },
  "Ascendancy": { "<Ascendancy Id>": { "en": "Elementalist", "ko": "엘리멘탈리스트", "character": "Metadata/Characters/Int/Int" } },
  "ClientStrings": { "ItemDisplayStringClass": { "en": "Item Class", "ko": "아이템 종류" } }
}
```

*   행 수는 RePoE fork 공개 JSON(국제판 3.29.3.x)으로 센 값이다. 실제 추출에서 달라질 수 있다.
*   은신처는 이름 사전에 넣지 않고 `Id` 규칙으로 판정한다(Q21).

**`game/quest_rewards.json`**

```json
{ "offers": { "<QuestRewardOffers Id>": { "quest": "a1q1", "npcs": ["<NPCs Id>"], "choices": [ { "gem": "<BaseItemTypes Id>", "classes": ["<Characters Id>"] } ] } } }
```

한 보상 묶음의 `choices`는 "이 중 하나를 고른다"는 뜻이다([`research/gem_reward_tables.md:107`](../../research/gem_reward_tables.md)).

**`game/gems.json`**

```json
{ "<BaseItemTypes Id>": { "support": false, "vaal": false, "required_level": 1, "color": "int" } }
```

`support`·`vaal`은 불리언, `required_level`은 요구 레벨이다. `color`는 `SkillGems.GemColour`에서 `"str"`·`"dex"`·`"int"`·`"white"`(1~4 순서)로 변환한다. 로더는 생략된 색을 `"white"`로 읽지만 현재 팩을 포장할 때는 `pack`이 모든 젬에 색을 요구한다.

**`game/items.json`**

*   `bases`: `BaseItemTypes.Id` → `{ en, ko, class, armour, evasion, energy_shield }`. `class`는 `ItemClasses.Id`이고, 세 방어 속성은 `ArmourTypes`의 해당 최솟값이 0보다 크면 각각 참이다.
*   `uniques`: 고유 아이템의 `{ en, ko }` 목록이다. `Words`의 `Wordlist = 6`에서 영어 `Text`와 한국어 `Text2`를 맞춘다.
*   빌더는 같은 한국어 이름이 서로 다른 영어 이름을 가리키면 그 매핑을 넣지 않는다([아이템 링크 메뉴 설계 §7.3](2026-11-26-phase6-context-menu.md#73-데이터-팩-형식-3)).

**`game/regex_ko.json`(선택)**

```json
["<BaseItemTypes Id>"]
```

`tables`가 `tools/datapack/exceptions.toml`의 `[[korean_search_gem]]` Id를 이 파일로 내보낸다. 앱은 저장소의 예외 파일을 읽지 않고 이 파일만 읽는다. 파일이 없으면 빈 집합이며 정규식은 모두 영어 이름이다(옛 팩도 읽힌다). 현재 예외 파일에는 해당 항목이 없어 배열이 비어 있다.

**`vendor/vendor_rewards.ko.json`**

```json
{
  "source": "https://www.poewiki.net/w/api.php",
  "license": "CC BY-NC-SA 3.0",
  "fetched_at": "<RFC 3339 시각>",
  "rewards": [ { "gem": "<BaseItemTypes Id>", "quest": "a1q2", "npc": "<NPCs Id>", "act": 1, "classes": "all" } ],
  "unresolved": [ { "wiki_page": "<문서 제목>", "reason": "<이유>" } ]
}
```

*   `classes`는 `"all"` 또는 `Characters Id` 목록이다. 빈 목록은 쓰지 않는다(R4 주의).
*   실행 중 판정: 퀘스트 보상이나 상인 판매에 그 직업이 있으면 **있음**, 젬은 찾았지만 그 직업이 없으면 **없음**, 둘 다 없거나 `unresolved`에 있으면 **알 수 없음**("획득처 미상")이다.
*   `unresolved[].wiki_page`는 Cargo의 `_pageName` 별칭이다. `items.metadata_id`가 없는 행의 제목 대체 맞춤과 미해결 식별에 쓴다.

#### 2.4 고지

*   **`NOTICE-GGG.txt`**: 게임 데이터, 아이콘·글꼴의 권리·추출 출처와 추출 도구, 패치 번호를 적는다. Phase 5부터 트리 태그와 트리 자료·궤도 각도 출처도 적는다. 재배포 권리 확인(Q11, Q12)은 공개 전에 한다.
*   **가이드 고지**: `pack`은 PoE1 기본 경로의 출처와 Lailloken의 MIT 라이선스를 담은 `guide/NOTICE-Exile-UI.txt`를 팩 루트에 복사한다(§3.6). 앞선 경로 자료의 `NOTICE-exile-leveling.txt`도 유지한다.
*   **`NOTICE-Exile-UI-hints.txt`**: 그림 힌트의 원본 경로와 Lailloken의 MIT 라이선스를 적는다. `pack`이 게임별 그림과 함께 복사한다(§3.9).
*   **`NOTICE-Exile-UI-layouts.txt`**: 지역 배치 그림의 원본 저장소·브랜치와 Lailloken의 MIT 라이선스를 적는다. `tools/datapack/layouts/<게임>/`의 고지를 `pack`이 `layouts/`와 함께 복사한다(§3.11). `check`는 `layouts/`가 있는데 이 고지가 없으면 실패한다.
*   **`vendor/LICENSE-vendor-data`**: `Source`(Wiki API 주소), `Original authors`(Path of Exile Wiki contributors, <https://www.poewiki.net/>; CC BY-NC-SA 3.0 §4(d)의 원저작자 표시, 소유자 결정 2026-12-01), `License`(CC BY-NC-SA 3.0 이름), `Original license`(<https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode> 링크이며 전문 복제는 요구하지 않는다), `Wiki Copyrights`(<https://www.poewiki.net/wiki/Project:Copyrights>), `Fetched at`(받은 시각), `Transformation`(젬 문서를 `BaseItemTypes Id`로, 직업 코드를 `Characters Id`로, NPC 이름을 `NPCs Id`로 바꿈, 예외 파일 적용)을 적는다. 이전 설계가 적은 Wiki 링크 `Path_of_Exile_Wiki:Copyrights`는 실제로 생성·승인한 고지의 `Project:Copyrights`로 정정했다. `pack`은 JSON의 `source`·`license`·`fetched_at`과 고지의 해당 항목이 각각 한 번씩 있고 일치하는지 검사하며 맞지 않으면 포장하지 않는다. 원천 고지와 설계 라이선스가 다르면 임의로 바꾸지 않고 소유자 판정 전 배포를 멈춘다.
*   **화면 출처 표시는 없앴다(UI 개편, 소유자, 2026-11-20)**: 상인 판매 안내 옆 "출처: PoE Wiki (CC BY-NC-SA 3.0)" 표시를 오버레이 크기를 줄이려고 뺐다. 오버레이와 설정 창에는 Wiki 판매 데이터 출처를 보이지 않고, 고지는 데이터 팩의 `vendor/LICENSE-vendor-data`와 README의 `데이터 출처` 절에 둔다. 이 위치가 CC BY-NC-SA 3.0의 출처 표시 요건을 충족하는지는 확인하지 않았다 `[미검증]`.
*   **README**: 상인 판매 파일 때문에 데이터 팩을 포함한 배포판은 비상업이라는 점, 코드를 상업적으로 쓰려면 이 파일을 빼야 한다는 점을 적는다(R4). `데이터 출처` 절에 Wiki 상인 판매 자료(CC BY-NC-SA 3.0, `vendor/LICENSE-vendor-data`)와 게임 그림·글꼴 추출(`NOTICE-GGG.txt`)을 적는다. 데이터 팩 폴더 안의 가이드를 직접 고치면 교체할 때 사라지므로 `exile-gpui guide copy`를 쓰라는 점도 적는다.

#### 2.5 패치 번호 검사

*   로그의 `Web root: https://poe.gdn.gamecdn.net/live/patch/<패치>/` 줄에서 패치 번호를 읽는다. 실제 로그에서 `Web root: https://poe.gdn.gamecdn.net/live/patch/3.29.3.3/` 형식을 확인했다. 세 로그에는 `3.29.3.1.4`처럼 다섯 자리 번호도 있으므로, 점으로 나눈 숫자를 자리 수와 상관없이 읽는다. 이 번호와 국제판 네 자리 번호의 대응은 Q23으로 확인한다. `Backup Web root:` 줄은 읽지 않는다(패턴을 줄 맨 앞에 고정, §5).
*   `meta.patch`는 자료를 만든 패치 번호를 기록한다. 앱은 이 번호와 게임 번호의 앞 두 자리인 리그 버전만 비교한다.
*   **리그 버전(`x.y`)이 다르면** 닫을 수 없는 경고 띠를 보인다: "다른 리그의 데이터 팩입니다. 이름과 가이드가 틀릴 수 있습니다."
*   **리그가 같으면** 핫픽스 번호가 달라도 경고나 알림을 표시하지 않는다(소유자 결정, 2026-11-30).

#### 2.6 Wiki Cargo

*   **주소와 질의**: <https://www.poewiki.net/w/api.php>, `action=cargoquery`, `tables=vendor_rewards,items`, `join_on=items._pageName=vendor_rewards._pageName`. 필드는 `vendor_rewards.quest_id`, `vendor_rewards.quest`, `items.metadata_id`, `vendor_rewards.act`, `vendor_rewards.class_ids`, `vendor_rewards.classes`, `vendor_rewards.npc`이고 별칭 `vendor_rewards._pageName=wiki_page`, `vendor_rewards._ID=row_id`를 더한다. exile-leveling과 같은 질의다(`el:seeding/src/seeding/quests.ts:125-146`, `el:seeding/src/wiki.ts:3-28`). 응답의 `row id`·`quest id`·`metadata id`·`class ids` 키를 명시적으로 읽으며 `row id`가 없거나 null이면 응답 실패다. 사전 COUNT 요청은 같은 `tables`와 `join_on`에 `fields=COUNT(*)=n`만 쓴다.
*   **나눠 받기**: COUNT를 한 번 요청한 뒤 `limit=500`, `order_by`를 `vendor_rewards.act`, `vendor_rewards.quest_id`, `vendor_rewards._pageName`, `vendor_rewards._ID` 순서로 고정하고 `offset`을 0, 500, 1000, …으로 늘려 빈 응답이 올 때까지 받는다. 빈 페이지가 끝이다. 수집 행 수가 COUNT와 다르거나 `row_id`가 중복되면 명령이 실패하고 이전 vendor 자료는 그대로 둔다. COUNT를 포함한 모든 요청 사이에 1초 이상 쉬고 자동 재시도와 redirect 추종은 하지 않는다. HTTP 200이어도 HTML이나 API error JSON이면 실패다. 행 수는 고정값이 아니다. 브리프의 1306행은 과거 기준이며 2026-11-17 실측 COUNT는 1308이다([Phase 0 결과](../phase0-results.md#p0-5-wiki-받기)).
*   **젬 맞추기**: `items.metadata_id`로 바로 `BaseItemTypes Id`를 얻는다. 브리프는 문서 제목으로 맞춘다고 적었지만, `items` 조인을 쓰면 제목 동음이의 문제를 피할 수 있다. 조인 결과나 `metadata_id`가 없을 때만 제목(`wiki_page`)으로 맞추고, 맞추지 못한 식별자는 `wiki_page`로 `unresolved`에 남긴다.
*   **직업**: `class_ids`의 속성 코드를 고정 표로 직업에 대응시킨다(`Str`=Marauder, `Dex`=Ranger, `Int`=Witch, `StrDex`=Duelist, `StrInt`=Templar, `DexInt`=Shadow, `StrDexInt`=Scion). 비어 있으면 `"all"`이다(R4). `classes`의 영어 이름과 결과가 다르면 `unresolved`로 보낸다. Cargo가 `class_ids`와 `classes`를 함께 null로 줄 수 있어(2026-11-17 첫 페이지 500행 중 185행) null은 빈 목록으로 읽는다. 한쪽만 제한 목록을 주면 위 집합 대조가 모순을 `unresolved`로 남긴다. `quest_id`·`npc`·`act`가 null인 행은 사유와 함께 `unresolved`로 보존한다.
*   **NPC**: 영어 이름을 `NPCs` 영어 이름으로 `Id`에 맞춘다. 후보가 하나이거나 `npc_alias`가 있으면 그것을 쓴다. 이름이 여럿에 맞으면(소유자 승인 2026-11-18) 후보 가운데 `NpcId`의 `/ActN/` 막이 행의 `act`와 같고 **원시** `NPCs` 표의 `ShopSet`이 null이 아닌 것으로 좁혀 정확히 하나일 때만 채택한다. 0개나 여럿이면 각각 사유와 함께 `unresolved`로 보내며 첫 후보나 사전순으로 고르지 않는다. 이전의 퀘스트 보상 NPC(`quest_rewards.json`의 `npcs`)와의 교차 규칙은 폐기했다. `ShopSet`은 `names.json`에 없으므로 `wiki`는 `build/raw/<패치>/tables/English/NPCs.json`의 `Id`·`ShopSet`을 읽고, 파일이나 열이 없으면 네트워크 수집 전에 실패한다. 데이터 팩 형식은 바뀌지 않는다.
*   **예외 파일**: 저장소 `tools/datapack/exceptions.toml`. exile-leveling의 퀘스트 분할(`a1q2`의 보조 젬은 `a1q2b`, `a1q4`의 Steelskin, Frostblink, Dash는 `a1q4b`, 오래된 `a2q9`는 건너뜀, `el:seeding/src/seeding/quests.ts:5-24`)과, 사람이 확인한 항목을 둔다.
*   **P0-5 판정과 보고**: `report.json`은 서버 COUNT, 수집 행 수, `_ID` 중복 수, 요청 수, 고유 Wiki 젬 수(분모), 맞춘 고유 게임 젬 수(분자), 건너뛴 기존 규칙을 담는다. 통과는 COUNT 일치, `_ID` 중복 0, 분모가 0이 아니고 분자×100 ≥ 분모×95, 미해결 보고서 생성이다. 2026-11-17 3차 실행 실측은 COUNT 1308, 고유 젬 457/458, 미해결 2행(`Metadata/Items/Gems/SkillGemArcaneLink`)이다. 이 2행은 소유자 결정(2026-11-18)으로 임의 매핑이나 예외 파일 변경 없이 미해결로 유지하며 unresolved 0을 주장하지 않는다. 산출물은 `<build-dir>/pack-staging/<patch>/vendor/`와 `<build-dir>/wiki/<patch>/report.json`이고, 전체 수집·변환을 마친 뒤에만 vendor 디렉터리를 교체한다.

#### 2.7 트리 데이터

*   데이터 팩에는 **최신 리그 버전(`x.y`)부터 `build.toml`의 `tree_leagues`개(현재 2)** 리그마다 가장 새 태그 하나씩 넣는다. `tree` 명령이 GGG 태그 목록 <https://api.github.com/repos/grindinggear/skilltree-export/tags>에서 빌드 패치의 리그 이하만 골라(게임보다 새 리그의 미리보기 트리는 넣지 않는다), 리그마다 가장 새 태그(`x.y.z` 뒤 소문자 접미사 허용, `-rc` 같은 태그 제외)를 쓴다. GGG 태그별로 `data.json`만 넣는다. `tree/index.json`의 `file`은 `tree/` 기준 상대 경로다(예: `3.30.0/data.json`). `pack`은 트리 태그를 다시 고르지 않고 staging의 `tree/index.json`을 기준으로 `meta.tree_tags`와 고지를 채운다(패치 번호를 생략하거나 `latest`로 지정하면 최신 번호 조회에만 네트워크를 쓴다). `tree_leagues`와 `tree_legacy_leagues`가 요청한 수만큼 리그를 고를 수 없으면 `tree`는 실패하며, `pack`도 인덱스와 비교 자료의 리그 수가 각각 설정과 정확히 맞아야 포장한다.
*   **`tree/orbits.json`**: 16칸 궤도 각도는 GGG README에서 가져온다(`0,30,45,60,90,120,135,150,180,210,225,240,270,300,315,330`, 태그 3.29.1 README). 40칸 궤도 각도는 README에 없으므로, Path of Building(MIT)의 값을 출처와 함께 적는다(`0`부터 `350`까지 10도 간격, 그리고 `45, 135, 225, 315`, PoB `src/Classes/PassiveTree.lua:1040-1061`, 커밋 `3dbca44`). 원본은 각도 표를 코드에 박아 두었다(`modules/leveling tracker.ahk:2756-2757`). 궤도 반지름은 원본처럼 `data.json`에서 읽는다(원본 `:2983`의 `constants.orbitradii`).
*   `orbits.json`은 `{"16": [각도 16개], "40": [각도 40개]}`다. 배열 색인은 0부터 시작하고 값의 단위는 도다. 16개 배열은 위 목록 그대로다. 40개 배열은 0부터 350까지 10도 간격인 36개 값에 45, 135, 225, 315를 넣어 오름차순으로 정렬한 것이다. 각도 배열 길이가 키의 칸 수와 다르면 읽기 오류다.
*   **`tree/changes.json`(선택, 2026-11-30 소유자 결정)**: 같은 고르기에서 팩에 넣는 리그 다음으로 오래된 리그 `tree_legacy_leagues`개(현재 3)의 가장 새 태그를, 팩의 가장 높은 리그 버전(`target`)과 비교해 바뀐 노드 번호를 담는다. `pack`은 이 파일에 기록된 태그를 `NOTICE-GGG.txt`에 적는다. 모양은 `{"target": "3_30", "versions": {"3_28": {"tag": "3.28.0", "changed": [노드 번호…]}}}`다. 두 버전에 모두 있는 노드 중 위치(그룹 좌표·`orbit`·`orbitIndex`), 연결(`out`∪`in`), 효과(`name`·`stats`·종류·`ascendancyName`·`masteryEffects` 등)가 하나라도 다르면 바뀐 노드다. `target`에 없는 노드는 넣지 않는다. 빌드 도구는 지난 태그의 `data.json`을 비교에만 쓰고 팩에 넣지 않는다. `target`이 `tree/index.json`에 없거나 `versions`의 버전이 인덱스에도 있으면 읽기 오류다. 같은 리그 버전 안의 태그 차이는 비교하지 않는다(§9.2).

### 3. 가이드(Q3)

#### 3.1 파일과 스키마

*   막마다 TOML 파일 하나(`act-N.toml`)를 둔다. 파일 맨 위 `[meta]`에는 `format_version`, `act`, `datapack_min`(가이드가 요구하는 최소 데이터 팩의 리그 버전 `x.y`)을 적는다.
*   가이드 형식은 `GUIDE_FORMAT = 3`이다. `text`와 `sub`에서만 아이콘을 지정하며 단계 `icons` 필드는 없다. 형식 2 이하는 `더 이상 지원하지 않습니다` 오류로 거부한다. 사용자 사본이라면 `guide reset <막|all>`로 백업하고 데이터 팩의 기본 가이드로 돌아간다(§3.7).
*   구간은 `[[section]]`, 페이지는 `[[section.page]]`, 단계는 `[[section.page.step]]`이다. 페이지의 `area`(`WorldAreas Id`)는 그 지역에 들어가면 이 페이지가 나온다는 뜻이다. 다음 지역으로 가는 줄(`➞ 다음 지역`)은 떠나는 지역의 페이지에 둔다. 단계의 `target_area`와 `passing`은 없다. 파일 순서가 곧 가이드 순서다. 제품 가이드 원본은 §3.6, 진행 판정과 페이지 묶음은 §3.8을 따른다.
*   알 수 없는 필드는 오류다.
*   빌드 도구와 앱은 데이터 팩의 `meta.patch`에서 `x.y`를 읽어 `datapack_min`과 비교한다. 낮으면 요구 버전과 현재 버전을 가이드 검사 오류로 알린다. 시작 때는 GUI 시작을 중단하고, 실행 중 다시 읽기에서는 이전 정상 가이드를 유지한다(§3.7).

| 필드 | 형식 | 뜻 |
| --- | --- | --- |
| `id` | 문자열, 전체에서 유일 | 고정 단계 `Id`(예: `a1.hillock.kill`). 한 번 정하면 다시 매기지 않는다. |
| `when` | 표, 생략한 축은 "전부" | `bandit = ["none", "alira", "kraityn", "oak"]` 중 일부, `league_start = true/false`, `library = true/false`, `optionals = true/false`. 적은 조건을 모두 만족해야 보인다. |
| `text` | 한국어 문장, 자리표시·글 속 아이콘 포함 | 사람이 직접 쓰는 안내. 이름은 `refs`의 데이터 팩 이름을 쓴다. |
| `refs` | 표: 자리표시 이름 → 종류가 붙은 `Id` | `"area:1_1_3"`, `"quest:a1q1"`, `"npc:<Id>"`, `"gem:<Id>"`, `"monster:<Id>"` |
| `sub` | 한국어 문장 배열 | 작은 글씨로 들여 쓰는 하위 힌트. 같은 `refs`, 조사와 글 속 아이콘 문법을 쓴다. |
| `hint` | 문자열, 생략 가능 | 확장자를 뺀 그림 이름. 같은 단계의 `text`나 `sub`에 `{@hint:글}`이 필요하다(§3.9). |
| `optional` | 불리언 | 선택 단계 |
| `recommended_level` | 정수 | 권장 레벨 |
| `quest` | `Quest Id` | 퀘스트 단계 |
| `reward_offers` | `QuestRewardOffers Id` 배열 | PoB 조건(§3.5)에 쓰는 보상 묶음. 한 퀘스트에 묶음이 여럿일 수 있다(예: `a1q2`와 분할된 `a1q2b`) |
| `source` | `{ repo, commit, file, line }` | 가이드 기본 출처와 다른 단계의 출처를 따로 기록할 때 쓴다(§3.6). |

**예(스키마 설명용)**

```toml
[meta]
format_version = 3
act = 1
datapack_min = "3.29"

[[section]]
id = "a1.strand"

  [[section.page]]
  area = "1_1_1"                   # (한국어 이름) / The Twilight Strand

    [[section.page.step]]
    id = "a1.hillock.kill"
    text = "{@kill}{boss:을} 처치"
    refs = { boss = "monster:<Hillock 몬스터 Id>" }

  [[section.page]]
  area = "1_1_2"                   # 해안 지대 / The Coast (갯벌로 가는 일은 해안 지대에서 한다)

    [[section.page.step]]
    id = "a1.mudflats.enter"
    when = { league_start = true }
    text = "{@waypoint}거점 ➞ {area}"
    refs = { area = "area:1_1_3" }
```

#### 3.2 조건과 조합 검사

*   단계는 `when`의 모든 축이 현재 조건 값을 포함할 때 보인다. 조건은 슬롯마다 있다(§4).
*   PoE1의 3막 도서관 안내는 Exile-UI 원본처럼 `league_start = true`와 `library = true`가 모두 맞아야 보인다. 후속 캐릭터에서는 `도서관`을 켜도 보이지 않는다(§3.6).
*   `optionals`는 선택 항목을 보여 줄지 정하는 슬롯별 조건이다(기본 `false`). 선택 항목은 `when = { optionals = true }`로 표시하며 리그 조건을 함께 적으면 AND로 판정한다. 가이드가 이 조건을 쓸 때만 캐릭터 설정에 체크박스를 둔다. 별도의 단계 필드 `optional`과는 다르다.
*   검사기는 게임에 적용되는 조건 조합별로 보이는 단계 목록을 만든다. 밴딧 4 × 리그 시작 2 × 도서관 2가 PoE1의 기본 조합이며, PoE1 기본 가이드처럼 `optionals`를 쓰는 가이드는 이 축의 두 값도 조합한다. 위반하면 파일과 줄 번호와 함께 오류를 낸다. `toml` 크레이트가 위치 정보를 준다.
    1.  구간마다 페이지가 하나 이상 있고 보이는 단계가 하나 이상 있다(페이지 없는 구간·빈 구간 없음).
    2.  페이지마다 단계가 하나 이상 있고, `area`가 데이터 팩에 있다.
    3.  단계 `Id`는 전체에서 유일하다.
    4.  `refs`의 `Id`가 데이터 팩에 있고 종류가 맞다. 자리표시마다 `refs` 항목이 있다.
    5.  가이드 파일의 한 페이지(`[[section.page]]`)에서 조합마다 보이는 줄(단계 줄 + 하위 줄)이 최대 **8줄**이다(`MAX_PAGE_GUIDE_LINES`). 조건으로 숨은 단계는 세지 않으므로 조합마다 따로 센다. 심각도는 쓰는 곳에 따라 다르다. 데이터 팩 빌드(`datapack-build check`·`pack`)는 오류이고, 앱 시작·다시 읽기(사용자 사본, `guide_dir`)는 경고라서 지금까지 열리던 가이드를 거부하지 않으며 넘는 페이지는 창이 더 커져서 보인다.
    6.  그림 힌트의 `hint`와 `{@hint:글}`은 같은 단계에서 짝이 맞아야 한다. 이름이 파일 이름으로 유효하고 팩에 `hints/<이름>.jpg`가 있어야 한다.
*   알 수 없는 `Id`에는 비슷한 후보를 붙인다. 후보는 `Id`와 한국어/영어 이름의 편집 거리로 고른다.
*   PoB 조건(§3.5)은 16조합 검사에 넣지 않는다. PoB 픽스처 시험(성공 기준 7, 8)에서 따로 검사한다.

#### 3.3 자리표시와 조사 문법

*   `{이름}` 또는 `{이름:조사}`이고, `이름`은 `refs`에 있어야 한다. `{{`, `}}`는 중괄호 글자 자체다.
*   `text`와 `sub`의 모든 아이콘은 관련 문구 바로 앞에 `{@이름}`으로 넣는다. 이름은 `quest_item`, `quest`, `kill`, `area_move`, `waypoint`, `portal`, `town`, `logout`, `trial`, `crafting`, `buy`, `dir_0`~`dir_7`(45도 단위, 0=위, 시계 방향)이다. `logout`은 `town`과 같은 그림을 쓴다. `refs`나 조사는 쓰지 않으며 알 수 없는 이름이나 조사가 붙은 토큰은 오류다. 예: `{@kill}{monster:을} 처치, {@quest_item}약품 상자 획득`.
*   `{@hint:글}`은 아이콘이 아니라 그림 힌트의 단서 문구를 청록색으로 강조하는 표기다. 예: `sub = ["{@hint:물줄기 따라} 둥지 3"]`, `hint = "follow_streams"`.
*   조사는 받침 있는 쪽 형태로 쓴다. `을`(을/를), `이`(이/가), `은`(은/는), `과`(과/와), `으로`(으로/로), `아`(아/야). 받침 없는 쪽 형태(`를` 등)로 써도 같은 쌍으로 읽는다.
*   고르는 규칙은 다음과 같다. 기준은 이름 사전 한국어 이름의 마지막 글자이며, 끝의 닫는 괄호(`)`, `]`, `}`), 따옴표(`'`, `"`, `’`, `”`), 마침표(`.`) 문자만 반복해 건너뛴다. 괄호 안 글자는 지우지 않는다.
    *   한글과 숫자는 한국어로 읽은 소리의 받침을 따른다. `으로/로`는 ㄹ 받침도 `로`를 쓴다. 계산식과 숫자 표는 21번 `particle.rs`에 둔다.
    *   **그 밖**(라틴 문자 등): `을(를)`, `이(가)`, `은(는)`, `과(와)`, `으로(로)`, `아(야)` 중 해당 쌍을 쓴다. 검사할 글자가 남지 않아도 같다.
*   조사는 문장 언어가 아니라 `{이름:조사}` 표기에만 적용한다. `{이름}`은 조사 없이 이름만 넣는다. 영어 문장도 별도 상태 표시 없이 그대로 보인다.

#### 3.4 번역 층 삭제(소유자, 2026-11-17)

가이드 문장은 `guide/act-N.toml`에 한국어로 직접 쓴다. 번역 파일, `source_hash`, "미번역"·"갱신 필요" 표시, `translations status`는 만들지 않는다. 과거 설계의 번역 키·검사·`[templates]`는 삭제했다. 기각한 대안은 대안 H에 기록한다.

#### 3.5 PoB 조건

가이드 파일은 바꾸지 않고 실행 중에만 PoB 조건을 적용한다.

*   **젬 획득처 고르기.** `plan(slot, pob, pack)`이 아래 규칙을 적용한 획득 계획 대상 젬마다 그 직업에 대해 퀘스트 보상과 상인 판매 후보를 모은다. 후보는 막 → 퀘스트 보상 우선 → offer·NPC·`GemId` 사전순으로 정렬하고 기본값은 가장 이른 막이다(같은 막이면 퀘스트 보상). **한 퀘스트 보상 offer에서는 젬 하나만 받는다.** 같은 offer를 원하는 젬이 겹치면 `GemId` 사전순으로 앞선 젬에 배정하고 나머지는 다음 합법 후보(판매 포함)로 보낸다. 사용자는 젬마다 막을 고르거나 Skip할 수 있다. 고른 막은 그 막 안에서만 배정하며 실패해도 다른 막으로 자동 변경하지 않고 `획득처 미상`을 보인다. 원본 동작을 참고했다([`research/repo_exile_ui_harvest.md:150`](../../research/repo_exile_ui_harvest.md)).
*   대상은 슬롯에서 선택한 스킬 세트(`skill_set_selection[i]`, 파일 등장 순서)의 `enabled = true`인 묶음에 든 젬 가운데 **개별 젬의 `enabled`도 true인 것**이다(`enabled` 속성이 없으면 true, 빈 묶음은 정상 빈 목록). `acquired`에 있거나 Skip한 젬은 계획에는 남지만 보상·구매 안내와 상인 정규식 대상에서 뺀다. 같은 `GemId`가 여러 묶음에 있으면 한 번만 센다. 획득함 체크를 풀면 다시 계산해 표시한다. 가용성은 직업 후보가 없으면 `No`(해당 직업 획득 불가), 양쪽 원천에 자료가 없거나 대응하는 `unresolved`가 있으면 `Unknown`(획득처 미상)이며 관계없는 미해결 행이 다른 젬을 모두 `Unknown`으로 만들지 않는다. 모르는 `nameSpec`은 PoB 경고이고 `nameSpec`이 이름을 정하며 XML `gemId`로 이름을 조립하거나 덮어쓰지 않는다.
*   **획득 계획에서 제외.** 위 대상 중 PoB 빌드 직업(`pob.class`)의 시작 젬 2개와 직업에 관계없이 `Empower Support`·`Enhance Support`·`Enlighten Support`는 후보를 모으기 전에 뺀다. 빠진 젬은 보상 offer를 차지하지 않아 다른 젬이 그 offer를 받을 수 있고, 보상 표시·막별 구매 안내·구매 정규식·획득함 팝업·설정 창 `가이드`의 젬 목록에 나오지 않는다. 항상 적용하며 끄는 설정은 없다. 슬롯에 이미 저장된 해당 젬의 선택·획득함 기록은 지우지 않고 무시한다(저장 형식 변경 없음).
    *   직업별 제외 목록은 Witch: `Fireball`·`Arcane Surge`, Shadow: `Viper Strike`·`Chance to Poison`, Ranger: `Burning Arrow`·`Momentum`, Duelist: `Double Strike`·`Chance to Bleed`, Marauder: `Heavy Strike`·`Ruthless`, Templar: `Holy Strike`·`Hallow`, Scion: `Spectral Throw`·`Prismatic Burst`다. Exile-UI `modules/leveling tracker.ahk:13-14`, `:2624-2625`와 같은 목록이다. 실제 각 직업의 시작 젬인지는 게임에서 확인하지 않았다 [미검증].
    *   `crates/core/src/acquire.rs`의 `STARTER_GEMS`·`EXCLUDED_SUPPORT_GEMS`에 `GemId` 기준으로 둔다(D21의 소유자 승인 예외, 2026-11-25). 데이터 팩 형식은 그대로다. 제외 규칙의 실제 게임 화면은 [미검증]이다.
*   **보상 단계.** `reward_offers`가 있는 단계에는 보상 젬을 그 단계 줄 끝에 ` → <젬 이름>`(젬 색)으로 붙인다. 한 단계에 보상 줄이 둘 이상이면 ` → 젬1, 젬2`로 잇는다(UI 개편. Phase 4에는 "보상 선택: {젬}" 하위 줄이었다). 그 묶음들에서 받을 것도 살 것도 없으면, `optional` 단계는 숨기고 나머지는 "건너뜀" 표시를 붙인다. 보상과 무관한 일반 단계는 숨기지 않는다.
*   **구매 안내.** 구매 대상이 있는 막에 `[구매 아이콘] 젬 구매 [키캡] 길게` 한 줄을 보인다. 키캡은 `[hotkeys] omni`의 실제 키 이름이다. `purchase_marker`는 그 막의 첫 보이는 anchor 뒤에 놓는다. 후보 퀘스트의 첫 보상 offer를 쓰거나, 보상 offer가 없으면 같은 `quest`를 쓴다. anchor가 없으면 그 막의 첫 마을 페이지 끝, 그것도 없으면 첫 페이지 끝이다. 안내에 단계 `Id`를 주지 않고 진행에 세지 않는다. UI 개편에서 젬별 구매 하위 줄과 오버레이의 Wiki 출처 표시를 없앴다(§2.4, §12). 게임 안 판정은 [미검증]이다.
*   PoB를 가져오면 그 슬롯의 진행을 초기화한다. 원본 동작(`:1505`)과 같다.
*   저장하는 것은 받은 raw·조건·선택·획득함·진행뿐이다. `Pob`와 `BuildPlan`은 실행 중에만 있고 JSON에 쓰지 않는다. 저장 raw를 다시 해석해도 네트워크를 쓰지 않으며 실패하면 raw·조건·진행은 그대로 두고 PoB 의존 안내만 끈다.
*   **구매 대상과 이월(UI 개편).** 대상은 건너뛰기·획득함이 아닌 구매 젬 중 (가) 고른 막이 표시 중인 막인 젬과 (나) 고른 막이 표시 중인 막보다 앞인 **이월 젬**이다. 이월 젬은 표시 중인 막에 그 젬을 파는 상인 후보(`Candidate { source: Vendor, act: 표시 막 }`)가 있을 때만 넣는다. 팔지 않는 젬을 넣으면 사지 못한 젬이 산 것으로 기록되기 때문이다(`BuildPlan::vendor_targets(act)`). "못 산 젬"은 따로 저장하지 않는다. 획득함에 없는 것이 곧 못 산 것이다. **퀘스트 보상 자동 획득함**: 보상 줄(`→ 젬`)이 붙은 페이지를 **앞으로** 지나면(F4 짧게·길게, 지역 진입에 따른 자동 진행) 그 보상 젬을 획득함에 기록한다. 보상을 받지 않고 지나가는 경우는 고려하지 않으며 F3는 기록을 지우지 않는다.

#### 3.6 변환과 다시 돌리기

**PoE1 제품 가이드.** `guide/act-1.toml`부터 `act-10.toml`까지는 Exile-UI v1.66.2의 `data/english/[leveltracker] default guide.json`(MIT)을 페이지 1:1로 옮긴다. 1~10막 페이지 수는 24·39·31·19·14·22·23·24·17·17이다. 각 막의 마지막 쪽에서 다음 막 첫 지역으로 들어가는 안내까지 원본 막 경계를 따른다. 10막 끝은 에필로그로 이어진다. 원본에 없던 exile-leveling 전용 단계는 싣지 않는다.

*   원본의 `optional:`·`leaguestart:`·`twinkrun:`과 도적 분기는 `when`으로 옮긴다. 무조건 보이는 본문 아래 조건부 힌트가 붙은 경우, 같은 본문을 상보적인 조건의 두 단계로 나누어 한 번만 표시한다. 3막 도서관은 리그 시작이면서 도서관을 켰을 때만 보인다. 후속 캐릭터의 은신처 젬 구매 단계는 `when`에서 PoB 여부를 검사할 수 없어 문구에 `PoB를 불러왔다면`이라고 쓴다.
*   젬 보상 단계는 `quest`·`reward_offers`와 기존 `Id`를 유지해 원본 페이지로 옮긴다. 다른 막으로 옮긴 단계는 새 `Id`를 준다. 없어진 옛 `Id`로 저장된 진행은 저장된 막의 첫 보이는 단계로 재배치한다(§3.8).
*   갱신할 때는 Exile-UI의 원본 페이지·막 경계·조건과 `guide/`의 한국어 문장·보상 연결을 대조한다. 출처 고지는 §2.4, 게임 점검은 [게임 안 점검표 「가이드 페이지 진행」](../ingame-checklist.md#가이드-페이지-진행)을 따른다. 이 갱신의 빌드·게임 점검은 [미검증]이다.

**exile-leveling 참고용 변환.** 아래는 별도 변환기의 출력 규칙이다. `convert-route`와 `tools/datapack/converted/`는 배포 가이드의 직접 원본이 아니며 앱과 데이터 팩은 그 출력을 읽지 않는다.

*   **입력.** `build/routes/act-N.json`(§2.1의 2). 고정 커밋 기준 원문은 막마다 `#section` 하나, 단계 줄 540개, `#sub` 하위 줄 168개, 조각 749개다.
*   **줄과 구간.** 막의 `#section`은 `[[section]]` 하나가 되고 `id`는 `a<막>`이다. 일반 줄은 단계, `#sub` 줄은 바로 앞 단계의 `sub` 항목이 된다.
*   **페이지 `area`.** 그 단계 줄을 평가하기 **전**의 현재 지역, 곧 그 일을 하는 지역이다. 같은 지역이 이어지는 단계는 `[[section.page]]` 하나로 묶인다. 그래서 `➞ {enter|1_1_town}` 같은 이동 줄은 떠나는 지역에 붙어 그 지역의 일과 한 페이지(§3.8)가 된다. 원본 Exile-UI도 "할 일 + 다음 지역 들어가기"를 한 페이지로 묶고 그 지역에 들어가면 다음 페이지로 넘긴다(`modules/client log.ahk:450-451`). 현재 지역을 바꾸는 조각은 exile-leveling 해석기와 같이 `enter`, 목적지가 있는 `waypoint`, `logout`, `portal|use`, `ascend`뿐이며, 각 줄의 `area_after`가 다음 줄의 현재 지역이 된다. 하위 줄도 다음 줄의 현재 지역에는 영향을 주지만 자기 단계의 지역은 정하지 않는다. 막의 첫 줄은 앞 막 마지막 줄의 `area_after`를 쓰고(2~10막은 첫 줄이 이동 줄이다), 1막처럼 앞 막이 없으면 그 줄의 `area_after`를 쓴다. 페이지는 막 경계를 넘지 않는다.
*   **조각 대응표.** 같은 종류가 한 줄에 여러 번 나오면 자리표시 이름에 `2`, `3`을 붙인다(`{area}`, `{area2}`).

| 조각 | `text` 또는 `sub`에 쓰는 것 | 다른 필드 |
| --- | --- | --- |
| `{enter\|ID}`, `{area\|ID}` | `{area}` | `refs.area = "area:ID"` |
| `waypoint_use` (`{waypoint\|ID}`) | `{@waypoint}Waypoint ➞ {area}` | `refs` |
| `waypoint`, `waypoint_get` | `{@waypoint}Waypoint` | 없음 |
| `logout` | `{@logout}Logout ➞ {area}`(그때의 마을) | `refs` |
| `portal_set` (`{portal\|set}`) | `{@portal}Portal` | 없음 |
| `portal_use` (`{portal\|use}`) | `{@portal}Portal ➞ {area}`(목적지) | `refs` |
| `kill` (`{kill\|이름}`) | `{@kill}{monster}`. 이름을 못 찾으면 `{@kill}` 뒤에 영어 원문을 그대로 쓰고 경고를 출력한다 | 이름을 찾으면 `refs.monster = "monster:Id"`(§2.3 `MonsterVarieties`) |
| `quest` (`{quest\|Q}`, `{quest\|Q\|O…}`) | `{@quest}{quest}` | `quest = "Q"`, `reward_offers = [O…]`. offer를 생략하면 `quest_rewards.json`에 있는 그 퀘스트의 묶음 전부. 모르는 묶음 `Id`면 변환 실패. exile-leveling의 묶음 키는 게임 `QuestRewardOffers.Id`에 같은 분할 예외(§2.6)를 적용한 것이라 이름공간이 같다 `[추정: 구현 때 확인]` |
| `{arena\|이름}`, `{generic\|글}` | 영어 원문 그대로 | 없음. 유지관리자가 참고해 `guide/`에 한국어로 쓴다 |
| `quest_text` (`{quest_text\|글}`) | `{@quest_item}` 뒤에 영어 원문 | 없음 |
| `trial` | `{@trial}Trial of Ascendancy` | 없음 |
| `ascend` (`{ascend\|판}`) | `{@trial}Ascend (판)` | 없음 |
| `crafting` (`{crafting}`, `{crafting\|ID}`) | `{@crafting}Crafting: <레시피 영어 이름, 쉼표로 이음>` | 없음 |
| `dir` (`{dir\|각도}`) | 그 자리에 화살표 글자 `↑ ↗ → ↘ ↓ ↙ ← ↖`(각도/45 순서, 0=위, 시계 방향). 오버레이는 Segoe UI Symbol의 굵은 화살표로 강조색 표시 | 없음. 아이콘으로 바꾸지 않는다 |
| `{reward_quest}`, `{reward_vendor}`, `{copy}` | — | 고정 커밋 원문에 없다. 나오면 변환 실패 |
| 지역 이동(조각을 이어 붙인 줄) | 줄이 `➞ ` 뒤 곧바로 지역 참조로 시작하면 `{@area_move}➞ {area}`. 그 외 위치의 `➞`에는 붙이지 않는다 | 없음 |

*   **일반 글자.** 조각 밖 글자(`➞`, `Find`, `Talk to` 등)는 그대로 `text`에 둔다. `{`, `}`는 `{{`, `}}`로 바꾼다. 줄의 `#` 뒤 주석은 버린다.
*   **조건 대응.** `LEAGUE_START` → `league_start`, `LIBRARY` → `library`, `BANDIT_KILL/ALIRA/KRAITYN/OAK` → `bandit`의 `none/alira/kraityn/oak`. 부정 지시문(`#ifndef`)은 나머지 값으로 바꾼다. 조건 중첩이 나오면 변환 실패로 끝낸다. exile-leveling은 맨 위 조건만 보고 우리 `when`은 모든 축의 "그리고"라서 뜻이 달라지기 때문이다. 고정 커밋 원문의 중첩 깊이는 최대 1이라 지금은 해당 없다.
*   **`Id`.** 변환 결과의 단계 `Id`는 `a<막>.<페이지 area>.<해시 6자리>`다. 해시는 `{text, sub, refs, when}`의 정규 JSON 바이트에 SHA-256을 낸 앞 6자리(소문자 16진)다. 변환기가 문장에 삽입한 글 속 아이콘 토큰은 `text`와 `sub` 모두 해시에 넣지 않는다. 문자열은 NFC로 바꾸고 `text`와 각 `sub` 문장의 앞뒤 공백만 없앤다. 내부 공백과 `sub` 배열 순서는 유지한다. 없는 `sub`와 `refs`는 각각 `[]`, `{}`로 쓴다. `when`에는 `bandit`, `league_start`, `library`를 모두 쓰고 생략한 축은 `null`로 쓴다. `bandit` 배열은 `none`, `alira`, `kraityn`, `oak` 순으로 정렬한다. 모든 객체 키는 사전순으로 쓰고, 공백과 줄바꿈 없는 UTF-8 JSON을 해시 입력으로 쓴다. 원문에 줄이 끼어도 다른 단계의 `Id`가 밀리지 않아 diff가 실제 변경만 보인다. 같은 막에서 내용이 똑같은 단계가 또 나오면 순서대로 `.2`, `.3`을 붙인다. `guide/`에 옮긴 뒤의 `Id`는 바꾸지 않는다. 손으로 쓰는 단계에는 유지관리자가 겹치지 않는 `Id`를 준다(§3.2 검사 3이 겹침을 잡는다).
*   **다시 돌리기.** 변환기는 `tools/datapack/converted/act-N.toml`만 새로 쓰며 저장소 `guide/`는 고치지 않는다. 제품 가이드를 갱신할 때 이 단계를 실행할 필요는 없다.
*   **결정적 출력.** 같은 입력이면 바이트 단위로 같은 파일이 나온다. 그래야 diff에 실제 변경만 보인다. `Id` 옆에 `# 한국어 / English` 이름 주석을 붙인다.
*   조각을 바꾼 결과는 `parts` 순서대로 구분자 없이 이어 붙인다. 조각 사이의 공백과 기호는 원문 문자열 조각에서 온다.
*   Exile-UI 힌트는 사람이 참고해서 옮겨 적는다. 변환기는 Exile-UI 파일을 읽지 않는다(설계 원칙 2).

#### 3.7 가이드를 읽는 곳과 사용자 사본

`act-1.toml`부터 `act-10.toml`까지 파일마다 아래 순서로 처음 있는 것을 읽는다.

1.  `settings.toml`의 `[paths] guide_dir`가 비어 있지 않으면, **그 폴더만** 읽는다. 유지관리자용이며 사용자 사본과 데이터 팩으로 빠진 막을 보충하지 않는다.
2.  `%APPDATA%\Exile-GPUI\guide\<파일>`(사용자 사본)
3.  데이터 팩의 `guide\<파일>`

*   **`exile-gpui guide copy <막|all>`**: 데이터 팩의 `guide\act-N.toml`을 사용자 `guide\act-N.toml`로 복사한다. 기존 사본은 절대 덮어쓰지 않으며 `이미 사본이 있습니다: <경로>`와 종료 코드 1을 돌려준다. 복사한 원본 바이트의 SHA-256 전체를 `state\guide_copies.json`에 `{ "files": { "act-N.toml": { "base_hash": "...", "pack_patch": "..." } } }` 형태로 기록한다(`format_version = 1`). 앱도 쓰는 상태이므로 §4의 여러 프로세스 쓰기 제한을 따른다.
*   `all`은 1~10막을 차례로 처리하며 일부가 실패해도 나머지는 계속한다. 파일 키는 `act-N.toml`이다. `guide_dir` 설정 시 명령 자체는 실행하지만 `guide_dir가 설정되어 있어 사용자 사본은 읽지 않습니다`를 출력한다.
*   **`exile-gpui guide reset <막|all>`**: 있는 사본을 `guide\backup\act-N.toml.<YYYYMMDDHHMMSS>`(UTC, 초 단위)로 옮기고 해당 상태 항목을 지운다. 같은 시각 이름의 백업이 있으면 아무 파일도 옮기지 않고 실패한다. 사본을 삭제하지 않으며 이후 데이터 팩 파일을 읽는다(`guide_dir` 설정 시는 예외).
*   **원본 변경 알림**: 시작 때와 가이드 다시 읽기 결과 수신 뒤, 사용자 사본이 있고 데이터 팩 파일의 해시가 `base_hash`와 다른 막마다 선택 알림 `N막 기본 가이드 변경됨`을 띄운다. **기본으로**는 `guide reset`처럼 백업하고 `N막을 기본 가이드로 되돌렸습니다`를 알린다. **유지**는 사본과 `pack_patch`를 유지한 채 `base_hash`만 지금 팩의 해시로 바꾸고 알림을 끈다. 병합하지 않으며 `guide_dir`를 쓰면 이 알림은 없다. 버튼의 실제 UI·게임 전경 유지는 소유자가 확인했다([Phase 3 결과](../phase3-results.md)).
*   **다시 읽기**(Phase 3): `notify`로 파일이 아니라 폴더를 하위 폴더 없이 감시한다. `guide_dir`를 쓰면 그 폴더만, 아니면 사용자 `guide\`와 데이터 팩 `guide\`에서 `act-1.toml`~`act-10.toml`만 다룬다. 시작할 때 없는 폴더는 건너뛰고 **재시작 전까지 감시하지 않는다**. 사용자 `guide\`는 `AppDirs::ensure`가 만든다. 만들기·삭제·이름 바꾸기·수정 뒤 300ms 동안 변경이 멎으면 **가이드 전체**의 읽는 곳을 다시 정해 작업 스레드에서 읽고 검사한다. 따라서 사본 생성·제거와 임시 파일의 이름 바꾸기 저장을 처리한다. 성공은 `가이드를 다시 읽었습니다`, 실패는 `가이드를 다시 읽지 못해 이전 내용을 유지합니다`를 알린다. 진단은 `파일:줄: 내용` 최대 5개와 `외 N건`으로 표시하고 전부 로그에 쓴다. 오류가 있으면 이전 정상 가이드를 유지한다.
*   **검색 목록 다시 읽기**: 사용자 폴더의 `search_strings.toml`도 같은 300ms 규칙으로 감시한다. 성공은 `검색 문자열을 다시 읽었습니다`를 알리고 열린 검색 메뉴·진행 중 감지·휠 붙여넣기 상태를 정리한 뒤 다음 omni-key·범용 키에 반영한다. 오류는 `검색 문자열을 다시 읽지 못해 이전 내용을 유지합니다`와 파일·줄 번호를 알린다. `settings.toml`은 감시하지 않고 재시작해야 반영된다(§4).

#### 3.8 진행 모델

슬롯마다 `max`(최대 진행)와 `display`(표시 위치)를 `{ step: 단계 Id, act: 막 }`으로, 그리고 `last_area`를 슬롯 상태에 저장한다. `last_manual_at`(마지막 수동 이동 시각)은 실행 중에만 두고 저장하지 않는다. `V`는 1막부터 10막까지 구간·단계 순서를 이어 붙인 뒤 현재 조건과 PoB 조건으로 거른 목록이다. 보상과 구매 안내는 별도 진행 칸이 아니다(§3.5).

**페이지.** 구간 안의 `[[section.page]]` 하나다. 화면에는 표시 위치가 든 페이지의 보이는 단계를 모두 보이고, 진행과 수동 이동도 페이지 단위로 한다. 저장하는 단계 `Id`는 페이지의 첫 보이는 단계이고, 페이지 중간 `Id`가 들어오면 그 페이지로 본다. 보이는 단계가 없는 페이지는 목록에 나타나지 않는다. 같은 구간에서 조건으로 숨은 페이지를 사이에 두고 붙은 같은 `area`의 페이지는 하나로 합쳐 보고 막 경계에서는 합치지 않는다. PoE1의 작성된 페이지와 막 경계는 원본을 따른다(§3.6).

자동 진행 대기는 수동 이동 뒤 2초 동안 지역 생성 줄로 진행 위치를 옮기지 않는 구간이다.

**지역 생성 줄 `X`를 받으면** (`max`와 `display` 중 뒤쪽 페이지를 현재 페이지 `P`로 본다)

1.  `X`가 `last_area`와 같으면 무시한다(같은 지역 재진입, `copilot:crates/route_engine/src/lib.rs:10-110`).
2.  마지막 수동 이동 뒤 2초가 안 지났으면 `last_area`만 바꾼다(`modules/client log.ahk:450-451`).
3.  **다음 페이지**: `P` 바로 다음 보이는 페이지의 `area`가 `X`이면 두 위치를 그 페이지로 옮긴다(마을 포함).
4.  **마을**: `X`가 마을(`is_town`)이면 `P`의 지역이 이어지는 페이지를 건너뛴 바로 다음 페이지만 보고, 그 `area`가 `X`일 때만 옮긴다.
5.  **우회 지역**: 마을이 아니고 `X`가 `P`가 아는 지역이면 그대로 둔다. 아는 지역은 `P`의 `area`와 `P`의 보이는 단계 `refs`가 `area:`로 가리키는 지역이다. 가이드가 "포탈로 가기", "옆 지역에 다녀오기"처럼 안내한 우회가 표시를 흔들지 않게 한다.
6.  **따라잡기**: 그 밖에는 `P` 다음 페이지부터 `lookahead_steps`(기본 3)개 페이지 안에서 `area == X`인 첫 페이지를 찾아 두 위치를 옮긴다. `P`의 지역이 이어지는 페이지는 개수에 세지 않는다. 찾지 못하면 바꾸지 않는다.

표시는 뒤로 가지 않는다. 이미 지난 지역에 다시 들어가거나 가이드와 다른 지역으로 가도 `display`는 그대로이며, 디버그의 `경로 밖` 표시는 없다. `lookahead_steps`보다 멀리 앞서 간 경우는 따라오지 못하므로 F4 길게(현재 지역의 페이지로 빨리 넘기기)로 맞춘다.

**수동 이동**(성공 기준 2)

*   F4 짧게: `display` 다음 페이지로 옮기고, `max`도 같은 곳으로 옮긴다. F3 짧게: 이전 페이지로, 두 위치 함께. `last_manual_at`을 갱신한다.
*   수동 이동은 `max`와 `display`를 같은 페이지로 함께 정한다. 따라서 F3로 돌아가면 `max`도 줄어든다.
*   F4 길게: `display` 페이지 뒤 남은 `V` 전체에서 `area == 현재 지역`인 첫 페이지로 두 위치를 함께 옮긴다. 없으면 진행은 그대로 두고 알림만 띄운다. 이때는 자동 진행 2초 대기를 시작하지 않는다. 원본도 빨리 넘기기 뒤에는 자동 진행 대기를 없앤다(`modules/leveling tracker.ahk:452-453`).
*   F3 길게: 두 위치를 첫 페이지로 옮긴다. 되돌리기는 없다(D24).
*   리그 시작·밴딧·도서관을 바꾸거나 PoB를 가져오면 그 슬롯의 진행을 초기화한다. `선택 항목`만 바꾸면 `Progress::relocate_after_filter`가 최대·표시 위치의 단계 `Id`를 각각 유지하고, 숨겨진 위치는 같은 페이지의 인접 보이는 단계부터 찾는다. 페이지가 통째로 숨으면 앞뒤 보이는 단계로 옮긴다.
*   가이드를 다시 읽었는데 저장된 `Id`가 없으면 저장된 막의 첫 보이는 단계로, 그 막도 없으면 전체 첫 보이는 단계로 옮기고 알린다. 최대·표시 위치를 각각 판정하며 남아 있는 위치는 유지한다. 현재 조건에 보이는 단계가 전혀 없으면 이전 정상 가이드를 유지한다.
*   **가이드 닫기(UI 개편).** `toggle_guide`로 가이드를 닫아도 로그 읽기와 자동 진행은 계속된다. 닫힘 상태는 저장하지 않고 앱을 다시 켜면 가이드가 보인다. 디버그 패널의 토글은 알림 영역 메뉴 `디버그 패널 켜기/끄기`와 같은 상태를 바꾼다(§5.15 개편 설계).
*   **가이드 자동 숨김.** 켜면 마지막으로 가이드를 보이게 한 계기 뒤 지정 시간이 지나자마자 가이드 창만 숨긴다(애니메이션 없음). 로그 읽기·자동 진행·F3/F4는 계속된다. 표시 페이지 변화(F3/F4, 자동 진행, 슬롯 전환, 가이드 내용 변경), 가이드를 다시 열기, 자동 숨김 켜기·시간 변경, 유지 조건 종료 때 지정 시간을 처음부터 센다. `toggle_guide`로 닫은 상태가 우선하며 자동 숨김을 끈다고 닫아 둔 창이 열리지는 않는다.
*   **유지 조건.** 커서가 가이드 창 자리(마지막 배치 사각형, 물리 픽셀)에 있거나, 현재 지역이 마을(`is_town`, 은신처 제외)이거나, 검색 목록·획득함 팝업·가이드 선택 창 중 하나가 열려 있으면 가이드를 보이고 타이머를 멈춘다. 자동 숨김이 켜져 있고 가이드를 닫지 않았고 게임에 연결된 동안만 커서를 약 100ms마다 확인한다. 게임이 배경에서 연결되어 가이드를 아직 한 번도 배치하지 않았다면 미리 숨기지 않는다. 게임 전경 규칙은 그대로다(53번).
*   유지 조건의 구성은 Exile-UI `Leveltracker_Fade`(`modules/leveling tracker.ahk:586-600`)와 같다. Exile-UI는 유지 조건이 끝난 즉시 숨길 수 있지만 여기서는 끝난 때부터 시간을 다시 센다(빌더 결정). 실제 게임 동작은 [미검증]이다.

#### 3.9 그림 힌트와 작은 글씨

`sub` 줄은 본문보다 작게 들여 쓴다. 본문 줄이 둘 이상인 페이지에서는 각 본문 줄에 `◆`를 붙이고, `when.optionals = true`로 표시하는 선택 항목은 대신 `+`를 붙인다. `{@hint:글}`은 청록색 단서이며 같은 단계의 `hint`에 대응한다(§3.1–3.3).

가이드가 보이는 동안 `그림 힌트` 키(`[hotkeys] guide_hint`, 기본 Tab)를 200ms 이상 누르면 현재 페이지에서 보이는 첫 그림을 가이드 왼쪽에 맞춰 위나 아래에 띄운다. 모니터 안에 가이드와 겹치지 않도록 그림의 비율을 유지한다. 창은 비활성이며 클릭을 통과시킨다. 게임이 전경일 때는 키 입력을 막고, 200ms 전에 뗐으며 재생 직전의 수정키 조합이 설정과 같을 때만 누름과 뗌을 게임에 보낸다. 기본 Tab과 바인딩이 다른 Shift+Tab·Alt+Tab은 그대로 통과한다. 그림은 키를 떼거나 페이지가 바뀌거나 가이드가 숨거나 게임이 전경을 잃으면 닫힌다(§6.2, §10.1). 같은 키로 지역 배치 그림(§3.11)도 함께 뜨며 각각 별도 창이다.

`pack`은 Exile-UI 16503판의 JPG를 `tools/datapack/hints/poe1`(26장) 또는 `tools/datapack/hints/poe2`(15장)에서 팩의 `hints/`로 복사하고 Lailloken의 MIT 고지 `NOTICE-Exile-UI-hints.txt`를 팩 루트에 둔다. 기본 가이드는 PoE1에서 26장·44단계, PoE2에서 15장·15단계에 연결한다. PoE1 1막 배들의 묘지 구간은 3.30에서 원래대로 돌아온 Exile-UI v1.66.2 경로(배들의 묘지 동굴 `1_1_9a`)를 따른다. PoE2 `road+sign`은 원본 그림을 저장소에서 지웠다. 팩 검사는 §3.2를 따른다.

#### 3.10 캠페인 타이머

설정 `가이드`에서 `캠페인 타이머`(`[ui] campaign_timer`, 기본 꺼짐)를 켜면 가이드 맨 아래에 `총 시간 | 막 | 막 시간`이 보인다(실행 흰색, 정지 회색, 완료 초록). [ESC 메뉴 §3](2026-12-01-exile-ui-feel.md#3-esc-메뉴)의 위 가운데 `타이머`를 클릭하면 시작·정지한다. 길게 눌러 `초기화`를 고르면 현재 슬롯의 타이머를 멈추고 가이드 진행과 함께 초기화한다. PoB와 슬롯 설정은 보존한다.

실행 중에도 게임이 전경이고 Windows 세션의 마지막 키보드·마우스 입력이 10초 안일 때만 시간이 흐른다(`GetLastInputInfo`). 설정 창이 전경인 시간은 세지 않는다. 은신처라고 해서 자동으로 정지하지 않는다(Exile-UI에도 실제 자동 정지가 없다). 실행 중 다음 막의 지역에 진입할 때만 막을 넘기며, 은신처 진입은 막 판정에서 무시한다. PoE1은 1~10막 순으로 세고 11(에필로그)에서, PoE2는 1·2·3·4·6(인터루드 전체를 한 구간) 순으로 세고 10(엔드게임)에서 완료한다. 페이지를 수동으로 옮겨도 타이머의 막은 바뀌지 않는다.

시간·막·완료 상태는 슬롯 JSON의 `campaign_timer`에 저장한다(§4). 실행 여부는 저장하지 않아 앱을 다시 켜면 자동 시작하지 않는다. 완료할 때만 게임별 홈의 `campaign-runs.csv`에 시작 시각(UTC), 막별 시간, 총 시간을 한 줄 추가한다. 정지·초기화만으로는 CSV를 쓰지 않는다.

두 기능의 빌드·자동 시험·게임 점검은 이 문서 갱신에서 [미검증]이며, 게임 절차는 [게임 안 점검표 「그림 힌트와 캠페인 타이머」](../ingame-checklist.md#그림-힌트와-캠페인-타이머)에 있다.

#### 3.11 지역 배치 그림(Act-Decoder)

원본 Act-Decoder 중 지역 배치 그림 보기만 구현한다(소유자 결정, 2026-12-01). `그림 힌트` 키(§3.9)를 200ms 이상 누르는 동안, 마을이 아닌 현재 지역(로그의 마지막 지역)에 배치 그림이 있으면 게임 창 왼쪽 가장자리에 세로 한 줄로 쌓아 세로 가운데에 보인다. 바깥 여백과 그림 사이 간격은 게임 창 높이 ÷ 200(원본의 `monitor.h / 200`을 게임 창에 적용), 크기는 게임 창 높이 ÷ 1080이며 넘치면 줄 전체를 비율대로 줄인다. `x` 그림은 다른 그림의 66% 크기다(원본은 2/3). 비활성 클릭 통과 창이고, 가이드 그림 힌트와는 각각 별도 창이다. 가이드가 보이지 않아도 배치 그림은 뜬다. 키를 떼거나 게임이 전경을 잃거나 가이드 페이지·지역이 바뀌면 닫힌다.

원본의 그림 고르기(선택 모드)와 하위 그림(`1_1` 같은 변형)은 없다. 파일 `<지역 ID> <변형>.jpg` 중 변형이 숫자 한 자리이거나 `x`인 그림만 `1, 2, …, x` 순으로 보인다. 지역 ID는 대소문자를 가리지 않고 맞춘다.

설정 `가이드`의 `지역 배치 그림`(`[ui] zone_layouts`, 기본 켬)을 끄면 배치 그림만 뜨지 않으며 즉시 적용한다(§4).

데이터: `datapack-build layouts`(PoE2는 `--game poe2 layouts`)가 Exile-UI GitHub의 `layouts`·`layouts_2` 브랜치의 그림을 받아 `build/layouts/`, `build/poe2/layouts/`에 캐시한다. 버전이 같으면 다시 받지 않고, 받은 그림은 디코딩으로 검사한다. `pack`은 캐시를 팩의 `layouts/`(PoE1 467장 약 17MB, PoE2 331장 약 12MB)와 `NOTICE-Exile-UI-layouts.txt`로 넣고, 캐시가 없으면 그림 없이 팩을 만든다. `check`는 이름 형식과 디코딩 실패를 오류로, 팩 이름표에 없는 지역은 경고로 처리한다. `tools/datapack/refresh-pack.ps1`에 `layouts` 단계가 들어 있다.

빌드·자동 시험·게임 점검과 장수·용량 재확인은 이 문서 갱신에서 [미검증]이며, 게임 절차는 [게임 안 점검표 「지역 배치 그림」](../ingame-checklist.md#지역-배치-그림)에 있다.

#### 3.12 미궁 배치 오버레이와 추적

Exile-UI의 Lab(Poelab 배치 그림 보기와 진행 추적)을 PoE1에서만 구현한다. 설정 `가이드`의 `미궁 배치 오버레이`(`[ui] lab_layout`, 기본 꺼짐)를 켠 PoE1에서만 동작하며 즉시 적용한다(§4). PoE2에서는 설정 항목이 없고 모든 동작을 무시한다.

**표시.** `그림 힌트` 키(§3.9)를 200ms 이상 누르는 동안 현재 지역(로그의 마지막 지역)이 미궁이면(ID에 `labyrinth`가 있고 `_trials`가 없는 지역, Plaza 포함) 지역 배치 그림과 가이드 그림 힌트 대신 미궁 오버레이가 뜬다. 키를 떼거나 게임이 전경을 잃거나 미궁을 떠나면 닫히며, 누른 채 미궁 안에서 방이 바뀌어도 유지한다. 게임 클라이언트 아래 가운데에 폭 = 클라이언트 폭 × 53/128(물리 픽셀), 높이 = 폭 × 556/1175로 놓고 그림 배율은 폭 ÷ 1175다. 저장한 그림이 없으면 32px 아이콘만 뜬다. 창은 마우스를 받는 비활성 `Interactive` 창이라 그 위 클릭은 게임에 가지 않고 게임은 전경을 유지한다.

*   그림 위에 방 마커(`core::lab::marker_rect`)를 그린다. 현재 방은 보라, 방문한 방은 초록으로 채우고 나머지는 투명하되 마우스를 올릴 수 있다. 마커와 이웃 방 약어는 추적 자료가 있고 오늘(UTC) 자료일 때만 그린다.
*   현재 방에서 갈 수 있는 방이 둘 이상이면 그 방들의 약어를 마커 위에 쓴다(시험 방 뒤로는 쓰지 않는다).
*   좌상단 아이콘: 빨강 = 그림이 없거나 자료 날짜가 지남, 노랑 = 그림만 있음, 초록 = 추적 가능(`core::lab::availability`). 클릭하면 `https://www.poelab.com/`을 열고 가져오기를 시작한다.
*   방에 마우스를 올리면 위쪽에 방 이름이 뜬다. 이름이 현재 지역 이름과 같으면 초록이며 `길게 클릭해 위치 지정` 안내가 붙는다. 그런 방을 250ms 이상 눌렀다 떼면 현재 방을 그 방으로 옮긴다(`Tracker::place`, 이름이 같을 때만).

**저장.** 게임별 홈의 `lab/layout.png`(붙여 넣은 그림에서 원본 크롭 `257,42,1175×556`이 들어가면 잘라 낸 원본 해상도 PNG, 안 들어가면 전체)와 `lab/compass.json`(받은 원문 JSON)이다. 새 그림을 가져오면 이전 `compass.json`을 지운다. 그림이 없으면 추적 자료는 쓰지 않는다. 설정을 켜면 백그라운드에서 읽고, 쓰기와 읽기는 잠금으로 직렬화한다. 디코딩·PNG 인코딩·파일 쓰기는 모두 백그라운드다.

**가져오기.** 시작은 두 가지다. (a) 아이템 링크 메뉴의 `poelab.com`을 고른다(기존 주소 열기 뒤). (b) 오버레이의 좌상단 아이콘을 클릭한다. 시작하면 이전 감시는 취소한다. 감시는 백그라운드에서 250ms마다 클립보드 시퀀스 번호가 바뀔 때만 내용을 읽으며, 게임이 전경을 잃은 시점의 클립보드를 기준으로 삼는다.

1.  이미지가 들어오면 크롭 영역이 들어가면 잘라서, 아니면 전체를 PNG로 저장하고 `compass.json`을 지운 뒤 `미궁 배치 그림을 가져왔습니다`를 알린다. 이후 이미지는 무시한다.
2.  텍스트가 `https://www.poelab.com/` 아래의 `.json` 주소(`core::lab::is_compass_url`)면 등록된 HTTP 클라이언트로 받는다(2 MiB, 10초, 리다이렉트 없음). 파싱에 성공하면 저장하고 `미궁 추적 자료를 가져왔습니다`를 알린 뒤 끝낸다. 실패하면 그 주소를 브라우저로 열고 `추적 자료를 받지 못했습니다. 열린 탭에서 Ctrl+A, Ctrl+C로 복사하세요`를 알리며 계속 본다.
3.  텍스트에 `"difficulty":`가 있으면(`looks_like_compass_json`) 직접 파싱한다. 성공하면 2와 같이 저장하고 끝낸다. 실패하면 알리고 계속 본다.

감시는 compass를 저장했을 때, 게임이 전경을 잃었다가 다시 전경이 되었을 때(그림만 받았다면 그대로 성공 상태), 10분이 지났을 때, 새 감시를 시작했을 때, 설정을 껐을 때, 게임 연결이 끊겼을 때 끝난다. 파일에 쓴 결과(그림·compass 저장)와 저장 실패는 감시가 바뀌었어도 반영하고 알린다. 감시 종료 처리, 브라우저 열기, 수동 복사 안내와 잘못된 자료 알림은 현재 감시 토큰이 맞을 때만 한다.

**추적.** 로그의 지역 생성(`AreaGenerated`)과 진입(`AreaEntered`)을 조정자가 `Tracker::on_area`·`on_entered`로 넘긴다. 규칙은 `core::lab`이 가진다. Plaza에 들어오면 방문 표시를 지우고 첫 방을 임시 현재 방으로 둔다. 방에 들어오면 이름이 같고 아직 씨드가 연결되지 않은 이웃 방으로 옮기고, 방 이름과 씨드가 같은 방문 방이면 되돌아간 것으로 본다. 시험 방은 이전 구간의 방문 표시만 남기고 이후 방은 지운다. 자료를 읽거나 새로 가져오면 `Tracker::start`로 현재 지역 ID와 마지막 진입 이름에서 다시 시작하며 상태는 저장하지 않는다(원본도 재시작 때 초기화한다). 방 이름은 추적 자료를 읽을 때 한국어로 바꾼다.

**원본과의 차이와 근거.**

*   한국어 로그에는 `set.source`가 없어 방 이름은 `: <지역>에 진입했습니다.` 줄로 읽는다. 지역 생성 줄이 지역 ID와 씨드를 준다.
*   주소는 `https://www.poelab.com/` 호스트의 HTTPS만 받는다. 원본은 `www.poelab.com`과 `.json`이 들어 있는 모든 클립보드 텍스트를 받는다.
*   원본은 크롭한 그림을 클라이언트 폭에 맞춰 JPEG로 줄여 저장한다. 여기서는 원본 크롭 PNG를 저장하고 표시할 때 배율을 적용해 클라이언트 크기가 바뀌어도 화질을 잃지 않는다.
*   원본은 게임이 비활성인 동안 감시를 끝없이 계속한다. 여기서는 10분으로 제한한다. 원본이 하는 클립보드 비우기도 하지 않는다.
*   표시 키는 `그림 힌트` 키를 공유한다. 원본도 미궁에서는 Act-Decoder와 가이드 그림 힌트 대신 Lab만 띄우므로, 미궁에서는 Lab만 뜬다.
*   원본의 난이도 불일치 화면(`lab_mismatch`)과 날짜 안내 글은 두지 않는다. 날짜가 지나면 아이콘이 빨강이고 마커를 그리지 않는다.

빌드·자동 시험·게임 점검은 이 문서 갱신에서 [미검증]이며, 게임 절차는 [게임 안 점검표 「미궁 배치 오버레이」](../ingame-checklist.md#미궁-배치-오버레이)에 있다.

#### 3.13 채팅 매크로

게임이 전경이고 채팅 입력을 닫은 상태에서 사용한다. 빠른 이동 키를 짧게 누르면 `/hideout`을 전송하고, 길게 누르면 설정 순서대로 `/<목적지>`를 커서 근처에 보인다. PoE2에서는 `guild`만 적용한다. 사용자 매크로 키를 짧게 누르면 첫 명령(기본 `/exit`)을 전송하고, 길게 누르면 두 번째 이후의 명령(기본 `/dnd`)을 보인다. 긴 누름의 목록이 비면 아무것도 하지 않는다. 비활성 메뉴의 항목을 클릭하면 해당 명령만 전송하며, 바깥 클릭·Esc·전경 상실로 닫을 수 있다.

설정 창 `단축키`에서 두 키와 `채팅 매크로 목록`을 편집하거나 `settings.toml`에서 바꾼 뒤 다시 시작한다. 기본값은 다음과 같다. 빈 키는 꺼짐이다.

```toml
[hotkeys]
fast_travel = ""
custom_macros = ""

[chat_macros]
fast_travel = ["kingsmarch", "monastery", "menagerie", "heist", "sanctum", "delve", "guild"]
custom = ["/exit", "/dnd"]
```

이동 목적지는 위 일곱 값만 쓸 수 있고 중복을 허용하지 않는다. 사용자 명령은 최대 9개이며 앞뒤 공백을 제거한 비어 있지 않은 한 줄이어야 한다. 원본의 짧은 별도 레이블 대신 메뉴에 명령 자체를 쓴다. 원본의 250ms 대신 omni와 같은 `timing.omni_long_press_ms`(기본 200ms)를 쓴다. 원본(`{Enter}`, `Sleep 100`, `^a^v{Enter}`)처럼 첫 Enter 뒤에 검색 붙여넣기의 Ctrl+F 뒤와 같은 `timing.paste_delay_ms`만큼 기다린 뒤 `Ctrl+A → Ctrl+V → Enter`로 채팅창에 남은 초안을 교체하고, 게임을 활성화하지 않는다. 전경이 달라지면 남은 키를 보내지 않는다. 원본처럼 클립보드는 복원하지 않는다. 마지막 Enter 뒤에 복원하면 게임이 지연될 때 Ctrl+V가 복원된 내용을 읽어 공개 채팅으로 보낼 수 있다. 키를 하나도 보내지 않고 취소한 경우만 이전 내용을 바로 복원한다. 첫 Enter 뒤 마지막 Enter 누름 전에 취소나 전경 상실로 멈추면 채팅 입력란에 명령이 남으므로 `채팅 명령 전송이 중단됐습니다. 채팅 입력란을 확인하세요`를 알린다. [게임 안 점검](../ingame-checklist.md#채팅-매크로)은 [미검증]이다.

### 4. 슬롯, 설정, 상태(Q6)

```text
%APPDATA%\Exile-GPUI\
  settings.toml               설정 창 또는 외부 편집기로 고침
  last-game.txt               마지막으로 연결한 게임
  logs\exile-gpui.log         공유 프로그램 로그(크기 제한, 회전)
  datapack\, datapack-poe2\   실행 파일 옆에 팩이 없을 때 사용하는 위치
  <poe1 또는 poe2>\
    search_strings.toml       사람이 고침
    guide\, guide\backup\     가이드 사용자 사본과 되돌린 사본
    campaign-runs.csv         완료한 캠페인 기록
    state\app.json            활성 슬롯, 창 위치, 끈 알림
    state\slots\1.json … 9.json
    state\calibration.json, state\calibration\<맥락별 파일명>.png
    state\guide_copies.json
```

게임은 앱 시작 때 자동 감지하고, 연결한 게임이 다르면 앱을 자동 재시작한다. 실패하면 그 세션에서는 다시 시도하지 않는다. 앱 홈에 남은 예전 PoE1 상태·사본·검색 목록은 `poe1/` 아래에 대상이 없는 항목부터 이전하며, 충돌 경로는 시작 오류로 알린다([PoE2 지원 §2](2026-12-01-poe2.md#2-결정)). 이 문서의 사용자 상태 경로는 따로 적지 않으면 게임별 폴더를 기준으로 한다.

*   **저장**: 같은 폴더의 임시 파일에 쓴 뒤 원래 파일과 바꾼다. 저장 순서는 14번 `store.rs`에 둔다.
*   UI가 현재 받은 동작을 모두 적용한 뒤 변경된 상태의 스냅샷을 파일마다 한 번 저장 요청한다. 같은 파일의 쓰기는 동시에 실행하지 않는다. 저장 중 새 요청이 오면 대기 스냅샷을 최신 것으로 바꾸고, 진행 중 쓰기가 끝난 뒤 이어서 저장한다. UI에 적용한 입력 동작은 합치거나 버리지 않는다. `guide_copies.json`은 전체 스냅샷으로 덮어쓰지 않고 기존 여러 프로세스 쓰기 규칙에 따라 작업 스레드에서 다시 읽고 자기 항목만 바꾼다. 저장 오류는 알리고 메모리 상태는 유지한다. 정상 종료는 새 입력을 중지하고 마지막 저장과 진행 중 클립보드 복원이 끝난 뒤 완료한다. 기다리는 동안 UI 스레드를 막지 않는다.
*   **여러 프로세스 쓰기**: `state\guide_copies.json`만 CLI(`guide copy/reset`)와 앱(원본 변경 알림의 되돌리기·사본 유지)이 함께 쓴다. 둘 다 `store::update_atomic`으로 쓰기 직전에 파일을 다시 읽고 자기 파일 항목만 바꾼 뒤 원자 교체한다. **프로세스 간 잠금은 없다.** 같은 순간에 함께 쓰면 한쪽 항목 변경이 유실되어 원본 변경 알림이 빠지거나 남을 수 있다. 이 경합으로 사용자 가이드 파일이 유실되지는 않는다. 다른 상태 파일은 앱만 쓴다.
*   **형식 버전**: 상태 JSON마다 `format_version`이 있다. `app.json`·`guide_copies.json`은 형식 1을 쓰고, 슬롯과 `calibration.json`(UI 개편, 맥락별 목록)은 형식 2를 쓰되 슬롯은 형식 1도, `calibration.json`은 형식 1도 변환해서 읽는다(아래 "형식 2", 14번). 형식을 올릴 때 필요한 이전 버전 변환을 함께 만든다. 해당 파일의 지원 버전보다 새로우면 읽지 않고 알린다. JSON이 깨졌으면 `<파일>.broken-<시각>`으로 이름을 바꾸고 빈 상태로 시작하면서 알린다.
*   새 형식 파일은 이름을 바꾸거나 덮어쓰거나 삭제하지 않는다. 해당 파일의 임시 기본 상태로 실행하되 그 경로는 읽기 전용으로 표시하고 저장 요청을 건너뛴다. 사용자에게 해당 파일과 지원 버전을 알린다.
*   **창 위치**처럼 프로그램이 바꾸는 값은 `state\app.json`에만 쓴다. 기본 배치는 물리 픽셀 단위로 게임 클라이언트를 기준으로 계산하며, 트리 도식은 물리 화면 좌표를 저장한다.
*   `state/app.json`은 `{format_version: 1, active_slot: 1, window_rects: {}, dismissed_notices: []}`다. `window_rects`는 창 종류 문자열을 키로 `{x, y, width, height}`의 물리 사각형을 저장한다. 가이드(`guide`)·디버그(`debug`)는 저장된 사각형이 있으면 배치에 쓰며, 획득함 팝업(`acquire_popup`)은 끌어서 놓을 때 저장한다. 검색 목록·보정·가이드 선택 창·설정 창·알림은 이 값을 읽거나 쓰지 않는다. 옛 키 `toast`·`slot`·`regex_menu`는 읽을 때 무시한다. Phase 5 창 키는 트리 도식의 `tree`만 쓴다. 젬 링크 안내의 위치는 저장하지 않으며 `gem_links` 키는 쓰지 않는다.

**`settings.toml` 스키마**

```toml
[paths]
game_dir = ""        # 비우면 실행 중인 게임 프로세스 경로
log_file = ""        # 비우면 <game_dir>\logs\KakaoClient.txt
datapack_dir = ""    # 비우면 게임별 기본 폴더(datapack 또는 datapack-poe2)
guide_dir = ""       # 유지관리자용
game_exe_names = ["PathOfExile_KG.exe", "PathOfExile_x64_KG.exe"]

[hotkeys]
guide_prev = "F3"
guide_next = "F4"
guide_hint = "Tab"        # 그림 힌트(짧게 눌렀을 때만 게임에 전달)
omni = "CapsLock"
game_passive_tree = "P"   # 게임 설정과 같게 맞춘다
universal = ""           # 범용 목록 키. 비우면 끈다
toggle_guide = ""        # 가이드 켜기/끄기. 비우면 끈다
toggle_guide_select = "" # 가이드 선택 창 열기/닫기
toggle_settings = ""     # 설정 창 열기/닫기
toggle_debug = ""        # 디버그 패널 켜기/끄기

[timing]
long_press_ms = 1000
omni_long_press_ms = 200
copy_wait_ms = 100
paste_delay_ms = 100
wheel_throttle_ms = 300

[progress]
lookahead_steps = 3

[capture]
tolerance = 15

[debug]
panel = false
force_redraw = false
save_failed_captures = false

[ui]
font_family = "Spoqa Han Sans Neo"
font_size = 14        # 물리 픽셀, 8~48
guide_fade = false    # 가이드 자동 숨김, 기본 꺼짐
guide_fade_seconds = 5 # 자동 숨김까지의 시간(초), 1~60
campaign_timer = false # 캠페인 타이머, 기본 꺼짐
zone_layouts = true     # 지역 배치 그림, 기본 켬
lab_layout = false      # 미궁 배치 오버레이(PoE1), 기본 꺼짐
```

*   `datapack_dir`의 팩이 다른 게임이면 경고를 남기고 기본 팩 폴더로 돌아간다. 기본 폴더는 `datapack`(PoE1) 또는 `datapack-poe2`(PoE2)이며, 실행 파일 옆에 없을 때만 앱 홈에서 찾는다. 손상 등 다른 로드 오류를 기본 팩으로 돌리지는 않는다. 여러 버전을 검색·병합하지 않는다. `game_dir`·`log_file`도 설치 폴더 이름으로 판정한 게임이 현재 게임과 다르면 경고를 남기고 자동 로그 경로를 사용한다([PoE2 지원 §2](2026-12-01-poe2.md#2-결정)). 데이터 팩은 읽기 전용 배포 자원이며 상태 저장 위치가 아니다(대안 K).

*   **단축키 문법**: `[수정키+]*키`다. 수정키는 `Ctrl`, `Shift`, `Alt`, `Win`이고 같은 수정키의 중복은 오류다. 주 키는 `F1`~`F24`, `A`~`Z`, `0`~`9`, `CapsLock`, `Tab`, `Space`, `Esc`, `Enter`, `` ` ``(숫자 1 왼쪽 키, Windows `VK_OEM_3`, UI 개편)만 받는다. 이름은 ASCII 대소문자를 가리지 않는다. 좌우 수정키는 같은 조건이며, 설정에 적은 수정키 집합과 현재 눌린 집합이 정확히 같아야 한다. 주 키를 누를 때 바인딩을 고정하고, 수정키를 먼저 떼어도 그 주 키의 뗌까지 같은 바인딩으로 처리한다. 같은 모드의 동일 주 키·수정키 조합이 두 기능에 배정되면 설정 오류다. 키 이름을 가상 키와 스캔 코드로 바꾸는 일은 `platform`이 맡는다(41번).
*   **`settings.toml`은 시작할 때 한 번만 읽는다.** 외부 편집기로 고친 값은 앱을 다시 켜야 반영된다. 설정 창에서는 `일반`의 글꼴·크기와 `가이드`의 자동 숨김·캠페인 타이머·지역 배치 그림·미궁 배치 오버레이(PoE1)만 실행 중에 즉시 적용한다. 나머지 `settings.toml` 값은 재시작으로 적용한다. `가이드` 항목의 슬롯 변경은 별도 상태 저장이다. 항목별 구성은 [ESC 메뉴와 설정 창 §4.1](2026-12-01-exile-ui-feel.md#41-항목)을 따른다.
*   **설정 창의 `[ui]` 저장.** Q6의 "프로그램은 사람이 고치는 파일에 쓰지 않는다"에 예외를 둔다. `일반`의 글꼴·크기나 `가이드`의 자동 숨김·캠페인 타이머·지역 배치 그림·미궁 배치 오버레이를 바꾸면 실행 중인 `font_family`·`font_size`·`guide_fade`·`guide_fade_seconds`·`campaign_timer`·`zone_layouts`·`lab_layout` 값을 원자적으로 함께 저장하고(`core::settings::save_ui`) 주석·순서·다른 절은 그대로 둔다. 키가 빠진 기존 파일은 저장할 때 `[ui]`에 빠진 키를 넣고, 파일이 없으면 기본 설정 파일을 만든 뒤 고친다. 읽거나 해석하지 못하면 쓰지 않으며 화면에 적용한 값은 그 실행 동안 유지한다. 외부에서 고친 `[ui]`를 재시작 전에 설정 창에서 저장하면 실행 중 값으로 덮어쓴다. `font_size`는 8~48이다. 설정 창은 설치되지 않은 `font_family`를 받지 않으며(`미설치 글꼴`), 외부에서 적은 미설치 이름은 GPUI에 넘기지 않고 게임 글꼴이나 `Malgun Gothic`으로 대체한다(57번).
*   **설정 창의 대기 변경 저장과 적용(Phase 6).** `crates/app/src/ui/settings_edit.rs`의 `SettingsEdits`가 `일반`의 디버그 값, `클라이언트`의 경로·실행 파일 이름, `단축키`의 `[hotkeys]`·`[timing]`, `화면 감지`의 오차·실패 캡처 저장, `가이드`의 앞보기·가이드 폴더를 대기 변경으로 모은다. 항목을 옮겨도 유지되고, `되돌리기`를 누르거나 적용하지 않고 창을 닫으면 버린다. 잘못된 값과 단축키 충돌은 해당 칸 아래에 표시한다. `FieldError.key`는 `Option<SettingKey>`이며, 해당 칸이 없는 오류(예: 휠 넘기기의 고정 `Esc`를 현재 키보드에서 찾지 못함)는 아래 적용 띠에 표시한다. 어느 쪽이든 오류가 있거나 IME 조합 중이면 적용할 수 없다. 존재하지 않는 경로는 경고만 보인다. `다시 시작해서 적용`은 최신 파일을 다시 읽고 바꾼 키만 병합해 값과 단축키 대응표를 검사한 뒤 원자 교체한다. 주석·순서와 바꾸지 않은 값은 보존하고, 같은 키에 대한 외부 편집보다 대기 값이 우선한다([Phase 6 설계 §7.2–7.5](2026-11-26-phase6-settings.md#72-대기-변경과-적용-띠)).
    병합 결과에 공백이 아닌 게임 실행 파일 이름이 하나도 없으면 저장과 재시작을 하지 않는다. 이미 적용을 눌렀다면 창을 닫아도 요청은 계속 처리한다.
*   **재시작 순서.** 설정 적용은 저장이 끝나면 `EXILE_GPUI_RESTART`로 옛 PID와 적용할 때 보고 있던 항목을 넘겨 같은 실행 파일을 인자 없이 띄운다. ESC 메뉴의 `재시작`은 항목 토큰 없이 넘겨 설정 창을 다시 열지 않는다. 설정 적용에서 띄우지 못하면 적용 띠에 `저장했지만 다시 시작하지 못했습니다. 앱을 직접 다시 켜 주세요`라고 알린다. 띄우기에 성공하면 옛 프로세스는 트레이 `종료`와 같은 경로로 입력·작업자를 멈추고 저장을 기다린 뒤 종료한다. 새 프로세스는 옛 프로세스가 이미 없거나 최대 15초 안에 종료를 확인한 경우에만 단일 실행 검사로 진행한다. 시간 초과나 대기 오류는 `이미 실행 중입니다`로 끝난다. 항목을 지정한 경우만 시작에 성공한 뒤 트레이 `설정`과 같은 경로로 해당 항목을 연다. 실제 재시작과 전경 전환은 [미검증]이다([게임 안 점검표](../ingame-checklist.md#esc-메뉴와-설정-창)).
*   **가이드 자동 숨김 설정.** `가이드` 항목의 `자동 숨김`에 `켬`/`끔` 버튼과 `− N초 +` 조절이 있으며 바꾸면 바로 적용하고 저장한다. `guide_fade_seconds`는 1~60초이고 범위를 벗어난 파일 값은 파싱 오류다. 동작은 §3.8을 따른다.
*   **창 여닫기 키(UI 개편).** `toggle_guide`, `toggle_guide_select`, `toggle_settings`, `toggle_debug`의 기본값은 빈 문자열(끔)이고, 비우면 그 키를 쓰지 않는다. 기본값은 소유자가 나중에 정하며(Q24) 게임 기능 키(F5 은신처 등)와 채팅 명령용으로 비워 둔 F6·F9를 피한다. `settings.toml`이므로 바꾸면 다시 켜야 반영된다. 판정과 충돌 규칙은 §6.4다.
*   앱 시작 때 `settings.toml`과 `search_strings.toml`이 없으면 내장 기본값을 UTF-8로 쓴다. 기본 검색 파일은 `id = "vendor"`, `name = "상인"`, 빈 목록 하나다. 잘못된 TOML은 원본을 보존하고 줄 번호와 오류를 알린 뒤 내장 기본값으로 시작한다. 실행 중 검색 파일 다시 읽기 오류는 직전 정상값을 유지한다.

**재시작으로 적용하는 숫자 범위.** [Phase 6 설계 §7.4 검사](2026-11-26-phase6-settings.md#74-검사)의 범위를 설정 창과 `Settings::parse` 양쪽에 적용한다. 새 범위를 벗어나는 기존 파일은 시작 때 줄 번호와 오류를 알리고 원본은 보존한 채 기본값을 쓴다.

| 키 | 범위 | `−/+` 한 칸 |
| --- | --- | --- |
| `omni_long_press_ms`, `long_press_ms` | 1~60000 ms (기존) | 10 ms |
| `copy_wait_ms`, `paste_delay_ms` | 0~2000 ms (새 범위) | 10 ms |
| `wheel_throttle_ms` | 0~5000 ms (새 범위) | 10 ms |
| `lookahead_steps` | 0~20 페이지 (새 범위) | 1 페이지 |
| `tolerance` | 0~255 (새 범위) | 1 |

**`search_strings.toml` 스키마**

```toml
[[list]]
id = "vendor"              # 기준 이미지 id와 같다
name = "상인"

  [[list.entry]]
  name = "이동 속도"
  strings = ["<문자열 1>", "<문자열 2>"]   # 둘 이상이면 휠로 넘긴다

  [[list.entry]]
  name = "숫자 바꾸기"
  template = "<앞부분>{n}<뒷부분>"
  n = { start = 1, min = 0, max = 9 }      # 휠 위 +1, 아래 -1, 범위에서 멈춤
```

*   원본의 `;N;` 표기(`modules/search-strings.ahk:307-348`)는 쓰지 않는다. 같은 동작을 `template`과 `n`으로 표현한다(설계 원칙 3). 원본에서 숫자가 0이면 바꾸기가 동작하지 않는 문제도 없다.
*   `strings`의 각 값은 250자 이하여야 한다. `template`은 `n`을 치환한 최종 문자열에도 같은 제한을 적용한다. 250자를 넘으면 붙여넣지 않고 파일과 항목 이름을 오류로 알린다.
*   **예약 `id`**: `passive_tree`(패시브 트리 창, §8)와 `universal`(범용 목록)은 화면 감지 목록 이름으로 쓰지 않는다. `id = "universal"` 목록은 화면 감지와 보정 대상이 아니고 `[hotkeys] universal` 키로만 연다(§7.1). 원본의 Universal search strings와 같은 쓰임이다(`modules/search-strings.ahk:24-28`, `:401-408`). 기본 파일에는 넣지 않는다.

**`state\slots\<번호>.json` 스키마**

```json
{
  "format_version": 2,
  "character_name": "",
  "conditions": { "bandit": "none", "league_start": true, "library": false, "optionals": false },
  "pob": {
    "raw": "<가져올 때 받은 PoB 코드 또는 XML 본문>",
    "imported_at": "<시각>"
  },
  "skill_set_selection": [true, false],
  "tree_selection": [true, true],
  "gem_choices": { "<BaseItemTypes Id>": { "act": 2 }, "<다른 BaseItemTypes Id>": { "skip": true } },
  "acquired": ["<BaseItemTypes Id>"],
  "progress": { "max": { "step": "a1.hillock.kill", "act": 1 }, "display": { "step": "a1.hillock.kill", "act": 1 }, "last_area": "1_1_1" },
  "tree_stage": 1,
  "campaign_timer": { "started_at": null, "splits": [], "act_index": 0, "current": { "secs": 0, "nanos": 0 }, "completed": false }
}
```

*   **슬롯 이름은 자동이다.** 설정 창의 목록은 캐릭터 이름과 전직 또는 직업을 보인다. 가이드 선택 창의 줄은 `번호 · 직업 · N막`이고 캐릭터 이름은 보이지 않는다(개인정보).
*   **캐릭터 화면**: 현재 설정 창의 `가이드` 항목에서 PoB 가져오기·교체, 캐릭터 고르기·삭제, 조건 변경(초기화 여부는 §3.8), 스킬 세트와 트리 체크, 젬별 막 선택·Skip·획득함 정정을 한다. 게임 중 작은 가이드 선택 창에서는 캐릭터 고르기와 PoB로 새 캐릭터 추가만 한다(61번). 삭제는 지울 수 있는 줄 오른쪽 끝의 `삭제` 버튼을 왼쪽 버튼으로 0.5초 이상 누른 뒤 그 버튼 위에서 놓을 때 한 번 일어나며, 일찍 놓기·버튼 밖으로 나감·설정 창 비활성화·슬롯 변경은 취소한다(Phase 4에는 원본 `modules/settings menu.ahk:3246`을 따라 줄에서 오른쪽 버튼 500ms였다). 슬롯은 최대 9개다(원본 `:2892`). 읽기 전용(새 형식) 슬롯은 교체와 삭제를 막는다.
*   캐릭터명은 개인정보다. 로컬 상태에만 두고 프로그램 로그에는 쓰지 않는다.
*   슬롯의 `pob.raw`에는 실제 받은 본문만 저장한다. pobb.in 주소를 받은 경우에도 요청 결과 본문을 넣는다. 슬롯을 읽을 때 현재 데이터 팩으로 다시 해석하고 직업·스킬 세트·트리는 실행 중에만 둔다. 재해석은 네트워크를 요청하지 않는다. 실패하면 오류를 알리고 PoB 의존 안내만 쓰지 않는다. 저장된 본문·조건·진행은 지우지 않으며 다른 슬롯 선택과 새 PoB 가져오기는 허용한다.
*   **슬롯 형식 2(Phase 4부터).** `gem_choices` 값은 `{"act": 1~10}` 또는 `{"skip": true}`이며, 키가 없으면 자동이다. 두 키를 함께 쓰거나 `skip=false`, 범위 밖 `act`는 읽기 오류다. 형식 1은 메모리에서 변환하고 다음 정상 저장 때 2로 쓰며, 형식 3 이상은 읽기 전용이다. `skill_set_selection`과 `tree_selection`은 PoB XML의 문서 위치다. 새 가져오기는 모든 세트와 트리를 체크하고, 저장된 선택은 유지하되 `tree_selection`이 없는 파일은 모두 체크로 읽는다. 전부 false도 유효하다. 선택 수가 맞지 않아도 저장값은 지우지 않는다. Phase 5 도식의 `Q`/`E`는 `tree_selection`을 쓴다(§9.3).
*   `campaign_timer`가 없는 기존 슬롯은 초기값으로 읽는다. 시작 시각·완료한 막별 시간·현재 막과 시간·완료 여부를 저장한다(§3.10).
*   **슬롯별 수명과 요청.** `SlotBank`가 슬롯 번호마다 `epoch`, 최신 `request`, 새 슬롯 예약을 관리한다. `begin_import`가 `ImportToken { slot, epoch, request, is_new }`를 발급하고 새 슬롯은 첫 빈 번호를 예약한다. 성공해도 활성 슬롯은 바꾸지 않으며, 실패·취소는 기존 값을 보존하고 예약을 해제한다. 삭제·새 가져오기·확정 편집·자동 보상 기록은 같은 슬롯의 이전 가져오기를 무효화하지만 단순 슬롯 전환은 취소하지 않는다. 창을 닫으면 그 창의 가져오기를, 게임 분리 때는 가이드 선택 창의 가져오기만 취소한다. 종료하면 모두 취소한다. 별도 `view_generation`은 슬롯 전환·확정 편집·가이드 다시 읽기·표시 막 변경에서 메뉴·붙여넣기·캡처를 무효화한다.
*   **저장 목적지.** 스냅샷은 `{슬롯 번호, epoch, 바이트}`이고 저장 observer가 그때의 번호로 경로를 계산한다(시작 때 경로를 캡처하지 않는다). 삭제도 같은 `SaveQueue`로 가며 한 worker가 같은 경로의 진행 중 쓰기 → 삭제 → 같은 번호 재생성 쓰기를 순서대로 처리한다. 완료는 경로·세대·epoch를 모두 대조해 오래된 완료가 새 슬롯 표시를 바꾸지 않는다. 삭제는 epoch 증가·예약 취소·대기 스냅샷 취소를 먼저 하며 마지막 슬롯을 지우면 비어 있는 슬롯 1로 돌아간다. 새 형식·읽기 전용 경로는 삭제하지 않는다.

### 5. 로그 처리

*   **게임 찾기**: 프로세스 이름이 `game_exe_names` 중 하나인 프로세스에서, 보이는 최상위 창 가운데 클라이언트 영역이 가장 큰 창을 고른다. poe2-oracle은 정확한 창 제목으로 찾지만([`research/oracle_research.md:108-117`](../../research/oracle_research.md)), 카카오 창 제목은 확인하지 않았으므로(Q20) 쓰지 않는다.
*   **경로**: `[paths] log_file`이 있으면 그 파일을 읽고, 비었으면 `[paths] game_dir` 또는 감지한 게임 실행 파일의 폴더 아래 `logs\KakaoClient.txt`를 읽는다. `LatestClient.txt`는 읽지 않는다(R6).
*   **읽기**: 공유 플래그 `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`로 연다. `GetFileInformationByHandle`의 볼륨 일련번호와 파일 인덱스로 파일이 같은지 판단한다. 250ms마다 한 번에 최대 1MiB를 읽는다(copilot과 같은 값). 파일이 바뀌었거나 길이가 읽은 위치보다 짧으면 다시 열고, 새 파일은 처음부터 읽는다. 프로그램 시작 때는 끝으로 이동해서 과거 줄을 재생하지 않는다. 반쯤 쓴 줄은 최대 64KiB까지 보관한다. 넘으면 그 줄의 나머지를 다음 줄바꿈까지 버리고 내용 없이 "로그 줄 크기 초과"만 알린 뒤 계속 읽는다. UTF-8로 읽고, 깨진 바이트는 대체 문자로 바꾼다.
*   시작할 때 로그 스레드는 파일 끝에서 거꾸로 읽어 마지막 `Web root:` 줄 하나를 찾는다. `Backup Web root:`는 제외한다. 찾은 패치 번호만 UI로 보내고 지역과 캐릭터는 복원하지 않는다. 파일 처음까지 없으면 패치 번호를 알 수 없는 상태로 둔다. 그 뒤 시작할 때 잡은 파일 끝부터 새 줄을 읽는다.
*   로그는 기존 250ms 폴링을 유지한다. 변경 통지는 파일 교체·잘림 후 읽기 처리를 대신하지 못해 별도 경로로 추가하지 않는다.
*   **해석**: 줄 끝의 CR/LF를 떼고 첫 `] ` 뒤의 문장만 본다. 날짜는 믿지 않고 읽은 순서를 쓴다(R6).

| 이벤트 | 패턴(`] ` 뒤) | 확인 |
| --- | --- | --- |
| 지역 생성 | `^Generating level (\d+) area "([^"]+)" with seed \d+$` | 실제 줄 확인 |
| 패치 번호 | `^Web root: https?://[^/\s]+/.*?patch/([^/\s]+)/?$` | `Backup Web root:` 줄은 맞지 않는다. 패치 문자열만 뽑는다. |
| 레벨업 | `^: ([^()]+)\([^()]*\) 님이 (\d+)레벨이 되었습니다\.$` | 설계 당시 집계: 세 로그에서 2,095줄 일치(1 + 1,283 + 811). 현재 정규식으로 다시 센 값은 아니다. |

*   한국어 이벤트는 시스템 메시지(`: ` 접두)만 받는다. 채팅과 귓속말은 버린다.
*   패치 번호의 형식 검사(점으로 나뉜 ASCII 숫자 조각 2개 이상, 각 조각은 `u32`)는 로그 파서가 아니라 패치 비교에 쓰는 `PatchVersion::parse`가 맡는다. `Session::apply_start_patch`는 로그나 팩 번호를 해석하지 못하면 패치를 알 수 없는 상태로 둔다(§2.5).
*   **캐릭터**: 슬롯의 `character_name`이 비어 있으면 첫 레벨업 캐릭터로 정한다. 다른 캐릭터의 레벨업은 알림 문구만 띄운다.
*   **새 캐릭터 시작과 로그 시각(UI 개편)**: 로그의 `1_1_1`(황혼의 해안) 진입은 새 캐릭터의 시작이다(떠난 뒤 다시 들어갈 수 없다). 이 진입이 나오면 가이드 선택 창을 저절로 연다. 바로 앞 지역 진입도 `1_1_1`이면 같은 캐릭터의 해안 인스턴스가 다시 만들어진 경우로 보고 다시 열지 않는다. 로그에 캐릭터 생성 기록이 없고 지역 진입 줄에 캐릭터 이름이 없어 이 진입으로 판단한다. 줄 앞머리의 게임 시각(`parse_log_time`, `YYYY/MM/DD HH:MM:SS`)은 이벤트가 아닌 줄에서도 읽어 디버그의 `마지막 로그 줄`로만 쓴다(줄의 나머지는 읽지도 보관하지도 않는다).
*   **재생 명령**: `datapack-build replay --pack <데이터 팩 폴더>`는 가이드에서 이동 경로를 만들어 진행 모델에 재생한다(성공 기준 1의 오프라인 판정). PoE2 팩에는 `--game poe2`를 지정한다. 조건 조합마다 보이는 페이지의 `area`를 순서대로 지역 생성 이벤트로 만들고, 마을 왕복과 같은 지역 재진입을 끼운 변형도 검사한다. `optionals`의 켬·끔은 이 조건을 쓰는 가이드에서만 조합한다. 들어갈 때마다 표시 페이지의 지역이 그 지역인지 보고(마을 왕복 변형의 마을과 이미 지난 지역 복귀는 우회라 제외), 어긋나면 조합, 변형, 단계 `Id`, 지역을 출력하고 종료 코드 1로 끝낸다. 예전 실제 로그는 자동 진행 실패와 가이드 밖 이동을 가를 수 없어 재생하지 않는다(C10).
*   **익명화**: `datapack-build anonymize-log`는 `parse_line`이 인식한 지역 생성, `Web root:`, 레벨업 줄만 남긴다. 남긴 레벨업 줄의 캐릭터명은 등장 순서대로 `캐릭터1`처럼 일관된 가짜 이름으로 바꾼다. 마지막으로 전체 입력의 레벨업·사망·지역 들어옴/나감 시스템 메시지에서 모은 이름이 출력에 남아 있으면 실패한다. `/whois` 응답은 형식을 확인하지 않아 이름을 모으지 않고, 허용 목록에 없으므로 출력에서도 뺀다. 설계 당시 집계에서 세 로그의 다른 플레이어 지역 들어옴/나감 줄은 2,129줄이었다. 시험 자료는 익명화한 장면만 저장소에 넣는다.

### 6. 입력 처리

#### 6.1 훅 스레드

*   전용 스레드에 메시지 루프를 두고 `WH_KEYBOARD_LL`과 전경 감시(`SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)`)를 건다. `WH_MOUSE_LL`은 UI 스레드의 요청(스레드 메시지)에 따라 걸고 뗀다. 키별 판정 상태 기계(§6.2)도 이 스레드가 가진다. 따로 판정 스레드를 두지 않는다.
*   **키보드 콜백**은 할당하거나 기다리지 않는다. 우리 입력만 거르고, 게임 전경과 입력 모드에 따라 키를 판정하고 막는다. 막은 누름의 뗌은 전경과 모드가 바뀌어도 막고 상태 기계에 전달한다. 판정과 마감 처리는 같은 훅 스레드에서 한다. 패닉 때는 키를 게임에 전달하고, 채널이 가득 차면 넘침을 센다. API와 상수는 38번 `hook/`에 둔다.
*   훅은 좌우 수정키를 따로 기록해 합친 비트로 조회한다. 주 키 누름의 바인딩과 막음 여부는 자동 반복과 뗌까지 유지한다. 훅 설치·복구 때 물리 수정키 상태를 다시 읽는다(§6.2).
*   **전경 콜백**: 같은 스레드에서 불린다. 게임 전경 원자 변수를 바꾸고, 모든 상태 기계를 `Idle`로 되돌리고, UI에 "전경 바뀜"을 보낸다. "누름을 막은 키 집합"은 비우지 않는다(나중에 오는 뗌을 막아야 하므로). 게임이 다시 전경이 되면 키보드 훅을 떼었다가 다시 건다. Windows가 시간 초과로 훅을 조용히 지웠을 수 있기 때문이다(R2). 다시 걸 때도 모든 상태 기계를 `Idle`로 되돌린다. 훅이 없던 동안 뗌을 놓쳤을 수 있기 때문이다.
*   훅 스레드는 한 단계 높은 우선순위를 요청한다. 키 훅의 최초 설치가 실패하면 감시 타이머를 만들지 않고 스레드가 종료되며, 앱은 오류를 알리고 훅 없이 게임 연결을 유지한다. 설치 후에는 게임이 전경이고 마지막 훅 입력과 마지막 재설치가 모두 10초 이상 지났으면 예방적으로 다시 건다. 재설치가 실패한 경우에만 다음 감시 주기에 재시도한다. 디버그는 키 훅 오류를 표시하고, 마우스 훅 설치 실패는 그 오류를 덮지 않는다. 키 훅을 다시 거는 데 성공하면 오류가 사라진다.

#### 6.2 판정 상태 기계

길게 누르기가 있는 키(F3, F4, 길게 판정 지역의 omni-key)는 `core::input::KeyMachine` 타입을 쓰며 모두 훅 스레드의 인스턴스가 판정한다(§6.1). 가이드 패널의 `<`, `>` 버튼과 그 UI 스레드용 `KeyMachine`·GPUI 타이머는 UI 개편에서 없앴고, 수동 페이지 이동 입력은 F3/F4 훅 경로(`Session::apply_action`)만 남는다.

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> Down: 누름(t0), 마감 = t0 + long_press_ms
  Down --> Down: 자동 반복 누름(무시)
  Down --> Idle: 마감 전 뗌 / 짧게
  Down --> LongFired: 마감까지 뗌 없음 / 길게
  LongFired --> LongFired: 자동 반복 누름(무시)
  LongFired --> Idle: 뗌
  Down --> Idle: 전경 바뀜 또는 훅 다시 걸기(아무것도 내지 않음)
  LongFired --> Idle: 전경 바뀜 또는 훅 다시 걸기
```

*   시각은 `KBDLLHOOKSTRUCT.time`(밀리초, 32비트 순환)을 쓰고, 마감도 같은 시계(`GetTickCount`)로 잰다. 짧게·길게는 훅의 누름·뗌으로만 판정한다. `GetAsyncKeyState`는 훅 설치·복구 때 물리 수정키 상태를 다시 맞추는 데만 쓴다.
*   판정 결과는 순서대로 UI 스레드로 간다. UI 스레드는 받은 동작을 **하나도 버리지 않고 차례로** 진행에 적용한 뒤, 한 번만 다시 그리기를 요청한다(R2). 창은 새로 만들지 않는다.
*   "강제 다시 그리기" 디버그 스위치는 동작마다 다시 그리기를 요청한다. 성공 기준 2(b)를 이 스위치를 켠 채로도 시험한다.
*   길게 누르기 임계값은 원본 조작감을 유지한다(§0). 누르는 동안 반복 이동하는 방식으로 바꾸지 않는다.
*   그림 힌트 키는 고정 200ms와 뗌을 판정한다. 키의 누름·반복·뗌을 막고 짧게 눌렀을 때만 게임에 재생한다. `[timing] long_press_ms`와는 별개다(§3.9).

#### 6.3 디버그 표시

상태, 화면·감지, 진행, 최근 입력 네 묶음을 두 열 표(이름은 보조색, 값은 고정폭 글꼴)로 보인다. 상태에는 `키 입력 감시`, `놓친 입력`, `입력 모드`(기본/휠 넘기기와 마우스 감시 연결 여부), `omni-key 방식`, `게임 전경`, 로그 읽기·강제 다시 그리기를 둔다. 화면·감지에는 `게임 화면`(클라이언트 물리 크기·배율·SDR/HDR·캡처 방식)과 `마지막 감지`(시각과 결과)를, 진행에는 지역, 표시·최대 단계, `페이지 지역`(표시 페이지의 `area`), `마지막 로그 줄`(로그 시각)을 둔다. 최근 입력은 디버그 패널이 켜졌을 때의 게임 전경 키만 최신 순 20줄로 보인다. 열은 시각·키·누름/뗌·막음·동작이다. `KBDLLHOOKSTRUCT.time`은 `tick_ms()`와의 차이로 로컬 `HH:MM:SS.mmm`으로 환산하고, 키 이름이 없으면 `0x3A` 같은 16진 색인을 쓴다. 마지막 훅 이벤트 시각, 훅 재설치 횟수, 개인정보는 보이지 않는다. 줄은 순수 함수 `debug_sections`가 만든다(58번).

#### 6.4 입력 모드

| 모드 | 막는 키(스캔 코드) | 보기만 하는 키 | 마우스 훅 | 끝나는 조건 |
| --- | --- | --- | --- | --- |
| 기본 | F3, F4, omni-key(설정값), 그림 힌트 키, 범용 목록 키와 네 창 토글 키(설정한 경우). 아이템 링크 메뉴가 없으면 수정키 없는 `Esc`도 짧게/길게를 판정한다. omni-key가 CapsLock이면 켜짐 상태가 바뀌지 않는다. | — | 아이템 링크 메뉴와 ESC 메뉴에서만 바깥 클릭 관찰 | 해당 없음 |
| 트리 도식 | 기본 단축키 + 수정키 없는 `1`~`4`, `Q`, `E` | `Alt`: 누르는 동안 도식과 제목 줄을 함께 숨긴다 | 오른쪽 버튼 누름/뗌(끌기), 가운데 버튼 누름/뗌(초기화) | omni-key, `Esc`, 게임 패시브 트리 키(`game_passive_tree`, 기본 `P`), 게임 전경 상실, 마우스 훅 설치 실패 |
| 휠 넘기기 | 기본 + `Esc` | — | 휠 위/아래를 막음(기본 300ms 간격 제한). 획득함 팝업 위에서는 목록이 스크롤될 때의 휠과 왼쪽 버튼 누름을 통과시킨다. | `Esc`, omni-key, 범용 목록 키, 게임 전경 상실, 팝업 위 왼쪽 버튼 외 마우스 버튼 누름, 진입 또는 마지막 휠 입력 뒤 10초 무입력 |

*   Phase 1에는 omni-key 바인딩을 만들지 않으므로 모든 모드에서 게임에 전달한다. Phase 2부터 표의 omni-key 막기를 적용한다.
*   휠 넘기기 모드에서는 휠을 검색 문자열 변경에 쓴다. 같은 휠 입력이 게임에도 들어가지 않도록 `WH_MOUSE_LL`에서 막는다. 그래서 이 모드에서도 마우스 훅을 건다(C7).
*   트리 도식을 닫는 `Esc`와 게임 패시브 트리 키는 게임에도 그대로 넘긴다. 둘 다 게임 트리 창도 닫는 키이므로, 도식과 게임 창이 함께 닫힌다.
*   휠 넘기기 모드의 `Esc`는 막는다. 이 키를 게임에 전달하면 상인 창이 닫힌다. 원본이 이 경우 `Esc`를 게임에 넘기는지는 `[미검증]`이다(`modules/GUI.ahk:1326`의 안내 문구만 확인).
*   열린 아이템 링크 메뉴의 수정키 없는 `Esc`는 메뉴를 닫으면서 게임에도 전달한다. 열린 ESC 메뉴의 `Esc`는 누름·뗌을 막고 그 메뉴만 닫는다.
*   **기본 모드의 ESC.** 게임 전경에서 아이템 링크 메뉴 없이 수정키 없는 `Esc`를 누르면 소비한다. 250ms 전에 떼면 표시된 누름·뗌을 훅 스레드 메시지 루프에서 다시 보낸다. 탭 도중 또는 재생 직전에 수정키가 눌리면 재생하지 않는다. 250ms에 도달하면 게임에는 보내지 않고 커서 중심에 비활성 ESC 메뉴를 연다. 설정·가이드·화면 보정·타이머(켠 경우)는 클릭, 재시작·종료·가이드 선택·타이머 초기화는 길게 누른 뒤 보조 칸에서 놓아 고른다. 자세한 입력 우선순위와 표시·닫기 조건은 [ESC 메뉴와 설정 창 §2–3](2026-12-01-exile-ui-feel.md#2-esc)을 따른다.
*   훅은 종료 키·전경 상실·휠 모드의 클릭과 무입력 마감을 처리해 UI 응답 없이 기본 대응표로 돌아간다. 트리 도식(Phase 5)은 시간 제한과 주기 재감지를 두지 않으며, 막아 둔 마우스 버튼이 모두 떼어진 뒤 마우스 훅을 뗀다. Tree 모드에 진입할 때 마우스 훅 설치가 실패하면 훅이 그 모드를 끝내고 `HookEvent::ModeEnded(EndedMode::Tree)`를 보낸다.
*   감지 뒤 자료를 읽는 동안 기본 모드의 새 `Esc` 판정과 게임에 통과한 트리 종료 키는 모드의 갱신 번호를 바꿔 첫 표시를 취소한다. 범용 목록이 한 항목을 바로 붙여넣을 때도 도식을 먼저 닫는다. 전경 조정 작업은 실제 훅 모드가 Tree가 아니면 남은 도식 창을 닫는다.
*   트리 도식의 1~4는 누르고 있는 동안만 다른 화면을 보이는 키라서, 짧게/길게 판정 없이 누름과 뗌을 그대로 UI로 보낸다. `Q`와 `E`는 누를 때마다 이전·다음 트리 스펙으로 바꾼다(슬롯의 `tree_stage`, 범위 끝에서 멈춤). 원본과 같다(`modules/hotkeys.ahk:481-483`). `W` 전체 보기는 `6afe59e`에서 제거했다.
*   **권한**: 시작할 때 게임 프로세스의 `TokenElevation`을 확인한다(poe2-oracle `platform/elevation.rs`). 게임만 관리자 권한이면 "훅과 키 보내기가 막힙니다" 알림을 띄운다(R2).
*   **창 여닫기 키(UI 개편).** `toggle_guide`, `toggle_guide_select`, `toggle_settings`, `toggle_debug`는 기본 대응표의 공통 항목(`entries`)에 누름 동작(`PressRelease`)으로 들어가며 기본·트리 도식·휠 넘기기 대응표가 같은 기본 대응표를 복제하므로 어느 모드에서나 토글한다. 기본값은 빈 문자열이며 이때는 항목을 넣지 않는다(끔). 게임이 전경일 때 누르면 그 키를 게임에 넘기지 않고 창을 토글한다(뗌은 UI 쪽에서 무시한다). 설정 창이 활성인 동안에는 게임이 전경이 아니라 이 표가 동작하지 않으므로 창 자신이 키를 받는다(§10.2의 9).
*   **단축키 충돌.** 같은 키 조합을 다른 단축키에도 주거나 휠 종료 키 `Esc`를 지정하면 `BindingError::Conflict`다. PoE1에서는 트리 도식의 수정키 없는 `Q`·`E`와 윗줄 `1`~`4`에 사용자 단축키를 배정해도 같은 오류다. PoE2는 이 키를 예약하지 않는다. 게임 연결 때 충돌하면 `단축키 설정 오류`를 알리고 입력 훅을 시작하지 않는다.
*   **획득함 숫자 키(UI 개편).** 획득함 팝업이 보이고 게임이 전경일 때만 수정키 없는 윗줄 숫자 `1`~`9` 가운데 줄이 있는 번호를 훅이 가로채 그 줄의 체크를 바꾸고 게임에 넘기지 않는다. 줄이 없는 번호는 가로채지 않고 10번째 이후 줄은 번호가 없어 마우스로만 바꾼다. 같은 숫자에 창 토글 키가 있으면 팝업의 가로채기가 먼저지만, **Tree 모드에서는 전직 화면 키 `1`~`4`가 팝업보다 우선**한다. 팝업이 해당 숫자를 가로챌 때에는 채팅에도 들어가지 않는다(소유자 수용). 휠 넘기기와 팝업이 함께 있을 때 팝업 목록이 스크롤되지 않으면 휠 정책은 그대로다.

### 7. omni-key, 클립보드, 키 보내기

#### 7.1 Phase별 분기 표

이 표는 개발 Phase마다 추가되는 동작을 나타낸다. v1의 최종 동작은 Phase 5 행이다. Phase 6 행은 v1 이후 동작이다. 개발 Phase를 고르는 실행 옵션이나 Cargo feature는 만들지 않는다.

| Phase | omni-key를 누르면 |
| --- | --- |
| 1 | 대응하지 않는다. 키가 게임으로 간다. |
| 2, 3 | 캡처 → 보정된 Search-Strings 창을 파일 순서대로 비교 → 첫 일치 창의 목록(항목이 하나면 바로 붙여넣기). 일치가 없으면 아무것도 붙여넣지 않고 "감지 실패" 알림과 직접 고르는 목록을 띄운다. |
| 4 | 마지막 로그 지역이 마을, 은신처, `1_3_17_1`이면 `omni_long_press_ms`(기본 200ms) 판정: 199ms 뗌은 짧게(Phase 2 흐름), 200ms 도달은 길게(Phase 4 당시에는 상인 정규식 메뉴, UI 개편 뒤에는 메뉴 없이 구매 문자열 바로 붙여넣기와 획득함 팝업, §12). 그 밖의 지역이나 지역 없음은 누르는 즉시 Phase 2 흐름이며 늦은 길게가 없다. 범용 목록 키는 항상 즉시이고 휠 중 omni는 모드 종료만 한다. |
| UI 개편 | omni-key 지역 판정이 `1_1_1`(황혼의 해안)이면 감지·검색 대신 가이드 선택 창을 열거나 닫는다. 아직 로그 지역을 관측하지 않았다면 슬롯의 저장 지역을 쓴다. 해안은 즉시형(`OmniProfile::Immediate`)이다. Phase 5부터 해안에서도 아이템·트리 확인이 먼저이고, 둘 다 해당하지 않을 때 가이드 선택으로 간다. 이미 열린 가이드 선택 창에서는 omni-key가 닫기만 한다. |
| 5 | `Immediate`의 `Press` 또는 `ShortLong`의 `Pending`(누름)에서 Ctrl+C 복사와 화면 감지를 동시에 시작한다. 한국어 아이템 글에서 젬을 찾고 `omni_long_press_ms` 이상 눌렀을 때만 젬 링크를 열며 구매하지 않는다. v1에서는 젬을 짧게 누르면 화면 분기로 갔으나 Phase 6부터는 [아이템 링크 메뉴 설계 §7.1](2026-11-26-phase6-context-menu.md#71-omni-분기)을 따른다. 화면 분기는 트리 창 → 마을·은신처·도서관의 길게(구매) → Search-Strings 순서다. 해안에서는 마지막 Search-Strings 대신 가이드 선택으로 간다. 한 누름에서 분기 결과는 하나만 확정하며 Ctrl+C와 붙여넣기는 각각 최대 한 번이다. |
| 6 | [아이템 링크 메뉴 설계 §7.1](2026-11-26-phase6-context-menu.md#71-omni-분기): 복사한 글이 아이템이면 화면 감지 결과를 버린다. 젬 위에서 길게 누르면 젬 링크, 짧게 누르면 아이템 링크 메뉴로 간다. 그 밖의 아이템은 누름 길이를 기다리지 않고 메뉴를 판정한다. 항목이 없으면 아무것도 하지 않는다. 복사가 비었거나 아이템 글이 아니면 기존 화면 분기로 간다. |

*   **범용 목록 키**(Phase 2부터, `[hotkeys] universal`): 캡처와 감지 없이 `universal` 목록을 띄운다(항목이 하나면 바로 붙여넣기). omni-key의 분기와 따로 동작하고, 누르는 즉시 판정한다. `universal` 목록이 없거나 항목이 비었으면 아무것도 붙여넣지 않고 알린다. 상인 창처럼 화면으로 구별할 필요가 없는 문자열을 위한 길이다.
*   분기 순서는 원본과 같다. 아이템이 먼저이고, 화면 확인은 트리 창부터 한다(`modules/omni-key.ahk:1-115`, `:118-217`).
*   Phase 5에서는 Ctrl+C 대기(`copy_wait_ms`, 기본 100ms)와 캡처를 동시에 한다. 순서대로 하면 아이템이 아닐 때마다 Search-Strings가 최대 100ms 늦어진다. Ctrl+C가 캡처 결과에 영향을 주지 않는지는 `[미검증]`이다. Phase 5 실기 점검에서 확인한다.
*   은신처는 `Id`에 `Hideout`이 들어간 지역이다(Q21).
*   `1_3_17_1`은 3막 도서관이다(`data/english/[leveltracker] areas.json:278-281`). 시오사에게 젬을 살 때 상인 정규식을 쓸 수 있도록, 원본처럼 이 지역도 길게 누르기 판정에 넣는다(`modules/omni-key.ahk:207-217`, [`research/repo_exile_ui_harvest.md:180`](../../research/repo_exile_ui_harvest.md)).
*   **프로필 책임.** `core::input::OmniProfile { Immediate, ShortLong }`가 판정 방식이고 `platform`의 훅은 원자 값(`HookHandle::set_omni_profile`)으로 읽는다. 훅은 새 누름 때 바인딩을 고정하므로 누르는 동안 프로필이 바뀌어도 그 누름은 처음 방식으로 끝난다. 지역→프로필 판정(`app/src/omni.rs::omni_profile`)과 활성화는 `app`의 몫이다. 입력은 가이드의 표시 단계 지역이나 막이 아니라 **앱이 마지막으로 관측한 로그 지역**이다. 이 값은 슬롯 전환·조건 초기화·현재 슬롯 가져오기로 지워지지 않으며 게임 재연결 시 프로필을 정한다. 앱 시작 후 로그 지역을 한 번도 관측하지 않았을 때만 활성 슬롯에 저장된 `last_area`를 대신 쓴다. 보정 화면이 열려 있으면 omni를 막는다.
*   **훅 시각과 합류(Phase 5).** `HookEvent::Action { action, at }`의 `at`은 물리 키 입력 또는 훅 마감 시각이다. 젬 링크의 누름 길이는 이 시각으로 잰다. 요청 번호와 전경 세대가 맞는 결과만 합류시킨다. 화면 분기 직전 크기·배율·HDR 등 캡처 맥락이 바뀌거나 읽을 수 없으면 불일치(`NoMatch`)로 간주하지 않는다. 그 요청은 구매·붙여넣기·메뉴·알림 없이 끝낸다.

#### 7.2 클립보드 저장과 복원

`platform::clipboard`는 poe2-oracle의 대기·복원 순서와 개인정보 보호 규칙을 따른다. 원본의 내용 읽기·쓰기는 GPUI를 쓰지만, 이 프로그램은 `platform`의 Win32 API로 구현한다([`research/oracle_research.md:128–130`](../../research/oracle_research.md)).

붙여넣기 전에는 수정키가 모두 떼어지기를 기다린다. 클립보드는 지원하는 텍스트·이미지 형식만 보존한다. 우리가 넣은 내용이 그대로 있을 때만 복원한다. 폴링 간격·제한 시간·복원 지연과 Win32 호출은 42번에 둔다.

**Ctrl+C 복사(Phase 5).** 저장물과 기준 변경 번호를 같은 `OpenClipboard` 세션에서 얻는다. 송신 직전 번호가 다르면 보내지 않는다. 송신 뒤에는 `copy_wait_ms`까지 변경을 기다리되 취소를 확인하면 복원 대기를 최대 120ms로 줄인다. 읽기 세션 안에서 `GetClipboardOwner`를 확인한다. 소유 창이 게임 PID의 창이 아니면 읽거나 복원하지 않고 `Copied { text: None }`을 돌려준다. 게임 창이거나 소유 창이 NULL이면 개인정보 표시를 먼저 확인하고 읽는다. 지연 렌더링까지 끝난 그 세션의 번호를 복원 토큰으로 쓰며 복원 세션에서도 번호가 같아야 복원한다. **게임과 다른 앱이 모두 NULL 소유자로 쓰면 출처를 구분할 수 없다.**

개인정보로 표시된 클립보드 내용은 일반 텍스트로 저장하거나 복원하지 않는다. 원본처럼 `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`, `CanUploadToCloudClipboard` 표시를 확인한다. 붙여넣기용 텍스트에도 클립보드 기록·클라우드 업로드를 제외하는 개인정보 보호 표시를 붙인다([`research/oracle_research.md:130`](../../research/oracle_research.md)).

#### 7.3 `SendInput` 순서

Search-Strings와 상인 정규식은 Ctrl+F → Delete → Ctrl+V 순서로 보내고 Enter는 보내지 않는다. 대기 시간은 설정을 따른다. 우리 입력에는 표시를 붙여 키 훅에서 다시 처리하지 않는다. 호출 순서는 43번에 둔다.

**Enter 관문 이력.** 실기 확인 전에는 붙여넣기 뒤 Enter를 보내는 순서를 기준으로 삼았다. 일반 상태, 채팅 입력 열림, Ctrl+F 포커스 실패를 기능별로 확인하고, Enter가 필요하면서 채팅 전송을 막을 수 없으면 소유자가 범위를 다시 정하기로 했다.

*   **Search-Strings 관문 결과(소유자, 2026-11-11)**: 일반 상태에서 Enter 없이 강조가 적용되고, 채팅 입력이 열린 상태에서는 당시 앱이 보낸 Enter가 문자열을 채팅으로 전송했다. 그래서 송신 순서에서 Enter를 뺐다(43번). Enter를 뺀 순서에서 채팅 열림·포커스 실패 두 상태는 [선택 점검 (Phase 2B)](../ingame-checklist.md#선택-점검-phase-2b)에 남아 [미검증]이다.
*   **상인 정규식(Phase 4)**: Search-Strings와 같은 `PasteWorker` 순서와 전경 재확인·조건부 복원을 쓴다. Enter를 추정으로 다시 넣거나 켜고 끄는 설정을 만들지 않는다. 게임 판정은 필수 7단계로 한정한다(소유자, 2026-11-20). 필수 점검 3번에서 상인 검색·강조와 채팅 오전송 여부를 보며, 일반·채팅 열림·Ctrl+F 포커스 실패를 따로 보는 세 상태는 [Phase 4 선택 점검](../ingame-checklist.md#선택-점검)에 남아 모두 [미검증]이다. 선택 점검은 판정을 막지 않는다.

*   omni-key 한 번에 붙여넣기는 최대 한 번, 휠 한 칸에 한 번이다. "키 한 번에 동작 한 번"을 넘지 않는다(Q15).

#### 7.4 한국어 아이템 글 해석(Phase 5)

*   구분선 `--------`으로 나뉜 첫 덩어리에서 `ClientStrings.ItemDisplayStringClass`와 `ItemDisplayStringRarity`의 한국어 값에 `": "`를 붙인 라벨을 찾는다. 종류 이름은 `ItemClasses`의 한국어 이름으로 맞추고, 아이템 이름은 희귀도 바로 다음 줄에서 읽는다.
*   젬 종류이면 젬 이름을 한국어로 맞춰 `GemId`를 고른다(여럿이면 §2.3 표의 순서로 고름). 슬롯 PoB에서 선택한 스킬 세트의 활성 묶음 중 그 젬이 든 묶음을 보인다(64번). 젬 링크 안내는 원본 동작을 참고한다([`research/repo_exile_ui_harvest.md:153`](../../research/repo_exile_ui_harvest.md)).
*   비영어 클라이언트에 두 번째 Ctrl+C를 보내던 동작은 원본 16503판에서 꺼져 있다([아이템 링크 메뉴 설계 §1.1](2026-11-26-phase6-context-menu.md#11-원본이-한국어에서-동작하지-않은-이유정적-확인)). 여기서도 한 누름에 Ctrl+C는 최대 한 번이다. 확장한 아이템 글 해석은 [같은 설계 §7.2](2026-11-26-phase6-context-menu.md#72-아이템-글-해석-확장coreitem_text)를 따른다.

### 8. 화면 감지와 캡처

*   **캡처 인터페이스**: `platform::capture`는 게임 클라이언트 영역의 물리 픽셀 사각형을 BGRA8 이미지로 돌려준다. P0-3의 네 방식 비교 뒤 WGC를 채택해 그 방식만 남겼다(소유자, 2026-11-11, Q10).
*   **비교(`core::detect`)**: 저장한 사각형을 사방 8픽셀 넓히고 클라이언트 영역과 겹치는 범위에서 기준 이미지를 밀어 가며 비교한다. 모든 픽셀의 B·G·R 채널 차이가 `tolerance`(기본 15, `modules/screen-checks.ahk:55`) 이하이면 일치로 본다. 알파는 무시한다. 처음 일치한 창을 쓴다. v1은 이 픽셀 비교 하나만 쓰며 상관도·불일치 비율 판정을 추가하지 않는다. 움직이는 내용이 섞이면 고정 영역으로 다시 보정한다.
*   **검사 순서**: 트리 창(Phase 5) → `search_strings.toml`의 목록 순서(`universal` 제외). 원본도 처음 일치한 목록을 연다(`modules/omni-key.ahk:207-243`).
*   **기준 영역 고르기**: 같은 종류의 창이 여럿이면(상인마다 이름이 다른 상인 창) 이름이 아니라 그 종류의 창에 공통인 고정 영역을 고른다. 그래야 한 목록이 그 종류 전체에 맞는다. P0-3의 상인 창 측정은 끝났으며, 같은 영역이 다른 상인에게도 일치하는지는 후속 점검으로 남았다. 2026-12-01 Phase 2B 필수 점검에서 같은 보정으로 다른 상인의 `구입` 창을 감지해 통과했다([Phase 2 결과](../phase2-results.md)).
*   **보정 메타데이터**(`state\calibration.json`, 형식 2): 이미지마다 캡처 방식, HDR 상태, 클라이언트 크기(물리 픽셀), 배율, 보정 시각을 적는다. 같은 대상도 이 맥락마다 따로 저장해, 맥락 조합마다 한 번만 보정하고 돌아가면 예전 보정을 쓴다. 같은 대상·같은 맥락으로 저장하면 그 항목만 바꾸고, 조회와 `필요` 판정은 지금 맥락과 같은 보정을 찾는다. 지금 맥락과 같은 보정이 없으면 무효로 표시하고 "다시 보정 필요"를 보인다(R3). 오래된 맥락의 보정을 지우는 화면은 만들지 않았다. HDR 상태는 DXGI 출력의 색 공간으로 판단한다.
*   **보정 화면("이 영역 캡처")**: 검색 목록의 `화면 보정`이나 트레이 메뉴로 들어가 **보정 대상을 먼저 고른다**(`필요` 표시, 59번). 게임 클라이언트 전체를 찍어 멈춘 화면을 상호작용 창에 띄우고 검정 55% 막으로 덮되 고른 영역은 원래 밝기로 두며 십자 커서를 쓴다. 사용자가 왼쪽 버튼으로 끌어 사각형을 그리고 조작 창의 `저장`을 누르면 PNG와 사각형을 저장한다. 저장하는 PNG는 막이 아니라 멈춘 원본에서 자른다. 대상은 `search_strings.toml`의 목록 `id`(`universal` 제외)와 패시브 트리 창의 예약 `id = passive_tree`다. 이 ID는 검색 목록 이름으로 쓸 수 없다. 두 종류 모두 같은 보정 자료를 저장하므로 글자 입력이 필요 없다.
*   **좌표**: 게임 관련 좌표는 모두 물리 픽셀이다. GPUI 논리 픽셀로 바꾸는 함수는 `core::geometry` 한 곳에만 두고, 배율 값은 `platform`이 `GetDpiForWindow`로 준다(R3).
*   **감지 실패 저장**: `[debug] save_failed_captures`를 켜면 실제 비교를 했지만 일치한 목록이 없을 때만 비교한 사각형(보정 영역에서 사방 8픽셀 확장)을 `logs\failed-captures\`에 저장한다. 전체 화면은 저장하지 않으나 부분 이미지에도 개인정보가 남을 수 있다.

### 9. PoB와 트리 도식

#### 9.1 가져오기

*   **입력**: 설정 창 `가이드` 항목의 현재 슬롯 교체·새 슬롯 가져오기와 가이드 선택 창의 `PoB 가져오기`(첫 빈 번호에 새 캐릭터)가 클립보드를 읽는다. 글자 입력 칸은 쓰지 않는다. Phase 4의 슬롯 화면 "클립보드에서 가져오기" 버튼을 이 두 곳이 대신한다.
*   **pobb.in 링크**: `^https?://pobb\.in/(u/[^/]+/)?([A-Za-z0-9_-]+)/?$`에 맞으면 `https://pobb.in/<id>/raw` 또는 `/u/<이름>/<id>/raw`를 받는다. 사용자 이름은 한 경로 segment로 인코딩한다. 이 주소는 pasteofexile README의 Public API에 적혀 있다(커밋 `db72ade`, `README.md:53-63`). README는 앱 식별과 연락처를 권하지만 **소유자 결정(2026-11-17)**에 따라 `User-Agent`는 `Exile-GPUI/<버전>`만 보내고 연락처는 넣지 않는다. 이는 문서 권고와 다른 소유자 선택이다. URL처럼 시작하지만 위 패턴과 완전히 맞지 않으면 `InvalidLink`이며 다른 호스트를 요청하지 않는다. 시간 제한 10초, 크기 제한 2MiB다. 네트워크는 이때만 쓴다(D25).
*   **코드 풀기**: 앞뒤의 ASCII 공백을 지운다. URL-safe base64를 패딩 유무와 상관없이 풀고, 표준 base64도 받는다. zlib을 풀 때 64MiB 제한을 둔다. `<`로 시작하면 XML 원문으로 본다. 제한값은 copilot과 같다(`copilot:crates/pob_import/src/decode.rs:14-101`).
*   **XML**: `Build`의 직업과 전직, 밴딧, `SkillSet`(제목, 묶음, 사용 여부, 젬), `Spec`(제목, `treeVersion`, `nodes`, `masteryEffects`)을 읽는다. DTD와 사용자 정의 엔티티 확장을 허용하지 않는다.
*   `SkillSet` 없이 `Skills` 바로 아래 `Skill`만 있는 옛 XML은 v1에서 지원하지 않는다. "옛 PoB 형식은 지원하지 않습니다. 현재 PoB Community에서 다시 내보내 주세요"라는 스킬 세트 없음 오류를 낸다.
*   **젬 맞추기**: `nameSpec`이 정확히 맞는지 먼저 보고, 다음으로 `nameSpec + " Support"`를 본다. `Royale`이 든 `Id`는 뺀다. 같은 이름이 여럿이면 퀘스트/상인 데이터에 있는 것, 요구 레벨이 낮은 것, `Id`가 사전순으로 앞인 것 순으로 고른다(`copilot:crates/pob_import/src/parse.rs:165-193`, `copilot:crates/content/src/game_data.rs:121-157`).
*   **오류 종류**: 빈 입력, pobb.in 링크 아님, 네트워크(시간 초과, 연결 실패), 없는 링크(404), 크기 초과, base64(위치), zlib, XML(줄, 열), 스킬 세트 없음. 모르는 젬 이름은 경고 목록으로 보인다. 네트워크 실패에는 "링크에서 코드를 받지 못함, 코드를 직접 붙여넣어 주세요"를 보인다(R8).
*   **스킬 세트 순서와 고정 픽스처**: SkillSet은 XML에 나온 순서대로 보존하며 id나 제목으로 재정렬하지 않고, 슬롯의 `skill_set_selection[i]`가 같은 위치를 쓴다. 고정 픽스처의 id 순서는 `[6,7,8,4,5,1,3,2,9]`이고 `activeSkillSet` id 1은 위치 5다. G3의 1막 시험은 위치 0(id 6)을 따로 고른다. 새 가져오기는 활성 id를 처음 선택에 쓰지 않고 모든 세트와 트리를 체크한다(UI 개편). 직업·전직은 `Build` 값을 쓰며 마지막 Spec의 다른 전직으로 덮어쓰지 않는다. 중복 SkillSet id는 위치 있는 XML 오류다.

#### 9.2 `treeVersion` → GGG 태그

*   PoB의 값은 `3_29`, `3_29_ruthless`, `3_25_alternate`, `3_25_ruthless_alternate` 같은 모양이다. 목록은 PoB `src/GameVersions.lua`의 `treeVersionList`에 있다(커밋 `3dbca44`).
*   `^(\d+)_(\d+)(_ruthless)?(_alternate)?$`로 나눈다. 변형이 붙어 있으면 "지원하지 않는 트리 종류"를 알린다(v1).
*   `tree/index.json`의 `{ "3_30": { "tag": "3.30.0", "file": "3.30.0/data.json" } }`로 찾는다. `file`은 `tree/` 기준 상대 경로다. 인덱스에 없고 `tree/changes.json`(§2.7)에 있는 버전은 `target` 자료로 대신 그린다. 헤더에 `3.28 → 3.30`을 보이고, 그린 노드 중 바뀐 노드에 고리를 두른다. 본 화면의 헤더에는 누락된 노드와 바뀐 노드가 있으면 각각 `누락 N`과 `변경 N`을 표시하고, 둘 중 하나라도 있으면 `새 PoB 필요`를 함께 경고한다. 저장된 슬롯의 PoB 원문·진행·선택은 바꾸지 않는다. 둘 다 없으면 "트리 버전 3.27이 데이터 팩에 없음(있는 버전: 3.30, 3.29)"을 알린다(R8).
*   같은 리그 버전(`x.y`) 안에서 PoB가 쓴 트리가 데이터 팩 태그와 다를 수 있다(예: `3.25.0`과 `3.25.3d`). 그래서 본 화면은 데이터에 없는 비클러스터 노드 번호를 세어서 경고하고, 있는 노드만 그린다(§9.3). 얼마나 자주 생기는지는 `[미검증]`이다.
*   v1은 데이터 팩의 명시적 대응표를 쓴다. PoB 버전 문자열에서 파일 경로를 추측하는 방식은 변형 트리를 잘못 고를 수 있어 쓰지 않는다.

#### 9.3 노드 집합

현재 집합 `C`는 슬롯의 `tree_stage`를 기준으로 고른 트리 스펙이고, 이전 집합 `P`는 **선택한 스펙 중 바로 앞**의 집합이다(그런 스펙이 없으면 빈 집합). `tree_stage`는 PoB 문서 위치다. 그 자리가 선택되지 않았으면 다음 선택으로, 다음이 없으면 마지막 선택으로 맞춘다. PoB를 가져오면 `tree_stage`는 0(첫 트리 스펙)이고, 도식에서 `Q`/`E`로 바꾸면 그 슬롯에 저장한다(§6.4).

*   **제외**: 노드 번호가 `65536` 이상이거나 GGG 자료에 `expansionJewel.parent`가 있으면 클러스터 주얼 노드로 제외한다(Q22 답). 본 화면에서 두 스펙의 합집합 중 자료에 없는 번호를 셀 때도 클러스터 번호는 제외한다.
*   **본 화면**(전직 노드 제외): 새로 찍을 = `(C − P)` ∪ 양쪽에 다 있지만 특화 효과가 바뀐 특화 노드(초록), 유지 = `(P ∩ C)`에서 새로 찍을 특화 노드를 뺀 집합(흰색), 뺄 = `P − C`(빨강). 원본 색과 같다(`:2874-2888`, `:2962-2991`).
*   **전직 화면**(`1`~`4`를 누르고 있는 동안): 원본 규칙(`modules/leveling tracker.ahk:2858-2864`)을 따른다. 스펙마다 전직 노드(`ascendancyName`이 있고 `isBloodline`이 아닌 노드)의 수에서 **시작 노드가 아니면서** `isMultipleChoiceOption` 또는 `isFreeAllocate`인 노드만 빼고 2로 나눈 몫을 `lab`이라 한다. `isFreeAllocate`는 `3.30.0`·`3.29.1` 두 태그에 없어 `false`로 읽는다. 화면 `n`은 PoB 문서 순서에서 `lab == n`인 첫 트리 스펙의 전직 노드를 화면 `n−1`과 같은 규칙으로 비교한다(앞 단계가 없으면 빈 집합).
*   이 계산은 `core::tree`의 순수 함수다. 성공 기준 6 앞부분은 픽스처로 집합이 정확히 같은지 검사한다.
*   **트리 선택.** 슬롯의 `tree_selection`(PoB 트리 스펙 문서 순서)이 체크한 트리만 `Q`/`E`가 넘긴다. 새 PoB는 모든 트리를 체크한다. 길이가 PoB 트리 수와 다르면 오류를 알리고 도식을 열지 않는다.
*   본 화면에서 이전 선택 스펙과 현재 스펙의 `treeVersion`이 다르면 `이전 트리 스펙의 버전이 현재와 다릅니다` 한 건만 알리고 해당 비교를 열지 않는다. 전직 후보는 체크 여부와 무관하게 현재 버전 문자열과 같은 스펙만 쓴다.

#### 9.4 위치 계산과 그리기

*   노드 위치는 GGG 그룹·궤도 데이터와 데이터 팩의 각도 표로 계산한다. 계산식은 30번 `tree/layout.rs`에 둔다.
*   양 끝 노드를 모두 그릴 때만 연결선도 그린다. 같은 묶음의 같은 원(궤도 0 제외)에 있는 두 노드는 묶음 중심을 기준으로 짧은 원호(최대 180°)로 잇고, 나머지는 직선으로 잇는다. 노드 크기(트리 좌표 기준 반지름)는 원본 값을 쓴다: 직업 시작 200, 특화 100, 키스톤 100, 주요 60, 일반 40, 연결선 두께 10(`modules/leveling tracker.ahk:2759`).
*   숙련 노드 가운데에 PoB에서 고른 효과의 순번(1부터)을 표시한다. 유지·추가는 현재 스펙, 제거는 이전 스펙을 쓰며, 고른 효과가 없거나 자료의 목록에 없으면 숫자를 생략한다. 숫자 크기와 투명도는 도식을 따르며, 도식이 아주 작으면(글자 크기 물리 8px 미만) 번호를 생략한다.
*   보기 범위는 그릴 노드와 연결선을 감싸도록 맞춘다. 게임이 전경이고 트리 도식 모드인 동안 오른쪽·가운데 버튼의 누름/뗌은 커서 위치와 무관하게 막는다. 오른쪽 끌기는 창 위치를 바꾸며, `Ctrl`+휠은 시작 노드의 화면 자리를 유지하며 배율을 바꾼다(40~200%). 창 크기와 위치는 클라이언트나 모니터 영역으로 제한하지 않으며, 창 위치는 물리 픽셀로 `state\app.json`에 저장한다. 화면 밖으로 옮겼더라도 가운데 버튼을 누르면 위치와 배율을 클라이언트 가운데와 100%로 되돌려 저장한다(성공 기준 6, 51번). `tree_stage`와 비교 집합은 바꾸지 않는다. 막은 누름의 뗌은 모드가 끝나도 짝을 맞춰 막는다.
*   제목 줄은 도식과 별개인 클릭 통과 창에 스펙 제목, 단계, 대체 버전, 경고를 표시하고 전직 보기 중에는 `전직 1`~`전직 4`도 표시한다. 게임 클라이언트 위쪽 가운데에 고정하며, 도식을 옮기거나 확대해도 따라가지 않는다. 너비는 내용에 맞추되 클라이언트 너비를 넘지 않으며, 높이는 글꼴 크기에 비례한다. 도식과 함께 표시·숨김·닫기 및 투명도 조절을 적용한다. 도식 아래쪽에는 범례나 배율·투명도 표시 줄을 두지 않는다.
*   오른쪽 버튼 이벤트에는 훅에서 받은 물리 점을 담는다. 누름·뗌의 두 점으로 최종 이동량을 계산하며, 중간 배치만 16ms 간격으로 커서를 읽는다.
*   GPUI 경로 그리기로 시작한다. Phase 5 트리 도식을 켠 측정이 P0-1과 같은 평균 프레임 시간 증가 0.5ms 기준을 넘고 GPUI 경로 최적화로 해결되지 않으면 `tiny-skia` 비트맵으로 바꾼다(R8). 이 전환의 실효성은 `[미검증]`이다.

### 10. 오버레이 창과 HWND 경계(Q8)

#### 10.1 창 목록

| 창 | 모드 | Phase |
| --- | --- | --- |
| 가이드 패널(버튼·스크롤 없음, 내용 높이에 맞춤, 설정에 따라 타이머 표시) | 클릭 통과 | 1, UI 개편과 캠페인 타이머에서 바뀜 |
| 그림 힌트(가이드 위 또는 아래, 키를 누르는 동안만 표시) | 클릭 통과 | v1 이후(§3.9) |
| 지역 배치 그림(게임 창 왼쪽 세로 한 줄, 키를 누르는 동안만 표시) | 클릭 통과 | v1 이후(§3.11) |
| 미궁 배치 오버레이(게임 클라이언트 아래 가운데, 키를 누르는 동안만 표시) | 상호작용 | v1 이후(§3.12) |
| 디버그 패널(네 묶음 두 열 표, 스크롤 없음) | 클릭 통과 | 1, UI 개편에서 바뀜 |
| 짧은 알림(버튼 없음, 커서 바로 위) | 클릭 통과 | UI 개편 |
| 선택 알림(버튼이 있음, 오른쪽 위쪽 22% 자리, `✕` 없음) | 상호작용 | UI 개편 |
| Search-Strings 목록, 감지 실패·전체 목록(`가이드 선택`·`화면 보정` 줄), 보정 화면(대상 목록, 조작 창) | 상호작용 | 2, UI 개편에서 바뀜 |
| 가이드 선택 창(캐릭터 고르기, PoB 가져오기) | 상호작용 | UI 개편 |
| 획득함 팝업(구매 대상 젬 체크, 끌어서 이동) | 상호작용 | UI 개편 |
| 설정 창(`일반`·`클라이언트`·`단축키`·`화면 감지`·`가이드`, 한 줄 입력) | 활성 도구 창(오버레이가 아님) | UI 개편, 통합 설정, ESC 메뉴와 설정 창 재구성 |
| 트리 도식, 젬 링크 안내 | 클릭 통과(트리 도식 끌기는 마우스 훅) | 5 |
| 트리 제목 줄(게임 클라이언트 위쪽 가운데) | 클릭 통과 | 5 |
| ESC 메뉴(설정·가이드·화면 보정·타이머와 보조 칸) | 상호작용 | ESC 메뉴와 설정 창 재구성, 캠페인 타이머 |
| 알림 영역 아이콘(설정, 설정 폴더 열기, 화면 보정, 디버그 패널 켜기/끄기, 로그 읽기 멈춤/계속, 종료) | 해당 없음 | 1, UI 개편에서 바뀜 |

*   **UI 개편에서 없앤 창**: 슬롯 화면과 상인 정규식 메뉴(Phase 4), 오른쪽 아래 고정 알림 창(스크롤, 모든 알림에 `닫기`)이다. 가이드의 `<` `?` `>` 버튼과 벡터 아이콘도 없앴다.
*   **클릭 통과 모드**: `WS_EX_LAYERED | WS_EX_TRANSPARENT`를 함께 켠다. 클릭이 게임으로 간다.
*   **상호작용 모드**: 클릭을 받지만 `WS_EX_NOACTIVATE`와 `WM_MOUSEACTIVATE → MA_NOACTIVATE` 때문에 게임이 전경으로 남는다(`oracle:crates/poe2-oracle/src/platform/win32.rs:418-443`, `:760-762`).
*   게임 중 오버레이에는 글자 입력이 없다. 그래서 오버레이는 `SetForegroundWindow`를 부르지 않는다. 글자 입력(한글 IME)이 있는 창은 일반 설정 창 하나뿐이며 활성화 예외와 입력 칸은 §10.2의 9와 61번에 있다. poe2-oracle `ui/text_area.rs`는 가져오지 않는다.

#### 10.2 창 처리 규칙

1.  GPUI가 창을 만들기 전에 프로세스가 Per-Monitor V2 DPI 인식이어야 한다. 고정 GPUI의 기본 기능 `windows-manifest`가 실행 파일에 이 선언이 든 매니페스트를 넣으므로(`zed:crates/gpui/resources/windows/gpui.manifest.xml`) 보통은 이미 설정되어 있다. 시작 코드(`platform::dpi::enable_per_monitor_v2`)는 실제 상태가 Per-Monitor V2가 아닐 때만 `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`를 부르고, 그래도 실패하면 경고를 남긴다. 이미 설정된 프로세스에서 이 호출은 `E_ACCESSDENIED`로 실패하므로 설정 여부를 먼저 본다. poe2-oracle은 시작 코드에서 설정한다([`research/oracle_research.md:110-117`](../../research/oracle_research.md)).
2.  `PopUp` 창에는 작업 표시줄 단추가 없다. 그래서 알림 영역 아이콘(`tray-icon` 0.25)을 두어 종료와 설정 창 열기 등을 제공한다. 이것이 없으면 프로그램을 작업 관리자로만 끌 수 있다. poe2-oracle도 같은 이유로 둔다(`oracle:crates/poe2-oracle/Cargo.toml`, `tray-icon` 항목 주석).
3.  오버레이 창은 투명하고 제목 표시줄이 없으며, 처음에는 숨긴 채 만들고 전경을 가져가지 않는다. GPUI 옵션은 51번에 둔다. 일반 설정 창은 예외다(9).
4.  `app`은 HWND를 `platform`에 넘긴다. 처음 보이기 전에 `platform`이 테두리·모드·비활성 스타일을 적용한다. 호출 순서는 35번과 51번에 둔다.
5.  `SetWindowPos`, `ShowWindow`처럼 메시지를 동기로 일으키는 호출은 `App` 대여 밖으로 미룬다. 대기열에 넣고 `app`이 `cx.spawn`한 전경 실행기 작업에서 실행한다. `App::defer` 콜백은 쓰지 않는다. `Effect::Defer`는 `flush_effects` 안에서 `App` 대여를 쥔 채 돌아서, 그 안의 동기 메시지가 GPUI의 `on_resize`/`on_moved`를 `RefCell already borrowed`로 버리게 한다(`zed:crates/gpui/src/app.rs:2275-2301`; 대여를 쥔 채 효과를 비우는 경로 `App::update` → `finish_update` → `flush_effects`는 `:1456-1473`, `Effect::Defer` 실행은 `:2436-2438`, `AsyncApp::update`는 `zed:crates/gpui/src/app/async_context.rs:176-179`; 실행으로 확인). 같은 이유로 `adopt`와 첫 `show`도 `open_overlay` 안이 아니라 그 작업에서 한다(`oracle:…/platform/win32.rs:302-318`은 참고일 뿐이다).
6.  보이기와 숨기기는 게임의 전경을 가져가지 않는다. 구현 순서는 35번에 둔다. 게임 중 오버레이(가이드, 디버그, 알림, 검색 목록, 보정, 가이드 선택 창, 획득함 팝업)는 게임에 연결되어 있고 게임이 전경일 때만 보이며, 가이드는 `guide_open`이 참일 때, 디버그는 토글이 켜진 경우, 알림은 남은 알림이 있는 경우에만 보인다. 연결 직후와 전경 상실 중에는 숨김을 유지하고, 복귀 시 최신 조건을 한 전경 작업에서 순서대로 적용해 이전 표시 요청이 나중 상태를 덮지 않게 한다.
7.  GPUI의 창 활성화 API는 부르지 않는다. 활성화할 때 가짜 Alt를 보내고, 그 Alt가 게임에 들어가기 때문이다(`zed:crates/gpui_windows/src/window.rs:817-869`, R1). 일반 설정 창도 GPUI 활성화 API를 쓰지 않는다(9).
8.  **`platform::window` API**(의사 코드): `adopt(hwnd, mode)`, `set_mode(hwnd, Passive | Interactive)`, `place(hwnd, PhysicalRect)`(미룸), `show(hwnd)`, `hide(hwnd)`, `exclude_from_capture(hwnd, bool)`, ESC 메뉴 경계의 `monitor_rect(hwnd)`, 설정 창 전용 `show_settings_window(hwnd)`·`activate_game_after_settings(hwnd)`·`settings_work_area(near)`. Win32 창 처리는 `platform`이 맡는다.
9.  **설정 창 전경 전환 예외.** 설정 창은 오버레이가 아니다. `WindowKind::PopUp`으로 만드는 맨 위 도구 창(`WS_EX_TOOLWINDOW | WS_EX_TOPMOST`)이지만 `adopt`하지 않아 활성화를 막는 스타일이 없다. 일반 앱 창으로 열었을 때 게임 위에 작업 표시줄이 나타났다(2026-11-26 소유자 보고). 트레이 `설정`, `toggle_settings`, ESC 메뉴의 `설정`으로 열면 App 대여 밖에서 `platform::window::show_settings_window`로 보이고 활성화를 시도한다. 활성 상태에서는 키보드 포커스와 한글 IME 입력을 받고, 게임이 전경이 아니어도 숨지 않는다. `✕`·Alt+F4·`toggle_settings`로 닫을 때는 같은 경계에서 `platform::window::activate_game_after_settings`로 연결된 게임에 전경을 돌리려 한다. 재시작·종료는 복귀시키지 않는다. 활성 설정 창의 `toggle_settings`는 훅이 아니라 설정 창 자신의 GPUI 키 처리로 받는다(`closes_settings`). 두 전경 전환이 거부되면 경고를 남기고 성공으로 보지 않는다. 합성 Alt·`AttachThreadInput`으로 우회하지 않으며 `clippy.toml`의 GPUI 활성화 금지는 그대로다. 실제 게임 전경 전환과 작업 표시줄 동작은 [미검증]이다(게임 안 점검표 「설정·IME」, 「ESC 메뉴와 설정 창」).

게임 중 오버레이는 게임 전경을 가져오는 창 모드를 두지 않는다. 전경 규칙의 예외는 일반 설정 창 하나뿐이다(§0).

#### 10.3 가져올 코드(D22)와 고지

| 원본 | 가져가는 곳 | 바꿀 점 | Phase |
| --- | --- | --- | --- |
| `oracle:…/platform/win32.rs` | `crates/platform/src/window.rs` | 가격 패널 전용 부분을 빼고, 모드 두 개로 정리 | 0 |
| `oracle:…/platform/game_window.rs` | `crates/platform/src/game.rs` | 창 제목 대신 프로세스 이름으로 찾기 | 0 |
| `oracle:…/platform/elevation.rs` | `crates/platform/src/elevation.rs` | 그대로 | 0 |
| `oracle:…/platform/clipboard_poll.rs` | `crates/platform/src/clipboard.rs` | 아이템 판정 대신 임의 텍스트, 붙여넣기 복원 | 2 |
| `oracle:…/platform/synth_input.rs` | `crates/platform/src/send.rs` | `dwExtraInfo` 표시 추가 | 2 |
| `oracle:…/platform/esc_hook.rs` | 가져오지 않음. 훅 스레드 구조(전용 스레드, 원자 변수, 스레드 메시지, `try_send`)의 참고만 | 해당 없음 | 0 |
| `oracle:…/ui/text_area.rs` | 가져오지 않음 | 앱 내 가이드 편집기 기각 | 해당 없음 |
| `oracle:…/platform/redraw_filter.rs`, `vsync_park.rs`, `d3d_threading.rs`, `gpu_memory.rs` | Phase 0 측정에서 필요할 때만 | 측정 결과에 따름 | 0 |
| `el:common/src/route-processing/` | `tools/extract/vendor/exile-leveling/common/src/route-processing/` | 원문 줄과 해석 후 지역 기록(빌드 도구 전용) | 1 |
| PoB 40칸 궤도 각도 | `tree/orbits.json`(데이터 팩) | 숫자만 | 5 |
| `oracle:…/platform/client_log.rs` | 36번 `game.rs`의 실행 경로 탐색 참고만 | HWND → PID → 실행 경로 방식은 참고한다. 로그 경로는 이미 찾은 `Game.exe_path`에서 만들고 탐색기를 둘로 만들지 않는다([`research/oracle_research.md:118`](../../research/oracle_research.md)). | 1 |
| `oracle:crates/oracle-data/src/lib.rs` | 가져오지 않음 | 서명 ZIP의 버전·호환 검사 사례만 참고한다. 이 프로그램은 JSON 폴더와 `format_version`을 쓰고 실행 시 파일 해시를 검사하지 않는다(§2.3, [`research/oracle_research.md:158`](../../research/oracle_research.md)). | 해당 없음 |

*   `oracle:…`은 `oracle:crates/poe2-oracle/src`를 줄인 표기다. poe2-oracle 원본 파일에는 라이선스 머리말이 없다([`research/oracle_research.md`](../../research/oracle_research.md)). 그래서 가져온 파일마다 첫 줄에 "원본: mttzzz/poe2-oracle `25b75b5` `<경로>`, MIT OR Apache-2.0" 주석을 단다.
*   **`THIRD_PARTY_NOTICES.md`**(저장소 루트): poe2-oracle(MIT와 Apache-2.0 전문, 가져온 파일 목록), exile-leveling(MIT 전문, 파일 목록), Path of Building(MIT 전문, 궤도 각도), GPUI/Zed(크레이트 라이선스는 `cargo about`으로 생성)를 적는다. 데이터 고지(GGG, Wiki)는 데이터 팩 쪽에 둔다고 안내한다.

#### 10.4 GPUI 고정 커밋 갱신 점검표

GPUI 고정 커밋(`05c93905c57a70f4177a59281dd096ddcaf4a3fd`)을 올릴 때마다 아래 점검을 모두 통과해야 한다. 리그 시작 주에는 올리지 않는다(R1).

1.  새 커밋으로 빌드하고, `Cargo.lock`과 이 문서의 인용 표에 커밋을 적는다.
2.  `crates/gpui_windows/src/window.rs`의 차이를 읽는다. `PopUp` 스타일, 활성화(가짜 Alt), 보이기/포커스 처리, 창 프로시저의 `WM_MOUSEACTIVATE`와 `WM_NCHITTEST` 처리를 본다.
3.  테두리 없음, 투명, 항상 위, 클릭 통과 모드의 클릭 통과를 확인한다.
4.  상호작용 창을 20번 클릭한 뒤에도 `GetForegroundWindow`가 게임이다.
5.  창을 보이고, 숨기고, 클릭하는 동안 입력 기록에 우리 표시가 없는 주입 Alt가 0개다.
6.  1초마다 보이기/숨기기를 10분 동안 해도 재진입 패닉이 없다.
7.  150% 배율에서 물리 사각형으로 놓은 창의 `GetWindowRect`가 같은 값이다.
8.  한국어 견본 문장이 깨지지 않는다.
9.  PresentMon 프레임 시간 증가가 평균 0.5ms 이내다(§11 P0-1과 같은 방법).
10. §10.3의 `redraw_filter.rs`, `vsync_park.rs`, `d3d_threading.rs`는 자기 실행 파일의 import 테이블을 바꿔 각각 `RedrawWindow`, `DwmFlush`, `D3D11CreateDevice` 호출을 가로채는 성능 패치다([`research/oracle_research.md:204-205`](../../research/oracle_research.md)). P0-1 측정 뒤 실제 채택한 패치가 있으면, 새 빌드에도 그 패치의 대상 import가 있는지 확인한다.

`overlay_check`는 점검 3·4·6·7의 자동 결과를 출력한다. 같은 표시·숨김·클릭 구간에 `hook_check`를 함께 실행해 점검 5의 주입 Alt를 판정한다. 점검 8의 한국어 문장은 사람이 실제 화면으로 확인하고, 점검 9는 PresentMon으로 따로 잰다.

UI 개편 이후 위 점검 4·5(상호작용 창 클릭 뒤 전경, 주입 Alt)는 게임 중 오버레이에 적용한다. 일반 설정 창의 활성화와 게임 전경 동작은 이 점검표가 아니라 [UI 개편 점검](../ingame-checklist.md#ui-개편-소유자-점검)에서 본다.

### 11. Phase 0 시험 계획과 분기

Phase 0 시험은 P0-1, P0-2, P0-4, P0-6이다. 구조(UI 스택, 입력 방식, 데이터 원천)를 바꿀 수 있는 시험만 Phase 0에 둔다. P0-3은 Phase 2를 시작할 때, P0-5는 Phase 4를 시작할 때 같은 표의 기준으로 한다(C9). 두 시험은 실패해도 해당 Phase 기능 하나만 막히고 크레이트 구조는 바뀌지 않는다. 시험 도구는 `crates/platform/examples/`와 `crates/app/examples/`에 둔다. 판정이 끝나면 `overlay_check`와 `hook_check`만 점검용으로 남기고 나머지는 지운다.

| 시험 | 절차 | 통과 조건(브리프) | 통과하면 | 실패하면 |
| --- | --- | --- | --- | --- |
| **P0-1 오버레이** | 3840×2160, 150%, 테두리 없는 DX12 카카오 PoE1 위에 클릭 통과 창(한국어 문장), 상호작용 창(버튼), 도식 크기 클릭 통과 창을 띄운다. 버튼 20번 클릭 후 전경 확인, 스타일 확인, 물리 사각형 배치 확인. 라이온아이 초소에 가만히 서서 60초씩, 오버레이 없이 3번, 있게 3번 PresentMon으로 잰다. 평균과 p95·p99 프레임 시간, PresentMode(독립 플립 여부)를 함께 기록한다(Q16). 대기 중 앱 CPU 사용률과 메모리 사용량도 기록한다. 이 추가 기록에는 별도 통과 기준을 두지 않는다. | 테두리 없음, 투명, 항상 위, 클릭 통과 창의 클릭 통과, 상호작용 창을 클릭해도 게임 전경 유지, 한국어 문장 표시, 150% 배율에서 물리 좌표 일치, 프레임 시간 증가 평균 0.5ms 이내 | 이 문서대로 GPUI `app` | (1) 프레임 시간만 실패하면 §10.3의 poe2-oracle 성능 패치를 하나씩 넣고 다시 잰다. (2) 그래도 실패하거나 창 스타일이나 게임 전경 유지 문제를 `platform`에서 고치지 못하면, **UI 대체안**: `crates/app`을 Win32 레이어드 창 + Direct2D/DirectWrite로 새로 쓴다. 위젯뿐 아니라 `app`의 상태 갱신과 비동기 작업을 새 UI에 연결하는 부분도 다시 쓴다. `core`와 `platform`은 그대로다. 새로 만들 부품은 글자 배치(DirectWrite, 한국어 글꼴 대체), 버튼, 목록 메뉴, 벡터 아이콘, 트리 그리기다. v1에는 편집 창이 없으므로 브리프의 "오버레이만 Win32"와 같은 결과다. Phase 6 편집기의 UI는 그때 다시 정한다. |
| **P0-2 키 훅** | 훅 스레드와 입력 기록만 있는 도구. 게임 전경에서 F4를 50번(각 누름 100ms 미만, 누름 시작 간격 150~250ms), 1.2초 누르기 10번, 0.3초 누르기 10번. 게임 프로세스 권한 확인(Q14). | F4 50회 누락 0, 길게 판정 정확, 권한 확인 | §6 그대로 | 게임이 관리자 권한이면(UIPI 차단) **권한 정책 재검토**: 이 프로그램을 관리자 권한으로 실행할지, 게임을 일반 권한으로 실행할지 소유자가 정한다. 시작 시 권한 확인과 알림은 어느 경우든 둔다. |
| **P0-3 캡처 4방식** | 방식마다 상인 창과 패시브 트리 창을 보정하고, 각각 20번 열고 닫으며 감지한다. 상인 창은 상인 이름이 아닌 공통 영역(§8)으로 보정하고 다른 상인에서도 맞는지 본다. Windows HDR/Auto HDR 켬과 끔 둘 다 한다. 첫 프레임을 포함한 호출 지연, 세션형 방식의 대기 중 GPU 사용, 오버레이가 섞이는지 잰다. 측정 범위와 방식 채택은 소유자가 정하고, 하지 않은 측정은 결과 문서에 미확인으로 남긴다. | 두 창 각 20회 연속 성공, 지연 50ms 이하인 방식이 하나 이상 | 통과한 방식 중 지연이 가장 짧은 것. 같으면 `WDA_EXCLUDEFROMCAPTURE`가 필요 없는 창 단위 방식(`PrintWindow`, Windows.Graphics.Capture)을 고른다. 화면 단위 방식(`BitBlt`, DXGI)을 고르면 모든 오버레이 창에 `exclude_from_capture`를 켜고, OBS와 Discord 공유에서 오버레이가 사라진다고 README에 적는다. | **기준 완화 또는 대체 캡처**를 소유자가 정한다. 그동안 Phase 2는 직접 고르는 목록과 범용 목록까지만 만들 수 있다. 자동 감지는 D6의 필수 조건이므로 Phase 2는 통과하지 못한다. |
| **P0-4 표 추출** | `tools/extract tables --patch 3.29.3.4`. 확인용 값 세 개, 1막 전 지역의 `WorldAreas` 한국어 이름과 카카오 로그 "…에 진입했습니다" 이름 대조(Q13). | 확인용 값 세 개, 1막 전 지역 일치 | §2 그대로 | 카카오 `Content.ggpk`를 `poe_data_tools --ggpk`로 읽어 대조한다. Node 추출 단계만 바뀌고, 출력 모양이 다르면 `datapack-build tables`에 입력 변환기를 더한다. |
| **P0-5 Wiki 받기** | `datapack-build wiki` | 서버 COUNT와 수집 행 수 일치, `vendor_rewards._ID` 중복 0, 고유 젬 95% 이상 맞춤, 나머지는 미해결 보고서(소유자 승인 2026-11-18. 과거 고정 1306행 기준을 대체) | §2.6 그대로 | 예외 파일을 보강한다. |
| **P0-6 손 정규식** | R7 규칙으로 만든 영어 젬 정규식 3~4개를 한국어 상인 검색칸에 넣는다. | 대상 젬 전부 강조, 다른 젬 설명문 오탐 없음 | 정규식 생성기는 영어 이름만 쓴다. | 실패한 젬만 한국어 이름을 쓴다. 예외 파일에 "한국어로 검색할 젬" 목록을 두고 생성기가 읽는다. |

### 12. 상인 정규식(Phase 4)

*   구매 대상은 §3.5의 대상 중 상인 구매로 정한 젬이다. 건너뛰기·획득함이 아닌 구매 젬 중 (가) 고른 막이 표시 중인 막인 젬과 (나) 고른 막이 표시 중인 막보다 앞인 **이월 젬**을 모은다. 이월 젬은 표시 중인 막에 그 젬을 파는 상인 후보가 있을 때만 넣는다(`BuildPlan::vendor_targets(act)`, UI 개편). 원본은 현재 표시 단계의 구매 목록으로 만들지만, 이 설계는 같은 막의 구매 검색을 한 번에 쓰려고 막 전체로 넓힌다. `GemId` 중복을 없앤 뒤 영어 이름을 얻고, 같은 영어 이름도 한 번만 넣는다. 액티브를 보조보다 먼저 놓고, 각 묶음 안에서는 영어 이름 사전순(대소문자 무시)으로 놓는다. 원본(`modules/leveling tracker.ahk:3533-3577`)은 힘, 민첩, 지능, 없음 순서로 묶지만, 이 순서는 강조되는 젬을 바꾸지 않으므로 따르지 않는다(C8). 그래서 정규식 순서에는 젬 속성이 필요 없다(`gems.json`의 `color`는 표시 색용이다).
*   이름 변환: 영어 젬 이름의 정규식 특수 문자를 먼저 이스케이프한다. 그 뒤 ` support`는 `.*t`로, 남은 공백은 `.`으로 바꾼다. ` support` 치환은 **대소문자를 가리지 않는다.** 원본은 AHK `StrReplace`의 기본값(대소문자 무시)이라 동작했고, 데이터 팩의 영어 이름은 `… Support`처럼 대문자로 시작하기 때문이다(`modules/leveling tracker.ahk:3570`). 결과 문자열의 대소문자는 이름 그대로 둔다.
*   P0-6에서 영어 검색이 실패한 젬만 예외 파일의 한국어 검색 목록(`[[korean_search_gem]]`)에 넣는다. `tables`가 그 `GemId`를 선택적 팩 파일 `game/regex_ko.json`으로 내보내고 앱은 저장소의 예외 파일이 아니라 이 파일만 읽는다. 그 젬은 한국어 이름의 정규식 특수 문자를 이스케이프하고 공백도 그대로 쓴다. 영어 보조 젬 축약은 적용하지 않는다. 이 대체 규칙이 카카오 검색칸에서 통하는지는 `[미검증]`이다. 현재 예외 파일에는 항목이 없어 배열이 비어 있고, 실패한 젬의 대체 문자열도 게임에서 확인해야 P0-6을 통과한다.
*   `|`로 이어 붙이다가, 덧붙인 뒤 길이가 246자를 넘으면 새 문자열을 시작한다. 각 문자열은 `^(…)$`로 감싸고 250자 이하다. 젬 이름 하나만으로 246자를 넘으면 오류로 알린다(원본에는 이 처리가 없다).
*   검사(R11 시험 4): 생성 문자열이 250자 이하인지, 대상 영어 이름이 모두 맞는지, 데이터 팩의 다른 젬 영어 이름은 맞지 않는지 확인한다.
*   Phase 4에는 고정 PoB의 1막 구매 대상 전체를 실제 상인 검색칸에서 확인한다. 모든 대상이 강조되고 다른 젬의 이름·설명 때문에 오탐하지 않아야 한다(G3). 설명문을 새 데이터 팩 표로 추출하지는 않는다. 자동 시험은 영어 이름 정규식이 대상 영어 이름에 맞고 데이터 팩의 다른 젬 영어 이름에 맞지 않는지만 보며, 한국어 검색칸의 설명문 오탐은 게임에서만 확인된다.
*   **바로 붙여넣기와 획득함 팝업(UI 개편).** 현재 **표시 페이지의 막**(마지막 로그 지역이 아님)을 기준으로 대상을 모은다. Phase 4의 정규식 메뉴는 없앴다. 마을·은신처·도서관에서 omni-key를 길게 누르면 기존 붙여넣기 순서(Ctrl+F, Delete, Ctrl+V, Enter 없음)로 첫 문자열을 메뉴 없이 바로 붙여넣고, 문자열이 여럿이면 붙여넣은 뒤 휠 넘기기 모드에 들어간다(§6.4). 살 젬이 없으면 붙여넣지 않고 알림 `이 막에서 살 젬이 없습니다`만 띄운다. 붙여넣은 직후 대상 젬을 모두 보이는 획득함 팝업(63번)이 뜬다. 표시 중인 막이 1막이면 체크가 모두 빈 채로, 2막부터는 모두 체크된 채 뜨고 체크된 젬은 팝업이 뜨는 순간 획득함으로 기록된다. 줄을 누르거나 숫자 키 `1`~`9`(팝업이 보이고 게임이 전경일 때 훅이 가로챔)를 누르면 체크와 획득함이 함께 바뀌며, 체크되지 않은 젬은 다음 막으로 이월된다. 팝업은 `✕`, 다음 붙여넣기, 지역 이동으로 닫히고 게임이 전경이 아니면 숨는다. 휠 세션은 붙여넣은 시점의 `Entry` 스냅샷(`Arc<PasteSelection>`) 하나를 소유하며 `search_strings.toml`이나 가짜 목록 id에 끼워 넣지 않고 휠마다 목록을 복제하지 않는다. 사용자 검색 목록 다시 읽기, 슬롯·조건·세트·표시 막 변경, 전경 상실·연결 끊김은 대기 중 붙여넣기와 휠을 끝내며 이미 지운 요청의 늦은 `Done`이 휠을 되살리지 않는다. 팝업의 체크 변경과 초기 기록은 휠을 무효화하지 않는다. 가이드의 구매 줄(`[구매 아이콘] 젬 구매 [키캡] 길게`)은 대상이 있는 막에서만 보이고 위치는 §3.5를 따른다.

### 13. Phase별 구성

이 표는 Phase별 기능을 계층별로 나눈다. 만드는 파일과 끝내는 조건은 Detailed Implementation Plan의 "진행 순서" 표에 있다.

| Phase | `core` | `platform` | `app` | 빌드 도구 |
| --- | --- | --- | --- | --- |
| 0 | 좌표 변환, 입력 상태 기계, 설정(단축키) | 창, 게임 찾기, 권한, 훅 | 오버레이 시험 | 표 추출 시험(Node) |
| 1 | 데이터 팩 읽기, 로그 해석, 가이드 읽기와 16조합 검사, 자리표시(이름만 한국어로), 진행, 재생 | 훅 스레드, 로그 파일 읽기 | 가이드 패널, 디버그, 알림, 알림 영역 아이콘 | 이름 사전, 게임 퀘스트 보상 파일, `convert-route`, `pack`, `check`, `replay`, 로그 익명화 |
| 2 | 화면 비교, Search-Strings 목록 | 캡처 4방식 비교(시작 때 P0-3) 뒤 고른 방식, 클립보드, SendInput, 마우스 훅 | 목록, 보정 화면 | 없음 |
| 3 | 조사 규칙, 사용자 사본·원본 변경 판정 | 없음 | 원본 변경 알림·두 버튼, 가이드·Search-Strings 다시 읽기, `guide copy/reset`·`id` 명령 | `convert-route` 차이를 참고한 한국어 문장 직접 작성(1~10막 파일 한국어화 반영, 소유자 확인·게임 판정은 별도 대기), Exile-UI 힌트 옮기기는 사람의 작업 |
| 4 | PoB 해석, PoB 조건, 젬 획득처, 정규식, 슬롯(형식 2·Skip·선택 위치), `OmniProfile` | 지역별 omni 프로필(`set_omni_profile`, 짧게/길게 판정) | 슬롯 화면과 요청 수명·저장 목적지, 정규식 메뉴, pobb.in 받기, 스냅샷 붙여넣기 휠, 지역별 omni 연결 | 상인 판매(시작 때 P0-5 Wiki 받기), 선택적 `game/regex_ko.json` 전달, 상인 자료 포장·고지 |
| UI 개편(Phase 4와 5 사이) | 젬 색(`GemColor`), 가이드 형식 2(글 속 `{@이름}`), 페이지 8줄 검사(`PageTooLong`), 맥락별 보정(`calibration.json` 형식 2), `[ui]`·네 창 단축키 설정과 `tree_selection` | 설정 창 전용 활성화(`show_settings_window`), 글꼴 설치 판정(`family_installed`), 네 창 단축키·획득함 숫자 가로채기, 키 이름과 로컬 시각 | 공통 테마, 게임 아이콘, 가이드 높이 맞춤, 짧은/선택 알림, 획득함 팝업, 설정 창(`캐릭터`·`화면`, 한 줄 한글 IME 입력), 가이드 선택 창, 검색 목록과 대상 우선 보정 화면, 디버그 네 묶음과 줄 모델 | `assets`(그림·글꼴 추출과 PNG 생성), 데이터 팩 형식 2 |
| 5 | 트리 집합과 위치, 아이템 글 해석 | Ctrl+C 복사 | 트리 도식, 젬 링크 안내 | 트리 데이터 |
| 6(v1 이후) | 설정 범위·단축키 검사, 바꾼 값만 병합·저장 | 옛 프로세스 종료 대기 | [통합 설정](2026-11-26-phase6-settings.md): `입력`·`고급`, 키 기록, 대기 변경, 재시작 | 없음 |
| 6(v1 이후) | 아이템 글 해석 확장, 링크 항목·주소 판정 | `open_url`, 메뉴 밖 클릭·`Esc` 관찰 | [아이템 링크 메뉴](2026-11-26-phase6-context-menu.md): 아이템 우선 omni 분기, 비활성 메뉴 창·링크 열기 | 데이터 팩 형식 3, `game/items.json` |
| v1 이후 | 변경 없음 | ESC 길게 판정·짧은 입력 재생, 메뉴 바깥 클릭 관찰, 설정을 닫을 때 게임 전경 복귀 | [ESC 메뉴와 설정 창](2026-12-01-exile-ui-feel.md): 상호작용 메뉴, 기능별 설정 항목과 내용 맞춤 | 변경 없음 |

앱 내 가이드 편집기는 두지 않는다(외부 편집기와 다시 읽기로 대신한다).

**Exile-UI와 다르게 둔 v1 동작(Phase 6 후보)**

*   주얼 소켓을 주요 노드 크기로 표시, 최소 선 폭, 별도 보기 범위 여백은 두지 않는다. 연결선은 §9.4대로 같은 묶음·같은 궤도(0 아님)면 짧은 원호, 그 밖은 직선이다.
*   `Q`/`E`는 양끝에서 조용히 멈춘다. PoB 트리 문서 순서를 뒤집거나 빈 트리를 자동으로 건너뛰지 않는다.
*   젬 링크는 선택된 세트의 해당 묶음을 한 창에 보인다. 세트별 보기·휠 넘기기·커서 근처 배치·끌기는 지원하지 않는다.

*   사용자용 CLI 하위 명령(`id`, `guide copy`, `guide reset`)은 같은 실행 파일에 둔다. 명령으로 실행하면 부모 콘솔에 붙어(`AttachConsole(ATTACH_PARENT_PROCESS)`) 결과를 출력한다. 개발용 명령(`check`, `replay`)은 `datapack-build`에 둔다.
*   **단일 실행**: GUI로 시작하면 이름 있는 뮤텍스(`Local\Exile-GPUI`)를 잡는다. 이미 잡혀 있으면 "이미 실행 중입니다" 메시지 상자를 띄우고 끝난다. 훅이 두 번 걸려 키 막기와 붙여넣기가 겹치는 것을 막기 위해서다. CLI 하위 명령은 뮤텍스를 잡지 않으므로 앱이 도는 중에도 쓸 수 있다.
*   UI 개편 행은 Phase 4와 5 사이의 별도 단계다. Phase 4 행의 슬롯 화면과 정규식 메뉴는 이 단계에서 설정 창의 `캐릭터` 항목, 가이드 선택 창, 획득함 팝업으로 바뀐다. Phase 5의 트리 도식과 젬 링크 창은 이 단계의 테마·게임 아이콘·단어 색을 그대로 쓴다.
*   2026-11-25 UI 개편 추가분은 `core`의 가이드 자동 숨김 판정·설정과 획득 계획 제외 규칙, `app`의 가이드 표시 연동과 `화면` 항목 조절이다. 데이터 팩 빌드는 바뀌지 않는다.

## Alternatives Considered

브리프 "Alternatives Weighed"의 대안과, 이 설계 단계에서 검토한 대안을 주제별로 모았다. 결정 표기는 브리프와 같다. **채택**, **대체안**(조건이 맞으면 바꿈), **보류**, **기각**, **Phase 0 판정**이다. 기각한 안을 되살리지 않는다.

마지막 열은 채택안의 단점, 기각안의 기각 이유, 대체안·보류안의 제약과 전환 조건을 적는다. 결정 뒤의 `소유자`는 소유자가 확정한 결정이고, `설계 단계`는 이 문서에서 정한 결정이다. `리뷰 후`는 리뷰를 반영한 시점을 뜻한다. 이 수식어는 결정 상태와 별개다. 대안 표는 장점과 단점·결정 이유를 현재 네 열로 유지한다.

### A. 재작성 방식과 범위(브리프)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| Exile-UI MIT 포크 + 작은 패치 | 기각 | 기존 오버레이의 해당 부분만 고친다. | "직접 만들고 싶다"(D2)를 채우지 못한다. AHK v1은 지원이 끝났다. |
| Exile-UI용 한국어 언어 팩만 만들기 | 기각 | 코드 없이 원작자가 인정하는 경로다. | 로그 파일 전환과 F3/F4 누락은 코드 문제다. 데이터 형식만 맞추는 안은 설계 원칙 3에 어긋난다. |
| Exile-UI 구조 전체를 가져오는 재작성 | 기각 | 동작이 원본과 같다고 보장하기 쉽다. | 원본 구조의 F3/F4 누락 원인도 따라온다(R2). 효율적인 개별 로직의 1:1 이식은 금지가 아니다. |
| PoE1과 PoE2 동시 지원 | 기각 → 채택(소유자, 2026-12-01) | 한 프로그램으로 두 게임을 지원한다. | 처음에는 사용자가 PoE2에서 Exile-UI를 거의 쓰지 않아 기각했다. PoE2 1.0 출시(2026-12-11)를 앞두고 채택했다. 데이터 팩과 사용자 상태는 게임마다 따로 둔다([PoE2 지원](2026-12-01-poe2.md) §2). |
| 플러그인 구조 | 기각 | 기능을 나중에 붙이기 쉽다. | 기능 수가 정해져 있다. |

### B. UI 스택(브리프, Phase 0 판정)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 업스트림 GPUI 고정 + 창 생성 후 HWND 수정(poe2-oracle 방식) | 채택, Phase 0 판정 | 포크 없이 필요한 창 속성을 구현한 코드가 있다. | 버전에 민감한 코드를 직접 관리해야 한다(R1, §10.4 점검표). |
| GPUI 포크 `fc-gpui` | 기각 | 창 속성이 이미 들어 있다. | 같은 결과를 업스트림으로 얻을 수 있다. 유지관리자가 한 명이고, 툴체인이 고정되어 있고, 문서 빌드가 실패한다. |
| 순수 Win32 레이어드 창 + Direct2D | 대체안 | 창, 훅, IME를 직접 제어한다. | 위젯을 직접 만들어야 한다. Phase 0 P0-1이 실패하면 이 안으로 바꾼다(§11). |
| 오버레이는 Win32, 편집 창만 GPUI 또는 WebView2 | 보류 | 오버레이 위험과 편집 UI를 나눈다. | UI 스택이 둘이 된다. v1에는 편집 창이 없으므로 v1에서는 위 대체안과 결과가 같다. 편집 창이 생기는 Phase 6에서만 다시 검토한다. |
| egui 오버레이 | 보류 | 투명/클릭 통과 창 예시를 참고할 수 있다 `[미검증]`. | 포커스 문제는 여전히 Win32 처리가 필요하다. v1에서는 전환하지 않고, v1 이후 UI 스택을 전면 재검토할 때만 다시 본다. |
| 일반 설정 창 활성화에 GPUI의 `App::activate`·`Window::activate_window` 사용 | 기각(빌더 결정, UI 개편) | 열린 창에 쉽게 포커스를 준다. | `platform`은 GPUI에 의존하지 않고, GPUI 활성화는 Windows에서 합성 Alt를 보낼 수 있다(R1). `clippy.toml`의 금지를 예외 없이 두고 `platform`의 설정 창 전용 Win32 함수 한 곳에서만 활성화한다(§10.2의 9). |
| 설정 창을 작업 표시줄 단추가 있는 일반 앱 창(`WindowKind::Normal`)으로 두기 | 기각(소유자, 2026-11-26) | 작업 표시줄·Alt+Tab으로 찾을 수 있고, 전경 전환이 거부되면 단추가 깜박여 알린다. | 게임 위에서 열면 작업 표시줄이 나타났다. Exile-UI처럼 맨 위 고정 툴 창(`WindowKind::PopUp`)으로 바꾸고 활성화는 그대로 둔다(§10.2의 9). |

### C. 입력(브리프)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| `WH_KEYBOARD_LL` 전용 스레드 + 상태 기계 | 채택 | 키를 조건부로 막고 뗌을 받는다. | 콜백이 Windows의 `LowLevelHooksTimeout` 제한을 넘기면 훅이 조용히 사라질 수 있다. 적용되는 제한값은 Windows 버전과 설정에 따라 구현 때 확인한다 `[미검증]`. 그래서 다시 걸기와 상태 표시를 둔다(§6). |
| `RegisterHotKey`(게임이 전경일 때만 등록하는 방식 포함) | 기각 | 구현이 단순하다. poe2-oracle도 일반 단축키에 쓴다([`research/oracle_research.md:90-105`](../../research/oracle_research.md)). | 뗌을 알려 주지 않아 길게 누르기(D12)를 판정할 수 없다. 항상 등록하면 다른 프로그램에서 F3/F4를 쓸 수 없다. |
| Raw Input | 기각 | 입력을 빠짐없이 받는다. | 키를 막을 수 없다. |
| 트리 도식에서 키보드를 막지 않고 화면 버튼만 | 보류 | 게임 스킬 키를 막는 위험이 없어진다. | 원본과 조작감이 달라진다. Phase 5에서 §6.4의 종료 조건을 처리한 뒤에도 다음 키 이벤트가 기본 대응표로 처리되지 않으면 이 안으로 바꾼다. |
| `LLKHF_INJECTED` 키를 전부 버리기 | 기각 | 주입 키를 한 조건으로 걸러 낸다. | PowerToys나 매크로 패드로 바꾼 키까지 사라진다. 자기 입력만 `dwExtraInfo` 표시로 거른다(R2). |
| 판정 전용 스레드 + 훅→판정 링 버퍼 | 기각(설계 단계, 리뷰 후) | 훅 콜백이 상태 기계를 돌리지 않는다. | 판정은 이미 훅이 준 시각으로 하므로 처리 지연이 결과를 바꾸지 않는다. 스레드, 링 버퍼, 대응표 교체 장치가 늘고, 막은 키의 뗌이 판정에 가지 않는 결함을 만들었다(critic_report B1). 상태 기계는 O(1)이라 훅 스레드에 둔다(§6.1). |
| 클립보드 대신 `KEYEVENTF_UNICODE` 직접 입력 | 기각(설계 단계) | 클립보드 저장·복원이 필요 없다. | 문자열 길이만큼 키 주입이 늘어난다. v1은 §7.2~7.3의 클립보드 경로를 유지한다. 카카오에서 직접 입력되는지는 `[미검증]`이다. |

### D. 화면 감지(브리프)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 캡처 4방식 비교 후 선택(D15) | 비교 완료(P0-3), WGC 채택(소유자, 2026-11-11) | 상인·패시브 트리 × HDR 끔·켬 네 조합에서 WGC를 측정했다. 창 단위로 캡처한다. | 보정이 방식에 묶이므로 선택한 방식만 남겼다(R3). 비교 결과와 미확인 항목은 [P0-3](../phase0-results.md#p0-3-캡처-4방식)에 남긴다. |
| 캡처 1방식만 시험 | 기각 | 시험 비용이 적다. | 소유자가 여러 방식 시험을 정했다(D15). 대신 판정 기준을 감지 안정성과 지연으로 좁혔다. |
| OCR로 창 판별 | 기각 | 보정 없이 글자로 창을 알아낸다. | 한국어 OCR 팩과 처리 시간이 필요하다. v1은 템플릿 비교만 쓴다(Non-Goals). |

### E. 데이터 출처(브리프)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 이름 사전: 국제판 CDN `pathofexile-dat`(D10) | 채택 | 한국어 표를 직접 뽑아 확인했다. Exiled Exchange 2도 같은 도구를 쓴다. | 실행할 때마다 최신 스키마를 받는다. 그래서 해시를 기록하고 고정 스키마와 대조한다(§2.1). |
| 이름 사전: RePoE fork 한국어 JSON | 보류 | 도구 없이 바로 쓴다. | 한 패치 늦을 수 있고 필요한 표가 다 있지 않다. v1에서는 대조용으로만 쓴다. CDN·GGPK 경로를 쓸 수 없을 때, 필요한 표 전부가 같은 패치로 있고 대조를 통과한 경우에만 재검토한다. |
| 이름 사전: 카카오 `Content.ggpk` 직접 읽기 | 대체안 | 카카오 빌드와 이름이 확실히 맞는다. | 69GB 입출력과 도구가 더 필요하다. P0-4 대조에서 차이가 나오면 쓴다. |
| 이름 사전: poedb 크롤링 | 기각 | 구현이 쉽다. | 깨지기 쉽고 이용 조건이 불분명하다. |
| 상인 판매: PoE Wiki Cargo, 프로젝트가 별도 파일로 공개(D20) | 채택 | 게임 표에 해당 정보가 없고, 허용적 라이선스 대체 출처도 없다. pobb.in과 exile-leveling이 같은 방식이다. | CC BY-NC-SA 고지와 출처 표시를 붙이고 비상업으로 유지해야 한다(§2.4). |
| 상인 판매: exile-leveling의 `quests.json`에 든 Wiki 사본 | 기각 | 경로 해석기 입력으로 이미 가져오는 파일을 쓸 수 있다. | 브리프는 외부 프로젝트의 젬 획득 데이터를 가져오지 않기로 했다(`concepts_brief.md:330`). D17대로 빌드 시점에 Wiki Cargo에서 받는다. |
| 상인 판매: 사용자 PC에서 Wiki 받기 | 기각 | 프로젝트가 데이터를 배포하지 않는다. | 사용자마다 네트워크와 도구가 필요하고, 라이선스 조건은 사용자에게 그대로 남는다. |
| 상인 판매: 안내하지 않음(PoB 젬 − 퀘스트 보상으로만 정규식) | 대체안 | 전부 게임 데이터로 된다. | NPC와 퀘스트 안내가 사라진다. Wiki 데이터를 쓸 수 없게 되면 이 방식으로 바꾼다. |
| 상인 판매: 프로젝트가 직접 확인한 표 | 기각 | 자체 라이선스로 둘 수 있다. | 리그마다 직업별로 상인을 직접 확인해야 한다. Wiki 미해결 항목의 예외 파일로만 쓴다. |
| 상인 판매: 퀘스트 보상 목록으로 대신 | 기각 | 데이터가 이미 있다. | 상인 판매 직업 목록이 보상과 다르다. 예: Freezing Pulse 보상은 위치/섀도우(타클레이), 상인 판매는 위치/섀도우/템플러(네사). |
| 상인 판매: poedb에서 가져오기 | 기각 | 한 곳에 정리되어 있다. | 페이지에 CC BY-NC-SA 표기가 있지만 출처가 Wiki인지 밝혀져 있지 않다. 이용 조건도 불분명하다. |
| Wiki 젬을 문서 제목으로 맞추기 | 기각(설계 단계) | 브리프에 적힌 방식이다. | 동음이의 문서와 변형 젬 처리가 필요하다. Cargo `items` 조인의 `metadata_id`가 `BaseItemTypes Id`를 바로 주므로 이것을 먼저 쓰고, 제목은 조인이 비었을 때만 쓴다(§2.6). |
| 트리 데이터: GGG skilltree-export | 채택 | 공식 원본이고 버전별 태그가 있다. | 라이선스 파일이 없어 재배포 확인이 필요하다(Q12). |
| 트리 데이터: PoB 자체 트리 데이터 | 대체안 | PoB 버전과 바로 맞고 궤도 상수를 가진다. | PoB 라이선스와 Lua 해석이 필요하다. GGG 공개 파일로 필요한 리그 트리를 읽지 못할 때, PoB 자료의 노드와 버전 대응을 확인하고 재배포 조건도 확인한 뒤 바꾼다. Q12 불가를 자동으로 우회하는 경로는 아니다. |

### F. 빌드 도구(설계 단계 Q1)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| Node는 추출과 경로 해석만, 나머지는 Rust `datapack-build` | 채택(소유자) | 데이터 팩 형식의 정의가 `core` 한 곳에 있다. 실행 중 다시 읽기 검사와 빌드 검사가 같은 코드다. | 툴체인이 둘이고, Node와 Rust 사이의 중간 JSON 형식을 정해야 한다(§2.1). |
| Node가 전부 맡음(`tools/datapack`) | 기각(소유자) | 경로 해석기와 exile-leveling 시드 코드를 같은 언어로 쓴다. | 데이터 팩 형식이 TypeScript와 Rust에 두 번 정의된다. 가이드 검사기는 실행 중 다시 읽기 때문에 어차피 Rust에 있어야 하므로, 검사 규칙도 두 벌이 된다. |
| Rust만 씀(`poe_data_tools`, D10 변경) | 기각(소유자) | 툴체인이 하나이고, `--schema`로 로컬 스키마를 지원한다. | D10(`pathofexile-dat`)을 바꿔야 한다. 경로 해석기를 다시 짜야 하고, 맨 위 조건만 보는 해석 방식까지 맞춰야 한다. 한국어 추출 실적이 `[미검증]`이다. P0-4가 실패하면 `--ggpk` 대조 도구로만 쓴다. |
| 이름 사전을 실행 파일에 묶기(바이너리나 Rust 코드) | 기각(설계 단계) | 파일 하나로 배포한다. | 실행 파일에 게임 데이터를 넣지 않는다는 결정(D21, Non-Goals)에 어긋나고, 패치마다 실행 파일을 다시 받아야 한다. |
| 데이터 팩을 MessagePack 같은 바이너리로 | 기각(설계 단계) | 파일이 작고 읽기가 빠르다. | CC BY-NC-SA 파일은 받은 사람이 그대로 읽고 다시 쓸 수 있어야 한다. 크기(표 수천 행)로 보아 JSON으로 충분하다. |

### G. 가이드 형식과 편집(브리프, 설계 단계 Q3)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| exile-leveling 뼈대 + Exile-UI 힌트(D18) | 채택 | `Id` 기준 변환이 쉽고 Exile-UI의 힌트를 살린다. | 출처 기록과 리그별 검토가 든다(R5). |
| exile-leveling만 | 기각 | 변환만으로 끝난다. | 스피드런 위주이고 Exile-UI의 힌트와 리그 시작 순서가 없다. |
| Exile-UI만 | 기각 | 익숙한 흐름이다. | 퀘스트 표기가 영어 이름 기반이라 변환 판단이 많다. |
| copilot 또는 poe-leveling-overlay 내용 | 기각 | 이미 구조화되어 있다. | 앞의 것은 exile-leveling 사본이고 조건이 빠져 있다. 뒤의 것은 출처를 알 수 없다. |
| `Id`를 쓰는 TOML(D23) | 채택(소유자) | 설정 파일과 형식이 같다. 조건이 세 축의 "그리고"뿐이라 평평한 키로 충분하다. | TOML 1.0 인라인 표는 한 줄이어야 한다. 조건이 깊게 중첩되면 표현이 불편해진다. |
| `Id`를 쓰는 RON(D23) | 기각(소유자) | Rust 열거형을 그대로 쓰고 중첩 제한이 없다. | 설정(TOML)과 파일 형식이 둘이 된다. 지금 조건 구조에는 중첩이 필요 없다. |
| 영어 이름으로 쓰는 TOML | 기각 | 편집이 쉽다. | 읽을 때 이름 변환이 필요하고, 같은 이름이 여러 `Id`에 맞는 경우를 처리해야 한다. |
| exile-leveling 같은 텍스트 | 기각 | 기존 TypeScript 해석기를 쓸 수 있다. | 실행 중 다시 읽으려면 Rust로 다시 짜야 한다. 원칙 3의 "자체 형식"에서도 멀어진다. |
| 문장을 조각 목록으로만 저장 | 기각(설계 단계) | 구조가 엄격하다. | 한국어는 어순이 달라지므로 자리표시가 든 문장 하나로 직접 쓴다(§3.1, §3.3). |
| 앱 내 가이드 편집기 | 기각(소유자, 2026-11-29) | 파일을 직접 고치지 않아도 된다. | 한국어 IME 위험(R1)과 유지 비용에 비해 효용이 작다. 외부 편집기와 다시 읽기로 대신한다. |
| 기계 번역 API 연동 | 기각 | 번역이 빠르다. | 네트워크와 키가 필요하고 용어 품질을 통제하기 어렵다(D5). |
| 변환기가 `converted/`에 새 파일만 쓰고, 바뀐 곳은 사람이 git diff를 보고 `guide/`에 옮김 | 채택(소유자, 리뷰 후) | 변환기가 단순하고 병합 규칙과 잠금 파일이 없다. | 리그마다 바뀐 곳을 손으로 옮겨야 한다(§3.6). |
| 변환기가 `guide/`를 그 자리에서 고쳐 씀(사람이 고친 단계는 건너뜀) | 기각(소유자, 리뷰 후) | 다시 돌리기만 하면 대부분 끝난다. | 사실상 자동 병합기라 기능이 크고, 손본 단계와 원본 변경이 부딪힐 때의 규칙이 없다. 사용자 사본에서도 같은 이유로 병합을 기각했다(대안 I). |
| 변환 `Id`를 원문 순서 번호로 매김 | 기각(설계 단계, 리뷰 후) | 읽기 쉽다. | 원문에 줄 하나가 끼면 뒤 번호가 모두 밀려 diff가 쓸모없어진다. 내용 해시를 쓴다(§3.6). |

### H. 번역 키(브리프)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 고정 단계 `Id` + 원문 해시 | 기각(소유자) | 과거안: 원문 변경을 "갱신 필요"로 드러낼 수 있다. | 2026-11-17: 번역 층을 없애므로 번역 키·해시를 유지하지 않는다(§3.4). |
| 위치(막/순번) | 기각(소유자) | 과거안: 구현이 단순하다. | 단계 하나가 끼면 뒤 키가 밀리며, 2026-11-17 결정으로 번역 키 자체가 없다. |
| 영어 문장 자체 | 기각(소유자) | 과거안: 별도 키가 필요 없다. | 쉼표만 바뀌어도 연결이 끊기며, 2026-11-17 결정으로 번역 층을 두지 않는다. |
| 번역된 가이드 전체 사본(영어 원본과 별도 관리) | 기각(소유자) | 번역 파일이 필요 없다. | 영어 원본과 한국어 사본을 이중 관리하지 않는다(2026-11-17). |
| `guide/` 문장을 한국어로 직접 작성 | 채택(소유자) | 번역 파일·원문 해시·상태 표시 없이 한 벌만 관리한다. | 처음 한 번 쓰고 리그 갱신 때 변환 참고 자료의 diff를 보고 손으로 고친다(2026-11-17, §3.6). |

### I. 사용자 수정 보존(설계 단계)

데이터 팩은 패치마다 통째로 바뀌고 가이드는 그 안에 있으므로, 사용자가 고친 가이드를 어떻게 지킬지 정해야 했다. Exile-UI(슬롯별 사본, `custom` 표시)와 exile-leveling(브라우저 저장소의 전체 사본, 비어 있으면 기본값, `el:web/src/state/route-files.ts`)은 모두 병합하지 않는다.

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 기본 가이드 따라가기 + 고치면 파일 전체 사본, 원본 변경 알림 | 채택(소유자) | 다른 프로젝트와 같은 방식이고 병합 코드가 없다. PoB는 PoB 조건으로 따로 두므로, PoB만 쓰는 사용자는 사본이 생기지 않는다. | 사본을 만든 파일은 원본의 다른 수정을 받지 못한다. 그래서 알림을 띄우고, 합치기는 사람이 한다(§3.7). |
| v1은 `guide_dir`만, 사본 기능은 Phase 6 | 기각(소유자) | v1 코드가 가장 적다. | 일반 사용자가 데이터 팩 폴더 안에서 직접 고치면 교체할 때 사라진다. |
| 가이드를 데이터 팩에서 분리하고 사용자 소유로 | 기각(소유자) | 갱신 시점이 데이터 팩과 독립이다. | 브리프 용어 정의를 바꾸고, 가이드와 데이터 팩의 버전 짝을 따로 관리해야 한다. 채택안으로도 사용자 수정이 지켜진다. |
| 키 단위 겹치기(바뀐 단계와 번역만 적음, 과거안) | 기각(소유자) | 원본의 다른 수정이 계속 들어온다. | 겹치기 문법·순서·대상 소멸 규칙이 필요하며, 번역 층도 2026-11-17에 삭제했다. |
| 단계 단위 자동 병합 + 충돌 선택(화면 또는 파일 안 표시) | 기각 | 충돌이 아닌 변경은 자동으로 들어온다. | 자동 병합과 충돌 처리 로직이 필요하다. 화면 방식은 v1에 새 화면을 더한다. |
| 파일 단위로 유지/교체/외부 병합 파일 내보내기 | 기각 | 프로그램은 병합하지 않는다. | 채택안의 "기본으로 되돌리기 / 사본 유지"와 차이가 외부 병합용 파일 내보내기 하나뿐이다. |

### J. 슬롯(설계 단계)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 슬롯 여러 개(최대 9, Exile-UI처럼) | 채택(소유자) | 두 캐릭터를 번갈아 키워도 각자의 진행과 빌드가 남는다. 사용자가 Exile-UI에서 쓰던 방식이다. | 슬롯별 상태와 캐릭터 선택이 필요하다(§4, §5). |
| 슬롯 하나(브리프 그대로) | 기각(소유자) | 가장 단순하다. | 캐릭터를 바꾸면 이전 PoB와 진행이 사라진다. |
| 진행 하나 + PoB 보관함 | 기각(소유자) | 다시 가져오지 않고 빌드를 바꾼다. | 진행이 하나라 병행 육성 때 진행을 잃는다. |
| 다른 캐릭터 레벨업 때 슬롯 자동 전환 | 기각(설계 단계) | 손이 덜 간다. | 레벨업 줄은 다른 캐릭터에도 나올 수 있다(R6 `[추정]`). 잘못 바뀌면 진행이 엉킨다. 알림만 띄운다. |
| 슬롯 화면 하나(오버레이)에 모든 기능 | 기각(소유자, UI 개편) | 기능이 한 화면에 모여 있다. | 내용이 커져 오버레이 하나로 두기 어렵다. 설정 창의 `캐릭터` 항목(모든 기능)과 게임 중 가이드 선택 창(캐릭터 고르기, PoB 가져오기)으로 나눈다(61번). |

### K. 설정과 상태(설계 단계 Q6)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 사람 파일 TOML + 기계 상태 JSON, `%APPDATA%`(R11) | 채택(소유자) | 사람이 고치는 파일과 프로그램이 쓰는 파일을 형식으로 나눈다. JSON은 `null`과 깊은 배열을 담는다. | 형식이 둘이다. 설정이 PC를 따라가지 않는다. |
| 모두 TOML | 기각(소유자) | 형식이 하나다. | `null`이 없어 "알 수 없음"을 따로 표현해야 하고, PoB 노드 목록 같은 큰 배열이 어색하다. |
| 실행 파일 옆 저장, 쓰기 불가 시 `%APPDATA%` | 기각(소유자) | 폴더 복사로 옮겨진다. | 저장 위치가 둘이 되고, 쓰기 권한 판정이 틀리면 설정이 나뉜다. |
| 창 위치 같은 값을 `settings.toml`에 쓰기 | 기각(설계 단계) | 파일이 하나 줄어든다. | 프로그램이 다시 쓰면 사용자가 단 주석과 순서가 깨진다. |
| 설정 창이 바꾼 `[ui]` 값만 `settings.toml`에 쓰기 | 채택(소유자, UI 개편). 쓰기 예외 확대(소유자, 2026-11-25) | 값을 바로 적용하고 다음 실행에도 남긴다. 주석·순서·다른 절을 보존한다. 이전에는 글꼴과 글자 크기 두 값만 썼고 이제 가이드 자동 숨김 여부와 시간도 쓴다. | Q6의 "프로그램은 사람이 고치는 파일에 쓰지 않는다"에 예외가 생긴다. 외부 편집기로 고친 값은 여전히 다시 켜야 적용된다(§4). |

### L. 크레이트 구성(설계 단계 Q8)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| `core` / `platform` / `app` + `datapack-build` | 채택(소유자) | 시험이 GPUI 없이 돌고, UI 교체 때 `app`만 바뀐다. | `core` 안의 모듈 경계는 관례로 지킨다. |
| 기능별 작은 크레이트 9개 | 기각(소유자) | 의존 방향을 컴파일러가 강제한다. | 초기에 타입이 자주 바뀌면 여러 크레이트를 함께 고쳐야 한다. |
| 크레이트 하나 + bin | 기각(소유자) | 가장 단순하다. | 모든 시험이 GPUI까지 빌드하고, UI를 바꿀 때 Win32 코드를 골라내야 한다. |

### M. 진행과 omni-key 세부(설계 단계)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 앞으로 `lookahead_steps`개 페이지 안에서 찾기 + 마을 규칙 | 채택 | 페이지 하나를 놓쳐도 다음 지역에서 따라잡는다. 포탈로 마을에 다녀와도 건너뛰지 않는다. | `lookahead_steps`개 페이지보다 앞서 가면 따라오지 못한다. 이때는 F4 길게로 맞춘다(§3.8). |
| 혼합 방식(다음 페이지 우선, 아는 지역이면 유지, 앞보기 따라잡기, 뒤로 표시하지 않음) | 채택(소유자 결정, 2026-12-01) | 우회 지역에 다녀와도 표시가 흔들리지 않고, 이전 지역에 다시 들어가도 표시가 앞 페이지로 되돌아가지 않는다. 가이드 형식 3의 페이지 `area`와 `refs`의 `area:`로 판정한다. | 이전 방식의 "뒤로 찾기"와 `경로 밖` 표시를 대체한다. 일부러 뒤로 가려면 F3를 쓴다(§3.8). |
| 현재 단계의 목표만 보기(원본) | 기각 | 잘못 건너뛰는 일이 없다. | 단계 목표를 한 번 놓치면 F4 길게를 눌러야 한다. |
| 거리 제한 없이 "처음 가는 지역"이면 받아들이기(copilot) | 기각 | 멀리 건너뛴 경우도 따라잡는다. | 방문 기록이라는 추정 상태가 더 필요하고, 새 인스턴스를 퀘스트 완료로 오해할 수 있다(`copilot:crates/route_engine/src/lib.rs:298-395`). |
| Phase 5에서 Ctrl+C 대기 뒤 캡처 | 기각 | 순서가 단순하다. | 아이템이 아닐 때마다 Search-Strings가 최대 `copy_wait_ms`(100ms) 늦어진다. 동시 실행이 캡처 결과에 영향을 주지 않는지는 Phase 5에서 확인한다(§7.1, `[미검증]`). |
| 성공 기준 1을 사용자의 예전 로그 재생으로 판정 | 기각(소유자, 리뷰 후) | 실제 플레이 기록이다. | 예전 판은 Exile-UI 가이드나 다른 순서로 진행했다. 그래서 "자동 진행이 못 따라감"과 "가이드와 다르게 감"을 가를 수 없고, 점수를 맞추려고 `lookahead_steps`만 늘리게 된다. 가이드에서 만든 경로를 재생한다(C10). |
| Search-Strings에 원본 `;N;` 표기 쓰기 | 기각 | 원본 목록을 그대로 옮겨 적을 수 있다. | 설계 원칙 3(자체 형식)에 어긋나고, 0일 때 동작하지 않는 원본 문제가 따라온다. `template`과 `n`으로 바꾼다(§4). |
| 상인 정규식 메뉴에서 고른 뒤 붙여넣기 | 기각(소유자, UI 개편) | 대상을 확인하고 붙여넣을 수 있다. | 단계가 하나 늘고, 못 산 젬이 다음 막에서 다시 안내되지 않는다. 길게 누르면 바로 붙여넣고 획득함 팝업으로 체크하며 못 산 젬은 이월한다(§12). |

### N. Phase 0 범위(리뷰 후)

| 대안 | 결정 | 장점 | 단점, 결정 이유 |
| --- | --- | --- | --- |
| 구조를 바꾸는 시험만 Phase 0(P0-1, P0-2, P0-4, P0-6) | 채택(소유자) | 가장 큰 불편(로그, F3/F4)을 고치는 Phase 1에 빨리 닿는다. Phase 0에 캡처 백엔드 4개와 `datapack-build`가 필요 없다. | P0-3이 실패하면 Phase 2 자동 감지가, P0-5가 실패하면 Phase 4 상인 안내가 그 Phase 시작 때 막힌다. 둘 다 크레이트 구조는 바꾸지 않는다. |
| 브리프대로 시험 6개 모두 Phase 0 | 기각(소유자) | 뒤 Phase에서 놀랄 일이 준다. | Phase 1 전에 캡처 백엔드 4개, Wiki 받기, 예외 파일, 데이터 팩 타입을 모두 만들어야 한다. |

## Risks & Mitigations

브리프의 위험 R1~R11과 그 대응을 따른다. 이 문서에서 대응을 적은 곳은 다음과 같다.

| 브리프 위험 | 이 문서의 대응 |
| --- | --- |
| R1 GPUI 오버레이 창 | §10, §10.4 점검표, §11 P0-1 |
| R2 키 입력 | §6, §11 P0-2 |
| R3 화면 캡처와 보정 | §8, §11 P0-3 |
| R4 데이터 파이프라인 | §2, §2.4 고지 |
| R5 가이드 구조, 변환, 편집 | §3 |
| R6 로그 처리 | §5 |
| R7 상인 정규식 | §12, §11 P0-6 |
| R8 PoB 임포트와 트리 도식 | §9 |
| R9 omni-key, 클립보드, 키 보내기 | §7 |
| R10 Context-menu poedb 버튼 | [Phase 6 아이템 링크 메뉴 설계 §7](2026-11-26-phase6-context-menu.md#7-결정-사항), §7.1·§7.4 |
| R11 설정, 상태, 시험 | §4, Verification Plan |

**이 설계 단계에서 새로 생긴 위험**

| 위험 | 언제 생기나 | 지금의 대응 | 남는 위험 |
| --- | --- | --- | --- |
| 입력 모드가 끝나지 않아 게임 키가 계속 막힘 | 트리 도식이나 휠 넘기기 모드에서 게임 창을 마우스로 닫았을 때 | 훅이 omni-key, `Esc`, 트리 키, 게임 전경 상실로 모드를 끝내고, 휠 모드는 클릭과 10초 무입력에도 끝낸다(§6.4). | 게임 트리 창을 마우스로만 닫으면 도식은 남는다. 도식의 종료 키 안내를 보고 `Esc`나 omni-key로 닫아야 한다. UI가 멎어도 이 종료 키와 전경 상실은 훅이 처리한다. |
| 훅이 조용히 사라짐 | 시스템 부하로 훅 콜백이 시간 제한을 넘겼을 때 | 전경 복귀와 10초 무이벤트 때 다시 걸고 설치 오류를 보인다(§6.1, §6.3). | 제거부터 복구까지 입력이 새어 나갈 수 있다. 정상 무입력 때도 재설치하며, 재설치만으로 G2의 누락 0을 보장하지 않는다. |
| 붙여넣기가 채팅으로 새어 전송됨 | 감지가 틀렸거나 Ctrl+F가 검색칸에 포커스를 주지 못했을 때 | 감지 실패면 붙여넣지 않고(§7.1) 붙여넣기 순서에는 원본과 달리 Enter를 보내지 않는다(§7.3). | 게임이 클립보드를 읽는 시점과 채팅 열림·포커스 실패의 별도 점검은 [미검증]이다(§7.3). |
| 프로그램 두 개가 동시에 돎 | 사용자가 두 번 실행하거나, 앱이 도는 중에 `guide copy/reset`을 실행할 때 | GUI는 단일 실행 뮤텍스로 두 번째 실행을 막는다(§13). `guide_copies.json`은 쓰기 직전에 다시 읽고 자기 항목만 바꾼다(§4). | CLI와 앱이 같은 순간(수 ms 안)에 쓰면 한쪽 갱신이 사라질 수 있다. 사용자 한 명이 손으로 하는 조작이라 드물다. |
| 관리자 권한으로 돌림 | P0-2에서 게임이 관리자 권한이고, 소유자가 이 프로그램도 관리자로 돌리기로 했을 때 | 소유자 결정(§11 P0-2) | pobb.in 받기, 클립보드 해석, 파일 감시가 모두 관리자 권한으로 돈다. |
| 계정 제재 | 카카오 약관이나 안티치트가 LL 훅, 키 주입, 오버레이를 문제 삼을 때 `[미검증]` | "키 한 번에 동작 한 번"을 넘지 않는다(Q15). | 공개 전에 Q15를 확인할 때까지 남는다. |
| 개인정보가 저장소나 파일에 남음 | 시험 로그를 저장소에 넣을 때, 감지 실패 화면을 저장할 때 | 익명화는 허용 목록 방식(§5). 프로그램 로그에 캐릭터명을 쓰지 않는다(§4). | 잘라 저장한 감지 실패 이미지에도 개인정보가 남을 수 있다(§8). |
| 핫픽스 알림이 늘 뜸 | 카카오 패치 번호가 국제판과 자리 수가 달라 맞지 않을 때 | 없음 | Q23에서 대응 규칙을 정할 때까지 남는다. |
| 설정 창 활성화가 게임 전경을 빼앗음 | 단축키·트레이·ESC 메뉴로 설정 창을 열거나 사용자가 닫을 때 | 설정 표시와 사용자 닫기 뒤 게임 복귀만 전경 전환을 시도한다(§10.2의 9). 합성 Alt나 `AttachThreadInput`으로 전경 잠금을 우회하지 않는다. | 실제 허용 여부는 [미검증]이다. 거부되면 경고를 남기고 전경 전환 성공으로 보지 않는다. |

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### 진행 순서

각 Phase는 통과 조건을 만족해야 다음으로 넘어가는 것이 원칙이다(브리프 Phase). 소유자가 판정 보류·유예를 승인하면 다음 Phase를 착수할 수 있으며, 확인하지 않은 조건은 통과로 보지 않는다. 소유자 결정으로 [Phase 1](../phase1-results.md#판정)은 기준 미충족 상태에서 판정을 보류하고 Phase 2로 진행했다(2026-11-09). Phase 2B·3은 게임 판정을 유예하고 Phase 4에 착수했다(소유자, 2026-11-17). Phase 4를 끝낸 뒤 Phase 5 전에 **UI 개편**을 별도 단계로 둔다. 공식 진행 순서는 Phase 4 → UI 개편 → Phase 5이며, Phase 2B 필수 6단계와 Phase 3 필수 4단계 소유자 점검을 새 UI로 한 번에 하기 위해서다(소유자, 2026-11-20). Phase 1이 통과할 때까지 사용자가 설치해 쓰는 Exile-UI를 대체 수단으로 남긴다. 참고용 원본 폴더 `Exile-UI/`의 보존 여부를 말하는 것이 아니다. 계층별 기능 범위는 §13 "Phase별 구성"을 따른다.

| Phase | 만드는 파일(아래 번호) | 끝내는 조건 |
| --- | --- | --- |
| 0 | 1~3, 5, 6, 7, 8, 12, 13, 27, 33~38, 40, 41, 46, 48, 49(최소 `main.rs`와 `lib.rs`), 51, 65, 77~79, 86 | §11의 Phase 0 시험 네 개(P0-1, P0-2, P0-4, P0-6) 결과를 `docs/phase0-results.md`에 적고, 분기를 정한다. 그 분기에 맞춰 Phase 1의 파일 계획을 갱신한다. |
| 1 | 4, 9~11, 14(`calibration.rs` 제외), 16~21(21은 `placeholder.rs`만), 23, 24, 26, 31·32(Phase 1 몫), 39, 49(GUI 시작), 50, 52~54, 57, 58, 66, 68, 69, 72, 74~76(76은 Phase 1 몫), 80~84, 87 | 성공 기준 1, 2 |
| 2 | 시작 때 P0-3 비교(44, 47, 이력). 그 뒤 14(`calibration.rs`), 15, 25, 31·32(Phase 2 몫), 42, 43, 45, 55, 59 | P0-3 결과를 [Phase 0 결과](../phase0-results.md#p0-3-캡처-4방식)에 기록했다. 성공 기준 4(G4)의 Phase 2B 필수 6단계를 새 UI로 소유자가 점검해 모두 통과했다(2026-12-01). 판정은 [Phase 2 결과](../phase2-results.md)에 있다. |
| 3 | 19(사용자 사본), 21(`particle.rs`), 31(Phase 3 몫), 49(`cli.rs`), 56, 58(알림 버튼), 84(한국어 문장 직접 작성). 22·60·73·85는 삭제(2026-11-17) | 성공 기준 5와 G10의 Phase 3 필수 4단계를 새 UI로 소유자가 점검해 모두 통과했다(2026-12-01). 판정은 [Phase 3 결과](../phase3-results.md)에 있다. 1~10막 한국어 문장의 용어·말투 전체 확인(G5)은 별도 소유자 확인 대기다. |
| 4 | 시작 때 P0-5(70). 그 뒤 29, 30(`acquire`, `regex`), 31·32(Phase 4 몫), 38·50·52·53·55(Phase 4 몫), 61~63, 75(상인 자료 포장), 76(Phase 4 몫) | P0-5 결과(승인된 COUNT 기준), 성공 기준 3, 7, 8과 G9의 상인 자료 분리·고지, G11. [Phase 4 판정 완료](../phase4-results.md#판정): 통과(소유자 보고 기준, 2026-11-20). 게임 판정은 필수 7단계에 한하며 선택 점검 40행 중 39행은 별도 [미검증]이다. |
| UI 개편 | 57, 58, 59, 61, 63, 4, 10, 13, 14, 16, 18, 20, 21, 27, 35, 38, 50~53, 55, 66, 72, 75, 78, 84, 87(UI 개편 몫), 8·12·30·88(2026-11-25 추가분) | [개편 설계 §7](2026-11-20-ui-redesign.md#7-끝내는-조건). [자동 검사 기록](../ingame-checklist.md#자동-검사)의 `48ebd35` 실행에서 build·clippy·fmt는 종료 0, workspace test는 종료 101이었다. 이 기록은 후속 커밋의 판정이 아니다. 3.30.0.4 `tables`의 빈 한국어 이름 실패 원인은 `6e5355e`에서 바꿨다(§2.2). 소유자 게임과 같은 패치의 완성 팩과 새 UI 게임 점검은 [미검증]이다. Phase 2B 필수 6단계와 Phase 3 필수 4단계는 새 UI로 소유자가 점검해 통과했다(2026-12-01). 원래는 그 전에 Phase 5를 계획하지 않기로 했으나 소유자 결정(2026-11-25)으로 관문을 유예하고 Phase 5 계획을 먼저 쓴다(§0). |
| 5 | 28, 30(`tree`), 31·32(Phase 5 몫), 38, 42, 43, 51, 55, 64, 71, 75 | 성공 기준 6. [Phase 5 자동 검사](../ingame-checklist.md#phase-5-자동-검사)에 명령별 결과를, 같은 점검표의 에이전트 대조와 소유자 게임 점검에는 각각 별도 근거를 기록한다. G6 소유자 게임 점검 8항목이 통과했다(2026-12-01). 판정은 [Phase 5 결과](../phase5-results.md)에 있다. |
| 6(v1 이후, 통합 설정) | [Phase 6 설계 §7](2026-11-26-phase6-settings.md#7-결정-사항)의 설정 검사·저장, 프로세스 대기, `입력`·`고급`과 재시작 | [Phase 6 설계 §9 검증](2026-11-26-phase6-settings.md#9-검증). [Phase 6: 통합 설정 점검표](../ingame-checklist.md#phase-6-통합-설정)에 자동 검사와 소유자 게임 점검을 따로 기록한다. 소유자 점검은 [미검증]이다. |
| 6(v1 이후, 아이템 링크 메뉴) | [아이템 링크 메뉴 설계 §7](2026-11-26-phase6-context-menu.md#7-결정-사항)의 아이템 해석·데이터 팩·omni 분기·메뉴 창 | [설계 §9 검증](2026-11-26-phase6-context-menu.md#9-검증). [Phase 6: 아이템 링크 메뉴 점검표](../ingame-checklist.md#phase-6-아이템-링크-메뉴)에 자동 검사와 소유자 게임 점검을 따로 기록한다. 소유자 점검은 [미검증]이다. |
| v1 이후(ESC 메뉴와 설정 창 재구성) | [ESC 메뉴와 설정 창 §2–4](2026-12-01-exile-ui-feel.md#2-esc)의 ESC 입력·메뉴와 설정 창 전경·배치·항목 | 구현됨. [게임 안 선택 점검](../ingame-checklist.md#esc-메뉴와-설정-창)은 [미검증]이다. |

**판정 구분.** 2026-11-17에는 소유자가 Phase 2B·3 게임 판정을 유예하고 Phase 4에 착수하도록 승인했다. 소유자 결정(2026-11-20)에 따라 Phase 2B는 [필수 6단계](../ingame-checklist.md#필수-점검-phase-2b), Phase 3은 [필수 4단계](../ingame-checklist.md#필수-점검-phase-3)로 판정했으며, 2026-12-01에 모두 통과했다([Phase 2 결과](../phase2-results.md#판정), [Phase 3 결과](../phase3-results.md#판정)). 선택 점검과 1~10막 전체 용어·말투(G5)는 [미검증]이며, 선택 점검은 판정을 막지 않는다. 2B 저장 화면 픽스처(계획 Task 5)는 게임 점검이 아니므로 유예를 유지한다. 소유자 결정(2026-12-01)으로 남은 게임 점검은 [남은 소유자 게임 점검](../owner-checks-todo.md)의 치명적 항목만 진행하고 나머지는 [미검증]으로 둔다.

**UI 개편 관문.** 원래는 Phase 5 계획 전에 소유자가 [UI 개편 점검](../ingame-checklist.md#ui-개편-소유자-점검)과 Phase 2B 필수 6단계·Phase 3 필수 4단계를 새 UI로 점검하기로 했다. 자동 검사 결과, 에이전트가 파일·소스로 대조한 것, PoE 없이 한 Win32 실측, 소유자 게임 보고는 서로 다른 증거이며 하나로 다른 하나를 대신하지 않는다. 기존 Phase 1~4의 판정과 소유자 보고 기록은 바꾸지 않는다. 소유자 결정(2026-11-25)으로 이 관문을 유예하고 Phase 5 계획을 먼저 쓰기로 했다(§0 "Phase 5 계획 관문 유예"). Phase 2B·3 필수 점검은 2026-12-01에 통과했다([Phase 2 결과](../phase2-results.md#판정), [Phase 3 결과](../phase3-results.md#판정)). UI 개편 소유자 점검은 [미검증]이다.

[Phase 4 결과](../phase4-results.md)는 구현의 승인 계약 반영, 자동 검사(각 명령의 종료 코드와 실패), 소유자 게임 판정을 구분한다. 자동 검사에서 알려진 HDR 단독 실패가 나와도 숨기거나 ignore로 바꾸지 않는다. 소유자가 [Phase 4 필수 점검](../ingame-checklist.md#필수-점검) 7단계만 게임 판정 범위로 정했고 이 범위에서 통과했다(소유자 보고, 2026-11-20). 자동 시험·정적 확인·합성 자료·G9 파일 대조는 실제 게임 전경·성능·한국어 검색 결과의 증거가 아니다. `acquire/expected.json`과 `oracle-notes.txt`의 기대값 대조는 Exile-UI 로직·자료와 일치해 소유자가 승인했으며 상인 NPC는 미대조다(소유자, 2026-11-20).

파일 번호는 아래 목록 번호다. **각 Phase가 끝나면 `cargo build --workspace`와 그 Phase까지 만든 시험이 모두 통과해야 한다.** 그래서 파일은 그 파일을 쓰는 첫 Phase에 만들고, 뒤 Phase에서 넓히는 함수·인자·하위 명령은 항목 본문에 "(Phase N에서 추가)"로 적는다. `lib.rs`와 `main.rs`의 모듈·하위 명령 선언도 그 모듈이 생기는 Phase에 더한다.

추가 목표는 다음 Phase의 종료 조건에 포함한다. Phase 1에서는 G9의 게임 데이터 분리와 패치 불일치 경고를 확인한다. Phase 3에서는 G10에 따라 가이드·검색 목록을 외부에서 고친 뒤 정상 변경 반영, 줄 번호가 있는 오류 표시, 오류 때 이전 내용 유지와 게임 전경을 확인한다. Phase 4에서는 G9의 상인 판매 파일 분리·라이선스 고지와 G11의 최대 9개 슬롯을 확인한다. 슬롯을 바꾸고 프로그램을 다시 켜도 각 슬롯의 PoB, 조건, 진행, 획득함 체크가 남아 있어야 한다.

### Target Files to Create/Modify

기존 참고 원본(`concepts_brief.md`, `concepts_brief.history.md`, `research/*`, `Exile-UI/`, `KakaoClient*.txt`)은 바꾸지 않는다. 아래 경로는 저장소 루트 기준이다.

아래 번호는 진행 순서의 파일 항목이다. `구현(Phase 5)`는 현재 코드의 경로와 시그니처다. 아직 구현되지 않은 Phase의 경로와 시그니처는 계획이며, 착수 전에 현재 코드 및 `Cargo.toml`·`Cargo.lock`과 대조한다.

#### 저장소 루트

##### 1. `Cargo.toml` (Create)

*   **Type / Scope**: Cargo 작업 공간
*   **Proposed Changes**: `members`는 크레이트가 생기는 Phase에 더한다(Phase 0: `crates/core`, `crates/platform`, `crates/app`. Phase 1: `crates/datapack-build`). `resolver = "3"`, `[workspace.package] edition = "2024"`. `[workspace.dependencies]`에 공용 버전을 모은다. GPUI 갱신 전 제안에서는 `gpui`, `gpui_platform`, `reqwest_client`, `http_client`를 `git = "https://github.com/zed-industries/zed", rev = "b54cc1d0acc8fe3f7581721ee1195516e7581f9d"`로 두었다. `windows = "0.62"`(GPUI가 쓰는 0.62 계열, Zed `Cargo.lock`은 0.62.2), `raw-window-handle = { version = "0.6", features = ["std"] }`, `serde`, `serde_json`, `toml`, `toml_edit`, `sha2`, `unicode-normalization`, `quick-xml`, `base64`, `flate2`, `regex`, `thiserror`, `log`, `env_logger`, `async-channel`, `notify`, `tray-icon = "0.25"`, `ureq`(`datapack-build` 전용), `clap`, `zip`, `image`를 둔다. `serde`는 `derive`를 켜고, `image`는 기본 기능을 끄고 PNG만 켠다. `quick-xml`은 이벤트 읽기 API를 쓰며 XML 직렬화 기능은 켜지 않는다. `toml`은 기본 기능(`std`, `serde`, `parse`, `display`)을 그대로 쓴다. 위치 정보는 `parse` 기능의 `toml::de::DeTable::parse`가 준다(16번, `toml` 1.2.1 `Cargo.toml` 기준). 크레이트 버전은 처음 만들 때의 최신 안정판으로 정하고 `Cargo.lock`으로 고정한다. `[profile.release]`에는 `lto = "thin"`, `panic = "unwind"`를 둔다. 훅 콜백의 `catch_unwind`가 동작하려면 `unwind`여야 한다.
*   **왜**: Q8의 크레이트 구성을 고정하고, GPUI 커밋을 한 곳에서 관리한다(§10.4).

##### 2. `rust-toolchain.toml` (Create)

*   **Type / Scope**: 툴체인 고정
*   **현재 설정**: `channel = "1.100.0"`, `components = ["rustfmt", "clippy"]`. 채널은 고정 커밋의 Zed `rust-toolchain.toml`과 같다. 위 `Cargo.toml`의 **Proposed Changes**는 당시 제안 기록이며, 현재 GPUI 고정 커밋은 §10.4를 따른다.
*   **왜**: GPUI 고정 커밋이 이 툴체인으로 빌드된다. GPUI 커밋을 올릴 때 같이 올린다(§10.4 점검표 1).

##### 3. `.gitignore` (Create)

*   **Type / Scope**: git 설정
*   **Proposed Changes**: `target/`, `build/`, `tools/extract/node_modules/`, `tools/extract/.cache/`, `Exile-UI/`, `KakaoClient*.txt`, `*.log`, `dist/`를 제외한다.
*   **왜**: 카카오 로그에는 캐릭터명, 귓속말, 길드명이 있다(R6). Exile-UI는 참고 원본이다.

##### 4. `README.md` (Create)

*   **Type / Scope**: 사용자 문서
*   **Proposed Changes**: 무엇을 하는 프로그램인지, 실행 파일과 데이터 팩을 따로 받는 방법, 데이터 팩 위치(실행 파일 옆 `datapack\` 또는 `%APPDATA%\Exile-GPUI\datapack\`), 단축키 기본값, 설정 파일 위치(`settings.toml`은 고친 뒤 다시 켜야 반영된다는 점 포함), CLI 명령(`id`, `guide copy`, `guide reset`)을 적는다. §2.3의 zip 풀기·통째 교체 절차와 두 팩이 있으면 실행 파일 옆 팩이 우선이라는 규칙을 적는다. 경고 네 가지를 넣는다. (1) 상인 판매 데이터 때문에 데이터 팩을 포함한 배포판은 비상업이다. 코드를 상업적으로 쓰려면 `vendor/`를 빼야 한다(R4). (2) 데이터 팩 폴더 안의 가이드를 직접 고치면 교체할 때 사라진다. (3) Exile-UI와 동시 실행은 지원하지 않는다(D24). (4) P0-3에서 화면 단위 캡처(`BitBlt`, DXGI)를 골랐을 때만 넣는다: OBS와 Discord 화면 공유에서 오버레이가 보이지 않는다.
*   **왜**: R4와 D20의 비상업 고지, §3.7 사본 규칙, D24를 사용자에게 알린다.

##### 5. `THIRD_PARTY_NOTICES.md` (Create)

*   **Type / Scope**: 라이선스 고지
*   **Proposed Changes**: poe2-oracle(커밋 `25b75b5`, MIT와 Apache-2.0 전문, 가져온 파일 목록: §10.3 표), exile-leveling(커밋 `b7b2dd0`, MIT 전문, `common/src/route-processing/` 파일 목록과 입력 JSON 목록), Path of Building(커밋 `3dbca44`, MIT 전문, 40칸 궤도 각도), Zed/GPUI(크레이트 라이선스 요약)를 적는다. 데이터 고지는 데이터 팩의 `NOTICE-GGG.txt`와 `vendor/LICENSE-vendor-data`에 있다고 안내한다.
*   크레이트 라이선스 절은 `cargo-about`으로 만든다. `cargo about init`이 저장소 루트에 `about.toml`·`about.hbs`를 만들고, `about.toml`의 `accepted`에 허용할 라이선스를 우선순위대로 적는다. `cargo about generate --workspace --locked -o target/about.md about.hbs`로 생성한 결과를 이 고지 파일의 크레이트 절에 반영해 함께 커밋한다. 근거는 `cargo-about` 문서 사이트의 `generate`·`config` 장과 README이고, 확인 시점의 최신 릴리스는 0.9.3이다. 처음 도입한 버전을 README에 적고 이후 같은 버전을 쓴다.
*   **왜**: D22와 브리프 "가져올 코드"가 요구한다.

##### 6. `.github/workflows/ci.yml` (Create)

*   **Type / Scope**: CI
*   **구현**: Windows에서 `cargo fmt --check`, workspace clippy, 네 크레이트 시험과 `cargo build -p exile-app --release`를 실행한다. Linux에서 `exile-core`·`datapack-build`를 시험하고 Node 22로 추출 도구의 `npm ci`, `npm test`, `tsc --noEmit`을 실행한다. CDN 추출은 CI에서 하지 않는다.
*   **왜**: `core`가 Windows 밖에서도 시험된다는 Q8의 전제를 계속 지킨다.

*   **라이선스 파일**: 코드 라이선스(Q17)를 소유자가 정하면, 첫 공개 전에 저장소 루트에 `LICENSE-MIT`나 `LICENSE-APACHE`를 만들고 `Cargo.toml`의 `license`를 채운다. v1 개발 중에는 만들지 않는다.

#### `crates/core` (순수 로직, `windows`와 `gpui` 의존 없음)

##### 7. `crates/core/Cargo.toml` (Create)

*   **Type / Scope**: 라이브러리 크레이트 `exile-core`
*   **Proposed Changes**: 의존: `serde`, `serde_json`, `toml`(위치 정보 포함 읽기), `sha2`, `unicode-normalization`, `quick-xml`, `base64`, `flate2`, `regex`, `thiserror`, `log`. 모듈: 아래 8~30.
*   Phase 2부터 개발 의존에 `image`를 더한다(기본 기능 끔, PNG만 켬). `capture/`는 PNG를 읽어 BGRA로 바꾼 뒤 순수 비교기에 넘긴다. 제품 `core`의 일반 의존에는 디코더를 넣지 않는다.
*   **왜**: R11의 게임 없이 하는 시험 7종을 GPUI 없이 돌린다.

##### 8. `crates/core/src/lib.rs` (Create)

*   **구현**: 모듈 선언과 공용 `Diagnostic { file, line, column, severity, kind, message, suggestions }`. `DiagnosticKind::PageTooLong`만 `Warning`이고 나머지는 `Error`다(§3.2).
*   **왜**: 빌드 검사와 실행 중 다시 읽기 검사가 같은 오류 형식을 쓴다(R5).

##### 9. `crates/core/src/ids.rs` (Create)

*   **Proposed Changes**: 문자열 새 타입 `AreaId`, `QuestId`, `OfferId`, `NpcId`, `GemId`(`BaseItemTypes Id`), `MonsterId`, `ClassId`, `AscendancyId`, `ItemClassId`, `StepId`. 종류가 붙은 참조 `TypedRef`와 `parse("area:1_1_3") -> Result<TypedRef>`.
*   **왜**: 이름이 아니라 `Id`로 참조한다는 원칙(D10, R5)을 타입으로 강제한다.

##### 10. `crates/core/src/datapack/mod.rs`, `meta.rs`, `names.rs`, `gems.rs`, `rewards.rs`, `vendor.rs`, `tree_index.rs`, `load.rs` (Create)와 `index.rs` (삭제, 2026-11-25)

*   **Proposed Changes**:
    *   `meta.rs`: §2.3의 `meta.json` 타입. `wiki_fetched_at`은 선택 필드다. `DATAPACK_FORMAT = 2`이며 로더는 형식 1과 2를 읽고, 3 이상은 젬 JSON을 읽기 전에 `NewerFormat`으로 거부한다.
    *   `names.rs`: `names.json` 타입. 표마다 구조체를 둔다(`AreaEntry { en, ko, act, is_town }`, `QuestEntry { en, ko, act }`, `AscendancyEntry { en, ko, character }`, 나머지는 `NameEntry { en, ko }`). `is_hideout(&AreaId) -> bool`(`Hideout` 포함, Q21).
    *   `gems.rs`: §2.3의 `game/gems.json` 타입. `GemEntry { support: bool, vaal: bool, required_level: u32, color: GemColor }`를 정의한다. `GemColor { Str, Dex, Int, White }`의 직렬화 값은 `"str"`·`"dex"`·`"int"`·`"white"`이며 빠진 필드는 `White`로 읽고 쓸 때는 `White`도 생략하지 않는다. `GemId`를 키로 읽고 쓴다.
    *   `rewards.rs`: `quest_rewards.json` 타입.
    *   `vendor.rs`: `vendor_rewards.ko.json` 타입. `classes`는 `enum Classes { All, List(Vec<ClassId>) }`이고, 빈 목록은 역직렬화 오류로 처리한다.
    *   `tree_index.rs`: `tree/index.json`, `orbits.json` 타입.
    *   `load.rs`: `DataPack::load(dir) -> Result<DataPack, LoadError>`. JSON 해석 오류에는 파일·줄·열이 있다. 지원 범위보다 새 형식은 `LoadError::NewerFormat`이고 해시는 검사하지 않는다(§2.3). `game/{names,quest_rewards,gems}.json`과 `guide/`는 필수다. `vendor/`가 있으면 판매 JSON을 읽고, `tree/index.json`과 `tree/orbits.json`은 각각 있을 때만 읽는다.
    *   `index.rs`(삭제): 영어/한국어 → `Id` 역색인이었으나 제품 코드에서 쓰지 않아 2026-11-25에 삭제했다.
*   **왜**: 데이터 팩 형식의 정의가 있는 유일한 곳이다. `datapack-build`는 같은 타입으로 파일을 쓴다.

##### 11. `crates/core/src/patch.rs` (Create)

*   **Proposed Changes**: `PatchVersion::parse("3.29.3.4")`는 점으로 나눈 숫자를 두 개 이상, 자리 수 제한 없이 받는다(`3.25.3.9.2`도 받음). `compare(pack, log) -> PatchMatch { Same, HotfixOnly, DifferentMinor }`는 앞 두 숫자(x.y)가 다르면 `DifferentMinor`, 같고 나머지가 다르면 `HotfixOnly`다.
*   **왜**: §2.5의 두 단계 경고.

##### 12. `crates/core/src/geometry.rs` (Create)

*   **Proposed Changes**: `PhysicalRect`, `PhysicalPoint`, `LogicalRect`, `to_logical(rect, scale)`, `to_physical(rect, scale)`, `clamp_into(rect, client)`.
*   **구현(UI 개편 추가)**: `PhysicalRect::contains`로 물리 좌표의 커서가 가이드 창의 마지막 배치 사각형 안에 있는지 판정한다(50번).
*   **왜**: 물리/논리 픽셀 변환을 한 곳에서만 한다(R3, 성공 기준 6).

##### 13. `crates/core/src/settings.rs` (Create)

*   **Proposed Changes**: §4의 `settings.toml` 타입과 기본값(Phase 2에서 `[hotkeys] universal`을 더함). 단축키 문법 해석 `Hotkey::parse("Ctrl+Shift+Q")`. 이 해석은 가상 키 이름 표만 담고, 스캔 코드 변환은 `platform`이 채운다.
*   **구현(UI 개편)**: `Hotkeys`에 `toggle_guide`, `toggle_guide_select`, `toggle_settings`, `toggle_debug`(`Option<Hotkey>`)를 더했다. 기본값은 빈 문자열(`None` = 끔)이다. 단축키 이름에 `` ` ``(`KeyName::Backtick`)가 들어가며 화면에 보일 때의 이름(`Hotkey::label`)도 `` ` ``다. 처음에는 `Ui`에 `font_family`·`font_size`(기본 `Spoqa Han Sans Neo`·14, 크기 8~48)를 두었다. `DEFAULT_SETTINGS_TOML`에 네 창 키(빈 값)와 `[ui]`가 들어 있다.
*   **구현(UI 개편 추가)**: `Ui`와 `DEFAULT_SETTINGS_TOML`에 `guide_fade`(기본 `false`)·`guide_fade_seconds`(기본 5)를 더했다. `GUIDE_FADE_SECONDS_RANGE`(1~60) 밖은 파싱·저장 오류다. `save_ui(path, &Ui)`는 이전에는 글꼴·글자 크기만 썼으며 이제 `[ui]` 네 값을 원자적으로 저장한다(빠진 키 추가, 주석·순서·다른 절 보존, 파일이 없으면 기본 설정 파일을 만든 뒤 고침, 읽거나 해석하지 못하면 쓰지 않음). 실패하면 `UiSaveError`를 돌려준다(§4).
*   **왜**: D7(텍스트 설정)과 R11의 단축키 문법.

##### 14. `crates/core/src/state/mod.rs`, `app_state.rs`, `slot.rs`, `calibration.rs`, `guide_copies.rs`, `store.rs` (Create)

*   **구현**: §4의 JSON 타입과 `store.rs`의 `save_atomic`, `update_atomic`, `load_or_default`. 같은 폴더에 임시 파일을 써 `sync_all` 뒤 `std::fs::rename`으로 교체한다. 더 새 형식은 `Loaded::writable`이 거짓이며 저장·삭제하지 않는다. 슬롯은 1~9번만 허용하고 PoB 해석 결과가 아니라 받은 본문을 저장한다.
*   **구현(Phase 4부터)**: `slot.rs`는 `SLOT_FORMAT = 2`, `Versioned::SUPPORTED_FORMAT`, `GemChoice { Act(u8), Skip }`를 쓴다. 형식 1은 다음 저장 때 2로 쓰고, 형식 3 이상은 원문을 보존한다. 젬 선택의 `act`·`skip` 동시 사용이나 중복 키는 거부한다. `initial_skill_selection`과 `initial_tree_selection`은 UI 개편 이후 모든 문서 위치를 체크한다. 저장된 선택은 길이를 검사하며 전부 false도 유효하다.
*   **구현(UI 개편)**: `calibration.json`은 형식 2다. `Calibration.entries`는 대상 id → 보정 목록(`Vec<StoredCalibration>`, 캡처 방식·HDR·클라이언트 크기·배율의 맥락마다 하나)이고, 같은 대상·같은 맥락으로 저장하면 그 하나만 바꾼다. 형식 1(대상마다 맥락 하나)은 읽을 때 대상마다 하나짜리 목록으로 바꾸며 다음 저장 때 형식 2로 쓴다. 감지와 `필요` 판정은 지금 맥락과 같은 보정을 찾고 같은 대상·같은 맥락이 여럿이면 `saved_at`이 가장 최근인 것을 쓴다. PNG 이름은 `{id}-{w}x{h}-{배율}-{hdr|sdr}-{방식}-{f32 비트}-{UTC 초}`다(§8). `AppState`는 `window_rects`를 읽을 때 옛 키 `toast`·`slot`·`regex_menu`를 무시한다. `SlotState`에 `tree_selection: Vec<bool>`(PoB 트리 스펙 문서 순서)을 더했다. 이 필드가 없는 기존 파일은 PoB를 해석한 뒤 모두 체크로 채우고(`fill_missing_tree_selection`) 형식 번호는 2로 유지한다.
*   **왜**: Q6 결정(기계 상태 JSON)과 슬롯 결정.

##### 15. `crates/core/src/search_strings.rs` (Create)

*   **구현**: `search_strings.toml` 타입(`List { id, name, entries }`, `Entry`의 `strings` 또는 `template` + `n`). `Entry::first() -> Cursor`는 문자열 인덱스 0 또는 설정의 `start`를 고른다. `Entry::render(cursor: Cursor) -> Result<String, TooLong>`가 문자열을 만들고, `Entry::wheel(cursor: Cursor, up: bool) -> Option<Cursor>`는 넘길 위치만 돌려준다(범위 끝에서는 `None`, 순환하지 않음). `Cursor { index, n }`는 열린 붙여넣기 세션이 보관하며 닫으면 버리고 저장하지 않는다. 문자열 길이는 §4의 250자 제한으로 검사한다. 예약 `id`(§4) 검사: `passive_tree`는 목록 이름으로 쓸 수 없고, `universal`은 범용 목록으로만 읽고 감지 순서에서 뺀다.
*   **왜**: §4의 Search-Strings 형식과 휠 넘기기.

##### 16. `crates/core/src/guide/mod.rs`, `schema.rs` (Create)

*   **Proposed Changes**: §3.1 표의 타입(`GuideFile { meta, sections }`, `Section { id, pages }`, `Page { area, steps }`, `Step { … }`), `deny_unknown_fields`. `GuideFile.sections`는 `#[serde(rename = "section")]`, `Section.pages`는 `rename = "page"`, `Page.steps`는 `rename = "step"`로 읽는다. 단계 `icons`·`target_area`·`passing` 필드는 거부한다. 글 속 아이콘 토큰 검사는 §3.3을 따른다. `GuideFile`은 직렬화하지 않는 `locations: SourceMap`도 가진다. `SourceMap`은 섹션/페이지/단계의 배열 인덱스와 필드 경로를 키로, `SourceLocation { line: u32, column: u32 }`를 보관한다. 중복 `Id`가 있어도 두 위치를 구별한다. `meta`의 각 필드, 섹션 `id`, 페이지 `area`, 단계 `id`·`when`·`text`·각 `sub`·각 `refs` 항목의 위치를 남긴다. 파서는 `toml::de::DeTable::parse(text)`로 한 번 읽는다. 결과 `Spanned<DeTable>`은 모든 키와 값에 바이트 범위(`Spanned::span()`)를 가지므로 이 표를 걸어 `SourceMap`을 만들고, 같은 표를 `toml::de::Deserializer::from(...)`에 넘겨 `GuideFile`로 역직렬화한다(`toml` 1.2.1의 `de/parser/detable.rs:20`, `de/deserializer/mod.rs:59-69`). 역직렬화 오류의 위치는 `toml::de::Error::span()`이다. 바이트 위치는 앞쪽 줄바꿈 수로 줄을, 그 줄 시작부터의 문자 수로 열을 구해 둘 다 1부터 센다. `parse_file(path, text) -> Result<GuideFile, Vec<Diagnostic>>`와 `check`는 이 위치를 진단에 쓴다. 빈 구간은 섹션 위치를, 단계 없는 페이지는 페이지 `area` 위치를 가리킨다.
*   **왜**: Q3(TOML) 결정의 스키마.

##### 17. `crates/core/src/guide/conditions.rs` (Create)

*   **Proposed Changes**: `Conditions { bandit, league_start, library }`, `When::matches(&Conditions)`, `all_combinations() -> [Conditions; 16]`.
*   **왜**: R5의 3축 16조합.

##### 18. `crates/core/src/guide/check.rs`, `suggest.rs` (Create)

*   **Proposed Changes**: `check(guide, datapack) -> Vec<Diagnostic>`. §3.2의 네 검사와 `datapack_min`·데이터 팩 `x.y`의 호환 검사를 한다. 별도 언어 인자는 없다(2026-11-17). `suggest.rs`는 알 수 없는 `Id`에 대해 `Id`와 이름의 편집 거리로 후보를 최대 3개 고른다.
*   **구현(UI 개편)**: `check`는 §3.2의 5번으로 16개 조건 조합마다 각 페이지의 가이드 줄(단계 줄 + 하위 줄)을 세어 `MAX_PAGE_GUIDE_LINES = 8`을 넘으면 `DiagnosticKind::PageTooLong`을 낸다. 이 종류의 심각도는 `Warning`이다. `datapack-build check`·`pack`(`read_checked`)은 이를 오류로 올려 배포 팩이 상한을 넘지 못하게 하고, 앱 시작·다시 읽기(`guide_dir`·사용자 사본)는 경고로만 알려 지금까지 열리던 가이드를 거부하지 않는다. PoB 조건이 숨긴 보상 단계 때문에 같은 지역의 두 묶음이 한 페이지로 합쳐지는 경우는 16조합 검사가 보장하지 못하며 그런 페이지는 창이 커져서 보인다.
*   **왜**: 빌드(`datapack-build check`)와 실행 중 다시 읽기가 같은 검사를 쓴다(R5).

##### 19. `crates/core/src/guide/sources.rs` (Create)

*   **구현(Phase 3)**: `SourceDirs { guide_dir, user_dir, pack_dir }`를 받아 `resolve_file(name, &dirs) -> Option<ResolvedFile>`·`resolve_all(&dirs)`로 §3.7의 막별 읽는 곳을 정한다. `load_guide(&dirs, pack)`는 전체 읽기·검사를 한다. `watch_dirs(&dirs)`는 감시 후보 폴더를 돌려주며, 없는 폴더를 건너뛰는 것은 `app::watch`다. `copy_act`, `reset_act`, `keep_copy`, `file_hash`, `stale_copies(copies, user_dir, pack_dir)`가 덮어쓰기 없는 사본 생성·백업·원본 SHA-256 비교를 맡는다. `GuideCopy`는 `base_hash`와 `pack_patch`를 기록하며 §4의 잠금 없는 경합 제한이 있다.
*   **왜**: "기본 따라가기 + 전체 사본 + 변경 알림" 결정.

##### 20. `crates/core/src/guide/view.rs` (Create)

*   **Proposed Changes**: `visible_steps<'a>(guide: &'a Guide, conditions: &Conditions, build: Option<&'a BuildPlan>) -> Vec<VisibleStep<'a>>`. 조건으로 거르고, `build`가 있으면 PoB 조건(§3.5)의 숨김과 건너뜀을 적용한다. `VisibleStep<'a> { act, section_id, step, skipped, quest_anchor, build }`는 `Copy`이고 `acquisition_lines(&self) -> impl Iterator<Item = &'a AcquireLine>`이 `reward_offers`를 `lines_by_offer`에 대응시켜 보상·구매 하위 줄을 참조로 순회한다(독립 `VisibleStep`·새 단계 `Id`·단계별 벡터 할당 없음). 보상 offer가 없는 퀘스트의 구매 줄(예: `a6q4`)은 소유자 승인(2026-11-20)에 따라 `quest`가 같은 기존 단계(여럿이면 가이드 순서의 첫 보이는 단계, `quest_anchor`)의 하위 줄로 `BuildPlan::lines_by_quest`에서 이 순회에 포함되며, 가짜 offer·새 단계 `Id`는 없고 숨김/건너뜀 판정은 계속 `reward_offers`만 본다. `validate_acquire_anchors(guide, build) -> Vec<String>`은 선택 획득처에 대해 보상 offer 단계도 `quest` 단계도 가이드에 없을 때만 게임 `Id`만 담은 진단을 낸다. `build`가 `None`이면 PoB 없는 기존 16조건 목록과 같다. 숨긴 단계는 목록에 없고 건너뜀 표시는 목록에 남는다.
*   **구현(UI 개편)**: `placeholder.rs`는 참조 종류와 `Icon`을 span으로 내고, 렌더러는 토큰 위치에 아이콘을 그리며 문장에서 추론하지 않는다. `schema.rs`의 `Icon::pack_path()`가 팩의 `icons/` 경로를 준다. `acquisition_lines`의 보상 젬만 단계 끝에 붙이고 구매 안내는 `purchase_marker(view, build, areas, act)`가 정한 위치에 `Icon::Buy`를 포함해 한 줄로 그린다(§3.5).
*   **왜**: 진행 모델과 화면이 같은 목록과 같은 페이지 묶음(§3.8)을 쓴다. 그래야 "짧게 N번 = 페이지 N개"(성공 기준 2(a))가 성립한다.

##### 21. `crates/core/src/guide/placeholder.rs`, `particle.rs` (Create)

*   **구현**: `parse_template(&str) -> Result<Vec<Piece>, TemplateError>`(`{name}`, `{name:조사}`, `{@이름}`, `{{`, `}}`). `render_spans(pieces, refs, pack)`는 글 속 아이콘과 참조 종류를 span으로 내보낸다. 조사를 명시한 자리표시에만 `particle::choose`를 적용한다(§3.3).
    *   **한글 음절**: 종성 번호 = (글자 코드 − 0xAC00) mod 28. 0이면 받침 없음. `으로/로`는 종성이 없거나 ㄹ(8)이면 `로`.
    *   **숫자**: 한국어로 읽은 소리의 받침을 쓴다. 0(영)ㅇ, 1(일)ㄹ, 2(이) 없음, 3(삼)ㅁ, 4(사) 없음, 5(오) 없음, 6(육)ㄱ, 7(칠)ㄹ, 8(팔)ㄹ, 9(구) 없음.
*   **왜**: R5의 조사 자리표시와 성공 기준 5.

##### 22. `crates/core/src/guide/translation.rs` (삭제, 2026-11-17)

*   **결정**: 소유자가 번역 층을 기각했다(§3.4). 파일·원문 해시·조회 상태는 만들지 않는다. 번호는 과거 설계 참조를 위해 유지한다.

##### 23. `crates/core/src/progress.rs` (Create)

*   **구현**: `Progress { max, display, last_area, last_manual_at }`. `on_area`, `next`, `prev`, `fast_forward(view)`(`last_area` 사용), `reset`, `relocate`는 `ProgressChange`를 돌려준다. `on_area`는 §3.8의 다음 페이지·마을·우회 지역·따라잡기를 적용하며 표시를 뒤로 옮기지 않는다. `ProgressNotice`에는 시작·끝·대상 없음·위치 재조정이 있다. 빈 목록은 `Session`에서 처리하고 이 함수에는 비어 있지 않은 목록을 넘긴다. 시각 차이는 `tick_ms()`와 같은 32비트 시계의 `wrapping_sub`로 잰다.
*   **왜**: R5 진행 모델과 성공 기준 1, 2.

##### 24. `crates/core/src/replay.rs` (Create)

*   **Proposed Changes**: `guide_walk(view: &[VisibleStep], areas, variant: Plain | TownRoundTrip | Reentry) -> Vec<LogEvent>`(가이드에서 지역 생성 이벤트 열 만들기, 마을은 그 막의 `is_town` 지역). `replay(events, view, areas, lookahead_steps) -> Vec<ReplayFailure { variant, step, area }>`(이벤트마다 §3.8을 적용하고 표시 페이지의 `area`가 그 지역이 아니면 실패로 모은다. 마을 왕복 변형의 마을과 이미 지난 지역 복귀는 우회라 제외). `replay_all(guide, datapack, settings) -> Vec<(Conditions, ReplayFailure)>`(조건 조합 × 세 변형).
*   **왜**: 성공 기준 1의 오프라인 판정. 진행 모델이 가이드대로 가는 플레이어를 놓치지 않는지 본다.

##### 25. `crates/core/src/detect.rs` (Create)

*   **구현**: `Image { width, height, bgra: Vec<u8> }`, `search_region(rect: PhysicalRect, client_size: (u32, u32)) -> PhysicalRect`(사방 8픽셀을 더하고 클라이언트 영역과 교차), `find(template: &Image, haystack: &Image, tolerance: u8) -> Option<PhysicalPoint>`(캡처 이미지 안에서 비교, §8). `CaptureMethod { PrintWindow, BitBlt, DxgiDuplication, GraphicsCapture }`, `CaptureContext { method, hdr: bool, client_size: (u32, u32), scale: f32 }`, `CalibrationEntry { id, rect: RectJson, context: CaptureContext, saved_at }`와 `CalibrationEntry::is_valid(current: &CaptureContext)`(맥락 값이 하나라도 다르면 무효, §8).
*   **왜**: R3 판정 기준과 R11 시험 7(저장 화면 비교).

##### 26. `crates/core/src/log/mod.rs`, `parse.rs`, `tail.rs` (Create)

*   **Proposed Changes**:
    *   `parse.rs`: `parse_line(&str) -> Option<LogEvent>`. 이벤트는 `AreaGenerated { level, area }`, `LevelUp { character, level }`, `WebRoot { patch }`. 패턴은 §5 표이고 `] ` 뒤만 본다.
    *   `tail.rs`: `TailState { identity, offset, partial }`, `on_read(identity, len, bytes) -> Vec<String>`(반쯤 쓴 줄 보관, 파일이 바뀌거나 잘리면 처음부터). 반쯤 쓴 줄의 64KiB 상한과 다음 줄바꿈까지 버린 뒤 계속 읽는 규칙은 §5를 따른다. 실제 파일 열기와 파일 식별자는 `platform`이 준다.
*   **왜**: R6. 파일 식별자 판정을 순수 로직으로 두어 회전과 잘림을 합성 자료로 시험한다.

##### 27. `crates/core/src/input/mod.rs`, `machine.rs`, `bindings.rs` (Create)

*   **Proposed Changes**:
    *   `machine.rs`: §6.2 상태 기계. `KeyMachine::on_event(RawKey, now: u32) -> Option<Action>`, `on_deadline(now: u32) -> Option<Action>`, `deadline() -> Option<u32>`, `reset()`. 시각은 `GetTickCount`와 같은 32비트 밀리초를 인자로 받고, 순환을 `wrapping_sub`로 처리한다.
    *   `Action { key: ActionKey, phase: ActionPhase }`를 정의한다. `ActionKey`는 `GuidePrev`, `GuideNext`, `Omni`, `Universal`(Phase 2), `ToggleGuide`, `ToggleGuideSelect`, `ToggleSettings`, `ToggleDebug`(UI 개편), `TreePrev`, `TreeNext`, `TreeAscendancy(u8)`, `TreeHide`, `TreeClose`, `WheelExit`이고 전직 번호는 1~4만 허용한다(`TreeOverview`는 `6afe59e`에서 제거). `ActionPhase`는 `Press`, `Release`, `Short`, `Long`이다. 휠과 끌기 좌표는 `HookEvent::Mouse`로 따로 보낸다. `ShortLong`은 짧게/길게를, `PressRelease`는 누름/뗌을 보낸다. `Observe`는 같은 누름/뗌을 보내되 게임 입력을 막지 않는다.
    *   `bindings.rs`: 입력 모드(기본, 트리 도식, 휠 넘기기)별 대응표(§6.4)와, 설정에서 세 대응표를 만드는 `build_tables(&Settings, resolve) -> [Bindings; 3]`. `Binding { action, consume, kind: ShortLong | PressRelease | Observe }`. 스캔 코드 색인은 `scan | (extended << 8)`이다. 모드마다 512칸을 두고 각 칸에는 수정키 조합 16개의 `Option<Binding>`을 고정 배열로 둔다. 수정키 비트는 Ctrl=1, Shift=2, Alt=4, Win=8이다. 배열은 시작할 때 만들며 콜백에서 할당하지 않는다. 트리 도식 키의 스캔 코드는 `1`~`4`가 `0x02`~`0x05`, `Q`가 `0x10`, `E`가 `0x12`, `Alt`가 `0x38`이다.
    *   **구현(UI 개편)**: `build_tables`의 공통 항목(`entries`)이 8개(`COMMON_BINDINGS`)가 되어 네 창 토글 키가 기본·트리·휠 세 대응표에 모두 `PressRelease`·막기 항목으로 들어간다(§6.4). 설정 값이 빈 문자열이면 항목을 넣지 않는다(끔). 같은 키·수정키 조합이 둘 이상이면 `BindingError::Conflict { first, second }`이며 휠 대응표의 `wheel_exit`(`Esc`)와도 같은 검사로 충돌한다. 단축키 문법에 `` ` ``(`KeyName::Backtick`, Windows `VK_OEM_3`)를 더했다(13번).
*   **왜**: 성공 기준 2(a)의 재생 시험을 Windows 없이 돌린다.

##### 28. `crates/core/src/item_text.rs` (Create, Phase 5)

*   **현재 구현**: `parse(clip: &str, pack: &DataPack) -> Result<ItemText, NotParsed>`, `ItemText { class: ItemClassId, rarity: Option<Rarity>, name: String, gem: Option<GemId>, base: Option<String>, unidentified: Option<bool>, item_level: Option<u32>, sockets: u8, map_reward: Option<String>, unique_modifier: bool }`. 종류·희귀도 머리줄은 `ClientStrings`의 한국어 값 + `": "`으로 찾는다(§7.4).
*   **왜**: D19(한국어 아이템 파서는 v1 범위)와 젬 링크 안내.

##### 29. `crates/core/src/pob/mod.rs`, `decode.rs`, `xml.rs`, `gems.rs`, `link.rs` (Create, Phase 4)

*   **Proposed Changes**: `link.rs`: `parse_pobbin(&str) -> Option<PobbinRef { user: Option<String>, id }>`, `raw_url(&PobbinRef) -> String`. `decode.rs`: `decode(input: &str) -> Result<Vec<u8>, PobError>`. §9.1의 입력 2MiB 제한(바깥 ASCII 공백을 지우기 전 크기), 바깥 ASCII 공백 제거, base64(URL-safe와 표준, 패딩 유무), zlib(64MiB+1까지만 읽어 초과는 `TooLarge`), 원시 XML(지운 안쪽 바이트를 다시 직렬화하지 않음). base64 위치는 원래 입력의 바이트 위치다. `xml.rs`: `parse_xml(xml: &[u8], pack: &DataPack) -> Result<Pob, PobError>`. 필요한 필드만 스트리밍으로 읽고 DTD와 사용자 정의 엔티티는 무시하는 하위 트리 안에서도 거부하며 `Import`·`Items`·`Notes` 하위 트리는 건너뛰고 Import 값은 결과에 저장하지 않는다. 선언 앞의 공백·주석은 잘못된 XML이다. `gems.rs`: `resolve(name_spec, pack) -> Option<GemId>`는 이름 정확 일치 → `nameSpec + " Support"` 순으로 찾고 Royale을 제외한 뒤 보상/판매 포함 → 낮은 요구 레벨 → `Id` 순으로 고른다. `mod.rs`: `parse(raw, pack) -> Result<Pob, PobError>`, `Pob { class, ascendancy, bandit, active_skill_set, skill_sets, active_spec, specs, warnings }`, `Pob::active_skill_set_index()`, `PobError { Empty, InvalidLink, Network(NetworkFailure { Timeout, Transport, Http(u16) }), NotFound, TooLarge { limit }, Base64 { offset }, Zlib, Xml { line, column, message }, NoSkillSet }`. 오류 표시에 raw·XML 조각·개인 URL을 넣지 않는다. 슬롯을 읽을 때도 저장된 본문을 같은 해석 경로로 처리한다.
*   **왜**: D25와 성공 기준 8. 네트워크 요청은 `app`이 한다(62번).

##### 30. `crates/core/src/acquire.rs`, `regex.rs`, `tree/mod.rs`, `tree/data.rs`, `tree/version.rs`, `tree/sets.rs`, `tree/layout.rs`, `tree/stage.rs` (Create, Phase 4~5)

*   **Proposed Changes**:
    *   `acquire.rs`: `plan(slot: &SlotState, pob: &Pob, pack: &DataPack) -> BuildPlan`. `SlotState`는 영속 자료, `Pob`는 파생 해석, `BuildPlan`은 선택과 팩에서 계산한 안내이며 원문을 매번 해석하지 않는다. `BuildPlan { gems: BTreeMap<GemId, GemPlan>, lines_by_offer: BTreeMap<OfferId, Vec<AcquireLine>>, lines_by_quest: BTreeMap<QuestId, Vec<AcquireLine>> }`, `GemPlan { gem, candidates: Vec<Candidate>, selected: Option<Candidate>, availability, skipped, acquired }`, `Candidate { source, act, offer: Option<OfferId>, quest, npc }`, `Availability { Yes, No, Unknown }`, `Source { Quest, Vendor, Unknown }`, `BuildPlan::vendor_targets(act) -> Vec<GemId>`(그 막에서 사기로 한 미획득·비Skip 젬, 중복 없음). 정렬·offer 용량·Skip/acquired 제외·고른 막 규칙은 §3.5다. 보상 offer가 없는 퀘스트(예: `a6q4`)의 구매 젬은 §3.5의 소유자 승인(2026-11-20)에 따라 가짜 offer를 `Candidate`나 `lines_by_offer`에 만들지 않고 `lines_by_quest`에 둔다.
    *   `regex.rs`: `vendor_regex(gems: &[GemId], pack: &DataPack) -> Result<Vec<String>, RegexError>`(§12). `RegexError { MissingGem(GemId), NameTooLong(GemId) }`. 본문은 246자 이하, 전체는 250자 이하이고 빈 입력은 빈 목록이다.
    *   **구현(UI 개편)**: `BuildPlan::vendor_targets(act)`는 구매로 고른 미획득·비Skip 젬 중 선택 후보의 막이 `act`인 젬과, 선택 후보의 막이 `act`보다 앞이고 `act`에 그 젬을 파는 상인 후보(`Candidate { source: Vendor, act }`)가 있는 이월 젬을 중복 없이 `GemId` 사전순으로 돌려준다(`GemPlan::purchase_candidates(act)`, §12). `BuildPlan.vendor_offers_by_quest`(구매 후보 퀘스트의 첫 보상 offer, 뒤 막 포함)는 `view::purchase_marker`가 구매 줄 anchor를 찾을 때 쓴다. `regex.rs`와 정규식 문자열 생성 규칙은 그대로이며 메뉴 대신 바로 붙여넣기에 쓴다(§12).
    *   **구현(UI 개편 추가)**: `acquire.rs`의 `plan`은 후보를 모으기 전에 `pob.class`에 해당하는 `STARTER_GEMS`와 공통 `EXCLUDED_SUPPORT_GEMS`를 `GemId`로 거른다(§3.5, D21 예외). 제외 젬은 `BuildPlan`에 들어가지 않으며 보상 offer 배정에도 참여하지 않는다.
    *   **구현(Phase 5)**: `tree/data.rs`: `TreeData::from_json(bytes: &[u8]) -> Result<TreeData, TreeDataError>`, `TreeData::load(path: &Path) -> Result<TreeData, TreeDataError>`, `is_cluster(id: u32, data: &TreeData) -> bool`.
    *   **구현(Phase 5)**: `tree/version.rs`: `resolve(tree_version: &str, pack: &DataPack) -> Result<TreeRef, TreeVersionError>`(§9.2).
    *   **구현(Phase 5)**: `tree/sets.rs`: `diff(prev: Option<&TreeSpec>, cur: &TreeSpec, data: &TreeData) -> TreeDiff`, `ascendancy_views<'a>(specs: impl IntoIterator<Item = &'a TreeSpec>, data: &TreeData) -> [Option<TreeDiff>; 4]`, `lab(spec: &TreeSpec, data: &TreeData) -> u32`(§9.3).
    *   **구현(Phase 5)**: `tree/layout.rs`: `position(node: &Node, data: &TreeData, orbits: &Orbits) -> Option<NodePosition>`, `edge_geometry(start: &NodePosition, end: &NodePosition) -> EdgeGeometry`, `bounds(points: impl IntoIterator<Item = (f32, f32)>) -> Option<Bounds>`, `fit(bounds: Bounds, width: f32, height: f32, margin: f32) -> Fit`(§9.4).
        *   그룹 좌표 `(gx, gy)`, 궤도 `o`, 궤도 안 번호 `i`, 그 궤도의 칸 수 `n`일 때 각도 θ는 `n = 16`이면 16칸 표, `n = 40`이면 40칸 표, 그 밖이면 `360·i/n`도(위쪽에서 시계 방향)다. 위치는 `(gx + r·sin θ, gy − r·cos θ)`이고 `r`은 `data.json`의 `constants.orbitRadii`에서 읽는다.
    *   **구현(Phase 5)**: `tree/stage.rs`: `pair(tree_stage: u32, selection: &[bool]) -> Option<StagePair>`, `step(tree_stage: u32, selection: &[bool], forward: bool) -> Option<u32>`(§9.3).
*   **왜**: 성공 기준 3, 6, 7.

##### 31. `crates/core/tests/*.rs` (Create)

*   **Type / Scope**: 통합 시험
*   **Proposed Changes**:
    *   `log_parse.rs`(Phase 1): 이벤트 세 종류. 16진 ID가 다른 줄, 날짜가 거꾸로 된 줄, 채팅 줄과 쓰지 않는 시스템 줄(지역 진입, `/whois`) 무시.
    *   `log_tail.rs`(Phase 1): 반쯤 쓴 줄, 잘림, 같은 길이 이상의 새 파일(식별자 변경).
    *   `log_replay.rs`(Phase 1): 픽스처 가이드로 `replay_all`을 돌리면 실패 0. 일부러 `lookahead_steps`보다 먼 지역을 끼운 이벤트 열은 표시와 `max`를 움직이지 않는다(성공 기준 1).
    *   `input_machine.rs`(Phase 0): 짧게 N번 → N, 마감 전 뗌 → 짧게, 마감까지 뗌 없음 → 길게 1번, 자동 반복 무시, 32비트 시각 순환, `reset()` 뒤 다음 누름부터 정상 판정.
    *   `progress.rs`(Phase 1): §3.8 규칙 각각(재진입 무시, 자동 진행 2초 대기, 다음 페이지, 우회 지역 유지, 앞보기 따라잡기, 이전 지역 재진입에도 뒤로 가지 않음, 마을 규칙, 빨리 넘기기 대상 없음, 초기화), 짧게 N번이 페이지 N개 이동이고 조건으로 숨은 단계는 세지 않음(성공 기준 2(a)).
    *   `guide_check.rs`(Phase 1): 정상 가이드 통과. 빈 구간, 알 수 없는 `Id`(후보 포함), 중복 `Id`, 자리표시 누락이 줄 번호와 함께 나온다.
    *   `guide_sources.rs`(Phase 1, Phase 3에 넓힘): §3.7 읽는 순서(`guide_dir`가 있으면 그것만, 사본, 데이터 팩), 사본을 만들거나 지운 뒤 같은 파일의 읽는 곳이 바뀜.
    *   `translation.rs` 시험 계획은 삭제(소유자, 2026-11-17, §3.4).
    *   `particle.rs`(Phase 3): 받침 있음/없음, ㄹ과 `으로`, 숫자, 라틴 문자, 끝 괄호, 조사 없는 자리표시와 이름·조사의 실제 렌더링(성공 기준 5).
    *   `regex_gen.rs`(Phase 4): 250자 이하, 대상 영어 이름이 모두 맞음, 데이터 팩의 다른 젬 이름은 맞지 않음(R11 시험 4). 특수 문자가 든 이름과 한국어 대체 목록(선택 `regex_ko`)도 같은 길이·대상 일치·다른 젬 비일치 검사를 한다. 획득함·비활성 묶음 제외, 서로 다른 묶음의 같은 젬 중복 제거, 이름순의 결정적 출력을 검사한다.
    *   `pob_import.rs`(Phase 4): 성공 기준 8의 픽스처 목록(pobb.in 링크 해석까지, 네트워크 없음). 입력·압축 해제 제한의 정확한 경계와 +1, 문서 순서 SkillSet, 활성 id의 위치, DTD·사용자 정의 엔티티 거부, 이름 대응 사례를 검사한다. `pob_fixture.rs`는 정제 픽스처의 계약(Import 요소 없음, 9세트·9Spec, 해시, 네 변형이 같은 XML 바이트)을 검사한다.
    *   `acquire.rs`(Phase 4): 고정 PoB 픽스처와 직업에 대해 보상/구매/미상 안내(성공 기준 7). 구매 젬이 여럿이어도 독립 단계가 늘지 않고, 구매 안내 변경만으로 진행 위치가 사라지지 않는지 확인한다. 개별 젬 `enabled`·offer 충돌·Skip·acquired·고른 막 규칙과 사람이 쓴 기대값과의 대조를 포함한다.
    *   `slot_choices.rs`(Phase 4): 슬롯 형식 1→2 변환, `GemChoice` 직렬화와 거부 사례, 새 형식 보존, 선택 위치 함수. `http_identity.rs`: UA가 `Exile-GPUI/<버전>`뿐이고 빈 버전·제어 문자를 네트워크 호출 전에 거부한다. `guide_view.rs`: 구매·보상 하위 줄, 숨김·건너뜀, 단계·페이지 수 불변, 보상 offer 없는 퀘스트(`a6q4` 유형)의 구매 줄이 같은 `quest` 단계 아래에 붙고 anchor 누락 진단은 offer도 quest 단계도 없을 때만 나온다(소유자 승인 2026-11-20).
    *   `tree_sets.rs`(Phase 5): 픽스처 두 트리 스펙의 유지/추가/제거 집합, 클러스터 제외, 전직 분리(성공 기준 6 앞부분).
    *   `detect.rs`(Phase 2): 합성 BGRA 이미지로 일치 위치, 허용 오차, 알파 무시, 탐색 영역을 검사한다. 실제 저장 화면 비교(R11 시험 7)는 유예다(32번).
    *   `geometry.rs`(Phase 0): 배율 왕복·음수 좌표·클라이언트 안 맞춤.
    *   `settings.rs`(Phase 0): 단축키 문법·잘못된 키·수정키 일치(§4).
    *   `patch.rs`, `state_store.rs`(Phase 1): 패치 비교, 깨진 파일, 새 형식의 저장 금지, 원자 저장 뒤 재읽기.
    *   `guide_sources.rs`는 Phase 3에 사본 복사·기존 사본 보존·같은 시각 백업 충돌·원본 변경 판정·사본 유지·상태의 다른 막 항목 보존도 검사한다.
    *   `search_strings.rs`(Phase 2): 양끝·숫자 범위·휠 방향.
    *   `item_text.rs`, `tree_version.rs`, `tree_layout.rs`(Phase 5): 한국어 라벨/이름 중복, 변형·없는 버전, 16/40칸 각도와 좌표·경계 상자.
*   **왜**: R11 "게임 없이 하는 시험" 7종과 성공 기준별 시험이다.

##### 32. `crates/core/tests/fixtures/` (Create)

*   **Proposed Changes**:
    *   `datapack-mini/`(Phase 1): 시험용 작은 데이터 팩(1~2막 지역, 젬 30개 안팎, 보상 묶음 몇 개). 실제 추출 결과에서 잘라 만들고, `meta.json`을 함께 둔다.
    *   `logs/`(Phase 1): `datapack-build anonymize-log`로 만든 장면(1막 시작부터 마을 왕복, 재진입, 2막 진입)과 합성 자료(`partial_line.txt`, `rotate_a.txt`/`rotate_b.txt`, `truncate.txt`).
    *   `pob/`(Phase 4): 고정 PoB 픽스처. 소유자가 제공한 Witch/Elementalist 92 빌드(스킬 세트 9, 트리 스펙 9, 활성 SkillSet id 1)에서 `<Import>` 요소 전체를 제거해 `fixed_build.xml`로 두고 코드 변형을 만든다: `urlsafe_padded.txt`, `urlsafe_unpadded.txt`, `standard_padded.txt`, `standard_unpadded.txt`, `with_whitespace.txt`, `corrupt_base64.txt`, `corrupt_zlib.txt`, `pobbin_links.txt`. 정상 네 base64 변형은 모두 같은 정제 `fixed_build.xml` 바이트를 인코딩한 것이다. `with_whitespace.txt`의 CR/LF/TAB은 의도한 시험 바이트다. 기대값은 디코더 실행 결과에서 만들지 않는다.
    *   `tree/`(Phase 5): GGG 3.29.1 `data.json`에서 픽스처 노드를 포함하도록 자른 파일과 기대 집합 `expected_sets.json`.
    *   `expected_sets.json`은 `{keep: number[], add: number[], remove: number[], mastery_ordinals: Record<string, number>, missing: number, ascendancy_views: object}`다. `mastery_ordinals`는 숙련 노드 번호를 키로 하고 효과 순번을 값으로 둔다. 유지관리자가 고정 PoB의 두 `Spec.nodes`와 숙련 선택을 직접 대조해 오름차순으로 쓰고, 사용한 노드 번호와 계산 근거를 같은 픽스처 주석 자료에 남긴다. 대상 `diff` 함수로 만들지 않는다. `acquire/expected.json`은 `[{gem, source, act, offer, npc, availability}]`다. `source`는 `quest`, `vendor`, `unknown`이고 없는 값은 `null`이다. 고정 직업과 데이터 팩의 보상/판매 행을 사람이 대조해 쓴다.
    *   `acquire/expected.json`·`oracle-notes.txt`(Phase 4): 에이전트가 XML과 게임/Wiki 표의 행을 직접 대조해 쓴 값(첫 세트, acquired 없음, 선택 덮어쓰기 없음)이다. Exile-UI 로직·자료 교차 확인 일치로 **소유자 승인(2026-11-20)** 상태이며, 상인 NPC는 Exile-UI 자료에 없어 대조하지 않았다. vendor 후보의 `offer`는 null이고 quest 후보에만 실제 offer를 쓰며 `availability`는 소문자 `yes/no/unknown`이다. 첫 세트의 한 젬은 개별 `Gem.enabled = false`라 대상에서 빠져 대상은 11개(quest 5, vendor 6)다.
    *   2026-11-25의 시작 젬·보조 젬 제외 규칙을 반영해도 고정 Witch 픽스처의 `acquire/expected.json`은 바뀌지 않았다(대상 11개).
    *   `capture/`(Phase 2B 유예): 상인·패시브 트리·비대상 화면과 기준 이미지. [Phase 2B 계획 Task 5](../plans/2026-11-09-phase2b-detect-calibrate.md#task-5-저장-화면-비교-시험r11-시험-7)는 소유자가 표본을 고른 뒤 진행한다.
    *   `guide/`(Phase 1): 정상 파일 하나와, 오류 종류마다 하나씩 만든 파일.
*   **왜**: 시험을 결정적으로, 다른 시험과 독립적으로 돌린다. 실명이 든 원본 로그는 저장소에 넣지 않는다(R6).

#### `crates/platform` (Win32, `gpui` 의존 없음)

##### 33. `crates/platform/Cargo.toml` (Create)

*   **구현**: 크레이트 `exile-platform`은 `#![cfg(windows)]`로 묶는다. 의존과 `windows` 기능은 이 파일에 있다. P0-3 비교 도구와 비교 전용 의존은 WGC 채택 뒤 제거했다(44·47번). WGC와 HDR 판정은 44번, DirectWrite 글꼴 확인은 35번을 본다.
*   **왜**: Q8. Win32 호출을 이 크레이트 하나에 모은다.

##### 34. `crates/platform/src/lib.rs` (Create)

*   **Proposed Changes**: 모듈 선언. 바깥에 보이는 타입은 `Hwnd(isize)`, `PhysicalRect`(core 것 재사용).

##### 35. `crates/platform/src/window.rs` (Create, poe2-oracle `platform/win32.rs`에서)

*   **Proposed Changes**: §10.2의 API: `adopt(hwnd, mode)`, `set_mode`, `place`(미루기 대기열에 넣기), `flush_deferred()`(`app`이 `cx.spawn`한 전경 실행기 작업에서만 부름. `App::defer`는 `App` 대여 아래에서 돌아 쓰지 않는다: `zed:crates/gpui/src/app.rs:2275-2301`, `:1456-1473`, `:2436-2438`, `zed:crates/gpui/src/app/async_context.rs:176-179`), `show`, `hide`(1×1로 줄이기), `exclude_from_capture`. `adopt`는 처음 보이기 전에 테두리 스타일 제거, `WS_POPUP`, `SWP_FRAMECHANGED`, 창 프로시저 바꾸기, `WS_EX_NOACTIVATE`, 모드 스타일을 차례로 적용하고, 마지막으로 DWM 테두리 색 없음과 모서리 둥글림 끔을 적용한다. 이 두 DWM 속성은 Windows 11 전용이라 실패해도 로그만 남기고 이어간다(Windows 10에서 오버레이가 막히지 않게 한다). 창 프로시저는 `WM_MOUSEACTIVATE → MA_NOACTIVATE`로 바꾼다. 보이기는 `SW_SHOWNOACTIVATE`, `HWND_TOPMOST | SWP_NOACTIVATE`로 한다. 숨기기는 1×1 물리 픽셀로 줄인 뒤 숨긴다(`oracle:…/platform/win32.rs:365-389`). 가격 패널 전용 코드는 뺀다. 첫 줄에 원본 고지 주석을 단다(§10.3).
*   **설정 창과 ESC 메뉴:** `show_settings_window(hwnd)`는 설정 창에 `square_frame`을 적용하고 `SW_RESTORE` 또는 `SW_SHOW` 뒤 활성화를 요청한다. `activate_game_after_settings`는 사용자가 닫을 때만 연결된 게임의 활성화를 요청한다. 두 호출은 App 대여 밖이며, `SetForegroundWindow`가 거부되면 `E_ACCESSDENIED`를 반환해 호출자가 경고를 남긴다(§10.2의 9). `settings_work_area(near)`는 게임 창이 있는 모니터(없으면 주 모니터)의 작업 영역과 DPI 배율을, `monitor_rect`는 ESC 메뉴 배치에 쓰는 모니터 전체 사각형을 준다. `fonts.rs`의 `family_installed(name)`는 DirectWrite `FindFamilyName`으로 지역화 이름의 설치 여부를 판정한다.
*   **왜**: R1 대응과 HWND 처리 모듈 경계.

##### 36. `crates/platform/src/game.rs` (Create, poe2-oracle `platform/game_window.rs`에서)

*   **구현**: `find_game(exe_names)`는 ToolHelp로 프로세스를 찾아 실행 경로를 읽는다(§5). `client_rect`는 `GetClientRect`와 `ClientToScreen`을 쓰고 `dpi_scale`은 `GetDpiForWindow / 96`을 쓴다. `is_alive`는 프로세스와 HWND가 같은 게임인지 검사한다. 전경 감시는 훅 스레드가 등록한다.
*   **왜**: 카카오 실행 파일 이름으로 찾는다(Q20). 로그 경로(R6)와 좌표 기준을 준다.

##### 37. `crates/platform/src/elevation.rs` (Create, poe2-oracle 권한 확인 코드를 고쳐 씀)

*   **Proposed Changes**: `is_elevated(pid) -> Result<bool>`, `self_elevated() -> bool`. 이 두 함수는 이 프로젝트의 API다. 원본의 `game_keys_blocked`와 토큰 조회 코드를 참고해 프로세스 `pid`를 받는 형태로 고친다(`oracle:…/platform/elevation.rs:26-109`).
*   **왜**: R2 권한(UIPI) 알림과 P0-2.

##### 38. `crates/platform/src/hook/{mod,thread,dispatch,wheel}.rs` (Create)

*   **구현**:
    *   `thread.rs`의 `HookThread::start(target, tables, timing)`은 훅 핸들과 용량 1024의 수신 채널을 돌려준다. `dispatch.rs`의 `HookEvent`에는 동작·전경·마우스·모드 종료·획득함 숫자·입력 기록이 있다.
    *   `HookHandle`: `set_mode(Mode)`(원자 값 갱신과 스레드 메시지로 휠 훅 설치·해제), `set_debug(bool)`(스레드 메시지), `stats()`(마지막 이벤트 시각, 넘침·재설치 횟수 등), `request_stop()`·`join()`·`stop()`(종료 요청과 대기). `set_omni_profile(Immediate | ShortLong)`은 원자 값으로 판정 방식을 바꾼다. UI는 마지막 지역이 바뀔 때 마을·은신처·`1_3_17_1`이면 `ShortLong`, 나머지는 `Immediate`로 정한다(Phase 4부터). 누르는 중에는 누를 때의 프로필을 유지한다. Phase 2~3은 항상 `Immediate`다. Phase 5는 omni-key 누름을 즉시 UI에 보내 복사와 캡처를 시작하고, 특별 지역의 짧게/길게 결과는 같은 누름의 후속 결과로 보낸다.
    *   **구현(Phase 4)**: `core::input::OmniProfile`, `Dispatcher::on_key(ev, game_foreground, mode, profile) -> Option<Verdict>`, `HookHandle::set_omni_profile`(원자 값). 새 누름 때만 `BindingKind`을 고정하고(`ShortLong`은 휠 모드가 아닐 때만) 누르는 동안의 프로필·모드 변경은 그 누름에 영향이 없다. omni `KeyMachine`은 처음에 하나 미리 만들고 콜백에서 할당하지 않는다. 휠 모드 진입 이력을 보존해 마감 타이머와 뗌 모두 대기 중인 길게를 취소한다. `omni_long_press_ms`(기본 200ms): 199ms 뗌은 짧게, 200ms 도달은 길게 한 번이다. 지역 판정은 `platform`이 아니라 `app/src/omni.rs`가 한다.
*   **구현(UI 개편)**: `ActionKey` `ToggleGuide`·`ToggleGuideSelect`·`ToggleSettings`·`ToggleDebug`는 기본 대응표의 `PressRelease`·막기 항목이다(27번). 게임이 전경일 때 누르면 그 키를 게임에 넘기지 않고 누름 동작을 UI로 보낸다. 획득함 팝업을 위해 `HookHandle::set_acquire_digits(count, generation)`가 팝업의 줄 수와 세대를 알리면, 게임이 전경이고 수정키 없이 윗줄 숫자 `1`~`count`(스캔 코드 `0x02`부터)가 눌렸을 때 `HookEvent::AcquireDigit { row, generation }`을 보내고 그 키를 게임에 넘기지 않는다. 팝업이 없거나 줄이 없는 번호는 가로채지 않으며, 같은 숫자에 창 토글 키가 있으면 숫자가 먼저다. `HookHandle::set_acquire_rect(Some((rect, scrolls)))`로 팝업 사각형과 목록 스크롤 여부를 알리면, 팝업 목록이 스크롤될 때만 커서가 팝업 위에 있는 휠을 훅이 통과시키고 나머지 휠은 휠 넘기기가 가져간다. `platform/src/keys.rs`는 최근 입력의 키 이름을 `GetKeyNameTextW`(스캔 코드·확장 비트)로 만들고 이름이 없으면 `0x3A` 같은 16진 색인으로 보인다. `local_ms_of_day`와 `tick_ms()`의 차이로 입력 시각을 로컬 `HH:MM:SS.mmm`으로 환산한다(§6.3).
    *   `thread.rs`는 키보드·마우스·전경 콜백과 메시지 루프, 우선순위 요청, 훅 재설치, 마감·무입력 타이머와 입력 모드 종료를 맡는다(§6.1, §6.4). 콜백을 `catch_unwind`로 감싸고 패닉이면 입력을 전달한다. 재설치 때 물리 수정키 상태를 채우며 이미 막은 키의 뗌은 계속 처리한다.
    *   `dispatch.rs`의 `Dispatcher`는 Win32 호출 없이 판정한다. 자기 주입(`LLKHF_INJECTED`와 `dwExtraInfo = 0x45475549`)은 건너뛴다. 이미 고정한 바인딩의 뗌을 전경·모드보다 먼저 처리해, 누름을 막은 키는 뗌도 막고 상태 기계에도 넣는다. 수정키 좌우 상태를 기록하고 자동 반복은 첫 판정을 유지한다. 새 누름은 게임 전경일 때 현재 모드·스캔 코드·수정키 조합의 대응표(27번)로 판정하고 뗌까지 고정한다. 콜백은 결과를 할당·대기 없이 `try_send`로 보내고 채널이 가득 차면 넘침을 센다.
    *   `wheel.rs`의 `WheelGate`는 휠 전송 간격과 10초 무입력을 판정한다. 팝업 위 휠과 클릭의 예외는 §6.4를 따른다.
    *   마감 타이머: `Dispatcher::next_deadline`의 가장 이른 기한에 스레드 타이머(`SetTimer`, 창 없음)를 건다. 지난 기한은 즉시 처리하고 `WM_TIMER`에서도 `on_deadline(GetTickCount())`를 부른다. 마감 처리의 현재 시각인 `GetTickCount`는 `KBDLLHOOKSTRUCT.time`과 같은 시계다.
    *   `tick_ms() -> u32`(`GetTickCount`): 훅과 UI의 진행 함수가 같은 시계를 쓴다.
*   **구현(Phase 5)**: `HookEvent::Action { action: Action, at: u32 }`, `HookEvent::ModeEnded(EndedMode)`, `HookHandle::set_mode(&self, mode: Mode) -> u64`(이 전환의 모드 토큰). `Dispatcher::on_key(&mut self, ev: KeyEvent, game_foreground: bool, mode: Mode, profile: OmniProfile) -> Option<Verdict>`는 기본 모드의 `ShortLong` omni 누름에 `ActionPhase::Pending`을 내고, Tree 모드의 전직 숫자를 획득함 숫자보다 먼저 처리한다(§6.4, §7.1).
*   **왜**: R2 설계 규칙과 성공 기준 2. 판정과 막기를 한 스레드에 두어, 막은 키의 뗌이 판정에서 빠지지 않는다(§6.1, §6.2).

##### 39. `crates/platform/src/file_id.rs`, `log_reader.rs` (Create)

*   **Proposed Changes**: `open_shared(path)`(`FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`), `identity(handle) -> FileIdentity { volume, index }`. 로그 경로는 `game::Game.exe_path`로 만든다(§5). `LogReader::spawn(path, sender) -> LogReaderHandle`이며 `stop()`과 종료 대기 핸들을 제공한다. 250ms마다 회당 최대 1MiB(§5)를 읽어 `core::log::tail`과 `parse`로 넘긴다. 시작 시 마지막 패치 번호 조회도 §5에 따라 이 스레드에서 한다.
*   **왜**: R6의 파일 식별자 판정.

##### 40. `crates/platform/src/dpi.rs`, `console.rs`, `instance.rs` (Create)

*   **Proposed Changes**: `enable_per_monitor_v2()`(시작 즉시), `attach_parent_console() -> bool`(CLI 출력용), `single_instance(name) -> Option<InstanceGuard>`(이름 있는 뮤텍스, 가드가 살아 있는 동안 유지), `message_box(text)`(단일 실행 알림용). `open_folder(path) -> Result<()>`도 `platform`이 제공한다. 폴더는 `ShellExecuteW`(동작 `open`)로 탐색기에서 연다. 이 함수는 `Win32_UI_Shell` 기능에 있고 `Win32_UI_WindowsAndMessaging` 기능도 요구한다(`windows` 0.62.2 `src/Windows/Win32/UI/Shell/mod.rs`). 반환값이 32 이하이면 실패로 본다.
*   **왜**: §10.2의 1, §13의 CLI와 단일 실행.

##### 41. `crates/platform/src/keys.rs` (Create)

*   **Proposed Changes**: `resolve(&Hotkey) -> ResolvedKey { vk, scan, extended, modifiers: u8 }`(`MapVirtualKeyW`).
*   **왜**: 설정의 단축키 이름을 훅이 쓰는 스캔 코드로 바꾼다.

##### 42. `crates/platform/src/clipboard.rs` (Create, Phase 2, poe2-oracle `platform/clipboard_poll.rs`에서)

*   **구현**: `Saved::capture() -> Result<Saved, ClipboardError>`(`CF_UNICODETEXT`, `CF_DIBV5`), `set_private_text(saved: &Saved, text: &str) -> Result<(), ClipboardError>`, `restore_if_unchanged(saved: &Saved, ours: &str) -> Result<Restore, ClipboardError>`. 파일 목록·HTML 등 다른 형식은 복원하지 않는다. 개인정보 표시 확인과 기록·클라우드 업로드 제외 표시는 §7.2를 따른다. `PasteWorker`는 Shift·Ctrl·Alt·Win이 모두 떼어질 때까지 5ms 간격으로 최대 500ms 기다리고 클립보드를 저장한다. 게임 전경을 확인하고 텍스트를 게시한 뒤 43번의 키를 보낸다. 마지막 키 송신 뒤 120ms 대기와 1ms 타이머 해상도 요청(`FineTimer::begin`)은 호출부가 맡는다. 복원은 쓰기 번호·식별 표시·원문을 확인해 아직 우리 쓰기일 때만 한다.
*   **Ctrl+C 복사(Phase 5)**: 붙여넣기와 같은 상주 작업자가 수정키 해제를 최대 500ms 기다리고 저장물·번호를 얻은 뒤 전경·취소·번호를 확인해 Ctrl+C를 최대 한 번 보낸다. 송신 직후와 이후 최대 5ms 간격으로 변경을 확인한다. 읽기 세션의 소유 창 검사, 취소 뒤 남은 대기와 조건부 복원은 §7.2를 따른다.
*   **구현(Phase 5)**: `Saved::capture_with_sequence() -> Result<(Self, u32), ClipboardError>`, `sequence() -> u32`, `read_text_with_sequence(accept: impl FnOnce(Option<u32>) -> bool) -> Option<(u32, Option<String>)>`, `restore_if_sequence(saved: &Saved, seq: u32) -> Result<Restore, ClipboardError>`. `accept`에는 소유 창 PID(`None`은 소유 창 없음)를 넘긴다. 앱의 작업자 API는 `PasteWorker::copy(&self, id: u64, copy_wait_ms: u32)`와 `PasteOutcome::Copied { id: u64, text: Option<String> }`이다.
*   **왜**: 성공 기준 4의 클립보드 복원과 R9.

##### 43. `crates/platform/src/send.rs` (Create, poe2-oracle `platform/synth_input.rs`에서)

*   **구현**: `Step { Down(u16), Up(u16), Wait(u32) }`, `paste_steps(paste_delay_ms: u32) -> Vec<Step>`, `wait_modifiers_released(timeout_ms: u32) -> bool`, `run(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> bool`. `run`은 키 누름 직전마다 호출자가 지정한 대상을 재확인하고, 취소·대상 불일치·송신 실패 때 이 실행에서 누른 키를 뗀다. `SendInput`의 `dwExtraInfo`는 `INPUT_MARK = 0x45475549`다. Ctrl+F → `paste_delay_ms`(기본 100ms) → Delete → Ctrl+V 순서로 보내며 Enter는 없다(§7.3). F·V를 뗀 뒤 Ctrl을 떼기 전에는 10ms 기다린다.
*   **구현(Phase 5)**: `copy_steps() -> Vec<Step>`, `run_copy(steps: &[Step], cancel: &AtomicBool, still_ok: impl FnMut() -> bool) -> bool`. C를 뗀 뒤 10ms 기다리고 Ctrl을 뗀다. 취소나 뗌 실패가 나도 C 누름을 보냈다면 `true`를 반환해 호출자가 변경을 확인하고 조건부 복원하게 한다.
*   **왜**: R2의 자기 입력 거르기와 R9 순서.

##### 44. `crates/platform/src/capture/{mod,wgc,hdr}.rs` (Create, Phase 2)

*   **구현**: `mod.rs`는 WGC의 `WgcCapturer`를 `Capturer`로 내보낸다. `new() -> Result<Self, CaptureError>`, `method(&self) -> CaptureMethod`, `capture(&mut self, hwnd: Hwnd, region: PhysicalRect) -> Result<Image, CaptureError>`를 쓴다. 창 단위 캡처라 `SCREEN_LEVEL = false`다. `hdr.rs`의 `hdr_active(hwnd: Hwnd) -> Result<bool, CaptureError>`는 DXGI 출력 색 공간으로 HDR 상태를 조회한다. P0-3의 `print_window.rs`, `bitblt.rs`, `dxgi_dup.rs`, `wgc.rs` 네 방식 비교는 이력이며, WGC 채택 뒤 나머지 방식과 비교 도구(47번)를 제거했다.
*   **왜**: D15, R3, P0-3.

##### 45. `crates/platform/src/mouse_pos.rs` (Create, Phase 2)

*   **Proposed Changes**: 보정 화면의 끌기와 트리 도식 끌기에 쓰는 물리 픽셀 커서 위치(`GetCursorPos`).
*   **왜**: 좌표를 물리 픽셀로 유지한다(R3).

##### 46. `crates/platform/examples/hook_check.rs` (Create, Phase 0, 남김)

*   **Proposed Changes**: 훅 스레드만 띄우고, 입력 기록과 판정 결과를 콘솔에 찍는다. 게임 권한도 출력한다. 전경을 유지한 채 시험 도구에서 훅을 해제해 무이벤트 복구와 설치 실패 표시를 확인한다. 정상 무입력 재설치 뒤에도 다음 누름·뗌이 짝을 이루는지 확인한다.
*   **왜**: P0-2. §10.4 점검표 5(주입 Alt 0개)에 다시 쓴다.

##### 47. `crates/platform/examples/capture_compare.rs` (Create, Phase 2 시작, 판정 뒤 삭제)

*   **이력(P0-3)**: 네 방식에서 같은 영역을 찍어 첫 프레임을 포함한 지연과 감지 결과를 표로 출력하고 이미지를 저장했다. 대상 창을 각각 열고 닫으며 20회 측정했으며 닫힘은 불일치가 기대값이었다. 도구와 측정 기록은 [P0-3 결과](../phase0-results.md#p0-3-캡처-4방식)를 참고한다. 비교 예제는 WGC 채택 뒤 제거했다.
*   **보정 자료**: 시험용 기준 이미지는 이관하지 않는다. [Phase 2B 계획](../plans/2026-11-09-phase2b-detect-calibrate.md#설계와-다르게-정한-것승인-대상)에 따라 보정 화면에서 다시 보정하며, 이관 명령은 만들지 않았다.
*   **왜**: P0-3.

#### `crates/app` (GPUI, 실행 파일 `exile-gpui`)

##### 48. `crates/app/Cargo.toml` (Create)

*   **구현**: `exile-app`의 실행 파일은 `exile-gpui`다. workspace의 GPUI·HTTP와 Win32 래퍼를 쓰며 시험은 GPUI `test-support`를 쓴다. 의존 목록은 이 파일을 따른다.
*   **왜**: GPUI를 쓰는 유일한 크레이트다(Q8).

##### 49. `crates/app/src/main.rs`, `lib.rs`, `cli.rs` (Create)

`main.rs`에는 `#![windows_subsystem = "windows"]`를 둔다. GUI 실행은 콘솔 창을 열지 않고 CLI는 기존 `attach_parent_console` 경로로 출력한다.

*   **Proposed Changes**: `lib.rs`는 `app`의 모듈을 선언한다. `main.rs`는 얇게 두고 `lib.rs`를 부른다. 그래야 `examples/overlay_check.rs`가 `overlay.rs`(51) 같은 모듈을 쓸 수 있다. Phase 0의 `main.rs`는 아무 창도 띄우지 않고 끝난다. Phase 1부터 인자가 없으면 GUI를 띄운다. Phase 3에 `cli.rs`를 더한다: 인자가 있으면 `attach_parent_console` 후 하위 명령을 실행한다. 하위 명령은 `id <이름>`(한국어/영어 이름 → `Id` 후보), `guide copy <막|all>`, `guide reset <막|all>` 셋이다. `guide copy/reset`의 대상 파일과 상대 경로는 §3.7을 따른다.
*   **왜**: R5의 ID 찾기 명령과 §3.7 사본 명령. 개발용 `check`, `replay`는 `datapack-build`에 있다(66번).

##### 50. `crates/app/src/app.rs` (Create)

*   **구현**: 단일 실행 확인 → DPI → 앱 홈과 로그 → 설정·검색 목록 → 팩·가이드 검사 → 상태와 활성 슬롯을 읽고, GPUI 시작 콜백에서 HTTP 클라이언트와 글꼴·아이콘을 설정한다. 팩·가이드 읽기 오류는 GUI 시작을 중단한다. 슬롯이 없으면 PoB 없는 슬롯 1에서 시작한다(§4). 게임이 없으면 오버레이를 숨기고 3초마다 게임을 찾고, 연결 뒤에는 250ms마다 창의 생존·사각형·배율을 확인한다. 연결할 때 권한·단축키를 검사하고 훅·로그·캡처 작업자를 붙인다. 게임 분리 때는 게임 중 창·입력·붙여넣기와 가이드 선택 창에서 시작한 가져오기를 정리하되 슬롯 진행과 설정 창의 가져오기는 유지한다. `ReqwestClient::proxy_and_user_agent`로 만든 `Exile-GPUI/<버전>` 클라이언트를 `cx.set_http_client`로 등록한다(62번). 창 토글은 §6.4와 §10.2, 표시 조건은 53번을 따른다.
*   **창 호출 위치**: 창 프로시저로 동기 메시지를 보내는 `platform::window` 호출(`adopt`, `show`, `hide`, `set_mode`, `flush_deferred`)은 GPUI 콜백, `update`, `App::defer` 안에서 부르지 않는다. 이들은 `App` 대여를 쥔 채 돈다(`Effect::Defer`는 `flush_effects` 안에서 실행: `zed:crates/gpui/src/app.rs:2275-2301`, `:1456-1473`, `:2436-2438`, `zed:crates/gpui/src/app/async_context.rs:176-179`). 모두 `cx.spawn`한 전경 실행기 작업에서 부른다. `place`는 어디서든 부를 수 있다.
*   **구현(UI 개편 추가)**: `GuideFadeWatch`가 `GuideFade`(88번)에 표시 페이지 변화, 유지 조건과 설정을 넘긴다. `Windows`의 마지막 가이드 배치 사각형으로 물리 커서 위치를 약 100ms마다 확인한다(12번). 가이드 표시 여부만 바꾸며 `guide_open`이 거짓이면 숨긴다. 게임 연결 끊김 때 마지막 배치와 자동 숨김 상태를 비우고 `toggle_guide`를 누르면 자동 숨김 상태를 새로 만든다(§3.8).
*   **왜**: §1 스레드 구조를 묶는다.

##### 51. `crates/app/src/overlay.rs` (Create)

*   **구현**: 고정 패널은 `open_overlay(cx, mode, rect, scale, show, build) -> Result<(WindowHandle<V>, Hwnd)>`로 연다. GPUI의 투명 `PopUp`을 숨긴 채 만들고 `HasWindowHandle`로 HWND를 잡는다. 전경 작업은 `App` 대여 밖에서 `adopt`를 부른 뒤 `cx.update` 안의 `request_place`로 배치 요청만 대기열에 넣는다. `cx.update`가 끝나면 대여 밖에서 `flush_deferred`로 Win32 배치를 적용하고 요청한 경우 `show`를 부른다. 동적 알림과 획득함 팝업은 `open_hidden_overlay`로 만든 뒤 소유자가 배치·표시·제거를 맡는다. 동기 Win32 호출에 `App::defer`는 쓰지 않는다(§10.2의 5).
*   **설정 창:** `open_settings_window`(`WindowKind::PopUp`, 숨김, 제목 표시줄 없음, 제목 영역 끌기 허용, `adopt` 안 함)로 따로 연다. `settings_rect`는 작업 영역과 내용 크기, 현재 왼쪽 위 위치로 사각형을 정한다. 동기 배치와 전경 전환은 App 대여 밖에서 한다(§10.2의 9; [설정 창 설계 §4.2](2026-12-01-exile-ui-feel.md#42-열기닫기배치)). 가이드 창의 높이·위치는 `guide_rect(client, saved, content_height)`가 정한다(아랫변 고정, 저장된 `guide`가 있으면 그 `x`·너비·아랫변을 쓰고 높이만 내용에 맞춘다).
*   **구현(Phase 5)**: 트리 도식은 `tree_window_size`, `tree_rect_for_size`, `tree_rect_for_anchor`, `tree_drag_rect`로 물리 사각형을 계산한다. 젬 링크는 `gem_links_rect(client: PhysicalRect, content_height: u32) -> PhysicalRect`로 배치한다.

기본 위치는 게임 클라이언트 기준이다. 가이드는 너비 640px, 가운데, 아랫변에서 높이의 2% 위에 고정한다. 디버그는 `(W-664, 24, 640, 내용 높이)`다. 검색 목록은 커서 오른쪽 아래 12px(너비 360px, 높이 상한 480px), 보정 화면은 클라이언트 전체, 가이드 선택 창은 가운데, 획득함 팝업은 가운데 위쪽(높이의 15%)에 둔다. 알림은 58번, 저장 위치는 §4를 따른다. 설정 창의 첫 배치는 모니터 작업 영역 가로 가운데·세로 1/8이며 이후에는 왼쪽 위를 기준으로 내용 크기에 맞춘다. ESC 메뉴는 커서 중심과 게임 모니터 전체 영역을 기준으로 한다. Phase 5 트리 도식의 크기는 도식 경계와 배율로 정하며, 경계가 없으면 1024×768이다. 저장한 `tree` 위치를 그대로 쓰고, 없으면 클라이언트 가운데에 둔다. 트리 제목 줄은 게임 클라이언트 위쪽 가운데에 클릭 통과 창으로 놓는다(§9.4). 제목 줄 위치는 저장하지 않는다. 젬 링크는 너비 400px, 측정된 내용 높이로 클라이언트 가운데에 두고, 클라이언트 크기 이하로 줄여서 안으로 맞추며 위치를 저장하지 않는다. `W`, `H`는 게임 클라이언트의 물리 크기다.
*   **왜**: R1 대응과 v1 전경 규칙.

##### 52. `crates/app/src/session.rs` (Create)

*   **구현**: `Session`은 활성 슬롯과 가이드 진행을 다루며 `slots.rs`의 `SlotBank`가 슬롯의 상태·진행·파생 PoB/계획을 소유한다. `apply_action`, `apply_log`, `reload_guide`는 진행과 가이드를 갱신하며 검색 목록 다시 읽기는 `MenuInput::SearchReloaded`에서 처리한다(56번). 슬롯 전환·확정 편집·가이드 재읽기·표시 막 변경은 뷰 세대를 바꾼다. 조건 변경과 가져오기는 §4, 저장은 `SaveQueue`를 따른다. UI는 진행 작업에 `tick_ms()`를 넘기고 동작을 차례로 적용한 뒤 다시 그린다(강제 다시 그리기 설정은 §6.2).
*   **구현(UI 개편)**: `navigate`가 앞으로 지난 페이지의 보상 젬을 획득함에 넣고 같은 슬롯의 진행 중 가져오기를 무효화한다. `acquire_purchases`·`toggle_purchase`도 팝업에서 바꾼 획득을 기록한다. 이 경로에서 뷰가 비어도 기록과 위치를 저장하며, 빈 뷰에서 F3/F4나 로그 진입으로 위치를 옮기지 않는다. `on_coast`와 `MenuInput::CoastEntered`는 관측한 해안 진입으로 가이드 선택 창을 연다(§5).
*   **구현(UI 개편 추가)**: `guide_page_generation`은 진행·슬롯·가이드 내용 등 표시 페이지가 바뀔 수 있는 변경을 식별한다. `GuideFadeWatch`는 이 세대가 바뀔 때 슬롯과 실제 표시 페이지를 비교한다. `in_town`은 현재 지역의 데이터 팩 `is_town`을 읽는다.

`ProgressNotice`의 시작·끝·대상 없음은 일회성 알림으로 보낸다.
*   **왜**: R2의 "진행 먼저, 화면은 한 번"과 성공 기준 2(b).

##### 53. `crates/app/src/tray.rs` (Create)

*   **Proposed Changes**: 알림 영역 아이콘 메뉴: 설정(UI 개편에서 맨 위에 추가), 설정 폴더 열기(`platform::open_folder`, 실패하면 알림), 화면 보정(Phase 2부터), 디버그 패널 켜기/끄기, 로그 읽기 멈춤/계속, 종료. 알림 영역 아이콘은 `ui/icons.rs`가 생성한 32×32 RGBA 이미지로 만든다. 별도 이미지 파일은 배포하지 않는다. 이미지는 `tray_icon::Icon::from_rgba(rgba: Vec<u8>, width, height)`로 넘기고, 실패(`BadIcon`)하면 시작 오류로 알린다(`tray-icon` 0.25.0 문서 기준).
*   **구현(Phase 4, UI 개편에서 바뀜)**: Phase 4는 `TrayCommand::OpenSlots`(메뉴 `슬롯`)를 두었으나 UI 개편에서 `슬롯` 메뉴를 없애고 메뉴 맨 위에 `설정`(`TrayCommand::OpenSettings`)을 두었다. 설정 창은 일반 창이라 `open_overlay`·`panel_visibility`에 넣지 않는다. 고정 패널의 HWND 순서는 가이드·디버그·검색 목록·보정·가이드 선택 다섯 개(`app.rs::Windows::hwnds`)이고 알림 창(`NoticeWindows`)과 획득함 팝업은 따로 열고 닫는다. `panel_visibility`는 가이드·디버그·검색 목록·보정·가이드 선택·획득함 팝업 여섯 칸을 계산하며 모두 연결됨·게임 전경일 때만 보인다. 가이드는 런타임 값 `guide_open`(저장하지 않음)이 거짓이면 숨는다. 메뉴의 `디버그 패널 켜기/끄기`와 `toggle_debug` 단축키는 같은 `debug_open` 상태를 바꾼다(개편 설계 §5.15). 가이드 선택 창이 열리면 검색·보정 창은 숨기고 옛 검색·붙여넣기·캡처를 취소한다.
*   **왜**: `PopUp` 창에는 작업 표시줄 단추가 없다(§10.2의 2).

##### 54. `crates/app/src/logging.rs` (Create)

*   **Proposed Changes**: `env_logger` 출력을 이 파일의 회전 writer에 연결한다. 연결은 `Builder::target(Target::Pipe(Box::new(writer)))`이고, writer는 `std::io::Write + Send + 'static`이어야 한다. `env_logger`는 받은 pipe를 `Mutex`로 감싸므로 기록은 이미 직렬화된다(`env_logger` 0.11.11 `src/writer/target.rs:4-11`, `src/writer/mod.rs:143`). 다른 버전을 고르면 이 두 곳을 다시 대조한다. writer는 `%APPDATA%\Exile-GPUI\logs\exile-gpui.log`를 쓰고 다음 기록으로 1MiB를 넘기면 닫고 기존 `.1`을 교체한 뒤 새 파일을 연다. `LogEvent` 원문·`Debug`는 기록하지 않고 이벤트 종류·지역 `Id`·레벨·패치 번호만 명시적으로 기록한다. 캐릭터명은 오류 메시지에도 넣지 않는다.
*   **왜**: §4의 개인정보 규칙.

##### 55. `crates/app/src/omni.rs`, `paste.rs` (Create, Phase 2)

*   **구현**: `omni.rs`는 §7.1의 해당 분기를 만들고 캡처·감지 결과에 따라 목록과 알림을 띄운다. `paste.rs`의 `PasteWorker`는 붙여넣기 요청을 상주 작업자 하나에서 받은 순서대로 처리한다. 각 요청은 클립보드 저장부터 조건부 복원까지 끝내고 다음 요청을 시작한다. 전경 상실로 대기 요청은 취소하고 진행 중 요청은 추가 키 송신을 멈춘 뒤 조건부 복원까지 처리한다(§7.2). `capture_worker.rs`의 `CaptureWorker`는 게임 연결 동안 전용 스레드에서 `WgcSource`와 WGC 세션을 소유하며, 감지 영역·보정용 전체 클라이언트 캡처를 직렬 처리하고 연결이 끝나면 같은 스레드에서 해제한다.
*   **구현(Phase 5)**: omni 누름에서 Ctrl+C와 캡처를 함께 요청하고 `OmniJoin`이 복사·감지·누름 판정 결과를 합류시킨다(§7.1). 패시브 트리 감지가 우선인 화면 분기와 달리, 열린 도식에서 omni는 훅이 모드를 끝내고 닫기만 한다(§6.4). 붙여넣기와 복사는 같은 상주 작업자·직렬 대기열을 쓴다(42번). 개발 Phase를 고르는 실행 옵션이나 Cargo feature는 없다.
*   **구현(Phase 4, UI 개편에서 바뀜)**: Phase 4의 정규식 메뉴(`MenuEffect::OpenRegex`, `MenuState::open_regex`·`on_regex_event`)는 없앴다. `MenuEffect::Purchase`가 구매 대상(`Purchase`·`PurchaseRow`, 이월 포함, §12)의 문자열을 모아 메뉴 없이 `PasteWorker`에 바로 제출하고, 붙여넣은 직후 획득함 팝업을 연다(개편 설계 §5.9, 63번). 살 젬이 없으면 붙여넣지 않고 알림 `이 막에서 살 젬이 없습니다`만 띄운다. `paste.rs`의 `PasteSelection { label, entry }`와 `WheelSession { selection: Arc<PasteSelection>, cursor }`는 대기 중 요청과 휠이 선택 당시의 `Entry` 스냅샷 하나를 공유하며 사용자 목록·항목 인덱스 역참조는 없다. 생성 문자열도 같은 `PasteWorker`로 제출하고 로그에는 라벨만 남긴다. 대기 중 요청 id는 view generation과 묶여 지운 뒤 도착한 옛 `Done`은 무시한다. 현재 구매·해안의 분기 순서는 §7.1, 휠과 팝업의 입력 우선순위는 §6.4를 따른다.
*   **왜**: R9의 Phase별 분기 표와 성공 기준 4.

##### 56. `crates/app/src/watch.rs` (Create, Phase 3)

*   **구현**: `spawn(WatchConfig)`가 `sources::watch_dirs`와 사용자 홈을 하위 폴더 없이 감시한다. 시작 때 없는 폴더는 건너뛰며 재시작 전에는 추가하지 않는다. `classify`·`Debounce`가 `act-1.toml`~`act-10.toml`과 `search_strings.toml`의 변경을 300ms로 모은다. 작업 스레드에서 가이드 **전체**의 읽는 곳을 다시 정하고 읽기·검사를 마친 `WatchResult`를 보낸다. `app.rs::watch_pump`가 `apply_guide_reload` → `Session::reload_guide` 또는 `MenuInput::SearchReloaded`로 전경 상태에 적용하고 원본 변경을 재판정한다. 오류는 이전 정상 내용 유지, 진단은 최대 5개 + `외 N건` 및 전체 로그다. `settings.toml`은 감시하지 않는다(§3.7).
*   **왜**: CUJ 7과 G10.

##### 57. `crates/app/src/ui/theme.rs`, `icons.rs`, `icon_set.rs`, `fonts.rs` (Create; UI 개편에서 바꿈)

*   **구현**: `theme.rs`는 창 바탕·버튼·선택·체크와 단어 및 젬 색을 정의한다. 물리 픽셀 크기 토큰을 사용하며 `[ui] font_size`에 비례해 조절한다. `fonts.rs`가 시작 때 글꼴을 적용하고 설정 창에서도 전역 `Theme`를 갱신한다. 기본은 `Spoqa Han Sans Neo`, 없으면 `Malgun Gothic`이다(§4). `IconSet`은 팩 PNG를 `core::guide::Icon`별로 사용한다. 파일이 없으면 해당 그림을 생략한다. `icons.rs`에는 알림 영역의 `tray_rgba`만 남는다.
*   **왜**: 글 속 아이콘은 게임 파일에서 직접 뽑아 데이터 팩에 둔다. 브리프 "가이드 아이콘"의 "벡터로 새로 그림" 결정을 소유자가 바꿨다(2026-11-20, 개편 설계 §5.5). 이 아이콘과 별개인 그림 힌트에만 Exile-UI JPG를 쓴다(§3.9).

##### 58. `crates/app/src/ui/guide_panel.rs`, `debug_panel.rs`, `debug_sections.rs`, `toast.rs` (Create, Phase 1; UI 개편에서 바꿈)

*   **구현**: 가이드 패널은 표시 페이지의 본문에 줄 높이와 원본 비율로 글 속 아이콘을 그린다. 별도 아이콘 칸·제목·버튼·스크롤은 없다. 하위 줄과 글머리는 §3.9를 따르고, 캠페인 타이머를 켜면 맨 아래에 표시한다(§3.10). `DifferentMinor`나 권장 레벨이 있을 때만 해당 줄을 더한다. `prepaint`에서 내용 높이를 재고 `guide_rect`와 `request_place`로 배치한다. 디버그 값은 `Consolas`, `Courier New`, 패널 글꼴 순으로 고른다(§6.3). `NoticeWindows`는 알림마다 창 하나를 연다. 짧은 알림은 커서 위 8px에서 클릭을 통과시키고 처음 보인 뒤 안내 2초·오류 4초에 사라진다. 선택 알림은 오른쪽의 높이 22%부터 쌓고 첫 창이 크면 위로 당겨 본문만 스크롤한다. `✕` 없이 사본 처리 버튼을 둔다. 설정 창에서 처리한 저장·글꼴·가져오기 오류는 창 안에서 알린다.
*   **왜**: 성공 기준 1·2를 확인할 Phase 1 화면이다.

##### 59. `crates/app/src/ui/search_menu.rs`, `calibrate.rs` (Create, Phase 2)

*   **구현**: 검색 목록은 제목·`✕`가 없고 창에서 커서가 벗어나면 닫힌다. 너비 360px, 높이 상한 480px이며 넘치면 스크롤한다. 빈 항목과 빈 목록의 머리글은 숨기고, 전체 목록 아래에 `가이드 선택`·`화면 보정`을 둔다. 보정 대상 목록에는 감지 목록과 `passive_tree`가 있다. `필요`는 현재 맥락에 맞는 보정 이미지가 없는 대상에 붙는다. 맥락을 아직 읽지 못했으면 쓸 수 있는 저장 이미지가 하나도 없는 경우에만 붙인다. 대상을 고른 뒤 화면을 멈추고 선택 영역·저장·닫기를 제공한다(§8). 대상 우선 흐름의 실제 게임 점검은 [미검증]이다.
*   **왜**: 성공 기준 4와 R3 보정.

##### 60. `crates/app/src/ui/translation_marks.rs` (삭제, 2026-11-17)

*   **결정**: 소유자 결정으로 번역 상태 표시는 만들지 않는다(§3.4). 원본 변경 알림의 두 버튼은 선택 알림(58번 `ui/toast.rs`의 `NoticeWindows`)의 버튼 경로에 구현했다. `ChoiceClick` → `MenuInput::NoticeChoice` → `NoticeAction` → `app.rs::apply_notice_action`(`copy_notice_pump`) → `sources::{reset_act, keep_copy}`로 이어진다. 파일 작업은 백그라운드에서 직렬 처리하며 창 활성화·포커스 호출은 추가하지 않는다. 실제 UI·전경은 [미검증]이다.

##### 61. `crates/app/src/ui/slot_screen.rs` (삭제, UI 개편)와 대체 파일 `settings_window.rs`, `character_settings.rs`, `guide_select.rs`, `text_input.rs` (Create, UI 개편)

*   **결정**: Phase 4의 슬롯 화면(`SlotScreen`, 오른쪽 버튼 0.5초 삭제, 줄 끝의 `(현재)`, 판매 옆 Wiki 출처 표시)은 한 오버레이로 두기에 커져서 없앴다. 같은 기능을 일반 설정 창의 `캐릭터` 항목과 게임 중 작은 가이드 선택 창으로 나눈다. 슬롯 모델(`SlotBank`, `ImportToken`, `SaveTracker`)과 §4의 슬롯별 수명·저장 규칙은 그대로다. 코드·상태 파일·이 문서의 내부 이름 `slot`/슬롯은 유지하고 화면 이름만 `캐릭터`, `가이드 선택`이다.
*   **`settings_window.rs`**: `SettingsWindow`는 활성화를 받는 맨 위 도구 창(`WindowKind::PopUp`, `overlay::open_settings_window`)이다. 왼쪽은 `일반`·`클라이언트`·`단축키`·`화면 감지`·`가이드` 항목, 오른쪽은 선택 내용이다. 처음에는 `일반`, 다시 열면 마지막 항목을 보인다. `일반`에서 글꼴 이름 칸에 포커스를 주고 이름으로 설치 목록을 좁힐 수 있다. `가이드`에 자동 숨김·캠페인 타이머·지역 배치 그림과 `CharacterSettings`를 둔다. 크기는 `FittedSettings`가 잰 내용에 맞추며 배치와 전경 전환은 [설정 창 설계 §4.2](2026-12-01-exile-ui-feel.md#42-열기닫기배치)를 따른다. `UiSettings`는 실행 중인 `[ui]` 값을 직렬·원자 저장한다(진행 중에는 마지막 값, 같은 값 재적용은 무시). 저장·글꼴·가져오기 오류는 해당 항목에 표시한다.
*   **`character_settings.rs`**: `CharacterSettings`는 왼쪽 열에 PoB 가져오기·교체, 로컬 이름과 전직/직업을 표시한 캐릭터 목록·삭제, 조건과 스킬 세트·트리 체크를 둔다. 오른쪽은 젬별 막 선택·Skip·획득함 목록이다. 보통은 오른쪽만 스크롤하고 큰 글자나 많은 세트로 왼쪽 내용도 넘치면 왼쪽에서도 휠로 끝까지 내린다. `CharacterEvent { Select, Delete, Import, ConfirmConditions, SkillSet, Tree, Choice, Acquired }`를 낸다. 선택된 줄은 강조색으로 구분한다. 삭제는 `삭제`를 0.5초 이상 누르고 그 버튼 위에서 놓을 때만 일어난다(`DeleteHold`; 이탈·비활성화·슬롯 변경이면 취소). 목록과 조건 사이에는 전체 너비의 1px 구분선이 있다. 젬 줄은 젬 색 이름과 보조색 획득처, 퀘스트/구매 아이콘을 보인다. PoB 가져오기 직후 모든 세트와 트리를 체크한다(§4).
*   **`guide_select.rs`**: `GuideSelect`는 제목 없이 오른쪽 위 `✕`, 캐릭터 줄(`번호 · 직업 · N막`, 직업을 모르면 `—`, 지금 캐릭터는 강조색 테두리), `PoB 가져오기` 버튼만 가진 작은 상호작용 창(`GuideSelectEvent { Select, Import, Close }`)이다. 빈 번호는 보이지 않고 `PoB 가져오기`는 첫 빈 번호에 새 캐릭터를 만든다. 줄을 누르면 그 캐릭터로 바꾸고 닫는다. 기본 자리는 클라이언트 가운데이고 너비는 글자 14 기준 물리 250px(글자 크기에 비례), 높이는 줄 수에 맞춘다. 캐릭터 이름은 표시하지 않는다(개인정보). 보정 중에는 열지 않는다.
*   **`text_input.rs`**: `TextInput`은 고정 Zed 예제 `crates/gpui/examples/input.rs`를 바탕으로 한 한 줄 입력 칸이다. `EntityInputHandler`와 `ElementInputHandler`로 한글 IME 조합(조합·확정·취소)을 받고 글자는 입력 처리기로만 들어온다. 키 누름은 편집 키(Backspace/Delete/←/→/Shift 선택/Home/End/Ctrl+A/Enter)만 처리하고 조합 중에는 모두 IME에 맡기며 `Enter`는 조합이 끝났을 때만 `Submit`이다. 제어 문자는 넣지 않는다. 실제 한국어 IME 입력은 [미검증]이다.
*   **왜**: 슬롯 결정, R8의 스킬 세트 선택과 "획득함" 목록, 개편 설계 §5.7·§5.11.

##### 62. `crates/app/src/pobbin.rs` (Create, Phase 4)

*   **구현**: `pub async fn fetch_raw(client: Arc<dyn http_client::HttpClient>, reference: &PobbinRef, executor: &gpui::BackgroundExecutor) -> Result<String, PobError>`와 `pub async fn import_text(text: String, pack: Arc<DataPack>, client: Arc<dyn HttpClient>, executor: BackgroundExecutor) -> Result<ImportedPob, PobError>`. 링크면 `core::pob::link::raw_url`의 본문을 `cx.http_client()`(`zed:crates/gpui/src/app.rs:2222`)로 받고, URL처럼 시작하지만 pobb.in 완전 일치가 아니면 `InvalidLink`로 거부하며 다른 호스트를 요청하지 않는다. 구현 클라이언트는 50번에서 등록한 `reqwest_client`이고 UA는 `Exile-GPUI/<버전>`이다. **소유자 결정(2026-11-17)**으로 연락처와 저장소 주소를 넣지 않는다(연락처를 권하는 문서와 다른 선택이다). 응답 본문 `AsyncBody`는 `futures::AsyncRead`이므로(`zed:crates/http_client/src/async_body.rs:114`) 2MiB + 1바이트까지만 읽어 크기를 판정한다. 404는 `PobError::NotFound`, 그 밖의 2xx 이외 응답은 `Network(Http)`, 연결 실패는 `Network(Transport)`, 시간 초과는 `Network(Timeout)`, 본문 2MiB 초과는 `PobError::TooLarge`로 바꾼다. 리디렉션은 따르지 않는다. 저장된 raw의 재해석은 이 함수를 거치지 않는다.
*   **10초 시간 제한**: "요청 보내기 + 본문 2MiB + 1바이트 읽기" 전체를 하나의 future로 묶고, `cx.background_executor().timer(10초)`(`zed:crates/gpui/src/executor.rs:200`)와 경주시킨다. 타이머가 먼저 끝나면 요청 future를 버리고 시간 초과로 판정한다. `ReqwestClient`는 future가 버려지면 보내는 중인 요청을 중단하고(`zed:crates/reqwest_client/src/reqwest_client.rs:300-301`), 본문 스트림은 버릴 때 함께 닫힌다. `HttpRequestExt::timeout`(`zed:crates/http_client/src/http_client.rs:50-62`)은 쓰지 않는다. 그 시간 초과는 헤더 단계에서는 `anyhow`에 든 `reqwest::Error`, 본문 단계에서는 `io::Error::other(reqwest::Error)`로 나와서(`reqwest_client.rs:303`, `:313`), 구별하려면 `app`이 `reqwest`에 직접 의존해 형식을 꺼내야 하기 때문이다. 타이머 방식은 판정이 우리 쪽에 있어 추가 의존이 없다.
*   요청은 `cx.spawn`으로 시작해 응답을 await한다. 받은 본문의 해석(base64·zlib·XML)은 무거운 동기 작업이므로 `background_executor().spawn`에서 한다. `cx.spawn`만으로는 동기 작업이 백그라운드로 가지 않는다(`docs/gpui-guide.md` §3 "이벤트, 포커스, 작업의 수명", §4.7). 작업 `Task`는 설정 창·가이드 선택 창의 가져오기 작업(`ImportJob`)에 보관하고, 결과는 요청 당시 슬롯에만 적용한다. 그 슬롯에서 더 최근 가져오기를 시작했으면 이전 결과는 적용하지 않는다.
*   Phase 4 선택 점검에서 없는 pobb.in ID의 404와 네트워크를 끊은 연결 실패를 각각 실행해 오류 알림을 확인한다. 두 경우는 네트워크 없는 31번 시험의 범위가 아니다.
*   **왜**: D25와 성공 기준 8의 네트워크 경우.

##### 63. `crates/app/src/ui/regex_menu.rs` (삭제, UI 개편)와 `crates/app/src/ui/acquire_popup.rs` (Create, UI 개편)

*   **결정**: Phase 4의 정규식 메뉴(`RegexMenuState`, `RegexMenuEvent`)는 없앴다. 마을·은신처·도서관에서 omni-key를 길게 누르면 메뉴 없이 구매 문자열을 바로 붙여넣는다(§12). 같은 대상 젬은 붙여넣은 직후 획득함 팝업이 보인다.
*   **구현**: `acquire_popup.rs`의 `AcquireView`는 젬 줄 목록(보조색 번호, 체크 상자, 젬 색 이름, 이월 젬은 구분선 아래에 원래 막을 보조색으로 붙임)과 오른쪽 위 `✕`만 가진다. 제목·안내 문구는 없다. `popup_rect`는 저장된 `window_rects["acquire_popup"]`가 있으면 그 자리를, 없으면 클라이언트 가운데 위쪽(위에서 높이의 15%)을 쓰고 항상 클라이언트 안으로 제한한다. 내용 높이가 클라이언트보다 크면 높이를 클라이언트에서 위아래 8px씩 뺀 값으로 줄이고 젬 줄 목록만 휠로 스크롤한다. `AcquireWindow`는 숨은 상호작용 창의 수명과 끌기를 맡는다. 표시 중인 막이 1막이면 모두 빈 체크로, 2막 이후면 모두 체크로 뜨며 체크는 획득함 기록과 같이 바뀐다. 2막 이후의 일괄 기록은 팝업을 실제로 표시했을 때 한 번만 한다. 젬 줄·번호·`✕`가 아닌 곳을 누르고 끌면 `request_place`로만 창을 옮기고(활성화 없음) 놓을 때 `window_rects["acquire_popup"]`에 저장한다. 끄는 동안에는 12ms마다 물리 커서와 주 버튼 상태(`platform::mouse_pos::cursor_physical`, `primary_button_down`, 읽기 전용)를 읽어, 창 밖에서 뗌이 배달되지 않아도 끝낸다. 숫자 키 `1`~`9`는 훅이 가로챈다(§6.1, §6.4).
*   **왜**: 개편 설계 §5.9의 구매 흐름과 성공 기준 3.

##### 64. `crates/app/src/ui/tree_view.rs`, `gem_links.rs` (Create, Phase 5)

*   **구현(Phase 5)**: `TreeOverlay::open(&mut self, cx: &mut AsyncApp, model: &Entity<SessionModel>, target: &TreeTarget<'_>) -> Result<(), UiNotice>`, `GemLinksWindow::open(cx: &mut AsyncApp, mut view: GemLinksView, client: PhysicalRect, scale: f32) -> anyhow::Result<Self>`. 젬 묶음은 `core::gem_links::links_for(pob: &Pob, skill_set_selection: &[bool], gem: &GemId) -> Result<Vec<LinkGroup>, LinksError>`가 고른다.
*   트리 도식은 `TreeDiff`와 `layout`으로 노드와 연결선을 그린다. `1`~`4`를 누르면 전직 화면, `Alt`를 누르면 숨긴다. `Q`/`E`는 체크한 트리 스펙만 넘기고(범위 끝에서 멈춤) 슬롯의 `tree_stage`를 저장한다(§9.3). 오른쪽 끌기로 이동한 위치를 물리 픽셀로 저장하며, 가운데 버튼으로 창 위치와 배율을 기본값으로 되돌린다(§9.4). 열릴 때 트리 도식 입력 모드를 켜고 §6.4의 조건에서 닫는다.
*   젬 링크 안내는 클릭 통과 창이다. 설정 창에서 고른 스킬 세트 중 일치하는 묶음을 최대 6개 보이고 나머지는 `외 N개`로 요약한다. omni-key를 놓아도 유지하고, 다음 omni-key나 게임 전경 상실 때 닫는다. 별도 입력 모드는 없다.
*   **왜**: 성공 기준 6과 D19.

##### 65. `crates/app/examples/overlay_check.rs` (Create, Phase 0, 남김)

*   **Proposed Changes**: P0-1의 창 세 개를 띄운다. 클릭 뒤 전경 확인, 스타일 확인, 물리 사각형 배치 확인, 보이기/숨기기 반복을 자동으로 돌려 결과를 출력한다. PresentMon 측정은 사람이 같은 장면에서 따로 한다.
*   **왜**: P0-1과 §10.4 점검표 3·4·6·7. 점검 5·8·9는 §10.4에 적은 별도 절차로 확인한다.

#### `crates/datapack-build` (Rust 빌드 명령)

##### 66. `crates/datapack-build/Cargo.toml`, `src/main.rs` (Create)

*   **Proposed Changes**: 패키지 이름 `datapack-build`. 의존: `exile-core`, `clap`, `ureq`, `serde_json`, `toml_edit`, `sha2`, `zip`, `log`, `env_logger`. 공통 인자는 `--patch`, `--build-dir build/`, `--repo .`이고, `check`와 `replay`는 `--pack <데이터 팩 폴더>`로 기준 데이터 팩을 받는다. Phase 1 명령은 `tables`, `convert-route`, `check`, `replay`, `anonymize-log`, `pack`이다. Phase 3은 명령을 추가하지 않는다(2026-11-17). Phase 4에 `wiki`, Phase 5에 `tree`를 더한다.

빌드 명령은 `--patch`를 생략하거나 `latest`로 주면 PoE1 최신 패치를 쓴다. 가공 산출물은 `<build-dir>/pack-staging/<patch>/` 아래에 쓴다.
*   **구현(UI 개편)**: `assets` 명령(`assets.rs`)을 더했다. `build/raw/<패치>/icons/manifest.json`·시트 DDS와 TTF를 읽어 staging에 PNG 18개와 글꼴을 만든다. DDS는 3.30.0.4에서 관측한 DXGI `BC7_UNORM` 첫 밉만 해제하고, 다른 코덱이 나오면 묵살하지 않고 빌드를 실패시킨다. 방향 그림은 `Common/FourIconArrowSmall`을 `points`로 위(0)에 맞춰 시계 방향 45도씩 돌려 만든다(직각은 픽셀 그대로, 그 밖의 각도는 보간). 글꼴은 TTF 이름 표의 family(ID 1)를 확인한다. `assets`가 실패하면 staging에 `.assets-incomplete` 표지를 남겨 `pack`이 거절한다. `check`는 배포 팩의 가이드 페이지 줄 수 초과(§3.2의 5)를 오류로, 앱 시작·다시 읽기는 경고로 다룬다.
*   **왜**: Q1의 Rust 쪽.

##### 68. `crates/datapack-build/src/tables.rs` (Create)

*   **구현**: 영어·한국어 원시 표를 §2.2대로 조인해 `game/names.json`, `game/quest_rewards.json`, `game/gems.json`, `game/regex_ko.json`을 쓴다. 이름 규칙과 확인용 값을 검사하며 빈 한국어 이름은 원본 이름으로 채우고 보고한다. `meta.json`은 쓰지 않는다.
*   **구현(UI 개편)**: `SkillGems.GemColour`를 원시 행을 읽을 때 `GemColor`(`str`·`dex`·`int`·`white`)로 바꿔 `game/gems.json`의 모든 젬에 `color`를 쓴다. 대응은 1=힘, 2=민첩, 3=지능, 4=무속성이며 3.29.3.4·3.29.3.5 원시 표를 영어·한국어 모두 대조해 정했다. 모르는 값이나 빠진 값은 JSON을 쓰기 전에 표 해석 오류로 실패한다.
*   **왜**: R4 규칙(언어 간 `Id` 연결, 행 번호는 같은 추출 안에서만).

##### 69. `crates/datapack-build/src/exceptions.rs` (Create)

*   **구현**: `tools/datapack/exceptions.toml`에서 퀘스트 분할, 추가 지역·몬스터, NPC 별칭, 몬스터 이름 대응, 한국어 검색 젬을 읽는다(83번).
*   **왜**: R4의 고정 예외 파일.

##### 70. `crates/datapack-build/src/wiki.rs` (Create)

*   **구현**: §2.6 질의와 나눠 받기. `CargoRow { row_id, wiki_page, quest_id: Option, quest, metadata_id: Option, act: Option, class_ids, classes, npc: Option }`, `parse_page(text) -> Result<Vec<CargoRow>>`, `map_rows(rows, names, gems, rewards, npc_shops: &BTreeMap<String, u8>, exceptions, fetched_at) -> WikiReport`(`npc_shops`는 원시 `NPCs`에서 `ShopSet`이 null이 아닌 행의 `NpcId` → `ActN`), `run(build_dir, repo, cfg) -> Result<WikiReport>`. `WikiReport`는 `vendor`, `rows`, `server_count: Option<usize>`, `duplicate_rows`, `requests`, `wiki_gems`, `matched_gems`, `skipped`를 담고 `passes_p05()`가 COUNT 일치·중복 0·분모 0 아님·분자×100 ≥ 분모×95를 판정한다(순수 `map_rows` 결과는 COUNT를 재지 않아 `server_count`가 `None`이다). HTTP 200이어도 HTML이나 API error JSON이면 실패다. 사전 COUNT 1회 → 1초 대기 → `_ID`까지 고정 정렬한 페이지를 빈 페이지까지 받고 요청 사이는 1초 이상이며 자동 재시도와 redirect 추종은 없다. `User-Agent`는 `core::http_identity::user_agent`가 만든 `Exile-GPUI/<버전>`이며 **소유자 결정(2026-11-17)**으로 연락처와 저장소 주소를 넣지 않는다. 결과 `vendor/vendor_rewards.ko.json`과 `vendor/LICENSE-vendor-data`는 전체 수집·변환을 마친 뒤에만 교체하며 도중 실패는 이전 자료를 보존한다.
*   **왜**: D17, D20, P0-5(Phase 4 시작).

##### 71. `crates/datapack-build/src/tree.rs` (Create)

*   **구현(Phase 5)**: `run(build_dir: &Path, cfg: &BuildConfig) -> anyhow::Result<TreeReport>`, `index(tags: &[String]) -> anyhow::Result<TreeIndex>`. GGG 태그 목록에서 빌드 패치의 리그 이하를 높은 순으로 골라 `tree_leagues`개 리그의 최신 태그별 `data.json`을 `https://raw.githubusercontent.com/grindinggear/skilltree-export/<tag>/data.json`에서 받아 검사하고 원본 바이트 그대로 staging의 `tree/<tag>/data.json`에 쓴다. 같은 `tree/`에 인덱스와 궤도 파일을 쓰고, `tree_legacy_leagues`가 0보다 크면 지난 리그 비교 자료를 쓴다(§2.7). `pack`은 로컬 staging의 트리 자료를 사용한다.
*   **왜**: R8, §2.7.

##### 72. `crates/datapack-build/src/convert_route.rs` (Create)

*   **Proposed Changes**: `build/routes/act-N.json`을 §3.6 규칙으로 변환해 `tools/datapack/converted/act-N.toml`에 새로 쓴다(기존 파일을 덮어씀). 이름 주석을 붙인다. 저장소 `guide/`는 읽지도 쓰지도 않는다.
*   **왜**: D18과 R5의 "다시 돌릴 수 있는 변환, 바뀐 단계만 사람이 검토". 바뀐 단계는 git diff로 본다.

##### 73. `crates/datapack-build/src/translations.rs` (삭제, 2026-11-17)

*   **결정**: 소유자가 번역 층을 기각했으므로 `translations status`와 빈 항목 채우기 명령은 만들지 않는다(§3.4). 번호는 유지한다.

##### 74. `crates/datapack-build/src/anonymize.rs` (Create)

*   **구현**: `anonymize-log <입력> <출력> [--from-line N --to-line M]`. §5의 허용 목록으로 출력하고 전체 입력의 레벨업·사망·지역 들어옴/나감에서 모은 이름이 남으면 실패한다. `/whois` 응답은 출력에서 빼되 이름은 수집하지 않는다.
*   **왜**: R6 시험 자료 규칙.

##### 75. `crates/datapack-build/src/pack.rs` (Create)

*   **구현**: staging 자료와 저장소 `guide/`로 `dist/exile-gpui-data-<리그>-<내용ID>/`를 만든다. `meta.json`과 출처 고지(§2.4)를 넣고 검사한 뒤 zip의 `datapack/` 아래에 포장한다. `converted/`는 넣지 않는다.
*   **구현(Phase 4, `pack.rs`)**: `run(build_dir, repo, cfg) -> Result<PathBuf>`는 유지한다. staging의 `game/`을 복사하고 `vendor/vendor_rewards.ko.json`과 `vendor/LICENSE-vendor-data`는 둘 다 있을 때만 검증해 복사한다. 한쪽만 있거나 일반 파일이 아니면 실패하고 둘 다 없으면 가이드 전용 팩을 만든다. 검증은 JSON `source`가 Wiki API 주소, `license`가 `CC BY-NC-SA 3.0`, `fetched_at`이 UTC RFC 3339 초 단위 시각이며 고지의 `Source`·`License`·`Original license`·`Wiki Copyrights`·`Fetched at`이 각각 한 번씩 있고 승인된 값·JSON과 일치하는 것이다. 전체 vendor 스키마는 기존 `DataPack::load` 검사가 맡는다. `meta.wiki_fetched_at`은 vendor가 있으면 그 `fetched_at`, 없으면 `null`이고 vendor 두 파일과 `game/regex_ko.json`의 해시가 `files`에 들어간다. 실패한 팩·build-cache·원본 PoB는 배포하지 않고 같은 입력이면 같은 zip이다.
*   **구현(UI 개편)**: 형식 2 팩은 PNG 18개(종류 10개·방향 8개)와 `fonts/spoqahansansneo-regular-poe.ttf`를 포장한다. `pack`은 에셋 누락, `.assets-incomplete` 표지, 명시적 `color` 누락을 거부한다. `assets`와 `pack`은 패치별 `.assets-pack.lock`을 쓴다. 팩과 가이드의 형식은 별개다(§2.3, §3.1).
*   **구현(Phase 5)**: 설정의 `tree_leagues`가 0보다 크면 staging의 `tree/`에 인덱스·궤도 파일과 인덱스가 가리키는 원본이 있어야 한다. `tree/`를 팩에 넣고 인덱스의 태그로 `meta.tree_tags`와 트리 출처 고지를 채운다. `tree`도 같은 패치별 `.assets-pack.lock`을 쓴다(71번).
*   **내용 ID(소유자 결정, 2026-11-30)**: 리그는 `meta.patch`의 `x.y`다. `meta.json`, `NOTICE-GGG.txt`, `NOTICE-exile-leveling.txt`, `vendor/LICENSE-vendor-data`는 출처 기록이므로 비교에서 뺀다. `meta.files`의 나머지 경로와 SHA-256을 쓰되, `vendor/vendor_rewards.ko.json`만 최상위 `fetched_at`을 빼고 키를 정렬해 직렬화한 JSON을 해시한다. 경로순으로 `경로<TAB>sha256:해시<LF>`를 이어 해시한 SHA-256의 소문자 16진수 앞 8자가 내용 ID다. `diff`도 같은 규칙으로 비교하며, 같은 리그에서 ID가 같으면 새로 배포하지 않는다.
*   **왜**: D21과 실행 파일/데이터 팩 분리.

##### 76. `crates/datapack-build/tests/convert_route.rs`, `wiki_map.rs`, `anonymize.rs` (Create)

*   **Proposed Changes**: 같은 입력으로 두 번 변환하면 출력이 바이트 단위로 같다. 조각 대응표(§3.6)의 경우마다 기대 TOML과 같다. 익명화 뒤 원래 이름이 없는지 본다(Phase 1, `convert_route.rs`, `anonymize.rs`). 직업 코드는 §2.6의 `Characters Id` 목록으로, 전체 직업 값은 `Classes::All`로 맞는지 본다. 빈 `class_ids`도 `Classes::All`이어야 한다. `classes` 영어 이름과 변환 결과가 다르면 `unresolved`여야 한다(Phase 4, `wiki_map.rs`). 고정 입력은 `crates/datapack-build/tests/fixtures/`에 둔다(`routes_act1.json`, `converted_act1.toml`, `log_sample.txt`는 Phase 1, `cargo_page.json`은 Phase 4).
*   **구현(Phase 4)**: `wiki_map.rs`는 고정 NPC 표본(Clarissa Town/Slums, Nessa Act1/Act6, Lilly Act6/Act10/Epilogue)으로 같은 `ActN`+`ShopSet` non-null 좁히기, 0개·여러 개·단일 후보·alias 보존, 원시 파일/`ShopSet` 열 누락 실패, COUNT → 1초 대기 → `_ID` 정렬 페이지 순서, COUNT 불일치·중복 ID 실패, 서버 COUNT 기반 P0-5, 앱 식별 UA, 도중 실패 때 이전 vendor 보존, HTML 200·API error 실패를 로컬 서버와 기록 시계로 검사한다. 외부 네트워크를 쓰지 않는다. `tests/pack.rs`는 vendor 포장, 쌍 불일치, 고지·시각 검증, 메타 해시, 결정적 zip을 검사한다.
*   **왜**: 변환 결과가 결정적이어야 리그마다 diff로 바뀐 곳만 볼 수 있다.

#### `tools/` (Node 추출과 빌드 설정)

##### 77. `tools/extract/package.json`, `package-lock.json`, `tsconfig.json` (Create)

*   **Proposed Changes**: `"type": "module"`, `"engines": { "node": ">=22" }`, 의존 `pathofexile-dat`는 정확히 `16.0.1`, 개발 의존 `typescript`, `tsx`. 스크립트 `tables`, `routes`. `tables`와 `routes`는 §2.1의 `npm run` 명령으로 실행되는 스크립트다. 저장소 루트를 기준으로 §2.1에 적힌 `build/` 경로에 쓰며, 다른 작업 디렉터리에서 실행되어도 이 기준을 유지한다.
*   **왜**: D10과 Q1의 Node 쪽.

##### 78. `tools/extract/src/tables.ts`, `config.ts` (Create)

*   **Proposed Changes**: `config.ts`에 표와 열 목록(§2.2)을 둔다. `tables.ts`는 라이브러리와 고정 스키마로 §2.1의 행 객체 배열을 만든다(§2.1의 1). 확인용 값 세 개를 검사하고 `extract-meta.json`을 쓴다.
*   **구현(UI 개편)**: `tools/extract/src/assets.ts`, `bundles.ts`, `icon_spec.ts`(시험 `icon_spec.test.ts`)와 `package.json`의 `assets` 스크립트는 같은 패치의 번들 색인에서 `Art/UIImages1.txt`와 미니맵 시트의 원본 DDS, PoE1 한국어 기본 글꼴 `art/2dart/fonts/spoqahansansneo-regular-poe.ttf`를 `build/raw/<패치>/icons/`(`manifest.json`, `sheets/`)와 `build/raw/<패치>/fonts/`에 꺼낸다. 그림 선택은 저장소 `tools/datapack/icons.toml`에 종류별로 적는다(미니맵은 64px 칸의 `[행, 열]`, 나머지는 스프라이트 이름). 그 패치에 없는 그림·시트·글꼴이면 패치와 누락 경로를 보이고 실패하며 다른 패치를 대신 받지 않는다. PoE2의 `Noto Sans CJK TC`는 꺼내지 않는다.
*   **왜**: R4의 조용한 영어 대체와 스키마 고정 문제.

##### 79. `tools/extract/schema/schema.min.json`, `schema/SOURCE.md` (Create)

*   **Proposed Changes**: 처음 추출할 때 받은 `dat-schema`를 저장하고, 받은 주소, 시각, SHA-256을 `SOURCE.md`에 적는다.
*   **왜**: R4 "스키마 파일을 저장소에 고정하고 해시를 기록한다".

##### 80. `tools/extract/src/routes.ts` (Create)

*   **구현**: `vendor/exile-leveling/common/data/routes/act-1.txt` … `act-10.txt`를 읽어 §2.1의 2대로 `build/routes/act-N.json`을 쓴다. 조건 조합 사이의 해석 결과가 다르거나 평가되지 않은 줄은 오류다.
*   **왜**: D18 변환의 입력.

##### 81. `tools/extract/vendor/exile-leveling/` (Create)

*   **구현**: 커밋 `b7b2dd0`의 경로 해석기, 입력 JSON과 `common/data/routes/act-N.txt`를 가져왔다. `LICENSE`(MIT)와 변경 내역 `NOTICE.md`를 둔다. 해석기에 원문 줄 번호와 해석 후 지역 기록을 더했다(§2.1의 2).
*   **왜**: D22. 빌드 도구 전용이고 실행 파일에는 들어가지 않는다.

##### 82. `tools/datapack/build.toml` (Create)

*   **구현**: `tree_leagues = 2`, `tree_legacy_leagues = 3`, `exile_leveling_commit = "b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba"`, 데이터 팩에 넣을 `ClientStrings` `Id` 목록(형식 2까지 `ItemDisplayStringClass`, `ItemDisplayStringRarity` 두 개. 형식 3부터 아이템 링크 메뉴 라벨을 더한다, [아이템 링크 메뉴 설계](2026-11-26-phase6-context-menu.md) §8). 패치 번호는 이 파일에 두지 않는다.
*   **왜**: 데이터 팩을 만드는 입력을 한 파일에 고정한다.

##### 83. `tools/datapack/exceptions.toml` (Create)

*   **구현**: 배열 표의 공통 필드는 `reason`과 `checked_on`(`YYYY-MM-DD`)이다. `[[quest_rule]]`은 `quest`, `gems`(빈 배열은 퀘스트 전체), `target_offer` 또는 `skip = true`를 쓴다. `[[npc_alias]]`는 `name`·`npc`, `[[extra_area]]`는 `area`, `[[extra_monster]]`는 `monster`, `[[monster_name]]`은 `name`·`area`·`monster`, `[[korean_search_gem]]`은 `gem`을 쓴다. 알 수 없는 필드·없는 `Id`·같은 조건의 중복은 오류다. 퀘스트 분할은 보상 조인 뒤 적용한다.
*   **구현(Phase 4)**: `[[korean_search_gem]]`은 `tables`가 `game/regex_ko.json`으로 내보내고 앱은 이 예외 파일을 읽지 않는다. `[[npc_alias]]`는 `wiki`의 NPC 맞춤에서 단일 후보와 함께 유지한다. 현재 파일에는 `korean_search_gem` 항목이 없다.
*   **왜**: R4의 리그 시작 지연 대응.

#### `guide/` (가이드 원본, 저장소에서 관리)

##### 84. `guide/act-1.toml` … `guide/act-10.toml`, `tools/datapack/converted/act-1.toml` … `act-10.toml` (Create)

*   **구현과 관리 흐름**: Phase 1에는 `convert-route` 결과로 시작했다. 현재 PoE1 제품 가이드는 Exile-UI v1.66.2 기본 가이드와 페이지 1:1로 맞춘 `guide/`다. 문구는 `docs/guide-glossary.md`의 용어와 데이터 팩 자리표시·조사로 한국어로 쓰고, 원본 대조와 단계 `Id` 규칙은 §3.6을 따른다. `converted/`는 별도 참고 출력이다.
*   **왜**: D18. 유지관리자는 `guide_dir`로 이 폴더를 가리켜 작업한다.

##### 85. `guide/translations/ko/act-1.toml` … `act-10.toml` (삭제, 2026-11-17)

*   **결정**: 소유자가 별도 번역 파일을 기각했다. 84번의 한국어 가이드 한 벌만 관리한다(§3.4). 번호는 유지한다.

#### `docs/`

##### 86. `docs/phase0-results.md` (Create, Phase 0)

*   **Proposed Changes**: P0-1, P0-2, P0-4, P0-6마다 날짜, 환경(패치, 드라이버, HDR), 측정값(PresentMon 평균·p95·p99와 PresentMode, 대기 CPU·메모리 사용량, 클릭 뒤 전경, 지연, 감지 횟수, 행 수, 비율), 판정, 고른 분기를 적는다. P0-3(Phase 2 시작)과 P0-5(Phase 4 시작) 결과도 같은 형식으로 더한다. UI 스택과 캡처 방식의 최종 선택(Q9, Q10)이 여기에 기록된다.
*   **왜**: 시험 결과로 정하는 두 결정의 근거를 남긴다.

##### 87. `docs/ingame-checklist.md` (Create, Phase 1부터 Phase마다 더함)

*   **Proposed Changes**: G1~G11을 해당 Phase에서 손으로 확인하는 순서와 기록 칸(R11 "게임 안 점검표"), 그리고 §10.4의 GPUI 갱신 점검표를 둔다. 붙여넣기는 §7.3의 Enter 유무·채팅 포커스 점검 결과와 원래 클립보드 내용의 오전송 여부를 기록한다. 입력 모드에서 UI 처리를 멈춰도 종료 키·전경 상실 뒤 다음 키 이벤트부터 기본 대응표를 쓰는지 확인한다. 휠 모드는 클릭과 10초 무입력 종료도 확인한다. 저장 지연 중 F4 50회, 연속 붙여넣기, 네트워크 대기 중 슬롯 변경, 작업 진행 중 종료를 확인한다. 입력 적용 수와 최종 저장 상태가 맞고 UI가 막히지 않아야 한다.
*   **Phase 4 절**: `Phase 4: PoB·젬 획득 안내·상인 정규식·슬롯`은 결과를 [미검증]으로 시작하며 구현·자동 시험 결과와 분리한다. 소유자 결정(2026-11-20)으로 필수 점검 7단계(소유자가 판정에 쓰는 표)와 선택 점검(미검증이어도 판정을 막지 않는 표), G9 파일 대조(에이전트가 파일로 확인)로 나눴다. 별도 `EXILE_GPUI_HOME`과 승인된 데이터 팩을 쓰고 실제 계정·캐릭터·Import 본문·로그는 기록하지 않는다. 기대값 `acquire/expected.json`은 게임 화면 확인이 아니라 Exile-UI 로직·자료 교차 확인 일치로 승인됐으며 상인 NPC는 미대조다(소유자, 2026-11-20).
*   **UI 개편 절**: `UI 개편: 소유자 점검`은 개편 설계 §7의 게임 점검(가이드, 구매·획득함, 검색·보정, 캐릭터, 설정·IME, 알림·디버그, 네 창 단축키·활성 설정 창 직접 닫기)과 같은 패치 데이터 팩 빌드 단계를 모두 [미검증]으로 시작한다. 근거를 자동 검사, 에이전트 대조·실측(PoE 없음), 소유자 게임 보고로 나눠 적고 서로 대신하지 않는다. 이어서 Phase 2B 필수 6단계와 Phase 3 필수 4단계를 새 UI로 다시 점검하는 표를 둔다. 과거 Phase 1~4의 판정과 소유자 보고 기록은 바꾸지 않는다.
*   **왜**: 게임 안에서만 확인할 수 있는 기준(2(b), 3, 4, 6의 배치)을 같은 방법으로 반복한다.

#### UI 개편 후 추가 파일

##### 88. `crates/core/src/guide_fade.rs` (Create, UI 개편 추가)

*   **구현**: `GuideFade`는 현재 시각·설정 시간·유지 조건·보임 계기를 받아 가이드를 보일지와 다음 만료 시각을 돌려주는 순수 상태 기계다. 유지 중에는 만료 시각을 비우고 유지가 끝나면 새로 센다(§3.8). `core/src/lib.rs`(8번)가 모듈을 선언하고 `app.rs`(50번)가 사용한다.
*   **왜**: 숨김 판정을 창 표시와 자동 진행에서 분리한다.

### Verification Plan

*   **Compilation/Build**: `cargo build --workspace --release`(Windows, MSVC). `npm ci --prefix tools/extract` 후 `npx --prefix tools/extract tsc --noEmit -p tools/extract`.
*   **Unit/Integration Tests**: `cargo test -p exile-core`(Windows와 Linux), `cargo test -p datapack-build`. 시험 목록은 31번과 76번이다.
*   **Static Analysis & Linting**: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
*   **Test Coverage Requirement**: 줄 비율 목표는 두지 않는다. 게임 없는 시험은 31번을 따르며 저장 화면 비교는 유예다. pobb.in의 실제 404·연결 실패는 62번의 선택 점검이며 Phase 4 필수 판정에 넣지 않는다.
*   **데이터 팩**: §2.1의 유지관리자 순서를 따른다. 상인·트리 자료를 포함한 형식 3 팩은 Rust 쪽에서 `tables` → `assets` → `wiki` → `tree` → `pack` 순서이며, 배포 폴더를 `check`·`replay`로 검사한다. Wiki 판정은 70번을 따른다.
*   **오프라인 재생(성공 기준 1)**: `cargo run -p datapack-build -- replay --pack <데이터 팩 폴더>`가 16개 조합 × 세 변형에서 실패 0으로 끝난다.
*   **Phase 0**: `cargo run -p exile-platform --example hook_check`, `cargo run -p exile-app --example overlay_check`, PresentMon 측정 결과는 [Phase 0 결과](../phase0-results.md)에 있다. **Phase 2 시작 이력(P0-3)**: 당시 `capture_compare` 비교 결과도 같은 파일에 있으며, 예제는 WGC 채택 뒤 제거했다.
*   **E2E(게임 안)**: 각 Phase의 성공 기준과 추가 목표 G9~G11의 해당 항목은 진행 순서의 종료 조건과 `docs/ingame-checklist.md`를 따른다. 게임 안 점검은 소유자 보고로 기록하며, G9의 팩 파일·라이선스 대조와 자동 검사는 게임 판정과 구분한다. F4 50회 시험은 게임 로그 읽기를 멈추고, 입력 기록의 누름 수와 진행 이동 수가 같은지 강제 다시 그리기 켬/끔에서 각각 확인한다. 각 누름은 100ms 미만이고 누름 시작 간격은 150~250ms다. 실제 캠페인 시험은 가이드를 따라 진행할 때 자동 진행 실패로 손으로 옮긴 횟수가 막당 1회 이하여야 한다. 1~10막 진행 중 수동 이동 횟수, Search-Strings 감지와 클립보드 복원, 상인 정규식 강조, 트리 도식 노드와 150% 배치, 키 막기와 풀림을 확인한다.
*   **UI 개편(Phase 4와 5 사이)**: 자동 검사는 [개편 설계 §7](2026-11-20-ui-redesign.md#7-끝내는-조건)의 네 명령(`cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`)이며 실행한 결과와 실패 이름을 [게임 안 점검표의 UI 개편 절](../ingame-checklist.md#ui-개편-소유자-점검)에 적는다. 소유자 게임과 같은 패치의 데이터 팩 빌드(`tables`, `assets`, 필요 시 `wiki`, `pack`, `check`)와 게임 점검은 자동 검사와 따로 기록하며 실행 전에는 모두 [미검증]이다. 자동 시험·파일 대조·에이전트 실측(PoE 없음)을 게임 화면 증거로 쓰지 않는다.
--------------------------------------------------------------------------------

*Drafted with EGM*
