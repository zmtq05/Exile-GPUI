# 빌드와 로컬 실행

[← 개발 문서 목록](../README.md)

## 소스에서 빌드 및 검사

Rust 툴체인 버전은 [rust-toolchain.toml](../../rust-toolchain.toml)이 정합니다.

```powershell
cargo fmt --all --check
pwsh -NoProfile -File tools/check-docs.ps1
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p exile-app --release
```

## 로컬 실행 (빌드·시험과 병행)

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

## 커밋 전 개인정보 검사

Python 3.8 이상이 필요합니다. 새 작업 트리에서 아래 명령으로 훅을 켭니다. 기존 `core.hooksPath` 설정이 있다면 먼저 확인하세요.

```powershell
git config --worktree core.hooksPath .githooks
git hook run pre-commit
```

커밋할 때 [검사 스크립트](../../.github/scripts/check_privacy.py)가 스테이징한 파일명과 추가한 줄을 검사합니다. CI는 PR과 main 푸시에 포함된 각 커밋을 검사하므로 중간 커밋에만 남은 내용도 차단합니다.

- `KakaoClient*.txt`와 `Client.txt`는 커밋에서 제외하세요.
- 게임 로그 예제는 더미 게임처럼 `Client 1`과 가상 이름으로 새로 만드세요. 다른 숫자가 들어간 `[INFO Client …]` 등의 헤더와 16자 이상의 세션 ID로 보이는 `POESESSID` 값을 검사합니다.
- 헤더 없는 이름·계정·채팅과 이미지 내용은 탐지하지 못합니다. 커밋 전에 직접 확인하세요.

## 6막 릴리의 판매 젬 검사

`cargo test -p exile-core`는 저장소의 미니 팩만 씁니다. Ubuntu CI처럼 공식 PoE1 팩의 전체 판매 목록까지 검사하려면 저장소 루트에서 Python 3.11 이상과 curl을 사용합니다.

```sh
python3 tools/datapack/check_core.py
```

[검사 도구](../../tools/datapack/check_core.py)는 공개한 PoE1 팩 `3.30.0.9.2`를 임시 폴더에 받고 크기와 SHA-256을 확인한 뒤 압축을 풉니다. 6막 테스트만 실행하려면 `--pack-only`를 붙입니다. Windows의 `tools/verify-pr.ps1`도 워크스페이스 테스트를 마친 뒤 이 명령으로 공식 팩을 검사합니다.

승인 팩이 이미 있다면 `EXILE_APPROVED_PACK_DIR`에 `meta.json`이 있는 폴더를 지정합니다. 이때는 ZIP을 받지 않고 지정한 폴더를 그대로 사용합니다. 팩을 받거나 검사하지 못하면 명령이 실패합니다.

배포 자산을 정리할 때는 CI에서 쓰는 ZIP을 남겨 둡니다. 검사할 버전을 바꿀 때는 `datapack` 릴리스의 `manifest.json`에서 PoE1 항목을 찾아 검사 도구의 파일명, 크기와 SHA-256을 함께 바꿉니다.
