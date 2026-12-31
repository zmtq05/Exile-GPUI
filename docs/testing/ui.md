# UI 검사

[← 개발 문서 목록](../README.md)

## UI 위치 변화 검사

Windows에서 `cargo test -p exile-app --lib --test ui layout_shift_`로 실행합니다. [Windows CI](../../.github/workflows/ci.yml)의 `cargo test --workspace`에도 포함됩니다.

클릭하거나 상태가 바뀔 때 그대로 있어야 할 탭, 입력칸, 이웃 버튼이 움직이지 않는지 검사합니다. 실제 글꼴의 영향은 아래 스크린샷의 `map-tracker-50` 장면으로 확인합니다.

## UI 스크린샷

게임 없이 주요 창을 그려 `target/ui-shots/out/*.png`로 저장합니다. 이름을 넘기면 그 장면만 그립니다. CI의 [UI 스크린샷](../../.github/workflows/ui-shots.yml)도 같은 갤러리를 씁니다.

Windows 스크립트는 시작할 때 이 작업 트리의 `target/` 아래에서 실행 중인 `exile-gpui.exe`만 강제 종료합니다. 저장하지 않은 작업을 잃을 수 있으니 해당 앱은 먼저 트레이의 `종료`로 닫으세요. 설치본은 켜 둬도 됩니다.

```powershell
.\tools\ui-shots.ps1                 # Windows
.\tools\ui-shots.ps1 -Only alarm     # 장면 하나만
```

Linux에서는 `tools/ui-shots.sh [NAME...]`를 씁니다. Vulkan 드라이버(헤드리스 lavapipe 가능)가 필요하고 필요한 패키지는 워크플로 파일에 있습니다. 이 스크린샷 테스트(`exile-app`의 `ui_shots`)는 Linux에서도 돌지만, 그 밖의 앱 단위·통합 테스트는 Windows에서만 실행됩니다.
