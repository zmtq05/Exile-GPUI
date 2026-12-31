# 게임 없이 시험하기

[← 개발 문서 목록](../README.md)

## 실제 게임 없이 더미 창으로 시험

실제 게임을 닫고 Exile-GPUI와 아래 더미 창 하나를 실행합니다. Windows 내장 C# 컴파일러로 `%LOCALAPPDATA%\Exile-GPUI\dummy-game` 아래에 게임별 실행 파일과 별도 로그를 만듭니다.

```powershell
.\tools\dummy-game.ps1                            # PoE1
.\tools\dummy-game.ps1 -Game poe2                 # PoE2
.\tools\dummy-game.ps1 -NoLaunch -CreateShortcut # 실행 없이 빌드하고 바탕화면 바로가기 생성
```

더미 창에서 F11로 전체 화면을 전환하고 상단 입력칸에서 검색 휠·채팅 명령·Ctrl+V를 확인합니다. 앱이 창을 감지한 뒤 1막 진입·은신처·맵 진입·레벨 업 버튼을 누르면 합성 로그가 추가됩니다. 가이드 진행과 맵 기록이 저장될 수 있으므로 테스트용 슬롯을 권장합니다.

## 로그 재생 데모

더미 창 두 번째 줄의 `재생 파일…`로 로그 시나리오를 열고 `다음 (F8)`으로 지역 하나씩, `자동 재생`으로 배속(1·4·16배속, 간격 0.3~3초)에 맞춰 로그를 덧붙입니다. 시나리오는 `KakaoClient.txt`와 같은 줄 형식이며 시각은 재생할 때 현재 시각으로 바뀝니다. 빈 줄과 `#` 줄은 건너뜁니다. 앱은 연결한 뒤 덧붙은 줄만 읽으므로 오버레이가 뜬 뒤 재생합니다. 시간 측정은 게임 창이 전경이고 마지막 입력 뒤 10초 안일 때만 하므로, 손을 떼고 자동 재생하면 맵·캠페인 시간이 멈춥니다.

`tools/demo.ps1`은 `%LOCALAPPDATA%\Exile-GPUI\demo-home`을 `EXILE_GPUI_HOME`으로 두고 더미 게임과 `run.ps1`이 배포한 앱을 함께 켭니다. 실제 슬롯·맵 기록은 바뀌지 않고, 데이터 팩은 실제 홈의 팩을 연결해 씁니다. 다른 Exile-GPUI가 켜져 있으면 직접 종료한 뒤 실행합니다.

```powershell
.\tools\run.ps1 -NoLaunch                                   # 앱 배포만
.\tools\demo.ps1 -Scenario tools\replay\poe1-maps.txt        # 맵 트래커 데모
.\tools\demo.ps1 -Game poe2 -Scenario tools\replay\poe2-maps.txt
.\tools\demo.ps1 -Reset                                     # 데모 홈의 게임 상태만 비우고 시작
```

`tools/replay`의 시나리오는 기능별로 나뉩니다. 파일 맨 위 주석에 어떤 기능을 보는지, 재생 뒤 무엇을 확인할지 적혀 있습니다. 기능을 고친 뒤 손으로 확인할 때 씁니다.

알람은 로그에 반응하지 않아 재생 시나리오가 없습니다.

PoE1 미궁은 지역 생성·입장 로그로 방 이동을 추적하지만 기본 재생 시나리오는 없습니다. 액트 가이드와 `미궁 배치 오버레이`를 켜고 미궁에서 `Tab`(기본값)을 길게 누르세요. 현재 방을 보려면 POELAB 배치 그림과 나침반 JSON이 필요합니다. 나침반에는 난이도가 있어야 하며, 날짜가 있으면 UTC 기준 오늘이어야 합니다.

가이드 데모 시나리오는 설치한 데이터 팩의 가이드 경로로 만듭니다. 변형은 `plain`, `town`(마을 왕복), `reentry`(재진입)입니다. 캐릭터명은 `TestExile`이고, 마을이 아닌 지역에 들어가면 그 지역 레벨까지 레벨 업 줄을 넣습니다.

```powershell
cargo run -p datapack-build -- replay-log --pack $env:APPDATA\Exile-GPUI\datapack $env:TEMP\act-walk.txt
cargo run -p datapack-build -- --game poe2 replay-log --pack $env:APPDATA\Exile-GPUI\datapack-poe2 --variant town $env:TEMP\act-walk-poe2.txt
```

직접 플레이한 로그를 재생하려면 `anonymize-log`로 이벤트 줄만 남기고 캐릭터명을 바꾼 파일을 씁니다. 그 파일은 저장소에 넣지 않습니다.

맵 이름이 늦게 도착했거나 시드가 없는 판이 다시 열렸는지 조사하려면 원본에 [`analyze-map-log`](../../tools/formal-traces/log-campaign-map/LOCAL.md)를 실행하세요. `anonymize-log`에서 빠지는 진입과 로그인까지 순서대로 읽고, 지역·레벨·이름·시드를 실행별 번호로 바꿉니다. [익명 JSON으로 후보 구간을 TLC에서 재생](../../tools/formal-traces/log-campaign-map/REPLAY.md)하면 같은 순서에서 알림의 발신 세대나 수동 종료 시점을 바꿔 결과를 비교할 수 있습니다.
