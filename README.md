# Exile-GPUI

Path of Exile 1 한국(카카오) 클라이언트용 Windows 오버레이이며, Path of Exile 2(얼리 액세스 0.5.x 기준 1단계)를 함께 지원합니다. Rust와 GPUI로 작성되었으며 캠페인 가이드(한국어 1~10막, [용어집](docs/guide-glossary.md))·검색 문자열 붙여넣기·PoB 가져오기·젬 획득 안내/구매 정규식·패시브 트리 도식(PoE1)·젬 링크·젬 세공(PoE2)을 제공합니다.

PoE1에서는 맵 모드 위험도를 확인하고 배신·침공·상인 레시피·강탈 및 탐험 치트시트를 열 수 있습니다.

> 구현 세부·설정 스키마·내부 동작의 기준은 `crates/` 코드입니다. 이 문서는 설치·조작·빌드·라이선스 안내만 다루며, 실제 게임 안 검증 통과 선언이 아닙니다. 남은 필수 게임 점검은 [남은 소유자 게임 점검](docs/owner-checks-todo.md)에 있습니다([미검증] 항목 포함).

## 설치 및 실행

배포본은 실행 파일 zip(`exile-gpui-<버전>-windows-x64.zip`)과 게임에 맞는 데이터 팩 zip을 **따로** 받아 사용합니다. 실행 파일은 서명되지 않았으므로 SmartScreen 경고 시 `SHA256SUMS.txt`로 SHA-256을 대조하세요.

1. `exile-gpui.exe`를 원하는 폴더에 둡니다.
2. 데이터 팩 zip을 풀어 PoE1은 `datapack\`, PoE2는 `datapack-poe2\` 폴더로 둡니다(우선순위: `[paths] datapack_dir` → 실행 파일 옆 → `%APPDATA%\Exile-GPUI\`).
3. 게임을 **테두리 없는 전체 화면**으로 실행한 뒤 `exile-gpui.exe`를 켭니다.
4. 데이터 팩을 교체할 때는 알림 영역 **종료** 후 기존 팩 폴더를 **통째로 교체**합니다(서로 다른 패치 파일 혼합 금지).

## 기본 조작

| 입력 | 동작 |
| --- | --- |
| `F3` / `F4` (짧게) | 이전 / 다음 가이드 단계 |
| `F3` / `F4` (길게 1s) | 가이드 처음 / 현재 지역 첫 단계로 이동 |
| `Tab` (길게 200ms) | 가이드 그림 힌트 및 지역 배치 그림 표시(게임에도 키 전달) |
| `CapsLock` (omni-key) | PoE1: 지도 위에서 맵 모드 위험도 체크 / 아이템 링크 메뉴 / 젬 길게(젬 링크) / 빈 곳(트리 도식 → 젬 구매 → Search-Strings) · PoE2: 미가공 젬 짧게(젬 세공) / 길게(젬 링크) |
| 알림 영역 **치트시트** / `[hotkeys] toggle_cheatsheet` | PoE1 치트시트 오버레이 열기·닫기. 단축키는 기본 미지정 |
| 알림 영역 **맵핑 트래커** / ESC 메뉴 **맵 기록** / `[hotkeys] toggle_map_tracker` | PoE1·PoE2 맵 기록 열기·닫기. 단축키는 기본 미지정 |
| `ESC` (전경·수정키 없음) | 짧게: 게임 전달(뗄 때) · 길게 250ms: ESC 메뉴(설정·가이드·화면 보정·타이머·재시작·종료) |
| `Q`/`E`, `1`~`4`, 우클릭/휠 | PoE1 트리 도식 열림 시 트리 전환·전직 보기·이동/배율/투명도 조절(`Alt`로 일시 숨김) |
| 윗줄 `1`~`9` | 획득함 팝업이 보일 때 해당 줄 체크 토글(게임 차단) |
| 알림 영역 / `toggle_*` | 설정, 설정 폴더 열기, 화면 보정, 디버그 패널, 로그 읽기 멈춤/계속, 종료 |

## 가이드 사본 CLI 및 설정 위치

`exile-gpui.exe`가 있는 폴더의 터미널에서 실행합니다(GUI 단일 실행 잠금과 무관하게 동작).

```powershell
.\exile-gpui.exe id "화염구"       # 한국어/영어 이름 검색
.\exile-gpui.exe guide copy 1      # 1막(또는 all) 사용자 사본 생성
.\exile-gpui.exe guide reset 1     # 사본 백업 후 데이터 팩 가이드로 복원
```

- **앱 홈:** `%APPDATA%\Exile-GPUI\`(환경 변수 `EXILE_GPUI_HOME`으로 재정의 가능).
- **공유 파일:** `settings.toml`, `last-game.txt`, `logs\exile-gpui.log` (외부 편집기로 `settings.toml` 수정 시 앱 재시작 필요; 로그 경로에 Windows 사용자 이름이 남을 수 있으니 공유 전 확인).
- **게임별 폴더 (`poe1\`, `poe2\`):** `guide\`, `search_strings.toml`, `state\`(슬롯 `1.json`~`9.json`, `app.json`, `calibration\`).
- **감지 실패 캡처 주의:** `[debug] save_failed_captures = true` 설정 시 `logs\failed-captures\`에 보정 영역 이미지가 저장되며 캐릭터명·채팅 등 개인정보가 포함될 수 있으므로 외부 공유를 금합니다.

## 유지관리자: 데이터 팩 빌드 및 릴리스

### PoE1 데이터 팩

PowerShell에서 `.\tools\datapack\refresh-pack.ps1`을 실행하면 최신 패치로 팩을 생성·검사·설치합니다(`-Patch <번호>`, `-NoInstall`, `-SkipWiki`, `-AssetsFrom <이전패치>` 지원). 수동 단계는 다음과 같습니다.

```text
npm run --prefix tools/extract tables
npm run --prefix tools/extract assets
cargo run -p datapack-build -- tables
cargo run -p datapack-build -- assets
cargo run -p datapack-build -- wiki
cargo run -p datapack-build -- tree
cargo run -p datapack-build -- layouts
cargo run -p datapack-build -- pack
cargo run -p datapack-build -- check --pack dist/exile-gpui-data-<리그>-<내용ID>
cargo run -p datapack-build -- replay --pack dist/exile-gpui-data-<리그>-<내용ID>
```

`cargo run -p datapack-build -- diff <이전 팩 폴더> <새 팩 폴더>`는 파일 차이와 이름·젬 데이터의 추가·삭제·변경 ID 개수 및 예시를 출력합니다.

### PoE2 데이터 팩

PoE2는 `--patch` 지정이 필수입니다(`latest` 불가). 빌드 산출물은 `build/poe2/`, 설정은 `tools/datapack/build-poe2.toml`입니다.

```text
npm --prefix tools/extract run tables -- --game poe2 --patch 0.5.5.10
cargo run -p datapack-build -- --game poe2 --patch 0.5.5.10 tables
npm --prefix tools/extract run assets -- --game poe2 --patch 0.5.5.10
cargo run -p datapack-build -- --game poe2 --patch 0.5.5.10 assets
cargo run -p datapack-build -- --game poe2 layouts
cargo run -p datapack-build -- --game poe2 --patch 0.5.5.10 pack
cargo run -p datapack-build -- --game poe2 check --pack build/poe2/datapack-poe2
```

### 앱 릴리스 및 수동 플랫폼 시험

- **릴리스:** `crates/app/Cargo.toml` 버전과 같은 태그(`vX.Y.Z`)를 푸시하면 [release.yml](.github/workflows/release.yml)이 실행됩니다. 로컬 패키징은 `EXILE_BUILD_COMMIT=<커밋>`으로 `cargo build -p exile-app --release` 후 `pwsh -File tools/release/package.ps1 -Version <버전> -Commit <커밋>`을 실행합니다.
- **수동 `#[ignore]` 시험:**
  - WGC 캡처: `cargo test -p exile-platform --test capture wgc_ -- --include-ignored`
  - 클립보드(기존 내용 덮어씀): `$env:EXILE_CLIPBOARD_TEST_CLEAR = "1"; cargo test -p exile-platform --test clipboard -- --include-ignored`

## 데이터 출처 및 라이선스

- **PoE Wiki 상인 판매 자료 (`vendor/vendor_rewards.ko.json`):** [Path of Exile Wiki](https://www.poewiki.net/) Cargo 자료를 변환했으며 [CC BY-NC-SA 3.0](https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode)이 적용됩니다. 이 자료를 포함한 배포판은 **비상업용**이며 재배포 시 `vendor/LICENSE-vendor-data`의 출처·변환 고지와 동일조건변경허락 조건을 지켜야 합니다.
- **게임 추출 자료·패시브 트리:** 이름 사전, 아이콘(`icons/`), 글꼴(`fonts/`), 패시브 트리(`skilltree-export`)의 권리는 Grinding Gear Games(GGG)에 있으며 데이터 팩의 `NOTICE-GGG.txt`에 출처를 적습니다. (GGG·트리 자료 재배포 권리 확인은 공개 전 과제 [미검증].)
- **캠페인 가이드·그림 힌트·지역 배치 그림:** [Exile-UI](https://github.com/Lailloken/Exile-UI) 및 u/xebtria 자료(MIT)를 바탕으로 하며, `NOTICE-Exile-UI.txt`·`NOTICE-Exile-UI-hints.txt`·`NOTICE-Exile-UI-layouts.txt`·`NOTICE-exile-leveling.txt`를 팩 루트에 포함합니다.
- **제3자 크레이트 고지:** [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) (`cargo-about`, `about.toml`, `about.hbs`로 생성).

## 개발 참고

- **진실의 원천(SSoT):** 코드 구조·기능 구현은 `crates/`와 `Cargo.toml`·`Cargo.lock`을 직접 확인하세요.
- **에이전트·개발 규칙:** [AGENTS.md](AGENTS.md), [GPUI·Win32 불변 규칙](docs/gpui-guide.md)
- **남은 작업·점검:** [남은 소유자 게임 점검](docs/owner-checks-todo.md), [PoE2 2단계 대기 범위](docs/designs/2026-12-01-poe2.md)
