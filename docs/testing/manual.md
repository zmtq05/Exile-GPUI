# 수동 점검과 플랫폼 시험

[← 개발 문서 목록](../README.md)

## 실게임 점검 창

게임을 켜고 저장소 루트에서 PowerShell 7로 [점검 창](../../tools/owner-checks.ps1)을 엽니다.

```powershell
pwsh -NoProfile -STA -File tools/owner-checks.ps1
```

- 미검증이나 나중에 항목이 한 탭에만 남으면 그 탭부터 열립니다. 여러 탭에 남았을 때는 실행 중인 카카오 게임 창이 하나면 해당 게임을, 아니면 **앱**을 엽니다. 단축키를 바꿨다면 지정한 키를 쓰세요.
- **통과**나 **나중에**를 누르면 저장하고 다음 항목을 표시합니다. **실패**는 증상만 적고 Enter로 저장하거나 ESC로 취소하세요. 이미 판정한 항목은 위 목록에서 골라 **결과 수정**을 누르세요.
- 같은 명령으로 다시 열면 남은 항목부터 이어갑니다. **나중에**로 미룬 항목은 미검증으로 남습니다. 한 항목의 일부 단계만 통과하면 **일부**, 한 단계라도 실패하면 **실패**입니다.
- **보고서**로 `target/owner-checks/owner-checks-todo.md`를 엽니다. 원본 [점검표](owner-checks-todo.md)는 바뀌지 않습니다. 다른 빌드를 점검하려면 `-OutputDir target/owner-checks-02`처럼 새 폴더를 지정하세요. 처음 열 때 `-AppCommit`에 앱의 커밋 해시를 지정할 수 있습니다.
- 이전 58단계 또는 22단계 기록을 처음 열 때 원본을 같은 폴더의 `session.legacy.*.json`에 보관합니다. 게임·항목·조작·통과 기준이 같은 단계만 결과와 시각을 이어받습니다. 보고서에 [PoE1 안전 기록](../develop/app-files.md)의 전경 전환 횟수와 창별 증가량을 자동으로 표시합니다. 비교할 자료가 부족하면 미검증으로 표시하며 수동 판정에는 합산하지 않습니다.

## 게임 없이 도는 테스트

시작, 업데이트, 훅, 재접속, 맵 이벤트, 붙여넣기는 게임 없이 아래 명령으로 확인합니다. 배포판에서 재시작 뒤 성공 알림이 실제로 보이는지는 별도 배포 검증 대상입니다.

```powershell
cargo test -p exile-app --lib --test logic -- pack_startup:: datapack_update:: app_update:: restart:: lifecycle::update_tests:: pump_reports_everything_ready
cargo test -p exile-platform --lib --test unit -- hook:: hook_dispatch::
cargo test -p exile-app --lib -- poe1_guide_ shown_windows_restart_after_each_toggle_without_shutdown
cargo test -p exile-platform --lib -- log_reader::tests::startup_ watchdog_recovers_missed_game_return first_inventory_key_passes
cargo test -p exile-core --lib --test core -- map_events:: input::scene:: map_event_lines korean_infamous_mercenary
cargo test -p exile-app --lib -- menus_and_overlays:: stash_ninja:: map_info:: map_event
cargo test -p exile-app --test paste
```

이 테스트로는 다음을 확인할 수 없습니다.

- 실제 게임 안에서 소지품이 열리는지
- 실제 UAC 보안 화면으로 전환될 때의 입력
- 실제 전투 중 맵 이벤트 알림이 잘 보이는지

## 수동 플랫폼 시험 (`#[ignore]`)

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

앱의 수동 시험은 열린 맵 정보 창을 훅 스레드 종료 전에 닫고 다시 연결할 수 있는지 확인합니다. [시험 코드](../../crates/app/src/app/tests/settings_and_hooks.rs)

## 리눅스에서 Windows 테스트

[tools/wine-tests.py](../../tools/wine-tests.py)는 `x86_64-pc-windows-gnu`로 빌드한 테스트를 Wine 12에서 실행합니다. Ubuntu 24.04에서 루트 권한, 디스크 약 20GB, 메모리 8GB가 필요합니다. 클라우드 세션에서는 `setup`을 한 번 실행하고, 고친 뒤 나머지를 실행합니다.

```sh
tools/wine-tests.py setup                 # 설치. 도구를 고치면 다시 실행
tools/wine-tests.py rust                  # cargo test --workspace와 같은 테스트
tools/wine-tests.py rust hook::tests::    # 이름에 이 글자가 든 테스트만
tools/wine-tests.py manual                # CI에서 돌지 않는 #[ignore] 시험
tools/wine-tests.py scripts               # Windows용 PowerShell 검사와 점검 창
tools/wine-tests.py all                   # Windows 대상 clippy와 위 전부
```

- [gaps.toml](../../tools/wine/gaps.toml)에 Windows가 필요한 테스트와 이유가 있습니다. 목록에 없는 실패는 오류입니다. 목록의 테스트가 통과하거나 없어지면 지우라고 알립니다.
- WinRT OCR, WGC 화면 읽기, GPUI의 실제 창과 글꼴은 Wine에서 확인할 수 없습니다. 화면은 `tools/ui-shots.sh`로 봅니다.
- 통과해도 Windows에서 똑같이 동작한다는 증거는 아닙니다. 마지막 확인은 Windows CI가 맡습니다.
- 작업 트리의 복사본에서 실행하므로 테스트가 저장소 파일을 바꾸지 않습니다. 설치 파일은 `/var/cache/exile-wine`에 있고 `EXILE_WINE_HOME`으로 옮길 수 있습니다.
