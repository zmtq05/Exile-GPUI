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

### 6막 릴리의 판매 젬 검사

`cargo test -p exile-core`는 저장소의 [미니 팩](../crates/core/tests/fixtures/datapack-mini)으로 6막 퀘스트 `a6q4`를 검사합니다. 위치가 도서관을 건너뛰는 리그 시작 경로에서 [젬 7개](../crates/core/tests/fixtures/acquire/a6q4-witch.json)가 퀘스트 단계에 정해진 순서로 표시돼야 합니다. Cargo 의존성이 준비돼 있으면 `cargo test --offline -p exile-core`로 외부 팩 없이 실행할 수 있습니다.

Ubuntu CI는 미니 팩에 더해 공식 PoE1 팩에 있는 릴리의 전체 판매 목록도 검사합니다. 같은 검사를 로컬에서 실행하려면 저장소 루트에서 Python 3.11 이상과 curl을 사용합니다.

```sh
python3 tools/datapack/check_core.py
```

[검사 도구](../tools/datapack/check_core.py)는 공개한 PoE1 팩 `3.30.0.9.2`를 임시 폴더에 받고 크기와 SHA-256을 확인한 뒤 압축을 풉니다. 6막 테스트만 실행하려면 `--pack-only`를 붙입니다. Windows의 `tools/verify-pr.ps1`도 워크스페이스 테스트를 마친 뒤 이 명령으로 공식 팩을 검사합니다.

승인 팩이 이미 있다면 `EXILE_APPROVED_PACK_DIR`에 `meta.json`이 있는 폴더를 지정합니다. 이때는 ZIP을 받지 않고 지정한 폴더를 그대로 사용합니다. 팩을 받거나 검사하지 못하면 명령이 실패합니다.

배포 자산을 정리할 때는 CI에서 쓰는 ZIP을 남겨 둡니다. 검사할 버전을 바꿀 때는 `datapack` 릴리스의 `manifest.json`에서 PoE1 항목을 찾아 검사 도구의 파일명, 크기와 SHA-256을 함께 바꿉니다.

### 커밋 전 개인정보 검사

Python 3.8 이상이 필요합니다. 새 작업 트리에서 아래 명령으로 훅을 켭니다. 기존 `core.hooksPath` 설정이 있다면 먼저 확인하세요.

```powershell
git config --worktree core.hooksPath .githooks
git hook run pre-commit
```

커밋할 때 [검사 스크립트](../.github/scripts/check_privacy.py)가 스테이징한 파일명과 추가한 줄을 검사합니다. CI는 PR과 main 푸시에 포함된 각 커밋을 검사하므로 중간 커밋에만 남은 내용도 차단합니다.

- `KakaoClient*.txt`와 `Client.txt`는 커밋에서 제외하세요.
- 게임 로그 예제는 더미 게임처럼 `Client 1`과 가상 이름으로 새로 만드세요. 다른 숫자가 들어간 `[INFO Client …]` 등의 헤더와 16자 이상의 세션 ID로 보이는 `POESESSID` 값을 검사합니다.
- 헤더 없는 이름·계정·채팅과 이미지 내용은 탐지하지 못합니다. 커밋 전에 직접 확인하세요.

### 로컬 실행 (빌드·시험과 병행)

Windows에서 `target/`의 실행 파일을 직접 켜 두면 빌드와 시험이 파일 잠금 때문에 실패할 수 있습니다. `tools/run.ps1`은 빌드한 앱을 `%LOCALAPPDATA%\Exile-GPUI\exile-gpui.exe`에 설치하고 실행합니다.

개발 중에는 앱을 켜 둔 채 `tools/run.ps1`을 다시 실행합니다. 설치가 끝나면 트레이나 게임 내 메뉴에서 `재시작`을 선택합니다. 실행 중인 앱은 재시작할 때까지 기존 버전으로 동작합니다. `cargo build`로 만든 빌드를 설치하려면 `tools/run.ps1 -NoBuild`를 실행합니다.

```powershell
# debug 빌드 후 %LOCALAPPDATA%\Exile-GPUI 로 복사·실행
.\tools\run.ps1

# release 빌드 실행 / 빌드 없이 설치·실행 / 실행 없이 갱신만 / 바탕화면 바로가기 생성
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

더미 창에서 F11로 전체 화면을 전환하고 상단 입력칸에서 검색 휠·채팅 명령·Ctrl+V를 확인합니다. 앱이 창을 감지한 뒤 1막 진입·은신처·맵 진입·레벨 업 버튼을 누르면 합성 로그가 추가됩니다. 가이드 진행과 맵 기록이 저장될 수 있으므로 테스트용 슬롯을 권장합니다.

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

알람은 로그에 반응하지 않아 재생 시나리오가 없습니다.

PoE1 미궁은 지역 생성·입장 로그로 방 이동을 추적하지만 기본 재생 시나리오는 없습니다. 액트 가이드와 `미궁 배치 오버레이`를 켜고 미궁에서 `Tab`(기본값)을 길게 누르세요. 현재 방을 보려면 [POELAB 배치 그림과 나침반 JSON](usage.md#미궁-배치poe1)이 필요합니다. 나침반에는 난이도가 있어야 하며, 날짜가 있으면 UTC 기준 오늘이어야 합니다.

가이드 데모 시나리오는 설치한 데이터 팩의 가이드 경로로 만듭니다. 변형은 `plain`, `town`(마을 왕복), `reentry`(재진입)입니다. 캐릭터명은 `TestExile`이고, 마을이 아닌 지역에 들어가면 그 지역 레벨까지 레벨 업 줄을 넣습니다.

```powershell
cargo run -p datapack-build -- replay-log --pack $env:APPDATA\Exile-GPUI\datapack $env:TEMP\act-walk.txt
cargo run -p datapack-build -- --game poe2 replay-log --pack $env:APPDATA\Exile-GPUI\datapack-poe2 --variant town $env:TEMP\act-walk-poe2.txt
```

직접 플레이한 로그를 재생하려면 `anonymize-log`로 이벤트 줄만 남기고 캐릭터명을 바꾼 파일을 씁니다. 그 파일은 저장소에 넣지 않습니다.

맵 이름이 늦게 도착했거나 시드가 없는 판이 다시 열렸는지 조사하려면 원본에 [`analyze-map-log`](../tools/formal-traces/log-campaign-map/LOCAL.md)를 실행하세요. `anonymize-log`에서 빠지는 진입과 로그인까지 순서대로 읽고, 지역·레벨·이름·시드를 실행별 번호로 바꿉니다. [익명 JSON으로 후보 구간을 TLC에서 재생](../tools/formal-traces/log-campaign-map/REPLAY.md)하면 같은 순서에서 알림의 발신 세대나 수동 종료 시점을 바꿔 결과를 비교할 수 있습니다.

### UI 위치 변화 검사

Windows에서 `cargo test -p exile-app --lib --test ui layout_shift_`로 실행합니다. [Windows CI](../.github/workflows/ci.yml)의 `cargo test --workspace`에도 포함됩니다.

- 같은 창 크기와 배율에서 입력·클릭·상태 갱신 전후의 `debug_bounds`를 비교합니다. 바뀌어야 하는 본문 대신 그대로 있어야 하는 탭, 입력칸, 이웃 버튼을 검사합니다.
- [맵 기록 검사](../crates/app/tests/ui/map_tracker.rs)는 필터를 켰다 끄면서 같은 좌표를 다시 클릭합니다. 창이 내용에 맞춰 줄어드는 경우 [화면 배치 검사](../crates/app/src/ui/map_tracker/tests.rs)에서 창의 원점도 비교합니다.
- 실제 글꼴의 영향은 `map-tracker-50` 장면에서도 확인합니다. 필터 전환으로 탭이나 바닥줄이 움직이면 아래 스크린샷 검사가 실패합니다.

### UI 스크린샷

게임 없이 주요 창을 그려 `target/ui-shots/out/*.png`로 저장합니다. 이름을 넘기면 그 장면만 그립니다. CI의 [UI 스크린샷](../.github/workflows/ui-shots.yml)도 같은 갤러리를 씁니다.

Windows 스크립트는 시작할 때 이 작업 트리의 `target/` 아래에서 실행 중인 `exile-gpui.exe`만 강제 종료합니다. 저장하지 않은 작업을 잃을 수 있으니 해당 앱은 먼저 트레이의 `종료`로 닫으세요. 설치본은 켜 둬도 됩니다.

```powershell
.\tools\ui-shots.ps1                 # Windows
.\tools\ui-shots.ps1 -Only alarm     # 장면 하나만
```

Linux에서는 `tools/ui-shots.sh [NAME...]`를 씁니다. Vulkan 드라이버(헤드리스 lavapipe 가능)가 필요하고 필요한 패키지는 워크플로 파일에 있습니다.

### 리눅스에서 Windows 테스트

[tools/wine-tests.py](../tools/wine-tests.py)는 `x86_64-pc-windows-gnu`로 빌드한 테스트를 Wine 12에서 실행합니다. Ubuntu 24.04에서 루트 권한, 디스크 약 20GB, 메모리 8GB가 필요합니다. 클라우드 세션에서는 `setup`을 한 번 실행하고, 고친 뒤 나머지를 실행합니다.

```sh
tools/wine-tests.py setup                 # 설치. 도구를 고치면 다시 실행
tools/wine-tests.py rust                  # cargo test --workspace와 같은 테스트
tools/wine-tests.py rust hook::tests::    # 이름에 이 글자가 든 테스트만
tools/wine-tests.py manual                # CI에서 돌지 않는 #[ignore] 시험
tools/wine-tests.py scripts               # Windows용 PowerShell 검사와 점검 창
tools/wine-tests.py all                   # Windows 대상 clippy와 위 전부
```

- [gaps.toml](../tools/wine/gaps.toml)에 Windows가 필요한 테스트와 이유가 있습니다. 목록에 없는 실패는 오류입니다. 목록의 테스트가 통과하거나 없어지면 지우라고 알립니다.
- WinRT OCR, WGC 화면 읽기, GPUI의 실제 창과 글꼴은 Wine에서 확인할 수 없습니다. 화면은 `tools/ui-shots.sh`로 봅니다.
- 통과해도 Windows에서 똑같이 동작한다는 증거는 아닙니다. 마지막 확인은 Windows CI가 맡습니다.
- 작업 트리의 복사본에서 실행하므로 테스트가 저장소 파일을 바꾸지 않습니다. 설치 파일은 `/var/cache/exile-wine`에 있고 `EXILE_WINE_HOME`으로 옮길 수 있습니다.

### 실게임 점검 창

게임을 켜고 저장소 루트에서 PowerShell 7로 [점검 창](../tools/owner-checks.ps1)을 엽니다.

```powershell
pwsh -NoProfile -STA -File tools/owner-checks.ps1
```

- 미검증이나 나중에 항목이 한 탭에만 남으면 그 탭부터 열립니다. 여러 탭에 남았을 때는 실행 중인 카카오 게임 창이 하나면 해당 게임을, 아니면 **앱**을 엽니다. 단축키를 바꿨다면 지정한 키를 쓰세요.
- **통과**나 **나중에**를 누르면 저장하고 다음 항목을 표시합니다. **실패**는 증상만 적고 Enter로 저장하거나 ESC로 취소하세요. 이미 판정한 항목은 위 목록에서 골라 **결과 수정**을 누르세요.
- 같은 명령으로 다시 열면 남은 항목부터 이어갑니다. **나중에**로 미룬 항목은 미검증으로 남습니다. 한 항목의 일부 단계만 통과하면 **일부**, 한 단계라도 실패하면 **실패**입니다.
- **보고서**로 `target/owner-checks/owner-checks-todo.md`를 엽니다. 원본 [점검표](owner-checks-todo.md)는 바뀌지 않습니다. 다른 빌드를 점검하려면 `-OutputDir target/owner-checks-02`처럼 새 폴더를 지정하세요. 처음 열 때 `-AppCommit`에 앱의 커밋 해시를 지정할 수 있습니다.
- 이전 58단계 또는 22단계 기록을 처음 열 때 원본을 같은 폴더의 `session.legacy.*.json`에 보관합니다. 게임·항목·조작·통과 기준이 같은 단계만 결과와 시각을 이어받습니다. 보고서에 [PoE1 안전 기록](usage.md#설정-위치-및-개인정보-주의)의 전경 전환 횟수와 창별 증가량을 자동으로 표시합니다. 비교할 자료가 부족하면 미검증으로 표시하며 수동 판정에는 합산하지 않습니다.

### 수동 점검에서 분리한 테스트

게임을 종료하거나 연결을 끊을 필요가 없습니다. 데이터 팩 서버에 연결할 수 없는 경우는 로컬 주소로 재현합니다. 테스트는 임시 폴더에서 기존 팩 유지, 재시도와 취소, 갱신 적용, 실행 파일 교체와 재시작 조건을 확인합니다. 배포판에서 재시작 뒤 성공 알림이 실제로 보이는지는 별도 배포 검증 대상입니다.

```powershell
cargo test -p exile-app --lib --test logic -- pack_startup:: datapack_update:: app_update:: restart:: lifecycle::update_tests:: pump_reports_everything_ready
cargo test -p exile-platform --lib --test unit -- hook:: hook_dispatch::
cargo test -p exile-app --lib -- poe1_guide_ shown_windows_restart_after_each_toggle_without_shutdown
cargo test -p exile-platform --lib -- log_reader::tests::startup_ watchdog_recovers_missed_game_return first_inventory_key_passes
cargo test -p exile-core --lib --test core -- map_events:: input::scene:: map_event_lines korean_infamous_mercenary
cargo test -p exile-app --lib -- menus_and_overlays:: stash_ninja:: map_info:: map_event
cargo test -p exile-app --test paste
```

- PoE1 재접속 테스트는 모의 로그로 로그인과 마을 진입을 재현합니다. Windows 테스트 창에서 가이드 표시 시점, 직접 끈 상태의 유지, 포커스 변화를 확인합니다. 전경 복귀를 감지하기 전후에 소지품 키(`I`)를 누르면 앱이 첫 누름·반복·뗌을 모두 통과시키는지도 검사합니다. 실제 게임 안에서 소지품이 열리는지는 판정하지 않습니다.
- 전경 전환 중 키·마우스 버튼을 놓치거나 계속 누른 경우는 훅 테스트에서 입력 순서를 재현합니다. 실제 UAC 보안 화면 전환은 이 테스트로 확인할 수 없습니다.
- 오버레이마다 반복하던 클릭과 숫자 키 확인은 입력 처리 테스트와 게임 안 대표 동작으로 나눴습니다. PoE1에서 가이드 본문, 젬 획득 창, 맵 정보로 확인하며 보관함 시세와 치트시트가 겹치는 경우는 PoE2에 남겼습니다.
- 클립보드 복원은 붙여넣기 테스트와 아래 Windows 플랫폼 시험에서 다룹니다. 일반·비공개 텍스트, 파일, HTML, 이미지, 지연 렌더링 플랫폼 시험은 2026-12-09에 통과했습니다.
- 맵 이벤트는 로그 예시와 알림 조건을 코드로 검사합니다. 실제 전투 중의 가독성과 새 대사 수집은 수동 출시 점검에서 제외했습니다.

### 수동 플랫폼 시험 (`#[ignore]`)

```powershell
# WGC 캡처 시험
cargo test -p exile-platform --test capture wgc_ -- --include-ignored

# 클립보드 시험 (기존 클립보드 내용을 덮어씁니다)
$env:EXILE_CLIPBOARD_TEST_CLEAR = "1"
cargo test -p exile-platform --test clipboard -- --include-ignored

# 대화형 Windows 데스크톱의 저수준 훅 시작·종료
cargo test -p exile-platform --test hook_thread -- --ignored

# 가짜 게임 창에 키와 클릭 보내기 (기존 클립보드 내용을 덮어씁니다)
cargo test -p exile-platform --test game_input -- --ignored

# 네이티브 데스크톱과 저수준 훅으로 연결 해제·재연결 확인
cargo test -p exile-app --lib attachment_stop_closes_open_map_info_before_joining_hook_and_allows_reconnect -- --ignored
```

`game_input`은 받은 키와 클릭을 기록하는 창을 게임 대신 띄우고 실제 훅과 오버레이 창 설정으로 [실게임 점검표](owner-checks-todo.md)의 입력 조건을 재현합니다. 게임이 받은 키로 무엇을 하는지, 화면 위 아이템을 어떤 글로 복사하는지는 여전히 게임에서 확인해야 합니다.

앱의 수동 시험은 열린 맵 정보 창을 훅 스레드 종료 전에 닫고 다시 연결할 수 있는지 확인합니다. [시험 코드](../crates/app/src/app/tests/settings_and_hooks.rs)

## 데이터 팩 빌드

### PoE1 데이터 팩

PowerShell에서 `.\tools\datapack\refresh-pack.ps1`을 실행하면 최신 패치로 데이터 팩을 생성·검사·설치합니다(`-Patch <번호>`, `-NoInstall`, `-SkipWiki`, `-AssetsFrom <이전패치>` 지원).

수동으로 실행할 때는 같은 PowerShell 창에서 아래 명령을 순서대로 실행합니다. 예시의 `<…>`는 꺾쇠괄호까지 실제 값으로 바꾸고 따옴표는 남겨 둡니다.

```powershell
$patch = cargo run --quiet -p datapack-build -- latest-patch
if ($LASTEXITCODE -ne 0) { throw "PoE1 최신 패치 번호를 받지 못했습니다 (종료 코드: $LASTEXITCODE)" }
npm run --prefix tools/extract tables -- --patch $patch
npm run --prefix tools/extract assets -- --patch $patch
cargo run -p datapack-build -- --patch $patch tables
cargo run -p datapack-build -- --patch $patch assets
cargo run -p datapack-build -- --patch $patch wiki
cargo run -p datapack-build -- --patch $patch tree
cargo run -p datapack-build -- layouts
cargo run -p datapack-build -- hints
cargo run -p datapack-build -- --patch $patch pack
cargo run -p datapack-build -- check --pack 'dist/exile-gpui-data-<리그>-<내용ID>'
cargo run -p datapack-build -- replay --pack 'dist/exile-gpui-data-<리그>-<내용ID>'
```

두 팩 간의 파일 차이와 이름·젬 ID 변경 내역 비교:

```powershell
cargo run -p datapack-build -- diff '<이전 팩 폴더>' '<새 팩 폴더>'
```

### PoE2 데이터 팩

PoE1처럼 처음 확인한 패치 번호를 끝까지 `--patch`로 넘깁니다. `datapack-build`에서 빼면 실행할 때마다 최신 패치를 다시 물어, 도중에 새 패치가 나오면 앞서 추출한 자료를 찾지 못합니다. 산출물은 `build/poe2/`에 생성됩니다.

```powershell
$patch = cargo run --quiet -p datapack-build -- --game poe2 latest-patch
if ($LASTEXITCODE -ne 0) { throw "PoE2 최신 패치 번호를 받지 못했습니다 (종료 코드: $LASTEXITCODE)" }
npm --prefix tools/extract run tables -- --game poe2 --patch $patch
cargo run -p datapack-build -- --game poe2 --patch $patch tables
npm --prefix tools/extract run assets -- --game poe2 --patch $patch
cargo run -p datapack-build -- --game poe2 --patch $patch assets
cargo run -p datapack-build -- --game poe2 layouts
cargo run -p datapack-build -- --game poe2 hints
cargo run -p datapack-build -- --game poe2 --patch $patch pack
cargo run -p datapack-build -- --game poe2 check --pack build/poe2/datapack-poe2
```

탐험 시세는 팩의 룬형태 조합(`game/runeshapes.json`)과 룬 그림(`icons/rune_*.png`)으로 보상을 알아보고, 룬만으로 정할 수 없는 줄은 글자로 읽습니다. 게임에 새 룬이 생기면 `check`가 그림이 없다고 알리므로 `tools/extract/src/icons.ts`에 추가합니다. 그 전에는 그 룬이 든 줄을 글자로 읽습니다.

인식률은 `cargo run --release -p exile-platform --example ocr_eval -- '<PoE2 팩 폴더>'`로 잽니다. 보상 목록 화면을 글꼴·화면 높이별로 그려 앱과 같은 코드로 읽고 오류율을 적습니다. 인식 코드를 고치면 앞뒤로 재서 견줍니다. `--runes`는 조합표에 있는 보상의 룬 그림도 그리고, 빼면 글자만으로 읽습니다. `--held-out`은 고칠 때 보지 않는 글꼴, `--scene hover`와 `--scene controller`는 커서를 올린 줄과 컨트롤러 화면, `--errors`는 틀린 줄을 보여 줍니다. 그린 화면이라 실제 게임과는 다를 수 있습니다. 룬 그림은 읽을 때 쓰는 팩의 그림을 그대로 그리므로, 그림 자체가 틀린 것은 드러나지 않습니다.

PoE2 `check`는 `tools/datapack/rune-rewards-poe2.txt`의 룬형태 조합 보상을 앱이 모두 알아보는지도 확인합니다. 이름이 빠진 보상이 있으면 그 이름을 적고 실패합니다. 게임이 보상을 더하거나 이름을 바꾸면 이 목록을 고칩니다.

## 데이터 팩 공개

`<팩 ZIP>`을 검사한 ZIP 파일의 경로로 바꿉니다. 다음 명령으로 자산 이름과 manifest 항목을 로컬에서 확인합니다.

```powershell
pwsh -File tools/release/publish-datapack.ps1 -Zip '<팩 ZIP>' -DryRun
```

소유자가 인증된 GitHub CLI 환경에서 같은 명령을 `-DryRun` 없이 실행합니다. 고정 태그 `datapack`에 ZIP과 `manifest.json`을 올리며, 다른 게임과 다른 팩 형식의 항목은 유지합니다. 앱 릴리스와 별개인 프리릴리스로 관리하고 오래된 ZIP 자산은 수동으로 정리합니다.

### 자동 갱신 워크플로

`.github/workflows/datapack.yml`이 GGG 패치 서버(`datapack-build latest-patch`)의 패치 번호를 공개 manifest와 비교해, 바뀐 게임의 팩을 만들고 `check`·`replay`로 검사합니다.

- 확인 주기: 매시 17분·47분에 깨어나며(정각·30분은 GitHub 예약이 몰려 빠지기 쉬움), 3시간 확인은 UTC 0·3·6…시 17분 예약이 맡습니다. 리그 첫 팩(PoE1은 앞 두 수, PoE2는 앞 세 수가 같은 패치 중 가장 오래된 ZIP)이 올라온 지 14일 안이면 매번, 그 밖에는 그 3시간 확인 예약에서만 확인합니다. 오래된 ZIP을 정리하면 남은 가장 오래된 ZIP을 기준으로 삼습니다.
- 자동 배포: 스키마 해시가 일치하고 공개 팩과 달라진 파일이 `game/` 아래와 `meta.json`뿐이면 바로 올립니다.
- 스키마가 바뀌면 배포를 보류합니다. 상류 스키마 해시가 `tools/extract/schema/source.json`과 다르면 `publish`를 켜도 릴리스와 태그를 변경하지 않습니다. 검사를 통과한 ZIP과 비교 결과는 실행 산출물로 남습니다. 변경 내용을 검토하고 `source.json`에 실행 요약의 새 해시를 반영한 뒤 다시 실행하세요.
- 스키마 해시가 일치해도 다른 파일이 바뀌었거나 공개 팩이 없으면 `datapack-release` 환경을 거칩니다. 현재 이 환경에는 필수 검토자가 없어 승인 없이 배포됩니다.
- 상인 자료: poewiki.net에 접속하지 못하면(러너 IP 403 등, `datapack-build wiki` 종료 코드 3) 공개 팩의 `vendor/` 상인 자료를 다시 씁니다. 이때는 공개 팩과 같은 리그(PoE1은 앞 두 수) 패치일 때만 자동 배포하고, 새 리그면 첫 공개 팩처럼 검토 경로로 배포합니다(environment에 승인 규칙이 있을 때만 승인을 기다립니다). 받은 자료의 검증 실패는 빌드를 멈춥니다.
- 그림: 이미지 가이드는 `files.sha256`과 해시가 맞으면 공개 팩의 것을 쓰고, 없거나 바뀐 것만 Exile-UI에서 받습니다. 지역 배치 그림은 상류가 바뀔 수 있어 먼저 받아 보고, 접속하지 못하면(HTTP 오류 상태 포함) 경고를 띄우고 공개 팩의 것을 다시 씁니다. 로컬에서도 `layouts`와 `hints`에 `--published <공개 팩을 푼 폴더>`를 붙이면 똑같이 동작합니다.
- 수동 실행: Actions에서 게임·`force`·`publish`를 골라 실행합니다. `publish`를 끄면 만들고 검사만 하며, 결과 ZIP과 비교 결과는 실행 산출물로 남습니다.

## 앱 릴리스 패키징

`crates/app/Cargo.toml`의 버전과 일치하는 태그(`vX.Y.Z`)를 푸시하면 [release.yml](../.github/workflows/release.yml) 워크플로가 실행됩니다.

첫 릴리스나 릴리스 절차를 바꾼 뒤에는 GitHub Actions 탭의 Release 워크플로에서 **Run workflow**로 예행연습을 먼저 돌립니다. 태그 없이 검사·빌드·패키징까지만 하고 공개 릴리스는 만들지 않으며, 만든 ZIP은 실행 결과의 아티팩트로 내려받습니다.

릴리스에는 `app-manifest.json`이 함께 올라갑니다. 버전, ZIP 이름, 크기, SHA-256이 들어 있으며 앱의 자동 업데이트가 `releases/latest`에서 읽습니다. `v1.0.0-rc.1`처럼 `-`가 든 태그는 프리릴리스라 자동 업데이트 대상이 아닙니다.

## CI 보호 규칙과 의존성 점검

`main`으로 머지하려면 [ci.yml](../.github/workflows/ci.yml)의 `ci-ok`가 통과해야 합니다. 모든 PR에서 `changes`가 개인정보를 검사하고 [변경 경로](../.github/scripts/ci_policy.py)에 따라 필요한 검사를 합칩니다. `ci-ok`는 선택한 작업이 성공하고 나머지는 건너뛰었는지 확인합니다.

- 문서만 바꾸면 문서 검사만 추가합니다. 파일을 삭제하거나 옮기면 링크도 검사합니다. 데모 초기화, 라이선스 목록, CI 스크립트, 시세 미러, 데이터 팩 배포 테스트는 관련 입력이 바뀔 때 실행합니다.
- 앱·플랫폼은 Windows에서, 코어와 데이터 팩 Rust 코드는 Windows와 Ubuntu에서 검사합니다. 추출 도구는 `extract`에서 검사합니다. `skip-ci` 라벨은 참고용 [UI 스크린샷](../.github/workflows/ui-shots.yml)만 끕니다.
- `ci.yml`을 바꾸거나 변경 범위를 구하지 못하면 PR 검사 전체를 선택합니다. `main` 푸시에서는 전체 검사와 `windows-release`를 실행합니다.

새 필수 작업을 추가하면 `ci-ok`의 `needs`와 결과 검사에 포함합니다. 앱의 경계 테스트는 Cargo가 해석한 직접 실행·빌드 의존성을 실제 패키지명으로 검사합니다. 플랫폼별 선언과 별칭도 포함하며 테스트 전용 의존성은 제외합니다.

`formal`은 변경한 Rust 파일을 다루는 [TLA+ 모델](../.github/scripts/formal_coverage.toml)과 명세·설정이 바뀐 모델을 검사합니다. 모델 목록과 소스 변경 경고도 확인합니다. 목록이나 실행 스크립트를 바꾸면 전체 모델을 검사합니다. 로컬에서는 `bash tools/check-formal-models.sh`를 실행합니다. 특정 모델만 검사하려면 스킬 이름을 인수로 넘깁니다.

`ubuntu`는 [Rust 실행 트레이스와 모델을 대조](../tools/formal-traces/README.md)하고 합성 로그로 익명화와 재생을 검사합니다. 코어 경로가 있는 모델의 명세나 설정만 바꿔도 이 작업을 실행합니다. 로컬에서는 Java 21과 Python 3.11 이상으로 `bash tools/formal-traces/run.sh --check`를 실행합니다. Windows의 `tools/verify-pr.ps1`에서도 같은 검사를 실행하며 `-Fast`, `-SkipRust`, `-SkipFormal` 중 하나를 지정하면 생략합니다.

Windows의 기본 테스트는 별도로 시험 창이 올바른 프로세스에 속하고 닫힌 창은 버리는지 확인합니다. 입력 경로에는 전경을 잃었다가 돌아오는 경우의 키 이벤트를 재생합니다. 실제 게임과 화면의 픽셀 내용은 수동 플랫폼 시험과 [소유자 게임 점검](owner-checks-todo.md)으로 확인합니다.

PR을 검토할 때 CI 실행 요약의 **PR head**와 **PR base**가 현재 PR의 변경 커밋과 대상 커밋에 각각 맞는지 확인합니다. **Tested revision**은 CI가 검사한 임시 병합 커밋입니다. 요약 표에서 필수 작업이 실제로 성공했는지 보고, 실패한 단계는 **Job logs**에서 재현합니다. 리뷰 결과도 같은 PR 커밋에서 확인합니다. 두 커밋 중 하나라도 달라지면 이전 결과를 그대로 쓰지 않습니다.

[deny.yml](../.github/workflows/deny.yml)은 매주 월요일과 의존성이 바뀐 PR에서 [deny.toml](../deny.toml) 기준으로 취약점·라이선스·출처를 검사합니다. Dependabot은 매주 Actions 업데이트 PR을 엽니다.

로컬에서 [릴리스 워크플로](../.github/workflows/release.yml)와 같은 의존성 고지를 넣으려면 `cargo-about`을 설치한 뒤 다음 명령을 실행합니다.

```powershell
$env:EXILE_BUILD_COMMIT = "<커밋SHA>"
cargo build -p exile-app --release
if ($LASTEXITCODE) { throw '앱 빌드에 실패했습니다.' }
cargo about generate --workspace --locked -o target/about.md about.hbs
if ($LASTEXITCODE) { throw '의존성 고지를 만들지 못했습니다.' }
pwsh -File tools/release/package.ps1 -Version "<버전>" -Commit $env:EXILE_BUILD_COMMIT -AboutFile target/about.md
```

## 상류와 다르게 둔 동작

기능은 상류인 [Lailloken/Exile-UI](https://github.com/Lailloken/Exile-UI)를 따른다. 상류 동작이 의도된 것이 아니거나 이 저장소의 원칙과 맞지 않을 때만 다르게 두고 여기에 적는다. 원칙은 포커스 비탈취, 한국어 클라이언트, 단순성이다. 상류와 대조할 때 이 목록에 있는 항목은 다시 논의하지 않는다.

- **맵 트래커·캠페인 타이머 시간 측정:** 게임 창이 전경이고 마지막 입력 뒤 10초 안일 때만 센다. 상류는 전경과 상관없이 센다. 소유자가 2026-12-10에 실제 플레이 시간만 재기로 정했다.
- **캠페인 타이머 일시정지:** 타이머는 직접 시작·정지·재개한다. 캐릭터가 연결된 슬롯으로 시작 지역에 들어가면 가이드와 타이머가 자동으로 멈춘다. 슬롯을 고른 뒤 타이머는 직접 재개한다. 트레이의 `게임 로그 읽기 일시정지`를 켜면 시간 집계도 멈추고, 끄면 실행 중이던 타이머의 집계가 이어진다.
- **PoE2 탐험 하위 지역:** `ExpeditionSubArea_*`는 새 맵으로 집계하지 않는다. 진행 중인 맵이 있을 때만 곁가지 지역으로 분류한다.
- **알람 시간 입력:** 상류는 입력칸에 시간을 적지만, 이 앱의 알람 창은 포커스를 받지 않으므로 자릿수마다 ▲·▼와 휠로 시간을 맞춘다.
- **치트시트·성유 검색:** 포커스를 받지 않고 훅이 글쇠를 받아 두벌식으로 읽는다. 검색칸을 누른 뒤 커서가 창 안에 있는 동안만 받으므로 Windows 입력기(세벌식 등)는 쓰지 않는다.
- **퀵메모 입력:** 상류는 입력창이 포커스를 가져간다. 이 앱은 입력칸이 열린 동안 훅이 글쇠를 받아 두벌식이나 영문으로 읽는다. 검색과 달리 커서 자리를 보지 않는다.
- **맵 메모 입력:** 오버레이는 포커스를 받지 않으므로 메모 글은 설정 창의 `맵 메모` 입력란에서 적는다. 오버레이에는 입력란을 여는 버튼과 클립보드 첫 줄을 붙이는 버튼만 둔다.
- **맵 정보 위험도 키 · 프리셋:** 상류는 `1`~`4`를 무해→치명 순으로 쓰지만, 이 앱은 화면에 보이는 순서대로 `1` 치명, `2` 주의, `3` 참고, `4` 무해로 매기고 우클릭으로 내장 기본값에 되돌린다(2026-12-24 소유자 결정). 상류는 전역 단일 목록에 저장하지만, 이 앱은 슬롯과 분리된 게임별 독립 프리셋(`map_mod_presets.json`, 기본 프리셋 포함 최대 9개)에 바로 저장한다(배신 보상 순위도 `betrayal_presets.json`으로 같은 독립 프리셋 구조를 쓴다). 상류의 `Space` 숨기기는 두지 않는다. "위험 모드만" 보기가 무해·참고 줄을 이미 접기 때문이다. 소유자가 2026-12-10 결정을 2026-12-17에 독립 프리셋 구조로 갱신했다.
- **PoE2 아이템 링크:** 상류는 영어 클라이언트에서만 베이스·고유 위키와 Craft of Exile을 보이지만, 이 앱은 데이터 팩의 영어 이름으로 한국어 클라이언트에도 보인다(PoE1과 같다). 1.0에서 나뉜 방패 종류(`Tower Shields`·`Targes`·`Crest Shields`)는 PoE2DB 종류 페이지로 연결한다. 상류 목록에 없는 종류는 메뉴를 비우지 않고 PoE2DB 종류 페이지를 남긴다. 바알 절 앵커는 PoE2DB 한국어 페이지의 `#바알오브타락인챈트`를 쓴다.
- **경험치 패널 지역 레벨:** PoE1 71레벨 이상 지역은 보정한 레벨로 배율을 계산한다. 화면에는 원래 지역 레벨을 보인다. 상류는 보정한 소수 값을 보인다.

## 내부 개발 문서

- [AGENTS.md](../AGENTS.md) — 저장소 작업 원칙 및 에이전트 안내
- [docs/owner-checks-todo.md](owner-checks-todo.md) — 남은 필수 게임 점검 항목
- [docs/designs/2026-12-01-poe2.md](designs/2026-12-01-poe2.md) — PoE2 2단계 대기 범위 및 외부 제약
- [docs/designs/2026-12-16-item-info.md](designs/2026-12-16-item-info.md) — 아이템 정보의 남은 설계 결정
