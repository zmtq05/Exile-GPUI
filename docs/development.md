# 개발 · 데이터 팩 · 릴리스 안내

[← README로 돌아가기](../README.md)

## 워크스페이스 구성

- `crates/core` — 게임 로그 파싱, 가이드·PoB·젬·정규식·설정·맵 트래커 등 순수 로직
- `crates/platform` — Win32 창·키보드/마우스 훅·WGC 캡처·클립보드 트랜잭션
- `crates/app` — GPUI 오버레이 UI, 트레이, CLI (`exile-gpui.exe`)
- `crates/datapack-build` — PoE1·PoE2 데이터 팩 생성·검증·비교 도구

## 소스에서 빌드 및 검사

Rust 툴체인은 [rust-toolchain.toml](../rust-toolchain.toml)(`1.100.0`)을 사용합니다.

```powershell
cargo fmt --all --check
pwsh -NoProfile -File tools/check-docs.ps1
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p exile-app --release
```

### 수동 플랫폼 시험 (`#[ignore]`)

```powershell
# WGC 캡처 시험
cargo test -p exile-platform --test capture wgc_ -- --include-ignored

# 클립보드 시험 (기존 클립보드 내용을 덮어씁니다)
$env:EXILE_CLIPBOARD_TEST_CLEAR = "1"
cargo test -p exile-platform --test clipboard -- --include-ignored
```

## 데이터 팩 빌드

### PoE1 데이터 팩

PowerShell에서 `.\tools\datapack\refresh-pack.ps1`을 실행하면 최신 패치로 데이터 팩을 생성·검사·설치합니다(`-Patch <번호>`, `-NoInstall`, `-SkipWiki`, `-AssetsFrom <이전패치>` 지원).

수동 실행 절차:

```powershell
npm run --prefix tools/extract tables
npm run --prefix tools/extract assets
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

PoE2는 `--patch` 지정이 필수입니다(`latest` 불가). 산출물은 `build/poe2/`, 설정은 `tools/datapack/build-poe2.toml`입니다.

```powershell
npm --prefix tools/extract run tables -- --game poe2 --patch 0.5.5.10
cargo run -p datapack-build -- --game poe2 --patch 0.5.5.10 tables
npm --prefix tools/extract run assets -- --game poe2 --patch 0.5.5.10
cargo run -p datapack-build -- --game poe2 --patch 0.5.5.10 assets
cargo run -p datapack-build -- --game poe2 layouts
cargo run -p datapack-build -- --game poe2 hints
cargo run -p datapack-build -- --game poe2 --patch 0.5.5.10 pack
cargo run -p datapack-build -- --game poe2 check --pack build/poe2/datapack-poe2
```

## 데이터 팩 공개

검사를 마친 팩 ZIP의 자산 이름과 manifest 항목을 로컬에서 확인합니다.

```powershell
pwsh -File tools/release/publish-datapack.ps1 -Zip <팩 ZIP> -DryRun
```

공개 재배포 검토를 마친 뒤 소유자가 인증된 GitHub CLI 환경에서 같은 명령을 `-DryRun` 없이 실행합니다. 고정 태그 `datapack`에 ZIP과 `manifest.json`을 올리며, 다른 게임과 다른 팩 형식의 항목은 유지합니다. 앱 릴리스와 별개인 프리릴리스로 관리하고 오래된 ZIP 자산은 수동으로 정리합니다.

## 앱 릴리스 패키징

`crates/app/Cargo.toml`의 버전과 일치하는 태그(`vX.Y.Z`)를 푸시하면 [release.yml](../.github/workflows/release.yml) 워크플로가 실행됩니다.

로컬 패키징 절차:

```powershell
$env:EXILE_BUILD_COMMIT = "<커밋SHA>"
cargo build -p exile-app --release
pwsh -File tools/release/package.ps1 -Version <버전> -Commit <커밋SHA>
```

## 내부 개발 문서

- [AGENTS.md](../AGENTS.md) — 저장소 작업 원칙 및 에이전트 안내
- [docs/gpui-guide.md](gpui-guide.md) — 전역 GPUI·Win32 불변 규칙과 고정 커밋 계약
- [docs/owner-checks-todo.md](owner-checks-todo.md) — 남은 필수 게임 점검 항목
- [docs/designs/2026-12-01-poe2.md](designs/2026-12-01-poe2.md) — PoE2 2단계 대기 범위 및 외부 제약
