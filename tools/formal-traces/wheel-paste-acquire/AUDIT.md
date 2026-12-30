# 휠, 붙여넣기, 획득 코드 대조

`2150aa53`에서 선택부터 작업자 전송과 창 확인까지 대조했다. [Rust 리플레이](README.md)는 core의 커서·키 판정·보상 선택을 실행한다. 앱과 플랫폼은 소스를 읽고 가능한 전이를 검토했다.

| 소스 | 구현과 검증 범위 |
| --- | --- |
| `core/search_strings`, `app/paste` | `first`, `wheel`, `far_end`는 문자열 인덱스와 숫자 범위의 방향이 다르다. `WheelSession::step_search`가 이웃 항목으로 넘어갈 때의 시작 위치를 `Step`과 별도 순서표 `Ring`으로 검사한다. 원본 모델은 빈 줄을 생략한다. 재생은 빈 줄 앞뒤의 실제 인덱스와 표시 순서, 숫자 최솟값과 최댓값에서의 순환까지 대조한다. |
| `app/omni/paste`, `app/omni/mod` | `pick_snapshot`은 이전 대기를 지운다. `step_in_context`는 마지막 렌더 실패 위치, 같은 세대의 마지막 대기, 적용 위치 순으로 고른다. `complete`와 `start_wheel`은 전달 성공과 휠 진입을 구분한다. 전송 뒤 모드 번호가 바뀌면 결과가 성공이어도 휠을 열 수 없다. |
| `app/app/coordinator/menu/effects`, `app/app/coordinator/menu/search`, `app/app/coordinator/mod`, `app/app/pumps` | 자동 검색과 구매는 `submit_omni`, 휠은 `submit_wheel`을 쓴다. `JobsMatchSelection`이 작업 종류와 순서를 확인한다. 세션 관찰자의 `sync_purchase_area` 호출은 모드 조건이 붙은 자동 검색도 취소한다. `apply_search_reload`는 실패해도 먼저 무효화한다. |
| `platform/hook/thread`, `platform/hook/mode`, `app/app/windows` | `mode_guard`와 `enter_wheel`이 모드 번호를 재검사한다. `end_mode`는 알림 전 모드를 바꾼다. `finish_map_info_open`은 직접 다시 열 때 `cancel_view_requests`를 사용하며 다른 경우 해당 휠만 취소한다. |
| `core/input/scene`, `platform/hook/keyboard`, `platform/hook/dispatch` | `Scene::digit`은 숫자와 글자 그룹을 구분한다. 키를 누를 때 결정한 `DigitTarget`을 `HookEvent::Digit`에 보존한다. 단일 획득 창의 한 행, 없는 번호와 조합 키를 실행했다. |
| `app/app/mod`, `app/app/coordinator/menu/mod`, `app/app/coordinator/menu/overlay_inputs`, `app/app/coordinator/menu/omni_input` | `OverlayInput::Acquire`는 창 ID와 전경 세대를 들고 간다. `current_input`, `handle_digit`, `handle_acquire_input`이 세대·행·표시 여부를 확인한다. `CaptureCurrentPopup`과 `EditRequiresVisibleReceipt`는 입력 저장과 실제 편집을 분리한다. |
| `app/ui/acquire_popup`, `app/app/coordinator/panels`, `app/app/coordinator/overlays` | `AcquireWindow::place`는 최초 배치를 실측한다. `place_acquire`는 표시 뒤 전경을 확인하고 장면을 게시한 뒤 획득을 처리한다. `hide_acquire`와 `close_acquire`는 먼저 장면에서 뺀다. `toggle`의 GPUI 갱신이 실패하는 경우는 제외한다. |
| `app/session/edits`, `app/session/guide`, `core/acquire` | `acquire_purchases`와 `toggle_purchase`는 편집 성공 후에만 표시를 바꾼다. 가이드의 `navigate`가 저장한 `claimed_rewards`와 `plan`의 이번 배정은 구분된다. `ReserveGem`은 청구자가 자신·다른 후보·계획 밖 젬인 경우를 구별한다. `vendor_targets_at`과 `lilly_targets`의 전체 직업 및 판매 목록은 모델 밖이다. |

`497dead0`의 자동 요청은 [전송 전 검사](../../../crates/platform/src/hook/thread.rs#L373)와 [휠 시작](../../../crates/platform/src/hook/thread.rs#L395)에 같은 번호를 쓴다. `RevokeTicket`이 전송 뒤에 일어나도 요청의 `ticketValid`를 지워야 한다. 번호를 남긴 사본에서는 `RevokedTicketCannotArm`이 실패했다. [구매 창 열기](../../../crates/app/src/app/coordinator/menu/omni_input.rs#L180)는 [휠 시작 요청](../../../crates/app/src/app/coordinator/menu/omni_input.rs#L215)보다 앞선다. 번호가 바뀌었다고 구매 창을 막는 사본은 `PurchasePopupAvailable`을 위반했다.

## 진행 조건과 반례

`ServiceQueue`는 작업자 처리, 결과 소비, 창 숨김 마무리를 묶는다. 처리 가능한 단계가 계속 있으면 언젠가 진행한다는 약한 공정성 아래에서 `QueueProgress`는 한정된 작업과 결과가 모두 큐에서 빠지는지 검사한다. 전송 실패·취소도 소비해야 한다. 전송 자체의 성공이나 창 표시를 강제하지 않는다.

- 자동 작업 한 건의 별도 경로에서 전송 직전 모드 검사를 생략하면 `RevokedTicketCannotSend`, 전달 후 휠 검사를 빼면 `RevokedTicketCannotArm`이 실패한다. 지역 변경 시 자동 검색만 취소하지 않으면 `AreaChangeCancelsGuardedSearch`가 실패한다.
- 구매를 일반 검색으로 보내거나 다른 젬의 보상을 표시하면 `JobsMatchSelection`과 `ReservationRespectsOwner`가 각각 실패한다.
- `HandleResult`를 제거하면 거부된 두 작업을 남기고 일곱 번째 상태부터 멈춘다. `Done` 자기 루프만으로 감지할 수 없었던 정지를 `QueueProgress`가 검출한다.

1차 감사에서 전체 설정은 171,301개, 흐름 설정은 212개의 서로 다른 상태를 확인했다. 흐름 설정에는 자동 작업의 모드 변경과 보상 배정이 없다. 네이티브 키 송신과 직전 검사 사이의 시간, 무한한 신규 요청, 세대 번호 순환은 범위 밖이다.

## 2차 대조에서 확인한 창 재표시

[AcquireWindow::place](../../../crates/app/src/ui/acquire_popup.rs#L643)는 최초 실측을 마치면 표시 전에 `needs_initial_placement`를 내린다. 표시 실패와 전경 이탈 뒤 `PlaceAgain`은 같은 창에서 실측을 반복하지 않는다. [popup_shown](../../../crates/app/src/omni/paste.rs#L180)은 이미 확인한 구매를 다시 획득하지 않는다. [place_acquire](../../../crates/app/src/app/coordinator/panels.rs#L769)가 키를 게시한 뒤 편집에 실패하면 구매를 지운다. 같은 [sync_panels](../../../crates/app/src/app/coordinator/panels.rs#L551) 호출이 이어서 [키를 거두고 창을 닫는다](../../../crates/app/src/app/coordinator/overlays.rs#L686). 이때 훅은 잠시 게시된 키를 읽을 수 있지만 다음 편집을 실행할 수는 없다.

[구매 장면](../../../crates/app/src/ui/acquire_popup.rs#L461)에서 측정 높이가 창보다 클 때만 휠을 넘긴다. [코어 입력](../../../crates/core/src/input/scene.rs#L318)은 커서 안쪽의 클릭과 스크롤을 구분한다. 모델은 겹치지 않은 단일 창이 게시된 동안의 입력만 표현한다. `PresentationReturns`는 패널 처리의 다음 단계가 계속 가능하면 진행한다고 가정한다. 닫힌 창의 재개방과 표시 성공은 요구하지 않는다.

두 번째 검사에서 기본 설정은 190,208개, 흐름 설정은 284개 상태를 확인했다. 숨길 때 스크롤을 남기면 `PopupCustody`, 네이티브 표시 실패 때 실측 표시를 지우면 `ReentryKeepsReceipt`가 실패했다. 편집 오류 뒤 숨김만 차단하면 `PresentationReturns`가 정지를 검출했다.

`QueueProgress`와 `PresentationReturns`는 `Next`에 실제 포함된 서비스에만 공정성을 적용한다. `ServiceQueue`나 실패 직후의 `BeginHide`를 전이 목록에서만 빼도 대기 반례가 나와야 한다. 기존 가정은 정의된 동작이 실제로 선택되는지 구별하지 않아 같은 변형을 통과시켰다.
