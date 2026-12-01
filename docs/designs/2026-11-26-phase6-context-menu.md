# Phase 6: 아이템 링크 메뉴(Context-menu)

*   **Author:** zmtq05
*   **Status:** 구현 반영, 소유자 점검 [미검증]
*   **Date:** 2026-11-26
*   **기준 문서:** [Exile-GPUI 설계](exile-gpui.md)(문제 정의 3, §7.1 Phase별 분기 표, §7.4 한국어 아이템 글 해석, §13 Phase 6, 위험 R10). GPUI 작업은 [GPUI 실전 가이드](../gpui-guide.md) §1과 §2의 "창 생성·표시·숨김·재배치", "게임 전경의 키·검색·붙여넣기" 행을 따른다.
*   **원본 기준:** Exile-UI 16503판(`Z:/projects/Exile-UI-Korean/Exile-UI`, 한국어 데이터 `data/ko-KR` 포함). 읽기 전용 참조로만 쓰는 커뮤니티판이며, 이 저장소의 `Exile-UI/`(영어 데이터만 있는 원본 16603판)와 구별한다. 아래 `omni-key.ahk:줄`은 16503판의 줄이다.

## 1. 의도

Exile-UI는 아이템 위에서 omni-key를 누르면 그 아이템의 poedb 속성 부여 페이지, Wiki, Craft of Exile 등으로 가는 링크 메뉴를 띄운다. 소유자는 한국어 카카오 클라이언트에서 이 메뉴를 쓰지 못했다. Exile-GPUI에서 **Exile-UI와 같은 링크 메뉴**를 한국어 클라이언트로 동작하게 만든다.

### 1.1 원본이 한국어에서 동작하지 않은 이유(정적 확인)

에이전트가 16503판 소스를 읽어 확인했다. 게임 안 확인은 [미검증]이다.

*   한국어 데이터(`data/ko-KR`)가 있으면 클라이언트 언어는 `unknown`이 아니다. [Exile-GPUI 설계](exile-gpui.md) 문제 정의 3에서 처음 추정했던 "`unknown`으로 잡혀 멈춘다"는 한국어 데이터가 없는 원본에 해당하며, 한국어 데이터를 쓴 소유자의 증상 원인이 아니다.
*   PoE1 비영어 클라이언트는 아이템 글 4번째 줄의 베이스 이름으로 베이스 DB(`data/global/item bases.json`)를 찾아 영어 종류를 얻는다(`item-checker.ahk:246-247`). 이 DB는 영어 이름뿐이라 한국어 베이스로는 종류가 비고, poedb 항목이 만들어지지 않는다(`omni-key.ahk:408-430`). Wiki·Craft of Exile 항목은 영어 클라이언트 전용이다. 메뉴가 거의 비고, 너비 50 이하의 빈 메뉴는 지운다(`omni-key.ahk:515-516`).
*   비영어 클라이언트에 Ctrl+C를 한 번 더 보내던 동작은 16503판에서 꺼져 있다(`item-checker.ahk:167`, `Loop, 1`과 옛 조건의 주석).

즉 원본에 빠진 것은 **한국어 베이스·고유 이름을 영어 이름과 종류·방어 속성으로 잇는 자료**다. 이 설계는 그 자료를 데이터 팩에 넣는다.

## 2. 목표

*   **M1.** 아이템 위에서 omni-key를 누르면 원본과 같은 순서로 아이템 처리가 먼저다. 아이템이면 화면 감지(트리 창·구매·Search-Strings·가이드 선택)로 가지 않는다.
*   **M2.** 링크 메뉴는 원본 16503판 PoE1의 링크 항목을 같은 조건과 주소로 보인다(§7.4). 영어 클라이언트 전용이던 항목도 한국어 클라이언트에서 영어 이름으로 동작한다.
*   **M3.** 판정은 한국어 아이템 글(Ctrl+C 한 번)과 데이터 팩만 쓴다. Ctrl+C를 더 보내지 않는다.
*   **M4.** 메뉴는 게임 전경을 가져오지 않는다. 항목을 누르면 기본 브라우저로 주소를 연다.

## 3. 범위 밖

*   **재조합(recombination)·도유(anoints) 도구.** 원본에서는 메뉴 항목이지만 링크가 아니라 자체 도구 창이다. 각각 별도 설계로 만든다(소유자, 2026-11-26). 이 메뉴에는 두 항목을 두지 않는다.
*   **원본의 다른 아이템 분기.** 정수 툴팁, 아이템 정보(iteminfo), 지도 정보(mapinfo), 보관함, 루트 필터, 군단 창, 장비 추적, 성유 재고, 성소 유물, 메모장 젬 추가, 미가공 젬 정규식. Exile-GPUI에 없는 기능이다. 이 분기들이 먼저 가져가던 아이템은 이 설계에서 메뉴로 간다(§7.1).
*   **두 번째 Ctrl+C.** M3.
*   **PoE2 분기.** Exile-GPUI는 PoE1만 다룬다.
*   **lab 가져오기·브라우저 툴팁.** 원본은 poelab·클러스터·색채 계산기를 열고 브라우저가 앞에 오면 마우스 툴팁을 띄우거나 lab 자료를 가져온다(`settings.qol.lab`, `settings.features.browser`). 링크만 연다.
*   **메뉴 끄기 설정.** 원본에도 없다.

## 4. 실패로 보는 경우

*   메뉴를 띄우거나 항목을 누르는 동안 오버레이가 게임 전경을 가져간다. 브라우저가 앞에 오는 것은 사용자가 항목을 누른 결과이며 실패가 아니다.
*   아이템 위의 한 누름에서 메뉴와 Search-Strings 붙여넣기·구매·가이드 선택이 함께 일어난다. 한 누름의 결과는 하나다(Q15).
*   한국어 이름을 다른 영어 이름으로 잇거나, 다른 종류·방어 속성으로 poedb 주소를 만든다. 확신할 수 없는 대응은 버리고 항목을 보이지 않는다(§7.3).
*   데이터 팩 형식 2로는 앱이 시작하지 못한다.
*   사용자의 클립보드를 아이템 레벨 말고 다른 값으로 덮어쓰거나, 아이템 레벨을 넣지 않아야 할 때 넣는다.

## 5. 제약

*   GPUI는 Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로 판단한다. 가이드 §1 규칙 1~9를 그대로 따른다. 메뉴는 오버레이이므로 숨김·비포커스 `PopUp`으로 열고 `platform`이 처음 보이기 전에 채택한다(규칙 3). `App::activate`·`Window::activate_window`는 쓰지 않는다(규칙 2).
*   계층: 아이템 해석·메뉴 항목 판정·주소 만들기는 `core`(GPUI·Win32 없음), 주소 열기와 클립보드는 `platform`, 창은 `app`.
*   데이터는 지금처럼 게임 표(`BaseItemTypes`, `ItemClasses`, `ClientStrings` 등)에서 빌드 때 만든다. poedb·Wiki를 긁어 오지 않는다(설계 Alternatives의 "이름 사전: poedb 크롤링" 기각). 재배포 조건은 기존 Q11과 같다.
*   `core::datapack::Names`는 알 수 없는 필드를 거부한다. 새 자료는 새 파일에 둔다(§7.3).
*   Phase 5의 omni 합류(`OmniJoin`): Ctrl+C 복사와 화면 감지를 같은 요청 번호로 동시에 시작하고, 복사 결과가 먼저 와야 판정한다. 다음 omni는 열린 젬 링크 창을 닫기만 한다. 이 구조를 유지한다.

## 6. 검토한 방식

### 6.1 누를 때의 동작

| 방식 | 결정 | 이유 |
| --- | --- | --- |
| 원본과 같이 아이템이면 아이템 처리만 | **채택(소유자)** | Exile-UI와 같다. 커서가 빈 곳이면 지금과 같다. |
| 짧게는 화면 분기, 길게는 메뉴 | 기각 | 원본과 다르다. |

### 6.2 한국어 이름을 영어로 잇는 방법

| 방식 | 결정 | 장점 | 단점 |
| --- | --- | --- | --- |
| A. 데이터 팩에 베이스·고유 이름(한국어·영어), 종류, 방어 속성을 넣는다 | **채택(소유자)** | 키 입력이 늘지 않는다. 게임 없이 시험한다. 원본과 같은 범위를 다룬다. | 데이터 팩 형식을 3으로 올린다. |
| B. 원본 옛 판처럼 Ctrl+C를 한 번 더 보내 영어 이름을 얻는다 | 기각 | 팩을 바꾸지 않는다. | 카카오에서 영어가 나오는지 [미검증]이고, 원본 16503판도 이 동작을 껐다. 키 입력이 늘어 Q15 위험이 커진다. |
| C. 영어 종류명과 아이템 글의 방어도·회피·에너지 보호막 줄만 쓴다 | 기각 | 가장 작다. | 베이스·고유 Wiki와 예외 베이스(Runic, 특정 반지 등)를 다룰 수 없다. 소유자가 원한 "원본 링크 전부"와 맞지 않는다. |

## 7. 결정 사항

### 7.1 omni 분기

Phase 5의 판정(`app::omni::decide`)을 다음 순서로 바꾼다. 모두 한 누름에 결과 하나다.

1.  복사 결과가 오기 전에는 기다린다(지금과 같다).
2.  복사한 글의 첫 덩어리에 아이템 머리줄(종류·희귀도 라벨 줄, §7.2)이 있으면 **아이템 처리**다. 화면 감지 결과는 버린다.
    *   종류가 젬(`Active Skill Gem`·`Support Skill Gem`)이면 놓거나 길게가 될 때까지 기다린다. `omni_long_press_ms` 이상 눌렀으면 젬 링크(지금과 같다). 젬 이름을 팩에서 찾지 못해 젬 ID가 없으면 젬 링크를 만들 수 없으므로 아무것도 하지 않는다(메뉴·화면 분기로 가지 않는다).
    *   그 밖에는 링크 메뉴(§7.4). 젬을 짧게 누른 경우도 메뉴다. 젬이 아니면 누름 길이를 기다리지 않고 바로 판정한다.
    *   메뉴에 보일 항목이 하나도 없으면 아무것도 하지 않는다. 화면 분기로 넘기지 않는다(원본 `omni-key.ahk:515-516`). 종류를 팩의 `ItemClasses`에서 찾지 못한 아이템(예: 팩보다 새 패치의 종류)이나 이름 줄이 없는 아이템 글도 항목이 0개다.
3.  복사가 비었거나 아이템 머리줄이 없으면 지금의 화면 분기(트리 창 → 마을·은신처·도서관의 길게 구매 → Search-Strings, 해안은 가이드 선택)다.

`ShortLong` 지역(마을 등)에서 아이템 위를 길게 눌러도 구매하지 않는다. 원본도 구매는 아이템이 없을 때의 분기다.

**[Exile-GPUI 설계](exile-gpui.md) §7.1의 Phase 5 행에서 "짧게 누르면 젬 위에서도 젬 링크 없이 화면 분기로 간다"는 이 설계로 바뀐다.** 보관함 아이템 위에서 omni를 짧게 누르면 Search-Strings 대신 메뉴가 나오거나 아무 일도 없다. Search-Strings는 커서를 빈 곳에 두고 누른다.

### 7.2 아이템 글 해석 확장(`core::item_text`)

`ItemText`에 메뉴 판정에 필요한 값을 더한다. 라벨은 지금처럼 데이터 팩 `ClientStrings`의 한국어 값으로 찾고, 소스에 한국어 라벨을 적지 않는다. 필요한 `ClientStrings` ID는 `tools/datapack/build.toml`의 `client_strings`에 더한다. `Exile-UI-Korean`의 `ko-KR/client.txt`(`아이템 레벨:`, `미확인`, `홈:`, `보상:`, `고유 속성 부여` 등)는 대조용이다.

| 값 | 원본 규칙 | 이 설계 |
| --- | --- | --- |
| 희귀도 | `아이템 희귀도:` 값 | 일반·마법·희귀·고유·화폐 등 열거형. 한국어 값은 `ClientStrings`에서 얻는다. 값이 남은 라벨과 맞지 않고 희귀도 값 라벨이 팩에 하나라도 없으면 "알 수 없음"이다(그 밖의 값은 "기타"). |
| 이름 | 희귀도 다음 줄에서 `exceptional `·`superior `·`synthesised `를 지움(`item-checker.ahk:194,196`) | 희귀도 다음 줄에서 `QualityItem`·`SynthesisedItem`의 한국어 텍스트 중 `{0}` 앞 문자열만 지운다. 베이스 줄에서는 `SynthesisedItem` 접두어만 지운다(§8). |
| 베이스 | 이름 다음 줄. 구분선이면 없음. 없으면 미확인·일반은 이름, 그 밖(비영어)은 이름에 들어 있는 베이스 중 가장 긴 것(`item-checker.ahk:218-244`) | 같다. 후보는 §7.3 베이스 표에서 아이템 글의 종류(`ItemClasses.Id`)와 같은 베이스의 한국어 이름이다. 충돌로 버린 이름(예: `천공의 돌`) 안에 다른 종류의 짧은 베이스(`천공` 젬)가 들어 있어도 그 베이스로 잇지 않는다. |
| 베이스 ID | 영어 베이스 DB 조회 | 한국어 베이스 이름 → §7.3 베이스 표의 ID. 못 찾으면 없음. |
| 미확인 | `\r\n미확인\r\n` 포함 | 같다(줄 단위). `ItemPopupUnidentified` 라벨이 팩에 없으면 "알 수 없음"이다. |
| 아이템 레벨 | `아이템 레벨:` 줄의 `: ` 뒤 | 같다. |
| 소켓 수 | 반지·벨트·목걸이가 아닌 아이템에서 끝 글자가 `R/G/B/W/A/S`인 줄의 `: ` 뒤 글자 수(공백·`-` 제외)(`omni-key.ahk:640-641`) | 같다. 원본처럼 라벨을 보지 않는다. |
| 지도 보상 | `보상:` 뒤 줄 끝까지, `반짝이 ` 제거 | 같다. |
| 고유 속성 표시 | 글에 `고유 속성 부여`가 있음 | 같다. |

종류는 지금처럼 `ItemClasses`의 한국어 이름으로 맞춘 `ItemClassId`(영어 ID)다. 원본처럼 베이스 DB로 종류를 거꾸로 얻지 않는다. 아이템 글의 `아이템 종류:` 줄이 이미 있기 때문이다.

### 7.3 데이터 팩 형식 3

*   `DATAPACK_FORMAT`을 3으로 올린다. 새 파일 `game/items.json`을 더하고 `meta.json`의 파일 목록과 해시에 넣는다. `names.json`은 바꾸지 않는다.
*   `game/items.json`:
    *   `bases`: `BaseItemTypes.Id` → `{ en, ko, class: ItemClasses.Id, armour: bool, evasion: bool, energy_shield: bool }`. 방어 세 값은 `ArmourTypes`에서 그 베이스의 최솟값이 0보다 크면 참이다. 원본이 베이스 DB 하위 분류(`armour`·`evasion`·`energy`)로 `_str`·`_dex`·`_int`를 붙이는 것(`omni-key.ahk:600-608`)과 같은 뜻이다.
    *   `uniques`: 고유 아이템 이름 `{ en, ko }` 목록. 원천은 `Words`(고유 이름 목록) 또는 `UniqueStashLayout → Words`다. 한국어 고유 이름이 게임 표에서 나오는지는 §8에서 먼저 확인한다.
*   넣는 베이스: 한국어 이름이 있고 `Id`에 `Royale`이 없는 `BaseItemTypes` 전부. 젬도 포함한다(Wiki 정확 이름). 
*   **한국어 이름 충돌:** 같은 한국어 이름에 영어 이름이 둘 이상이면 그 한국어 이름은 넣지 않고 빌드 로그에 경고를 남긴다. 영어 이름까지 같으면 한 행으로 본다. 고유 이름도 같다. 기존 `ItemClasses` 중복 검사와 같은 방식이다.
*   추출(`tools/extract/src/config.ts`의 `TABLES`)에 `ArmourTypes`와 고유 이름 원천 표를 더하고, `BaseItemTypes` 행 선언에 `ItemClassesKey`를 더한다.
*   **로더 호환:** 새 로더는 형식 2와 3을 받는다. 형식 2(`items.json` 없음)는 빈 표로 읽는다. 그러면 베이스·고유 대응이 필요한 항목은 보이지 않는다. 또 조건 판정에 필요한 `ClientStrings` 라벨이 팩에 없으면 그 조건은 "알 수 없음"이고, 그 조건에 걸린 항목은 숨긴다(§4). 희귀도 값 라벨이 없으면 고유인지 알 수 없어 1a 말고는 2·3·4·4'·5·6·7·8·9가 숨고, 미확인 라벨이 없으면 확인 여부를 알 수 없어 5·10·11과 고유의 2가 숨는다. 실제 형식 2 배포 팩의 `ClientStrings`에는 종류·희귀도 머리줄 라벨 두 개만 있으므로 메뉴는 거의 항상 비고, 아이템 위 omni는 아무 일도 하지 않는다(젬을 길게 누른 젬 링크는 그대로). 게임 표에서 호환 라벨을 따로 공급하지 않는다. 앱 동봉 팩은 형식 3으로 다시 만든다.

### 7.4 메뉴 항목

원본 16503판 PoE1의 순서와 조건을 따른다. "영어 이름"은 §7.3에서 얻은 값이다. 대응을 못 찾은 값이 필요한 항목은 보이지 않는다.

| 순서 | 항목(화면 문구) | 보이는 조건 | 주소 |
| --- | --- | --- | --- |
| 1a | `wiki: <보상>` | 지도류(아래)이고 지도 보상 줄이 있음. 이 경우 1a만 보인다 | Wiki(보상의 영어 이름: 베이스, 없으면 고유) |
| 1b | `wiki: inscribed ultimatum` | 각인된 최후통첩이고 희생 줄이 있음. 1a가 아닐 때. 이 경우 1b·1c만 보인다 | Wiki(`Inscribed Ultimatum`) |
| 1c | `wiki: <희생>[ && <보상>]` | 1b이고 "희생된 화폐"가 아님 | 희생·보상의 영어 베이스 이름마다 Wiki 하나씩. 메뉴를 열 때 클립보드에 `^(<희생>[|<보상>])$`(공백은 `.`)를 넣는다(원본 `omni-key.ahk:390-397`). 정규식은 한국어 이름으로 만든다 |
| 2 | `wiki: <이름>` | 미확인 고유가 아니고, 베이스가 있거나 희귀도가 마법·희귀·화폐가 아님(또는 이름에 "파편") | Wiki(고유가 아니고 베이스가 있으면 베이스의 영어 이름, 아니면 아이템 이름의 영어 이름. 원본의 `Foulborn` 제거는 고유 이름에서 `MutatedUniqueName`(`삿된 {0}`)의 `{0}` 앞 접두어를 지운 뒤 고유 표를 찾는 것으로 옮긴다. 게임 `Words`에는 접두어 없는 이름만 있다. 이 라벨이 없는 팩에서는 지우지 않는다) |
| 3 | `wiki: <종류>` | 고유가 아니고 종류가 있음(원본의 DB 종류·정수·갑충석·기폭제·성유·기억·액체 감정 조건, `omni-key.ahk:408-420`) | Wiki(영어 종류 또는 원본의 대체 이름). Runic 베이스면 표시에 `runic `을 붙인다 |
| 4 | `poe.db: 속성 부여` | 3의 안에서 군 주얼이 아니고 베이스 표의 종류이거나 강탈 장비 | poedb(아래) + 아이템 레벨을 클립보드에 |
| 5 | `craft of exile` | 3의 안에서 확인된 아이템이고 정수·갑충석·기폭제·성유가 아니며 베이스 표의 종류 | `https://www.craftofexile.com/?game=poe1` |
| 4' | `poe.db: 바알 속성 부여` | 고유이고 종류와 방어 속성 접미사가 있음 | poedb 고유(아래) + 아이템 레벨을 클립보드에 |
| 6 | `poelab.com` | 이름이 여신의 제물(`to the goddess`) | `https://www.poelab.com/` |
| 7 | `raelys' blight-helper` | 3의 종류 판정이 성유 | `https://blight.raelys.com/` |
| 8 | `poe.db: all clusters`, `poe.db: <small\|medium\|large> clusters` | 군 주얼 | poedb 군 주얼(아래) + 아이템 레벨을 클립보드에 |
| 9 | `cluster calc` | 8이고 큰 군 주얼 | `https://clusters.poetools.dev/` |
| 10 | `vilsol's calculator` | 확인된 무궁한 주얼(Timeless Jewel)이고 글에 고유 속성 표시가 있음 | `https://vilsol.github.io/timeless-jewels/tree?jewel=<번호>&conqueror=<영어 지도자, 첫 글자 대문자>&seed=<시드>&mode=seed`. 지도자·시드를 못 읽으면 항목을 보이지 않는다(원본은 실패해도 연다) |
| 11 | `chromatic calculator` | 확인되고 소켓이 있음 | `https://siveran.github.io/calc.html` |

*   **"베이스 표의 종류"(장비 종류 집합):** 원본 베이스 DB의 `_classes` 39개다. `Amulets`, `Talismans`, `One Hand Axes`, `Two Hand Axes`, `Belts`, `Body Armours`, `Boots`, `Bows`, `Claws`, `Daggers`, `Rune Daggers`, `Life Flasks`, `Mana Flasks`, `Hybrid Flasks`, `Utility Flasks`, `Gloves`, `Grafts`, `Helmets`, `Jewels`, `Abyss Jewels`, `Cluster Jewels`, `Charm Jewels`, `One Hand Maces`, `Sceptres`, `Two Hand Maces`, `Quivers`, `Rings`, `Shields`, `Staves`, `Warstaves`, `One Hand Swords`, `Thrusting One Hand Swords`, `Two Hand Swords`, `Tinctures`, `Wands`, `Heist Gear`, `Heist Tools`, `Heist Cloaks`, `Heist Brooches`(`data/global/item bases.json`). `core`에 이 영어 이름 목록을 상수로 두고 `ItemClasses`의 영어 이름(`names.item_classes[...].en`)과 비교한다. 데이터 팩 `items.json`에 들어간 종류 전부가 아니다. 원본에 없던 종류(젬, 화폐 등)에 poedb·Craft of Exile 항목이 생기지 않게 하기 위해서다. 주소의 "영어 종류"도 이 영어 이름이다. 3번 이하 항목은 "고유가 아님"을 알아야 하므로, 희귀도 값 라벨이 없는 형식 2 팩에서는 보이지 않는다(§7.3 로더 호환).
*   **지도류 판정:** 원본은 영어 이름에 `Map`·`Chart`·`Invitation`·`Blueprint:`·`Contract:`·`Expedition Logbook`이 있고 `Doryani`·`Maple`이 없는지 본다(`omni-key.ahk:312,372`). 이 설계는 베이스의 영어 이름에 같은 규칙을 적용한다. 원본에서는 보상 줄이 없는 비고유 지도류가 지도 정보 기능으로 가고, 그 기능이 꺼져 있으면 메뉴로도 가지 않는다(`omni-key.ahk:312-321,350-352`). 지도 정보 기능이 없으므로 이 설계에서는 메뉴로 보내고, 해당 항목이 있으면 보인다.
*   **각인된 최후통첩:** 원본은 영어 라벨(`requires sacrifice:`, `reward:`, `sacrificed currency`)로 읽는다. 한국어 라벨은 `ClientStrings`에서 찾는다. 찾지 못하면 1b·1c를 보이지 않고 일반 항목으로 간다.
*   **Wiki 주소:** `https://www.poewiki.net/wiki/<대상>`. 공백은 `_`, 정확히 `body_armours`면 `Body_armour`, Runic 베이스면 앞에 `Runic_base_type#`, `Jewels`는 `jewel`, 강탈 장비 종류면 `Rogue's_equipment#<종류에서 heist 제거>`(`omni-key.ahk:525-531`). 원본의 이 변환을 그대로 옮긴다.
*   **poedb 주소:** `https://poedb.tw/kr/<페이지><앵커>`. 언어는 `kr` 고정(`ko-KR/client.txt:57`).
    *   군 주얼: `Cluster_Jewel`(전체) 또는 `Small_`·`Medium_`·`Large_Cluster_Jewel`, 앵커 `#EnchantmentModifiers`.
    *   Runic 베이스: 종류가 장화면 `Runic_Sabatons`, 투구면 `Runic_Crown`, 그 밖은 `Runic_Gauntlets`.
    *   베이스가 `Unset Ring`·`Iron Flask`·`Bone Ring`·`Convoking Wand`·`Bone Spirit Shield`·`Silver Flask`이거나 종류가 주얼·강탈이면 영어 베이스 이름(공백→`_`).
    *   그 밖은 영어 종류(공백→`_`) + 방어 속성 접미사(`_str`·`_dex`·`_int`를 이 순서로 해당하는 만큼).
    *   앵커: 고유 `#VaalOrbCorruptedImplicit`, 군 주얼 `#EnchantmentModifiers`, 그 밖 `#ModifiersCalc`.
    *   원본은 대소문자 무시 비교와 대소문자 구분 비교(`LLK_PatternMatch`)를 섞는다. 영어 이름 비교의 대소문자 규칙은 원본 비교 하나하나를 따른다.
*   **군단 지도자:** 원본은 지도자 이름 바로 뒤 `(`가 붙은 줄을 찾아 첫 숫자열을 시드로 읽는다(`seed-explorer.ahk:328-385`). 주얼 번호: glorious vanity 1, lethal pride 2, brutal restraint 3, militant faith 4, elegant hubris 5. 한국어 지도자 이름 15개와 영어 이름의 대응표는 `core`에 상수로 둔다. 게임 표에서 이 대응을 얻을 수 있으면 표를 쓴다(§8). `ko-KR/client.txt:519-534`와 대조한다.
*   메뉴 문구는 원본 영어 문구를 그대로 쓴다. 다만 4·4'의 `속성 부여`·`바알 속성 부여`는 원본 한국어 데이터의 값이다.

### 7.5 메뉴 창

*   `Interactive` 오버레이(검색 메뉴와 같은 `WS_EX_NOACTIVATE`·`MA_NOACTIVATE` 경로). 젬 링크 창(`Passive`)과 달리 클릭을 받는다.
*   커서 위치 오른쪽 아래에 놓고 게임 클라이언트의 오른쪽·아래를 넘으면 안쪽으로 당긴다(`omni-key.ahk:508-511`). 물리 좌표 배치는 기존 오버레이 배치 경로를 쓴다. 숨긴 채 배치한 뒤 창의 실제 물리 사각형(`GetWindowRect`)을 다시 읽어 요청과 같을 때만 훅 관찰을 켜고 표시한다. 배치가 실패했거나 다른 자리에 놓였으면 보이지 않은 채 닫는다.
*   항목을 세로로 늘어놓는다. 공통 테마를 쓴다.
*   **닫기:** 항목 누름, 다음 omni 누름, 게임 전경 상실, 게임 연결 해제. 보이는 메뉴는 게임 클라이언트 이동·크기 조절이나 글꼴 변경 등으로 계산한 물리 사각형이 달라지면 옮기지 않고 닫는다. 다음 omni는 메뉴를 닫고 **그 누름을 평소처럼 처리**한다(원본은 새 메뉴로 바꾼다). 메뉴 밖의 왼쪽 클릭과 수정키 없는 `Esc`로도 닫으며, 그 클릭과 `Esc`는 게임에 그대로 간다(가로채지 않는다).

### 7.6 주소 열기와 클립보드

*   `platform`에 `open_url(url: &str) -> Result<()>`을 둔다. `ShellExecuteW("open", url)`이며 `open_folder`와 같은 오류 규칙(반환값 32 이하)을 쓴다. `https://`로 시작하는 주소만 받는다.
*   실패하면 짧은 알림 `주소를 열지 못했습니다`.
*   브라우저 전경은 Windows 규칙에 맡긴다. 전경 잠금을 우회하지 않는다(가이드 §1 규칙 2). 브라우저가 게임 뒤에 열리는지는 [미검증]이며 소유자 점검 항목이다.
*   **아이템 레벨:** 4·4'·8을 누르면 주소를 연 뒤 아이템 레벨 숫자를 클립보드에 넣는다. 기존 `platform::clipboard::set_private_text`(클립보드 기록·클라우드 제외 표시)를 쓰고 복원하지 않는다. 아이템 레벨이 없으면 넣지 않는다.
*   **최후통첩 정규식:** 1c가 보이면 메뉴를 열 때 같은 방식으로 정규식을 넣는다(원본과 같다).

### 7.7 기존 문서 반영(같은 변경에서)

*   `docs/designs/exile-gpui.md`: 문제 정의 3의 원인 서술을 §1.1로 고친다. §7.1 Phase 5 행의 짧은 젬 누름 서술과 Phase 6 행, §7.4의 두 번째 Ctrl+C 서술(꺼진 것으로 확인, 쓰지 않음), §13 Phase 6 행, 위험 R10, 진행 순서에 이 설계 링크.
*   `docs/gpui-guide.md` §2: 새 창·`open_url`을 해당 행에 더한다(가이드 §8).
*   `README.md`: omni-key 설명에 아이템 위 메뉴와 Search-Strings는 빈 곳에서 누른다는 점.
*   `docs/ingame-checklist.md`: `## Phase 6: 아이템 링크 메뉴` 절(준비·환경·자동 검사·소유자 점검).

## 8. 먼저 확인할 것

구현 첫 작업으로 확인하고 결과를 이 문서 §8 아래에 적는다.

*   **한국어 고유 이름:** 카카오 패치의 `Words`(또는 `UniqueStashLayout`이 가리키는 행)에서 한국어 고유 이름을 얻을 수 있는지. 스키마는 `Words.Text`·`Text2`를 번역 열로 표시하지 않으므로 추출기가 한국어 파일을 건너뛸 수 있다. 얻을 수 없으면 `uniques`는 비우고, 고유 아이템의 2번 항목(Wiki 정확 이름)은 보이지 않는다. 이 경우 소유자에게 알리고 진행한다.
*   **`ClientStrings` ID:** 아이템 레벨, 미확인, 지도 보상, 반짝이, 고유 속성, 최후통첩 희생·보상·희생된 화폐 라벨의 ID와 한국어 값. `ko-KR/client.txt`와 대조한다.
*   **군단 지도자 이름:** 게임 표에서 한국어·영어 대응을 얻을 수 있는지. 없으면 §7.4의 상수표.
*   **한국어 이름 충돌 수:** §7.3 규칙으로 버려지는 베이스·고유 이름 목록.

### 확인 결과

대상: `tools/datapack/build.toml`의 `3.29.3.4`, `tools/extract/schema/schema.min.json` 버전 7의 PoE1 표. 아래 JSON은 `build/raw/3.29.3.4/tables/{English,Korean}/` 기준이다.

| 원천 | 열과 조인 |
| --- | --- |
| `BaseItemTypes.json`, `ItemClasses.json` | 언어 간 베이스 이름은 `BaseItemTypes.Id`로 조인한 `Name`. 종류는 `BaseItemTypes.ItemClassesKey` → 같은 언어의 `ItemClasses._index` → `ItemClasses.Id`. 베이스 5,461행, 종류 103행, 미해결 키 0개(언어별). |
| `ArmourTypes.json` | `BaseItemTypesKey` → `BaseItemTypes._index`. `ArmourMin`, `EvasionMin`, `EnergyShieldMin`(모두 i32)이 각각 `> 0`이면 참. 최댓값 열은 `ArmourMax`, `EvasionMax`, `EnergyShieldMax`. 양쪽 DAT는 같은 색인 위치이고 481행 모두 베이스 키가 해소된다. |
| `Words.json` | `Wordlist = 6`인 행을 양쪽 `_index`로 조인해 영어 `Text`와 한국어 `Text2`를 사용한다. 한국어 DAT의 `Text`는 영어다. 양쪽 4,117행 중 고유 이름 1,644행, 빈 영·한 이름 0개. 예: `_index = 1368`, `Mageblood` → `마법사의 피`. `uniques`를 비우지 않는다. |
| `UniqueStashLayout.datc64` | 스키마의 `WordsKey` → `Words._index`; 별도 이름 열 없음. 양쪽 색인 위치가 같고, 캐시에 없는 `Folders/0/data.datcl64.bundle.bin`은 CDN 404로 행 대조 [미검증]. `Words`를 직접 쓰므로 추출에 추가하지 않는다. |

`ArmourTypes`와 `Words`를 추출 목록에 추가했다. 스키마상 `Words.Text`·`Text2`에 번역 플래그가 없지만, 추출기는 `Data/Korean/Words.datc64`를 먼저 조회하므로 별도 변경 없이 실제 한국어 파일을 읽는다.

#### ClientStrings

`ClientStrings.json`의 `Id`와 한국어 `Text` 원문이다. `ItemDisplayStringClass`(`아이템 종류`)와 `ItemDisplayStringRarity`(`아이템 희귀도`)는 기존 설정을 유지한다. Task 2는 아래 표의 ID를 `client_strings`에 추가한다. 16503판 `data/ko-KR/client.txt`의 화면 라벨에는 종류·희귀도·아이템 레벨·지도 보상 뒤에 콜론이 붙지만, 게임 표의 해당 `Text`에는 콜론이 없다. 이름·보상 템플릿의 `{0}` 앞 공백은 원문 그대로다.

| 용도 | `Id` | 한국어 `Text` |
| --- | --- | --- |
| 일반 | `ItemDisplayStringNormal` | `일반` |
| 마법 | `ItemDisplayStringMagic` | `마법` |
| 희귀 | `ItemDisplayStringRare` | `희귀` |
| 고유 | `ItemDisplayStringUnique` | `고유` |
| 화폐 | `ItemDisplayStringCurrency` | `화폐` |
| 젬 | `ItemDisplayStringGem` | `젬` |
| 아이템 레벨 | `ItemDisplayStringItemLevel` | `아이템 레벨` |
| 미확인 | `ItemPopupUnidentified` | `미확인` |
| Superior | `QualityItem` | `상급 {0}` |
| Synthesised | `SynthesisedItem` | `결합된 {0}` |
| 지도 보상 | `ItemDisplayCompletionReward` | `보상` |
| 지도 보상 Foil | `ItemDisplayFoilReliquaryReward` | `반짝이 {0}` |
| 고유 속성 | `ModDescriptionLineUnique` | `고유 속성 부여` |
| 삿된 고유 | `MutatedUniqueName` | `삿된 {0}`(영어 `Foulborn {0}`) |

*   PoE1 게임 표에 Exceptional 아이템 이름 템플릿이 없어 제외(소유자 결정 2026-11-26). `EldritchCurrencyTier4.Text`의 `특출난`은 엘드리치 화폐 등급이며 아이템 이름 접두어 템플릿이 아니다. 아이템 글의 이름에서 제거하는 접두어는 `QualityItem`·`SynthesisedItem` 두 이름 템플릿의 `{0}` 앞 문자열뿐이다. `MutatedUniqueName`의 접두어(`삿된 `)는 고유 표를 찾을 때만 지운다(§7.4의 2).
*   결전 템플릿은 `UltimatumItemisedTrialItemRequirement` = `필요한 대가: {0}`, `UltimatumItemisedTrialItemRequirementQuantity` = `필요한 대가: {0} {1}개`, `UltimatumItemisedTrialReward` = `보상: {0}`, `UltimatumItemisedTrialRewardQuantity` = `보상: {1} {0}개`. `Sacrificed Currency`/`희생된 화폐` 라벨은 없으므로 이 네 ID를 추가하지 않고 **1b·1c 모두 숨긴 뒤 일반 항목으로 간다**(소유자 확인). 결전 베이스 `BaseItemTypes.Id`는 `Metadata/Items/Ultimatum/ItemisedTrial`(`Inscribed Ultimatum` / `새겨진 결전`)이다.
*   `items_cannon`(`Trarthan Cannon` / `트라투스 대포`)은 16503판 `data/{english,ko-KR}/client.txt`의 PoE2 전용 블록에 있고, 대상 PoE1의 `BaseItemTypes.Id`/`Name`에는 해당 베이스가 없다. poedb 예외에서 제외한다(소유자 결정 2026-11-26).

#### 군단 지도자

게임 표에서 완전한 15쌍을 확인하지 못했다. `LegionFactions.Id`는 진영 ID, `LegionMonsterVarieties`는 몬스터 등의 참조 표다. 양쪽 `AlternatePassiveSkills.Id`/`Name`에 지도자 이름이 없고, `MonsterVarieties.Name`과 `NPCs.Name`은 일부만 제공한다. `AlternateTreeVersions`의 확인된 스키마 열은 `Id`뿐이며 DAT는 CDN 404로 [미검증]. §7.4의 상수표는 16503판 `data/{english,ko-KR}/client.txt`의 각 `seed_*` 그룹을 순서대로 대조한 다음 15쌍이다.

| 주얼 | 한국어 → 영어 |
| --- | --- |
| 1 Glorious Vanity | 아후아나 → Ahuana, 도리아니 → Doryani, 지바콰 → Xibaqua |
| 2 Lethal Pride | 아코야 → Akoya, 카옴 → Kaom, 라키아타 → Rakiata |
| 3 Brutal Restraint | 아세나스 → Asenath, 발바라 → Balbala, 나시마 → Nasima |
| 4 Militant Faith | 아배리우스 → Avarius, 도미누스 → Dominus, 막사리우스 → Maxarius |
| 5 Elegant Hubris | 카디로 → Cadiro, 카스피로 → Caspiro, 빅타리오 → Victario |

#### 버릴 한국어 이름 (§7.3)

베이스는 언어 간 `Id`를 맞추고, `Id`에 `Royale`이 들어 있거나 한국어 `Name`이 빈 행을 제외했다(4,874행, 한국어 이름 4,300개). 고유 이름은 `Words.Wordlist = 6`의 영어 `Text`·한국어 `Text2`를 이용했다(1,644행, 한국어 이름 1,642개). 같은 한국어에 서로 다른 영어가 연결된 값은 다음과 같다.

| 종류 | 버릴 한국어 이름 | 서로 다른 영어 이름 |
| --- | --- | --- |
| 베이스 | 곰 부적 | `Ursa Talisman` / `Ursine Charm` |
| 베이스 | 구타하는 울기생체 | `Battering Uulgraft` / `Spiking Uulgraft` |
| 베이스 | 무거운 화살통 | `Heavy Arrow Quiver` / `Heavy Quiver` |
| 베이스 | 전쟁군주 | `The Warlord` / `Warlord` |
| 베이스 | 진노 | `The Wrath` / `Wrath` |
| 베이스 | 천공의 돌 | `Celestial Stone` / `The Celestial Stone` |
| 베이스 | 히네코라의 머리카락 | `Hinekora's Hair` / `Hinekora's Lock` |
| 고유 | 먼지처럼 사라져라 | `Army of Bones` / `To Dust` |
| 고유 | 웅힐의 고리 | `Ungil's Coil` / `Ungils's Coil` |

실제 게임 화면 및 복사 텍스트 대조는 [미검증].

## 9. 검증

자동 검사(구현자가 실행해 결과를 기록):

*   `datapack-build`: `items.json` 생성(베이스 종류·방어 속성 조인, 충돌 제외, Royale 제외), 형식 3 포장.
*   `core`: 형식 2·3 로드, 아이템 글 해석 확장(희귀도별 베이스, 마법 아이템 최장 일치, 미확인, 아이템 레벨, 소켓, 지도 보상), 메뉴 항목 판정과 주소(§7.4 표의 행마다, poedb 예외 전부, Wiki 변환 전부, 군단 시드·지도자), 대응 없음 → 항목 없음.
*   `app`: omni 판정(아이템 → 메뉴, 젬 길게 → 젬 링크, 젬 짧게 → 메뉴, 항목 없음 → 아무것도 안 함, 아이템 아님 → 화면 분기), 메뉴 닫기 규칙, 항목 누름 → 열기 요청과 아이템 레벨.
*   `platform`: `open_url`이 `https://`가 아닌 값을 거부.
*   전체: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`.

시험의 아이템 글은 직접 만든 견본을 쓴다. 실제 로그·캐릭터명·계정·채팅을 옮기지 않는다.

소유자 점검(실행 전까지 **[미검증]**, [점검표 Phase 6: 아이템 링크 메뉴 절](../ingame-checklist.md#phase-6-아이템-링크-메뉴)):

*   희귀 장비(방어 속성 하나·둘), 마법 장비, 고유 장비, 군 주얼(큰), Runic 장비, 무궁한 주얼, 소켓 있는 장비, 성유, 지도 보상 있는 지도 위에서 omni → 메뉴 항목과 열리는 페이지가 맞는지.
*   poedb 항목 뒤 클립보드에 아이템 레벨이 있는지.
*   메뉴와 항목 누름 중 게임 전경이 유지되고, 브라우저가 앞에 열리는지.
*   보관함 빈 곳에서 omni → Search-Strings가 지금처럼 동작하는지. 아이템 위에서는 Search-Strings가 붙지 않는지.
*   젬 길게 → 젬 링크, 젬 짧게 → 메뉴.
*   메뉴 밖 클릭·`Esc`·다음 omni로 닫히고, 그 클릭·`Esc`가 게임에도 가는지.

## 10. 구현자에게 맡기는 것

*   `ItemText` 확장 필드와 메뉴 항목·주소 타입의 이름과 모양.
*   `items.json`의 Rust 타입 이름, 정렬·직렬화 세부(형식 자체는 §7.3).
*   메뉴 창의 글자 크기·여백·강조 색(공통 테마 안에서).
*   원본 조건을 옮길 때 영어 이름 비교의 대소문자 규칙(§7.4).

## 11. 이 설계에서 에이전트가 정한 것 (소유자 확인 대상)

*   원본의 다른 아이템 분기(지도 정보 등)가 먼저 가져가던 아이템도 메뉴로 보낸다. 보상 줄 없는 지도도 메뉴로 간다.
*   메뉴에 항목이 없으면 아무것도 하지 않는다(화면 분기로 넘기지 않는다).
*   다음 omni는 메뉴를 닫고 그 누름을 평소처럼 처리한다. 메뉴 밖 클릭과 `Esc`도 닫되 게임으로 그대로 보낸다.
*   poedb 언어는 `kr` 고정. Wiki·Craft of Exile 등은 영어 사이트.
*   한국어 이름 충돌은 버리고 항목을 보이지 않는다.
*   군단 지도자·시드를 못 읽으면 vilsol 항목을 숨긴다(원본은 그래도 연다).
*   lab 가져오기·브라우저 툴팁은 하지 않는다.
*   poedb·Craft of Exile 대상 종류는 원본 베이스 DB의 39개 종류 목록을 `core` 상수로 옮겨 정한다(§7.4).
*   데이터 팩 형식 2도 계속 읽는다. 조건 판정에 필요한 `ClientStrings` 라벨이 없으면 그 조건은 알 수 없음으로 보고 그 조건에 걸린 항목을 숨긴다(희귀도 "기타"를 "고유 아님"으로 보지 않는다). 실제 형식 2 팩에는 희귀도 값·미확인 라벨이 없어 메뉴가 거의 비거나 아무 일도 하지 않는다. 게임 표에서 호환 라벨을 공급하지 않는다(§7.3).
*   주소 열기 실패 알림 문구 `주소를 열지 못했습니다`.
*   `Exceptional` 아이템 이름 접두어는 PoE1 게임 표에 템플릿이 없어 제외한다(소유자 결정 2026-11-26, §8).
*   대포(`items_cannon`)는 PoE2 전용이라 PoE1 poedb 예외에서 제외한다(소유자 결정 2026-11-26, §8).
*   원본 베이스 DB의 종류를 맞추기 위해 `Jewels`에서 영어 베이스 이름에 `Cluster Jewel`이 들면 `Cluster Jewels`, `Amulets`에서 이름이 ` Talisman`으로 끝나면 `Talismans`, `Charms`의 `Lupine Charm`·`Corvine Charm`·`Ursine Charm`은 `Charm Jewels`로 판정한다.
*   `Grafts`는 게임에서 `RemovedItem`이고 종류 이름이 비어 있어 `Grafts`로 복원하거나 종류 기반 항목을 표시하지 않는다.
*   각인된 최후통첩은 일반 항목 2(Wiki 정확 이름)와 3(Wiki 종류)를 표시한다(§7.4, §8).
*   지도 보상 항목 1a의 지도류 판정에도 `Chart`를 포함한다(§7.4).
*   보이는 메뉴의 물리 사각형이 달라지면 재배치하지 않고 닫는다(§7.5).
*   메뉴를 표시하기 직전에 훅 관찰을 켠다. 그 순간에 들어온 닫기 입력은 메뉴를 닫되 게임에도 그대로 전달한다.
*   마우스 훅을 설치할 수 없으면 메뉴를 표시하지 않고 로그에만 남긴다.
