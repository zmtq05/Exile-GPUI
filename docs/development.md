# 개발 · 데이터 팩 · 릴리스 안내

[← README로 돌아가기](../README.md)

## 워크스페이스 구성

- `crates/core` — 게임 로그 파싱, 가이드·PoB·젬·정규식·설정·맵 트래커 등 순수 로직
- `crates/platform` — Win32 창·키보드/마우스 훅·WGC 캡처·클립보드 트랜잭션
- `crates/app` — GPUI 오버레이 UI, 트레이, CLI (`exile-gpui.exe`)
- `crates/datapack-build` — PoE1·PoE2 데이터 팩 생성·검증·비교 도구

## 소스에서 빌드 및 검사

Rust 툴체인 버전은 [rust-toolchain.toml](../rust-toolchain.toml)이 정합니다.

```powershell
cargo fmt --all --check
pwsh -NoProfile -File tools/check-docs.ps1
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p exile-app --release
```

### 로컬 실행 (빌드·시험과 병행)

`target/` 안의 실행 파일을 직접 켜 두면 Windows 파일 잠금 때문에 `cargo build`와 `cargo test --workspace`가 실패합니다. `tools/run.ps1`은 빌드한 뒤 `%LOCALAPPDATA%\Exile-GPUI\exile-gpui.exe`로 복사해 실행하므로, 앱을 켜 둔 상태에서도 빌드와 시험을 그대로 돌릴 수 있습니다. 실행 중 `target/`에 새 빌드가 생기면 앱이 알림을 띄우고 트레이 메뉴의 `새 빌드로 재시작`(또는 게임 내 메뉴의 `재시작`)으로 바로 교체 재시작할 수 있습니다.

```powershell
# debug 빌드 후 %LOCALAPPDATA%\Exile-GPUI 로 복사·실행
.\tools\run.ps1

# release 빌드 실행 / 빌드 없이 복사만 / 실행 없이 갱신만 / 바탕화면 바로가기 생성
.\tools\run.ps1 -Profile release
.\tools\run.ps1 -NoBuild
.\tools\run.ps1 -NoLaunch
.\tools\run.ps1 -NoBuild -NoLaunch -CreateShortcut
```

### 실제 게임 없이 더미 창으로 시험

실제 게임을 닫고 Exile-GPUI와 아래 더미 창 하나를 실행합니다. Windows 내장 C# 컴파일러로 `%LOCALAPPDATA%\Exile-GPUI\dummy-game` 아래에 게임별 실행 파일과 별도 로그를 만듭니다.

```powershell
.\tools\dummy-game.ps1                            # PoE1
.\tools\dummy-game.ps1 -Game poe2                 # PoE2
.\tools\dummy-game.ps1 -NoLaunch -CreateShortcut # 실행 없이 빌드하고 바탕화면 바로가기 생성
```

더미 창에서 F11로 전체 화면을 전환하고 상단 입력칸에서 검색 휠·채팅 매크로·Ctrl+V를 확인합니다. 앱이 창을 감지한 뒤 1막 진입·은신처·맵 진입·레벨 업 버튼을 누르면 합성 로그가 추가됩니다. 가이드 진행과 맵 기록이 저장될 수 있으므로 테스트용 슬롯을 권장합니다.

### CapsLock 화면 감지 시간 재기 (Windows)

앱이 실행 중이지 않은 상태에서 새 PowerShell 창을 열어 릴리스 빌드를 실행합니다.

```powershell
$env:RUST_LOG = 'info,exile_perf::omni=trace'
.\target\release\exile-gpui.exe
```

게임에 포커스를 두고 현재 해상도에 맞게 보정한 목록을 일반 CapsLock으로 감지합니다. 실패 캡처 저장은 끕니다. `%APPDATA%\Exile-GPUI\logs\exile-gpui.log`에서 `exile_perf::omni` 줄만 봅니다. 이 줄에는 화면, 좌표, 목록 이름, 클립보드 내용이 없습니다. 다른 캡처나 룬 디버그 키 조합은 줄을 남기지 않습니다. `EXILE_GPUI_HOME`을 지정했다면 그 아래의 `logs` 폴더를 봅니다.

| 필드 | 잰 구간 |
|---|---|
| `key_to_result_ms` | Windows 키 이벤트부터 캡처 작업자의 결과 준비까지. 작업자 대기열을 포함하며, 클립보드 작업 완료나 첫 화면 표시 시각은 아닙니다. |
| `capture_us` | 캡처 요청 한 번. 첫 장치·세션 준비와 아래 두 WGC 구간을 포함합니다. |
| `frame_select_us` | 세션 준비 후 프레임을 고르는 구간. 새 프레임 대기, 크기 검사와 전체 텍스처 복사 요청 등을 포함합니다. 순수 GPU 시간은 아닙니다. |
| `read_region_us` | 선택 영역을 CPU 이미지로 읽는 구간. 좌표 확인, 스테이징 텍스처 준비, GPU 대기와 행 복사를 포함합니다. |
| `search_us` | 실제로 실행한 템플릿 검색 시간의 합. 실패 이미지 저장이나 룬 이미지 자르기는 제외합니다. |

`na`는 측정값이 없다는 뜻입니다. `status=match`는 룬을 포함한 템플릿 일치, `status=no_match`는 불일치입니다. 두 상태는 따로 집계하며, `capture_us`와 `search_us`가 모두 있는 줄만 시간 비교에 씁니다. 오류·취소·결과 수신 종료는 따로 셉니다. 보정이 없어 작업이 생기지 않거나 실행 전에 큐가 닫히면 줄이 없습니다. 작업자 결과가 준비된 뒤 포커스를 잃어 창이 뜨지 않을 수도 있습니다.

첫 입력은 다시 실행한 뒤 따로 재고, 반복 입력은 같은 화면에서 한 번씩 눌러 비교합니다. 정지·움직이는 화면, 가까운·먼 보정 좌표를 나눠 각 조건의 표본 수와 중앙값·p95를 기록합니다. 실제 표시까지 보려면 키보드와 화면을 같은 고속 카메라로 촬영해 키를 누른 프레임부터 결과가 처음 보인 프레임까지 셉니다. 240fps라면 한 프레임은 약 4.2ms입니다. 원본 영상을 공유할 필요는 없습니다.

측정을 마치면 트레이에서 **종료**를 선택하고 앱이 완전히 꺼질 때까지 기다립니다. PowerShell을 닫아도 실행 중인 앱의 로그 설정은 바뀌지 않습니다. 트레이에서 **재시작**하면 기존 설정을 물려받습니다. `RUST_LOG`가 설정되지 않은 새 PowerShell에서 앱을 다시 실행합니다. 같은 PowerShell을 쓰려면 저장소 루트에서 다음을 실행합니다.

```powershell
Remove-Item Env:RUST_LOG -ErrorAction SilentlyContinue
.\target\release\exile-gpui.exe
```

### 로그 재생 데모

더미 창 두 번째 줄의 `재생 파일…`로 로그 시나리오를 열고 `다음 (F8)`으로 지역 하나씩, `자동 재생`으로 배속(1·4·16배속, 간격 0.3~3초)에 맞춰 로그를 덧붙입니다. 시나리오는 `KakaoClient.txt`와 같은 줄 형식이며 시각은 재생할 때 현재 시각으로 바뀝니다. 빈 줄과 `#` 줄은 건너뜁니다. 앱은 연결한 뒤 덧붙은 줄만 읽으므로 오버레이가 뜬 뒤 재생합니다. 시간 측정은 게임 창이 전경이고 마지막 입력 뒤 10초 안일 때만 하므로, 손을 떼고 자동 재생하면 맵·캠페인 시간이 멈춥니다.

`tools/demo.ps1`은 `%LOCALAPPDATA%\Exile-GPUI\demo-home`을 `EXILE_GPUI_HOME`으로 두고 더미 게임과 `run.ps1`이 배포한 앱을 함께 켭니다. 실제 슬롯·맵 기록은 바뀌지 않고, 데이터 팩은 실제 홈의 팩을 연결해 씁니다. 다른 Exile-GPUI가 켜져 있으면 직접 종료한 뒤 실행합니다.

```powershell
.\tools\run.ps1 -NoLaunch                                   # 앱 배포만
.\tools\demo.ps1 -Scenario tools\replay\poe1-maps.txt        # 맵 트래커 데모
.\tools\demo.ps1 -Game poe2 -Scenario tools\replay\poe2-maps.txt
.\tools\demo.ps1 -Reset                                     # 데모 홈의 게임 상태만 비우고 시작
```

`tools/replay`의 시나리오는 기능별로 나뉩니다. 파일 맨 위 `# 확인할 것:` 목록이 재생 뒤 보여야 하는 결과라서, 기능을 고친 뒤 손으로 회귀를 확인할 때 씁니다.

| 시나리오 | 기능 |
| --- | --- |
| `poe1-maps.txt`, `poe2-maps.txt` | 맵 트래커 기본 (두 판, 사망) |
| `poe1-map-mechanics.txt` | 맵 트래커 리그 메카닉 감지, 포탈 수, 부가 지역 사망, 포탈 알림 |
| `poe2-map-mechanics.txt` | PoE2 메카닉, 심연 부가 지역, 마을 경유 재진입, 지도별 통계 |
| `poe1-campaign.txt` | 캠페인 가이드 진행, 사망 뒤 마을 경유, 다른 캐릭터 레벨 업 알림 |
| `poe2-campaign-bonuses.txt` | PoE2 영구 보상 자동 체크 |

알람과 미궁 안내는 로그로 움직이지 않으므로 재생 시나리오가 없습니다.

가이드 데모 시나리오는 설치한 데이터 팩의 가이드 경로로 만듭니다. 변형은 `plain`, `town`(마을 왕복), `reentry`(재진입)입니다. 캐릭터명은 `TestExile`이고, 마을이 아닌 지역에 들어가면 그 지역 레벨까지 레벨 업 줄을 넣습니다.

```powershell
cargo run -p datapack-build -- replay-log --pack $env:APPDATA\Exile-GPUI\datapack $env:TEMP\act-walk.txt
cargo run -p datapack-build -- --game poe2 replay-log --pack $env:APPDATA\Exile-GPUI\datapack-poe2 --variant town $env:TEMP\act-walk-poe2.txt
```

직접 플레이한 로그를 재생하려면 `anonymize-log`로 이벤트 줄만 남기고 캐릭터명을 바꾼 파일을 씁니다. 그 파일은 저장소에 넣지 않습니다.

### UI 스크린샷

게임 없이 주요 창을 그려 `target/ui-shots/out/*.png`로 저장합니다. Windows 스크립트는 시작할 때 이름이 `exile-gpui`인 프로세스를 모두 강제 종료하므로, 쓰고 있는 앱은 먼저 트레이의 `종료`로 끄세요(강제 종료는 저장 단계를 건너뛸 수 있습니다). 이름을 넘기면 그 장면만 그립니다. CI의 [UI 스크린샷](../.github/workflows/ui-shots.yml)도 같은 갤러리를 씁니다.

```powershell
.\tools\ui-shots.ps1                 # Windows
.\tools\ui-shots.ps1 -Only alarm     # 장면 하나만
```

Linux에서는 `tools/ui-shots.sh [NAME...]`를 씁니다. Vulkan 드라이버(헤드리스 lavapipe 가능)가 필요하고 필요한 패키지는 워크플로 파일에 있습니다. 이 스크린샷 테스트(`exile-app`의 `ui_shots`)는 Linux에서도 돌지만, 그 밖의 앱 단위·통합 테스트는 Windows에서만 실행됩니다.

### 수동 플랫폼 시험 (`#[ignore]`)

```powershell
# WGC 캡처 시험
cargo test -p exile-platform --test capture wgc_ -- --include-ignored

# 클립보드 시험 (기존 클립보드 내용을 덮어씁니다)
$env:EXILE_CLIPBOARD_TEST_CLEAR = "1"
cargo test -p exile-platform --test clipboard -- --include-ignored

# 대화형 Windows 데스크톱의 저수준 훅 시작·종료
cargo test -p exile-platform --test hook_thread -- --ignored

# 네이티브 데스크톱과 저수준 훅으로 연결 해제·재연결 확인
cargo test -p exile-app --lib attachment_stop_closes_open_map_info_before_joining_hook_and_allows_reconnect -- --ignored
```

앱의 수동 시험은 열린 지도 정보 창을 훅 스레드 종료 전에 닫고 다시 연결할 수 있는지 확인합니다. [시험 코드](../crates/app/src/app/tests/settings_and_hooks.rs)

## 데이터 팩 빌드

### PoE1 데이터 팩

PowerShell에서 `.\tools\datapack\refresh-pack.ps1`을 실행하면 최신 패치로 데이터 팩을 생성·검사·설치합니다(`-Patch <번호>`, `-NoInstall`, `-SkipWiki`, `-AssetsFrom <이전패치>` 지원).

수동 실행 절차:

```powershell
cargo run -p datapack-build -- latest-patch   # GGG 패치 서버에 최신 번호를 묻는다
npm run --prefix tools/extract tables -- --patch <패치>
npm run --prefix tools/extract assets -- --patch <패치>
cargo run -p datapack-build -- tables
cargo run -p datapack-build -- assets
cargo run -p datapack-build -- wiki
cargo run -p datapack-build -- tree
cargo run -p datapack-build -- layouts
cargo run -p datapack-build -- hints
cargo run -p datapack-build -- pack
cargo run -p datapack-build -- check --pack dist/exile-gpui-data-<리그>-<내용ID>
cargo run -p datapack-build -- replay --pack dist/exile-gpui-data-<리그>-<내용ID>
```

두 팩 간의 파일 차이와 이름·젬 ID 변경 내역 비교:

```powershell
cargo run -p datapack-build -- diff <이전 팩 폴더> <새 팩 폴더>
```

### PoE2 데이터 팩

PoE2 패치 번호는 `tools/datapack/build-poe2.toml`의 `patch` 한 곳에서 정합니다. 추출 도구와 `datapack-build` 모두 이 값을 읽으므로 새 패치는 이 줄만 바꿉니다. 다른 패치를 시험할 때만 추출 명령에 `--patch <번호>`를 붙입니다. 산출물은 `build/poe2/`에 생성됩니다.

```powershell
npm --prefix tools/extract run tables -- --game poe2
cargo run -p datapack-build -- --game poe2 tables
npm --prefix tools/extract run assets -- --game poe2
cargo run -p datapack-build -- --game poe2 assets
cargo run -p datapack-build -- --game poe2 layouts
cargo run -p datapack-build -- --game poe2 hints
cargo run -p datapack-build -- --game poe2 pack
cargo run -p datapack-build -- --game poe2 check --pack build/poe2/datapack-poe2
```

## 데이터 팩 공개

검사를 마친 팩 ZIP의 자산 이름과 manifest 항목을 로컬에서 확인합니다.

```powershell
pwsh -File tools/release/publish-datapack.ps1 -Zip <팩 ZIP> -DryRun
```

소유자가 인증된 GitHub CLI 환경에서 같은 명령을 `-DryRun` 없이 실행합니다. 고정 태그 `datapack`에 ZIP과 `manifest.json`을 올리며, 다른 게임과 다른 팩 형식의 항목은 유지합니다. 앱 릴리스와 별개인 프리릴리스로 관리하고 오래된 ZIP 자산은 수동으로 정리합니다.

### 자동 갱신 워크플로

`.github/workflows/datapack.yml`이 GGG 패치 서버(`datapack-build latest-patch`)의 패치 번호를 공개 manifest와 비교해, 바뀐 게임의 팩을 만들고 `check`·`replay`로 검사합니다.

- 확인 주기: 매시 17분·47분에 깨어나며(정각·30분은 GitHub 예약이 몰려 빠지기 쉬움), 3시간 확인은 UTC 0·3·6…시 17분 예약이 맡습니다. 리그 첫 팩(앞 두 자리가 같은 패치의 가장 오래된 ZIP)이 올라온 지 14일 안이면 매번, 그 밖에는 그 3시간 확인 예약에서만 확인합니다. 오래된 ZIP을 정리하면 남은 가장 오래된 ZIP을 기준으로 삼습니다.
- 자동 배포: 공개 팩과 달라진 파일이 `game/` 아래와 `meta.json`뿐이면 바로 올립니다.
- 검토 경로 배포: 그 밖의 파일이 바뀌었거나, 상류 스키마 해시가 `tools/extract/schema/SOURCE.md`와 다르거나, 공개 팩이 없으면 `datapack-release` environment를 거쳐 올립니다. 실제 승인 대기는 environment에 승인 규칙(Required reviewers)이 있을 때만 생기며, 소유자 결정(2026-12-14)으로 지금은 없어 승인 없이 올라갑니다. 다시 승인을 받으려면 environment에 Required reviewers를 추가하세요. 스키마가 바뀌었다면 실행 요약의 새 해시로 `SOURCE.md`를 갱신하세요.
- 상인 자료: poewiki.net에 접속하지 못하면(러너 IP 403 등, `datapack-build wiki` 종료 코드 3) 공개 팩의 `vendor/` 상인 자료를 다시 씁니다. 이때는 공개 팩과 같은 리그(앞 두 자리) 패치일 때만 자동 배포하고, 새 리그면 첫 공개 팩처럼 검토 경로로 배포합니다(environment에 승인 규칙이 있을 때만 승인을 기다립니다). 받은 자료의 검증 실패는 빌드를 멈춥니다.
- 수동 실행: Actions에서 게임·`force`·`publish`를 골라 실행합니다. `publish`를 끄면 만들고 검사만 하며, 결과 ZIP과 비교 결과는 실행 산출물로 남습니다.

## 앱 릴리스 패키징

`crates/app/Cargo.toml`의 버전과 일치하는 태그(`vX.Y.Z`)를 푸시하면 [release.yml](../.github/workflows/release.yml) 워크플로가 실행됩니다.

첫 릴리스나 릴리스 절차를 바꾼 뒤에는 GitHub Actions 탭의 Release 워크플로에서 **Run workflow**로 예행연습을 먼저 돌립니다. 태그 없이 검사·빌드·패키징까지만 하고 공개 릴리스는 만들지 않으며, 만든 ZIP은 실행 결과의 아티팩트로 내려받습니다.

## CI 보호 규칙과 의존성 점검

`main`으로 머지하려면 [ci.yml](../.github/workflows/ci.yml)의 `ci-ok`가 통과해야 합니다. `ci-ok`는 라이선스·정책 검사를 하는 `changes`, `docs`, `formal`, 변경 경로에 따라 실행하는 `windows`·`ubuntu`·`extract`, `main` 푸시에서 실행하는 `windows-release`의 결과를 확인합니다. 문서만 바꾸면 Windows 빌드는 생략하고 문서 검사는 실행합니다. `skip-ci` 라벨은 참고용 [UI 스크린샷](../.github/workflows/ui-shots.yml)만 끕니다.

새 필수 작업을 추가하면 `ci-ok`의 `needs`와 결과 검사에 포함합니다. 앱의 경계 테스트는 Cargo가 해석한 직접 실행·빌드 의존성을 실제 패키지명으로 검사합니다. 플랫폼별 선언과 별칭도 포함하며 테스트 전용 의존성은 제외합니다.

`.agents/skills/` 아래의 모든 TLA+ 형식 검증 모델은 Linux의 `formal` 작업에서 검사합니다. 커버리지 목록(`.github/scripts/formal_coverage.py`)과 PR 드리프트 경고도 같은 작업에서 확인합니다. 로컬에서는 `bash tools/check-formal-models.sh`를 실행합니다(특정 스킬만 돌리려면 스킬 이름을 인수로 넘깁니다). 모델을 검사하는 작업이므로 Windows나 게임을 띄우지는 않습니다.

Windows의 기본 테스트는 별도로 시험 창이 올바른 프로세스에 속하고 닫힌 창은 버리는지 확인합니다. 입력 경로에는 전경을 잃었다가 돌아오는 경우의 키 이벤트를 재생합니다. 실제 게임과 화면의 픽셀 내용은 수동 플랫폼 시험과 [소유자 게임 점검](owner-checks-todo.md)으로 확인합니다.

PR을 검토할 때 CI 실행 요약의 **PR head**와 **PR base**가 현재 PR의 변경 커밋과 대상 커밋에 각각 맞는지 확인합니다. **Tested revision**은 CI가 검사한 임시 병합 커밋입니다. 요약 표에서 필수 작업이 실제로 성공했는지 보고, 실패한 단계는 **Job logs**에서 재현합니다. [자동 리뷰](../.github/workflows/claude-review.yml) 또는 별도 리뷰어의 결과도 같은 PR 커밋에서 확인합니다. 두 커밋 중 하나라도 달라지면 이전 결과를 그대로 쓰지 않습니다.

[deny.yml](../.github/workflows/deny.yml)은 매주 월요일과 의존성이 바뀐 PR에서 [deny.toml](../deny.toml) 기준으로 취약점·라이선스·출처를 검사합니다. Dependabot은 매주 Actions 업데이트 PR을 엽니다.

로컬 패키징 절차:

```powershell
$env:EXILE_BUILD_COMMIT = "<커밋SHA>"
cargo build -p exile-app --release
pwsh -File tools/release/package.ps1 -Version <버전> -Commit <커밋SHA>
```

## 상류와 다르게 둔 동작

기능은 상류인 [Lailloken/Exile-UI](https://github.com/Lailloken/Exile-UI)를 따른다. 상류 동작이 의도된 것이 아니거나 이 저장소의 원칙과 맞지 않을 때만 다르게 두고 여기에 적는다. 원칙은 포커스 비탈취, 한국어 클라이언트, 단순성이다. 상류와 대조할 때 이 목록에 있는 항목은 다시 논의하지 않는다.

- **맵 트래커·캠페인 타이머 시간 측정:** 게임 창이 전경이고 마지막 입력 뒤 10초 안일 때만 센다. 상류는 전경과 상관없이 센다. 소유자가 2026-12-10에 실제 플레이 시간만 재기로 정했다.
- **캠페인 타이머 일시정지:** 타이머는 직접 시작·정지·재개한다. 캐릭터가 연결된 슬롯으로 시작 지역에 들어가면 가이드와 타이머가 자동으로 멈춘다. 슬롯을 고른 뒤 타이머는 직접 재개한다. 트레이의 `로그 멈춤`을 켜면 시간 집계도 멈추고, 끄면 실행 중이던 타이머의 집계가 이어진다.
- **PoE2 탐험 하위 지역:** `ExpeditionSubArea_*`는 새 맵으로 집계하지 않는다. 진행 중인 맵이 있을 때만 곁가지 지역으로 분류한다.
- **알람 시간 입력:** 상류는 입력칸에 시간을 적지만, 이 앱의 알람 창은 포커스를 받지 않으므로 `+10분`·`+1분`·`+10초` 버튼으로 시간을 쌓는다.
- **맵 메모 입력:** 오버레이는 포커스를 받지 않으므로 메모 글은 설정 창의 `맵 메모` 입력란에서 적는다. 오버레이에는 입력란을 여는 버튼과 클립보드 첫 줄을 붙이는 버튼만 둔다.
- **지도 정보 위험도 키 · 프리셋:** 상류처럼 모드 줄 위에서 `1`~`4`로 무해, 참고, 주의, 치명을 매기고 우클릭으로 내장 기본값에 되돌린다. 상류는 전역 단일 목록에 저장하지만, 이 앱은 슬롯과 분리된 게임별 독립 프리셋(`map_mod_presets.json`, 기본 프리셋 포함 최대 9개)에 바로 저장한다(배신 보상 순위도 `betrayal_presets.json`으로 같은 독립 프리셋 구조를 쓴다). 상류의 `Space` 숨기기는 두지 않는다. "위험 모드만" 보기가 무해·참고 줄을 이미 접기 때문이다. 소유자가 2026-12-10 결정을 2026-12-17에 독립 프리셋 구조로 갱신했다.
- **PoE2 아이템 링크 메뉴:** 상류는 영어 클라이언트에서만 베이스·고유 위키와 Craft of Exile을 보이지만, 이 앱은 데이터 팩의 영어 이름으로 한국어 클라이언트에도 보인다(PoE1과 같다). 1.0에서 나뉜 방패 종류(`Tower Shields`·`Targes`·`Crest Shields`)는 PoE2DB 종류 페이지로 연결한다. 상류 목록에 없는 종류는 메뉴를 비우지 않고 PoE2DB 종류 페이지를 남긴다. 바알 절 앵커는 PoE2DB 한국어 페이지의 `#바알오브타락인챈트`를 쓴다.
- **경험치 패널 지역 레벨:** PoE1 71레벨 이상 지역은 보정한 레벨로 배율을 계산한다. 화면에는 원래 지역 레벨을 보인다. 상류는 보정한 소수 값을 보인다.

## 내부 개발 문서

- [AGENTS.md](../AGENTS.md) — 저장소 작업 원칙 및 에이전트 안내
- [docs/owner-checks-todo.md](owner-checks-todo.md) — 남은 필수 게임 점검 항목
- [docs/designs/2026-12-01-poe2.md](designs/2026-12-01-poe2.md) — PoE2 2단계 대기 범위 및 외부 제약
- [docs/designs/2026-12-16-item-info.md](designs/2026-12-16-item-info.md) — 아이템 정보의 남은 설계 결정

## GitHub App으로 리뷰 게시

리뷰 작성자는 `review-outbox` 브랜치의 `review-request.json`을 갱신한다. 기본 브랜치의 GitHub Actions만 이 요청을 읽고 게시한다. 두 브랜치의 수신 워크플로 파일은 같아야 한다. 게시 작업은 수신 브랜치나 PR 코드를 체크아웃하지 않는다.

### 활성화

1. 저장소 변수 `EXILE_REVIEW_PRODUCER_ID`에 요청을 푸시하는 GitHub 계정의 숫자 ID를 넣는다. 커밋 작성자가 아니라 Actions에 기록되는 실행 주체다.
2. `codex-review-publisher` 환경은 배포 브랜치를 `main`으로만 제한한다. 해당 환경에 `EXILE_REVIEW_APP_ID`, `EXILE_REVIEW_APP_INSTALLATION_ID`, `EXILE_REVIEW_APP_BOT_LOGIN`을 설정한다. 봇 로그인에는 `[bot]`을 포함한다. 관리자는 키를 이 환경의 `EXILE_REVIEW_APP_PRIVATE_KEY` 시크릿에만 등록한다. App 권한은 이 저장소의 Pull requests 읽기 및 쓰기만 사용한다.
3. `review-outbox` 브랜치에는 기본 브랜치의 `.github/workflows/codex-review-outbox.yml`을 그대로 복사한다. 수신 워크플로가 바뀌면 해당 브랜치의 사본도 갱신한다.
4. `EXILE_REVIEW_PUBLISH_ENABLED`를 설정하지 않은 상태에서 `validate` 요청을 확인한다. 게시 워크플로에 `validated`가 표시되고 App 작업은 실행되지 않아야 한다. 같은 상태에서 `verify-app` 요청을 한 번 보내 `app-verified`를 확인한다.
5. 실제 게시 점검을 승인받은 대상이나 이미 게시할 예정인 리뷰 하나를 고른다. 그 요청은 직접 게시하지 않는다. 저장소 변수 `EXILE_REVIEW_PUBLISH_ENABLED`를 `true`로 설정한 뒤 그 요청만 `publish`로 보낸다.
6. GitHub에서 App이 게시한 리뷰를 확인한 뒤 각 자동화를 새 경로로 전환한다. 한 요청을 두 경로로 보내지 않는다. 게시를 중단하려면 변수를 해제하고 이미 시작한 게시 작업은 취소한다.

### 요청 형식

`review-outbox`는 공개 브랜치다. `validate` 요청에도 공개할 수 없는 정보는 넣지 않는다. PR 번호와 SHA는 대상 PR의 현재 값으로 바꾼다.

```json
{
  "version": 1,
  "mode": "validate",
  "request_id": "00000000000000000000000000000001",
  "pr_number": 123,
  "head_sha": "0123456789abcdef0123456789abcdef01234567",
  "body": "리뷰 본문",
  "comments": [
    {"path": "crates/app/src/main.rs", "line": 17, "side": "RIGHT", "body": "인라인 의견"}
  ]
}
```

- `validate`는 요청과 대상 PR을 확인한다. App 토큰을 발급하거나 리뷰를 게시하지 않는다.
- `verify-app`은 읽기 권한만 있는 App 토큰으로 봇 로그인, 설치 ID, 저장소 범위를 확인한다. 리뷰를 게시하지 않는다.
- `publish`와 게시 허용 변수가 모두 설정된 경우에만 쓰기 권한을 요청하고 `COMMENT` 리뷰를 게시한다.
- 전체 요청은 64 KiB 이하로 작성한다. 본문은 16 KiB 이하로 작성한다. 인라인 의견은 오른쪽 줄 번호를 사용한다. 의견당 4 KiB 이하, 최대 20개다. 없으면 빈 배열을 보낸다. HTML 주석과 별도 필드를 넣지 않는다.
- `request_id`는 시도마다 다른 소문자 16진수 32자리로 지정한다. 같은 내용을 재시도해도 파일이 바뀌어야 수신 작업이 다시 실행된다. 게시 중복은 시도 ID가 아니라 PR과 HEAD로 판단한다.

### 게시 결과 확인

게시 워크플로 실행 이름에 수신 실행 ID와 outbox 커밋 SHA가 표시된다. 로그에서 요청 ID, PR 번호, PR HEAD, 게시된 리뷰 ID를 확인한다. `duplicate`는 현재 HEAD에 같은 완료 표식이 붙은 기존 Dot 또는 App 리뷰가 있다는 뜻이다. GitHub에서 봇 작성자와 현재 HEAD의 완료 표식을 확인한 뒤 게시 완료로 처리한다.

30분이 지난 수신 실행은 처리하지 않는다. 대상 PR은 `main`에 대한 열린 일반 PR이어야 한다. 게시 직전에도 PR 상태와 HEAD를 다시 확인한다. GitHub API는 지정된 커밋에 리뷰를 고정하지만, HEAD 확인과 게시 사이에 새 커밋이 올라오는 것까지 막지는 못한다.
