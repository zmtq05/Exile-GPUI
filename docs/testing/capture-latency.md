# CapsLock 화면 감지 시간 재기 (Windows)

[← 개발 문서 목록](../README.md)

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
