# 키 판정과 휠 대상

| 코어 호출 | 모델 전이 | 관측값 |
| --- | --- | --- |
| `KeyMachine::on_event(Down)` | `RtPress`, 반복은 `RtIgnored` | 기한과 `is_hold_open`. 원시 누름에서는 아직 판정이 나오지 않는다. |
| `on_deadline` | `RtDeadline` 또는 `RtIgnored` | 100ms 경계와 뒤로 간 시각, 32비트 순환, 반복 타이머에서 `Long`이 한 번만 나온다. |
| `on_event(Up)`, `reset` | `RtRelease(FALSE)`, `RtWheelCancel`, `RtIgnored` | `Short`, `Long`, 응답 없음, 남은 기한과 열림 상태 |
| `on_hold_event`, `cancel_hold`, `on_deadline` | `HoldDown`, `HoldUp`, `HoldCancel`, `HoldTimer` | 안내와 배치도의 열림, 반복, 시각 순환, 짧은 뗌의 늦은 도착, 열기 전후의 취소 |
| 두 `KeyMachine`의 `on_hold_event`, `on_deadline`, `cancel_hold` | `PictureDown`, `PictureTick`, `PictureEnd` | 각 키의 원시 응답, 기한, 열림 상태를 한 쌍으로 비교한다. |
| `Scene::new`, `needs_mouse` | `WriteScene`, `PublishSceneFlag` | 세트 선택, 페이지 메모, 젬 획득 팝업이 마우스 훅을 요청하는지 확인한다. |
| `Scene::wheel`, `passes_during_paste` | 두 모드의 `WheelInput` | 세트, 메모, 통과 여부. Rust에서도 창 ID와 메모 번호를 확인한다. |

시각은 시작 틱에 대한 부호 있는 오프셋으로 기록한다. `-1`인 기한은 대기 중인 타이머가 없음을 뜻한다. 재시도에서는 한 칸짜리 채널과 재전송 칸에 남은 이벤트를 `RtConsume`, `RtWatchdog`으로 넘긴 뒤 다음 실제 누름을 대조한다. `Pending`과 `Release`는 플랫폼이 보낸다. 코어는 기한에서 이미 `Long`을 반환한 뒤 뗄 때 추가 동작을 반환하지 않는다. 뗄 때 처음 `Long`을 반환한 경우에도 모델은 뒤따르는 `Release`를 요구한다.

휠 입력은 왼쪽 경계와 사각형을 벗어나는 오른쪽 경계에서 실행한다. `cover`는 스크롤하지 않는 획득함이다. `stack`은 성유 창 위에 놓인 페이지 메모이며 기본 모드에서 메모를 넘기고 붙여넣기 중에는 성유 창에 휠을 넘긴다. 게시 잠금, 마우스 훅 설치와 모드 전환은 환경 단계다. 실제 Win32 콜백, 이벤트 큐와 WGC 캡처는 실행하지 않는다.

안내와 배치도는 `on_hold_event`를 사용한다. 타이머가 100ms에서 먼저 열었어도 입력 시각 99ms의 뗌이 나중에 도착하면 코어는 `Short`를 반환한다. 타이머를 거친 101ms의 뗌은 `Release`다. `HoldDisposition`은 이 둘을 구분해 플랫폼이 열린 안내를 닫고 전경에서만 짧은 탭을 다시 보낼 조건도 검사한다.

두 키 시나리오는 가이드 그림(1)과 배치도(2)를 함께 누른다. 시작 틱은 32비트 순환 직전이다. `pictures_tied`와 `pictures_reverse_close`는 만료 순서와 닫는 순서를 바꾼다. `pictures_timer_full`과 `pictures_long_on_up`은 타이머에서 열기 전송이 실패한 경우와 뗌에서 처음 열기 전송이 실패한 경우를 구분한다. `pictures_late_tap`과 `pictures_cancel_waiting`은 열림 뒤 늦게 온 짧은 탭과 한 키만 기한 전에 취소한 경우다. 각 시나리오가 다음 누름까지 진행한다.

`keep`은 채널을 그대로 둔다. `busy`는 비었으면 재전송 또는 다른 이벤트로 채우고 `drain`은 수신과 재전송을 마친다. 이 세 입력과 한 칸이라는 한도는 모델의 가정이다. 코어가 반환한 `Long`은 여전히 큐에서 거절될 수 있다. 실제 Win32 전달 결과로 간주하지 않는다.

[18개 소스 경로와 캡처·훅 대조 결과](AUDIT.md)
