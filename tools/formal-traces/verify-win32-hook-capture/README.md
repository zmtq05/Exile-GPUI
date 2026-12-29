# 키 판정과 휠 대상

| 코어 호출 | 모델 전이 | 관측값 |
| --- | --- | --- |
| `KeyMachine::on_event(Down)` | `RtPress`, 반복은 `RtIgnored` | 기한과 `is_hold_open`. 원시 누름에서는 아직 판정이 나오지 않는다. |
| `on_deadline` | `RtDeadline` 또는 `RtIgnored` | 100ms 경계와 뒤로 간 시각, 32비트 순환, 반복 타이머에서 `Long`이 한 번만 나온다. |
| `on_event(Up)`, `reset` | `RtRelease(FALSE)`, `RtWheelCancel`, `RtIgnored` | `Short`, `Long`, 응답 없음, 남은 기한과 열림 상태 |
| `Scene::new`, `needs_mouse` | `WriteScene`, `PublishSceneFlag` | 세트 선택 또는 페이지 메모가 마우스를 요구하는지 확인한다. |
| `Scene::wheel`, `passes_during_paste` | 두 모드의 `WheelInput` | 세트, 메모, 통과 여부. Rust에서도 창 ID와 메모 번호를 확인한다. |

시각은 시작 틱에 대한 부호 있는 오프셋으로 기록한다. `-1`인 기한은 대기 중인 타이머가 없음을 뜻한다. 재시도에서는 한 칸짜리 채널과 재전송 칸에 남은 이벤트를 `RtConsume`, `RtWatchdog`으로 넘긴 뒤 다음 실제 누름을 대조한다. `Pending`과 `Release`는 플랫폼이 보낸다. 코어는 기한에서 이미 `Long`을 반환한 뒤 뗄 때 추가 동작을 반환하지 않는다. 뗄 때 처음 `Long`을 반환한 경우에도 모델은 뒤따르는 `Release`를 요구한다.

휠 입력은 왼쪽 경계와 사각형을 벗어나는 오른쪽 경계에서 실행한다. `cover`는 스크롤하지 않는 획득함이다. `stack`은 성유 창 위에 놓인 페이지 메모이며 기본 모드에서 메모를 넘기고 붙여넣기 중에는 성유 창에 휠을 넘긴다. 게시 잠금, 마우스 훅 설치와 모드 전환은 환경 단계다. 실제 Win32 콜백, 이벤트 큐와 WGC 캡처는 실행하지 않는다.
