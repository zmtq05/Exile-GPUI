# 앱 릴리스

[← 개발 문서 목록](../README.md)

`crates/app/Cargo.toml`의 버전과 일치하는 태그(`vX.Y.Z`)를 푸시하면 [release.yml](../../.github/workflows/release.yml) 워크플로가 실행됩니다.

첫 릴리스나 릴리스 절차를 바꾼 뒤에는 GitHub Actions 탭의 Release 워크플로에서 **Run workflow**로 예행연습을 먼저 돌립니다. 태그 없이 검사·빌드·패키징까지만 하고 공개 릴리스는 만들지 않으며, 만든 ZIP은 실행 결과의 아티팩트로 내려받습니다.

릴리스에는 `app-manifest.json`이 함께 올라갑니다. 버전, ZIP 이름, 크기, SHA-256이 들어 있으며 앱의 자동 업데이트가 `releases/latest`에서 읽습니다. `v1.0.0-rc.1`처럼 `-`가 든 태그는 프리릴리스라 자동 업데이트 대상이 아닙니다.

## 로컬에서 패키징하기

로컬에서 [릴리스 워크플로](../../.github/workflows/release.yml)와 같은 의존성 고지를 넣으려면 `cargo-about`을 설치한 뒤 다음 명령을 실행합니다.

```powershell
$env:EXILE_BUILD_COMMIT = "<커밋SHA>"
cargo build -p exile-app --release
if ($LASTEXITCODE) { throw '앱 빌드에 실패했습니다.' }
cargo about generate --workspace --locked -o target/about.md about.hbs
if ($LASTEXITCODE) { throw '의존성 고지를 만들지 못했습니다.' }
pwsh -File tools/release/package.ps1 -Version "<버전>" -Commit $env:EXILE_BUILD_COMMIT -AboutFile target/about.md
```
