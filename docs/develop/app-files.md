# 앱이 쓰는 파일

[← 개발 문서 목록](../README.md)

- **앱 홈:** `%APPDATA%\Exile-GPUI\` (환경 변수 `EXILE_GPUI_HOME`으로 재정의 가능)
- **공유 파일:** `settings.toml`, `last-game.txt`, `notepad.json`, `logs\exile-gpui.log`
  - 외부 편집기로 `settings.toml`을 수정한 경우 앱을 재시작해야 반영됩니다. 이 버전에 없는 항목은 건너뛰고 시작할 때 이름을 알려 줍니다. 나머지 설정은 그대로 적용합니다.
- **게임별 폴더 (`poe1\`, `poe2\`).** `guide\`(사용자 가이드 사본), `search_strings.toml`, `cheatsheets\`, `map-runs.csv`, 캠페인 기록(PoE1 `campaign-runs.csv`, PoE2 `campaign-runs-1.0.csv`)이 있습니다.
  - `state\`에는 `app.json`, `map_mod_presets.json`, `betrayal_presets.json`, `calibration.json`, `calibration\`, `guide_copies.json`, `anoints_stock.json`이 있습니다. 슬롯은 `state\slots\1.json`~`9.json`에 저장합니다. 아이템 정보에서 저장한 장착 장비의 복사 글도 슬롯 파일의 `gear`에 들어갑니다. 탐험 시세와 보관함 시세가 함께 쓰는 시세 캐시 `poe_ninja.json`과 보관함 시세 탭 설정 `stash_ninja.json`은 게임마다 그 게임의 `state\`에 저장합니다.
  - `state\safety.json`에는 안전 장치가 움직인 횟수와 연 창의 횟수를 앱 커밋마다 더해 최근 20개까지 남깁니다. 빌드할 때 `EXILE_BUILD_COMMIT`을 지정하지 않은 앱은 모두 `local` 하나로 셉니다. 게임이 꺼지거나 앱을 끝낼 때 저장하고 외부로 보내지 않습니다. 이름, 입력한 글, 키 종류는 적지 않습니다.
    - `overlay_shows`: 오버레이 창이 화면에 나타난 횟수. 알림과 게임으로 돌아올 때 다시 나타난 창도 셉니다.
    - `focus_taken`: 오버레이가 게임이나 다른 프로그램에서 전경을 가져간 횟수. 0이어야 합니다. 설정 창과 트레이 메뉴는 세지 않습니다.
    - `keys_consumed`: 앱이 쓰려고 게임에 넘기지 않은 키 누름. 누르고 있는 동안의 반복, 게임에 다시 보내는 짧은 누름(`ESC`, `Tab`), 퀵메모에 쓰는 한/영 키는 세지 않습니다.
    - `releases_recovered`: 앱이 놓쳤다가 뒤늦게 찾아낸 키 뗌.
    - `clipboard_borrowed`, `clipboard_not_restored`: 되돌려 놓을 생각으로 클립보드를 쓴 횟수와, 그 가운데 원래 내용이 돌아오지 않은 횟수. 비공개로 표시된 내용은 비우므로 뒤쪽에도 셉니다. 다른 프로그램이 새로 쓴 내용, 복사한 글을 확인하지 못해 되돌리지 않은 경우는 세지 않습니다.
    - `sends`, `sends_focus_changed`: 붙여넣기, 채팅 명령, 아이템 복사 키를 보내기 시작한 횟수와, 보내기가 끝났을 때 게임이 전경이 아니던 횟수. 보내는 도중 전경을 잃으면 바로 멈춥니다.
    - `opened`: 직접 연 횟수를 창 종류별로 셉니다. 검색 메뉴, 퀵메뉴, 아이템 링크·채팅 명령 메뉴(`ItemMenu`), 맵 정보, 맵 기록, 젬 링크, 젬 세공, 에센스 표, 치트시트, 성유 조합, 보관함 시세만 셉니다. 가이드나 메모처럼 떠 있는 창과 나머지 창은 여기에 없으므로, 없다고 쓰지 않은 것은 아닙니다.
