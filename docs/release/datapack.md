# 데이터 팩 빌드와 공개

[← 개발 문서 목록](../README.md)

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

이미지 가이드와 지역 배치 그림을 공개 팩에서 재사용하려면 `layouts`와 `hints`에 `--published <공개 팩을 푼 폴더>`를 붙입니다.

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

소유자가 인증된 GitHub CLI 환경에서 같은 명령을 `-DryRun` 없이 실행합니다. 고정 태그 `datapack`에 ZIP과 `manifest.json`을 올리며, 다른 게임과 다른 팩 형식의 항목은 유지합니다. 앱 릴리스와 별개인 프리릴리스로 관리하고 오래된 ZIP 자산은 수동으로 정리합니다. 자동 갱신은 남은 ZIP 중 가장 오래된 것으로 리그가 시작한 때를 짐작하므로, 리그 초반에는 그 리그의 첫 ZIP을 지우지 마세요. CI가 쓰는 ZIP도 남겨 둡니다([검사할 팩 바꾸기](../develop/build.md#6막-릴리의-판매-젬-검사)).

### 자동 갱신 워크플로

[datapack.yml](../../.github/workflows/datapack.yml)이 새 패치를 찾아 팩을 만들고 검사한 뒤 올립니다. 직접 할 일은 세 가지입니다.

- **수동 실행.** Actions에서 게임, `force`, `publish`를 골라 실행합니다. 패치 번호가 그대로면 `force`를 켜야 다시 만듭니다. `publish`를 끄면 만들고 검사만 하며, ZIP과 비교 결과는 실행 산출물로 남습니다.
- **스키마가 바뀌어 보류됐을 때.** `publish`를 켜도 올라가지 않습니다. 실행 산출물로 변경 내용을 검토하고 `tools/extract/schema/source.json`에 실행 요약의 새 해시를 반영한 뒤 다시 실행하세요.
- **새 리그의 첫 팩.** 실행 요약에 상인 자료를 재사용했다고 나오면 이전 리그의 자료가 들어 있으니 확인하세요.
