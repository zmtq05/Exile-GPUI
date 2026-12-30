# Win32 입력 훅과 캡처 코드 대조

`2150aa53`의 지정 경로 18개를 읽고 호출자와 수신자도 따라갔다. [28개 코어 실행 시나리오](README.md)는 원시 키 기한과 화면 위 휠 판정을 비교한다. Windows 훅, GPU 캡처와 앱은 소스와 모델로 검사했다.

| 경로 | 구현과 검증 범위 |
| --- | --- |
| `platform/hook/controls`, `platform/hook/thread`, `app/ui/map_info` | `activate`가 쓰기 잠금 안에서 사각형과 ID를 게시하고 `outside`는 읽기 잠금을 먼저 얻는다. 누르고 보는 맵 정보는 `None`으로 활성화하고 표시 전에 영역을 게시한다. `update_rect`는 같은 ID의 영역만 바꾼다. `clear_owner`와 `deactivate_owner`의 조건부 해제를 `OwnerOnly`로 검사한다. 비활성화는 재배치 요청을 남긴다. |
| `platform/hook/keyboard`, `platform/hook/dispatch`, `platform/hook/foreground` | `accepts_source`는 반대 출처의 반복 누름과 뗌을 `other_down`에 기록한다. `KeyOverlap`을 토글에서 눌림 표본으로 고쳤다. `KeySlot::release`는 먼저 누른 쪽을 놓으면 다른 쪽을 게임에 넘긴다. `drain_missed_keys`와 `reconcile_key`에서 누락된 뗌, 일반 전경 복귀와 훅 복구를 구분한다. `calibration_press`는 최초 소유자를 유지한다. |
| `core/input/machine` | `elapsed_ticks`의 음수 절단, 순환, 기한과 뗌 순서, `cancel_hold`를 관측한다. `HoldDisposition`은 타이머 뒤 늦게 온 짧은 탭에서 열렸던 안내를 닫고 전경에서만 탭을 재생하는 `release_binding`을 대조한다. 실제 탭 전송은 제외했다. |
| `platform/hook/state`, `app/app/coordinator/menu/omni_input`, `app/app/coordinator/menu/mod` | `observe_mode`는 휠 세대가 바뀌면 판정 전 키를 취소한다. `handle_paste_outcome`은 진입 성공 시 `cancel_pending_omni`를 부른다. `handle_hook`의 모드 토큰 검사는 누름에만 적용된다. `RtWheelCancel`은 이미 받은 대기를 해제하고 아직 받지 않은 누름을 오래된 토큰으로 표시한다. `RtCancelBeforeReceipt`는 전송한 Long이 수신 대기 중인 경우다. |
| `app/app/coordinator/overlays`, `app/app/mod` | `track_omni`는 해당 세대에서만 Long을 반영한다. `end_omni`가 표를 닫는다. `accepts_action`은 전경과 세대도 확인한다. 한 전경 세대에서 일반 이벤트도 먼저 보류분을 내보내는 `EventRetry::emit`을 `RetryBeforeOther`로 확인했다. 전경 변경 메시지는 별도 우선순위를 갖는다. |
| `platform/hook/mouse`, `platform/hook/mode`, `platform/hook/wheel` | `dispatch_mouse`는 Ctrl 창고 휠을 먼저 검사한다. `sync_mode_at`과 `mouse_watchdog`은 필요할 때 훅을 설치한다. 기존 화면 전이는 입력을 받을 수 있는 상태와 0이 아닌 휠을 가정한다. 별도 `GateStep`에서 간격 미달이면 전송하지 않고 큐가 비었을 때만 소비한다. 간격이 충분해도 전송을 거절하면 `last_sent`는 바뀌지 않는다. |
| `core/input/scene`, `app/app/coordinator/panels`, `app/ui/gem_links` | `shown_scene`은 실제로 보이는 표면을 모은다. `GemLinksWindow::wheel`은 여러 세트와 본문 넘침을 구분한다. `Scene::wheel`은 맨 앞 메모를 넘기지만 `passes_during_paste`는 그 아래 성유 창을 본다. 게시 중 키 누름이 새 장면을 읽지 못한 경우와 마지막 장면을 사용하는 휠을 구분한다. |
| `platform/capture/wgc`, `platform/capture/mod` | `capture_region`은 프레임 큐를 비운 뒤 100ms 기한에서 마지막으로 조회한다. `check_open` 후 `discard_resized_frame`은 프레임이나 풀 크기가 바뀌면 캐시도 지운다. `validate_cached_client_size`는 캐시 부재와 클라이언트 크기 불일치를 구분한다. `WgcCacheSafety`는 크기·형식 오류, 세션 무효, 시간 초과와 정상 캐시 재사용을 검사한다. |
| `app/capture_worker` | `WgcSource`는 장치 손실 때 캡처 객체를 버린다. `request_stop`이 결과와 요청 채널을 닫는다. `perform`의 중단 확인, 패닉 시 `Pending::drop`의 오류 전송과 마지막 `join`을 한 요청으로 검사했다. 전송 직전 중단을 포함한다. |

`497dead0`의 [메뉴 닫기](../../../crates/platform/src/hook/controls.rs#L236)는 활성 ID를 지운 뒤 준비 요청의 소유자를 별도로 비교한다. 그 사이 훅이 새 창의 준비를 확인할 수 있다. 이전 창이 활성 ID를 무조건 지우면 `OwnerOnly`, 준비 요청을 무조건 지우면 `MenuCleanupRespectsOwner`가 실패했다.

고정 메모의 [게시 번호](../../../crates/app/src/ui/notepad.rs#L258)에는 창을 연 번호와 휠 대상 목록의 변경 횟수가 들어간다. [수신 시점](../../../crates/app/src/app/coordinator/menu/mod.rs#L633)에 번호를 확인하지 않거나 게시 번호에서 변경 횟수를 빼면 `NoteWheelDelivery`가 실패했다.

## 반례와 활성 조건

- 소유자 비교, 반대 출처 기록, 전경 복귀의 차단 유지, 크기 변경 시 캐시 폐기와 빈 캐시 검사를 각각 생략하면 위반이 생긴다. 휠 취소 후 대기 유지, 늦은 누름 수락, 보류 이벤트 추월, 짧은 탭 뒤 닫기 누락, 비전경 재생, 큐가 찼을 때 휠 소비, 전송 실패 후 간격 초기화도 검출했다.
- 중단 뒤 전송과 조기 합류를 검사했다. 첫 모델은 패닉 직후와 합류 완료의 상태가 같아 조기 합류를 놓쳤다. `exited`를 분리한 뒤 같은 변이가 `WorkerSafety`를 위반했다.
- `ServiceProgress`는 처리 가능한 일이 계속 있으면 해당 처리를 무한히 미루지 않는다고 가정한다. 하나의 실행은 하나의 부분만 선택한다. 모드 동기화, 보정 뗌 복구, 키 종료 전달, 한 번의 프레임 선택, 중단한 워커의 합류를 검사한다. 키 수신이나 워커 합류를 따로 제거하면 각각 무한 정지 반례가 나온다.
- 세션 닫기 검사 이후의 콜백, OS 호출이 반환하지 않는 경우, GPU 픽셀 내용, 전경 세대 교체와 이벤트 재시도의 모든 교차 순서, 여러 키의 동시 판정은 제외했다. 크기 변경 후 같은 세션에서 재선택할 수 있다. 기한 내 재시도 횟수와 실제 시간은 모델링하지 않는다.

## 가이드 그림과 배치도의 동시 만료

- `platform/hook/dispatch.rs::machines_for`는 기한이 같은 두 그림 중 가이드 그림을 먼저 둔다. `keyboard.rs::emit_deadlines`가 기한별로 호출한다. 코어가 두 `Long`을 내도 `Completion::of`는 그림 키별 `Release`만 보관한다. `EventRetry::flush`가 먼저 들어온 닫기를 처리해야 새 누름이 허용된다.
- `release_binding`에서 타이머 뒤의 짧은 탭도 열린 그림을 닫는다. 뗌에서 처음 길게 누른 것으로 판정한 경우 `handle_key`는 열기를 보낸 경우에만 뒤따르는 닫기를 보낸다. `missed_key`와 `reconcile_key`의 취소는 `end_press`를 거쳐 `cancel_hold`에 도달한다. `coordinator/overlays.rs::GuideHint::key`는 두 그림을 다른 슬롯으로 보낸다.
- 별도 사본에서 순서를 바꾼 경우와 전송에 실패한 열기 뒤에 닫기를 남긴 경우 `PictureOrder`가 실패했다. 닫기 누락은 `PictureCustody`, 재전송 중단은 `PictureReleaseProgress`가 검출했다. 이 활성 검사는 사용자가 키를 놓을 때까지 기다리는 시간을 제한하지 않는다. 전경 종료와 전송 도중 채널 여유가 바뀌는 경우는 제외했다.

기존 종료 키 검사에서는 `RetryNext`에서 `ServiceRetry` 호출만 지워도 공정성 가정이 그 호출을 계속 요구해 통과했다. `ServiceProgress`가 실제 `Next`에 있는 전이에만 공정성을 적용하도록 고쳤다. 같은 사본 변형에서 무한 정지를 검출했다.

그림 닫기가 밀렸을 때 상위 `Next`에서 `PictureNext` 호출을 막으면 하위 전이만 보는 공정성 가정이 대기를 가렸다. `PictureReleaseProgress`는 실제 `Next`가 허용하는 수신·재전송에만 공정성을 둔다. 같은 변형에서 닫기를 못 보내는 반례가 나왔다.
