<div align="center">

# Exile-GPUI

**지역을 옮기면 한국어 액트 가이드가 다음 단계로 넘어가고**<br>
**지도 위에서 `CapsLock`을 누르면 위험한 모드를 표시합니다.**

카카오 한국 클라이언트의 Path of Exile 1과 2를 위한 무료 Windows 오버레이

[![최신 릴리스](https://img.shields.io/github/v/release/zmtq05/Exile-GPUI?label=release)](https://github.com/zmtq05/Exile-GPUI/releases/latest)
![Windows 10 · 11 64비트](https://img.shields.io/badge/Windows%2010%2F11-64bit-0078D6)
[![라이선스 MIT 또는 Apache-2.0](https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-green)](docs/notices.md)

**[다운로드](https://github.com/zmtq05/Exile-GPUI/releases/latest)** · [설치](#설치) · [핵심 단축키](#핵심-단축키) · [상세 사용법](docs/usage.md)

</div>

<table>
  <tr>
    <td align="center" valign="top">
      <img src="docs/images/guide.png" width="360" alt="1막 갯벌의 액트 가이드. 물줄기를 따라 상형 문자 3개를 찾고 물에 잠긴 길로 이동하라고 안내한다."><br>
      <b>액트 가이드</b><br>지금 지역에서 할 일이 나옵니다.<br><br>
      <img src="docs/images/image-guide.jpg" width="360" alt="따라갈 물줄기를 하늘색 선으로 표시한 갯벌의 이미지 가이드"><br>
      <b>이미지 가이드</b><br><code>Tab</code>을 누르는 동안 길 찾는 단서가 뜹니다.
    </td>
    <td align="center" valign="top">
      <img src="docs/images/map-info.png" width="400" alt="희귀 지도의 회복 속도 감폭은 치명, 몬스터 추가 속성 피해와 명중 시 위축은 주의로 표시한 맵 정보 창"><br>
      <b>맵 정보</b><br>지도 위에서 <code>CapsLock</code>을 눌러 위험한 모드를 확인합니다.
    </td>
  </tr>
</table>

<div align="center"><sub>앱이 그린 화면입니다.</sub></div>

## 설치

준비물은 세 가지입니다.

- Windows 10 또는 11 64비트
- Path of Exile 1 또는 2 카카오 클라이언트. 스팀이나 글로벌 클라이언트는 지원하지 않습니다.
- 게임 화면 설정의 **테두리 없는 전체 화면** 또는 창 모드. 독점 전체 화면에서는 오버레이가 가려질 수 있습니다.

> [!IMPORTANT]
> 실행 파일에 코드 서명이 없어 Windows SmartScreen 경고가 뜰 수 있습니다. [받은 파일을 확인](#받은-파일은-어떻게-확인하나요)한 뒤 **추가 정보** → **실행**을 누르세요.

1. [최신 릴리스](https://github.com/zmtq05/Exile-GPUI/releases/latest)에서 `exile-gpui-<버전>-windows-x64.zip`을 받습니다. `exile-gpui-<버전>-symbols.zip`은 개발용이라 받지 않아도 됩니다.
2. `C:\Exile-GPUI`처럼 쓰기 권한이 있는 폴더에 압축을 풉니다. `C:\Program Files`에 두면 앱이 스스로 업데이트하지 못합니다.
3. 게임을 켠 뒤 `exile-gpui.exe`를 실행합니다. 처음에는 앱이 데이터 팩을 내려받습니다. 그다음 트레이에 아이콘이 나타나고 앱이 게임 창에 연결됩니다.
4. 게임 안에서 `Esc`를 길게 누릅니다. 아래 퀵메뉴가 열리면 설치가 끝납니다.

<div align="center">
  <img src="docs/images/quick-menu.png" width="296" alt="액트 가이드, 설정, 화면 보정, 치트시트, 맵 기록 등 아홉 개 버튼이 있는 퀵메뉴">
</div>

게임을 관리자 권한으로 실행했다면 Exile-GPUI도 관리자 권한으로 실행하세요. 권한이 다르면 단축키와 붙여넣기가 막힙니다.

## 핵심 단축키

| 키 | 동작 |
| --- | --- |
| `CapsLock` | 커서 아래의 지도와 경로석은 위험 모드를, 다른 아이템은 정보와 링크를 확인합니다. |
| `Tab` 길게 | 누르는 동안 캠페인에서는 지역 배치도와 이미지 가이드가, 맵과 은신처에서는 맵 기록과 마지막 맵 정보가 뜹니다. 짧게 누르면 게임에 그대로 전달됩니다. |
| `F3` / `F4` | 가이드의 이전 / 다음 단계로 갑니다. |
| `F5` | 짧게 누르면 `/hideout`을 보냅니다. 길게 누르면 빠른 이동 목록을 엽니다. |
| `Esc` 길게 | 퀵메뉴를 엽니다. 짧게 누르면 게임에 그대로 전달됩니다. |

키는 **설정 → 모든 단축키**에서, `F5`는 **설정 → 채팅 명령**에서 바꿉니다. 전체 목록은 [단축키 안내](docs/usage.md#전체-단축키-및-트레이-메뉴)에 있습니다.

## 주요 기능

### 캠페인

- **[액트 가이드](docs/usage.md#액트-가이드).** 게임 로그에서 지역 이동을 읽어 한국어 가이드를 다음 단계로 넘깁니다.
- **[지역 배치도](docs/usage.md#지역-배치도와-이미지-가이드).** 지금 지역의 배치도 후보와 길 찾는 단서를 게임 위에 띄웁니다.
- **[PoB 연동](docs/usage.md#pob-연동).** `pobb.in` 주소나 PoB 코드를 불러오면 게임 안에서 젬 링크와 PoB 노트를 확인합니다. 스킬 세트를 바꿀 레벨이 되면 앱이 알려 줍니다.
- **[슬롯](docs/usage.md#슬롯).** 캐릭터, PoB, 가이드 진행을 최대 9개까지 따로 저장합니다.
- **[캠페인 타이머](docs/usage.md#캠페인-타이머)**(기본 꺼짐). 막마다 걸린 시간을 가장 빠른 기록과 비교합니다.

### 맵과 아이템

<div align="center">
  <img src="docs/images/map-tracker.png" width="400" alt="진행 중인 맵의 경과 시간과 최근에 완료한 맵 목록이 있는 맵 기록 창"><br>
  <b>맵 기록</b><br>
  <sub>수치는 예시입니다.</sub>
</div>

<br>

<div align="center">
  <img src="docs/images/cheatsheet.png" width="680" alt="구성원별로 수송, 방어, 연구, 개입 보상을 정리한 배신 치트시트"><br>
  <b>치트시트</b>
</div>

- **[맵 정보](docs/usage.md#맵-정보).** 지도와 경로석의 모드를 치명, 주의, 참고, 무해로 나눕니다. 위험도는 모드마다 직접 정합니다.
- **[맵 기록](docs/usage.md#맵-기록).** 맵별 완료 횟수, 평균 시간, 최고 시간, 사망률을 남깁니다.
- **[아이템 정보](docs/usage.md#아이템-정보).** 무기 DPS와 방어 수치, 위키와 DB 링크가 나옵니다.
- **[치트시트](docs/usage.md#치트시트).** 배신, 침공, 상인 레시피 같은 표를 게임 위에서 검색합니다.
- **[정규식](docs/usage.md#정규식).** 저장한 검색어를 상점이나 보관함에 붙여넣고 클립보드를 원래대로 복원합니다.
- **[보관함 시세](docs/usage.md#보관함-시세)와 [탐험 시세](docs/usage.md#탐험-시세poe2)**(기본 꺼짐). poe.ninja 시세를 게임 위에 표시합니다. 탐험 시세는 켠 뒤 화면 보정도 해야 합니다.

[성유 조합(PoE2 감정 조합)](docs/usage.md#성유-조합poe2-감정-조합), [알람](docs/usage.md#알람), [스티커 메모](docs/usage.md#스티커-메모), [채팅 명령](docs/usage.md#채팅-명령), [가이드 주고받기](docs/usage.md#가이드-주고받기) 기능도 있습니다.

### 게임별 지원

같은 실행 파일이 두 게임을 모두 지원합니다.

| 기능 | PoE1 | PoE2 |
| --- | :---: | :---: |
| 한국어 액트 가이드 | 1~10막 | 1~6막 |
| 지역 배치도, PoB 연동, 젬 링크 | ✓ | ✓ |
| 맵 정보와 맵 기록 | ✓ | ✓ |
| 아이템 정보, 치트시트, 성유·감정 조합, 정규식, 보관함 시세 | ✓ | ✓ |
| 상인 젬 구매, 패시브 트리 도식, 미궁 배치 | ✓ | |
| 미가공 젬 세공, 탐험 시세 | | ✓ |

PoE2 5·6막 가이드는 아직 카카오 클라이언트에서 끝까지 확인하지 못했습니다. 틀린 곳을 찾으면 [이슈](https://github.com/zmtq05/Exile-GPUI/issues)로 알려 주세요.

## 자주 묻는 질문

### 계정이 정지될 위험은 없나요?

위험이 없다고 보장하지 못합니다. Exile-GPUI는 비공식 팬 프로젝트이며 GGG와 카카오게임즈의 승인을 받지 않았습니다. 앱이 하는 일을 보고 직접 판단하세요.

- 게임 로그 `KakaoClient.txt`, 게임 설정 파일, 게임 화면, 클립보드를 읽습니다.
- 단축키를 누르면 아이템 복사, 검색어 붙여넣기, 채팅 명령에 필요한 키를 게임에 보냅니다.
- 게임 메모리를 읽거나 바꾸지 않고 게임 파일도 수정하지 않습니다.

### 어떤 서버에 접속하나요?

- **GitHub**에는 앱을 시작할 때 접속해 새 앱 버전과 데이터 팩을 확인합니다. poe.ninja에서 시세를 받지 못할 때도 GitHub에 있는 사본을 씁니다.
- **poe.ninja**에는 보관함 시세나 탐험 시세를 켰을 때 접속합니다.
- **pobb.in**에는 이 사이트의 주소로 PoB를 불러올 때 접속합니다.
- **poelab.com**에는 미궁 나침반 JSON 주소를 복사해 불러올 때 접속합니다.

위키, PoEDB, Craft of Exile, POELAB 같은 링크는 누를 때만 브라우저로 엽니다.

### 업데이트는 어떻게 하나요?

앱이 새 버전을 자동으로 받아 확인한 뒤, 진행 중인 작업이 없을 때 묻지 않고 재시작해 적용합니다. 재시작할 때를 직접 고르려면 **설정 → 고급 설정 → 데이터 팩 → 업데이트 자동 재시작**을 끄세요. 자세한 조건은 [앱 자동 업데이트](docs/usage.md#앱-자동-업데이트)에 있습니다.

### 받은 파일은 어떻게 확인하나요?

ZIP을 받은 폴더에서 PowerShell을 열고 아래 명령을 실행합니다. 결과가 같은 릴리스의 `SHA256SUMS.txt`에 있는 값과 같아야 합니다. 대소문자는 달라도 됩니다.

```powershell
Get-FileHash .\exile-gpui-*-windows-x64.zip
```

### 다른 시세 확인 도구와 같이 써도 되나요?

네. 두 도구에 서로 다른 단축키를 지정하세요. 보관함 시세를 켜면 다른 도구의 시세 표시와 겹치기도 합니다.

### 어떻게 제거하나요?

트레이 메뉴에서 **종료**를 누른 뒤 압축을 푼 폴더를 지웁니다. 설정과 기록까지 지우려면 `%APPDATA%\Exile-GPUI` 폴더도 지웁니다.

## 문제 신고

[GitHub 이슈](https://github.com/zmtq05/Exile-GPUI/issues)에 앱 버전, 게임(PoE1 또는 PoE2), 문제가 생긴 순서를 적어 주세요. 앱 폴더에서 아래 명령을 실행하면 개인 정보를 가린 진단 보고서가 `diag.txt`로 저장됩니다. 올리기 전에 내용을 한 번 확인하세요.

```powershell
.\exile-gpui.exe diag -o diag.txt
```

## 크레딧과 라이선스

[Lailloken/Exile-UI](https://github.com/Lailloken/Exile-UI)의 오버레이 설계와 MIT 라이선스 캠페인 자료를 바탕으로 만들었습니다.

소스 코드는 [MIT](LICENSE-MIT) 또는 [Apache-2.0](LICENSE-APACHE) 중 하나를 골라 쓰면 됩니다. 게임 자료와 데이터 팩에는 다른 조건이 적용되며 일부 자료는 비상업용입니다. 자세한 내용은 [데이터 출처와 라이선스 고지](docs/notices.md)에 있습니다.

[개발과 빌드 안내](docs/development.md) · [한국어 용어집](docs/guide-glossary.md)
