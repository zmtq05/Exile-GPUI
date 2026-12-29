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

## 진행 조건과 반례

`ServiceQueue`는 작업자 처리, 결과 소비, 창 숨김 마무리를 묶는다. 처리 가능한 단계가 계속 있으면 언젠가 진행한다는 약한 공정성 아래에서 `QueueProgress`는 한정된 작업과 결과가 모두 큐에서 빠지는지 검사한다. 전송 실패·취소도 소비해야 한다. 전송 자체의 성공이나 창 표시를 강제하지 않는다.

- 자동 작업 한 건의 별도 경로에서 전송 직전 모드 검사를 생략하면 `RevokedTicketCannotSend`, 전달 후 휠 검사를 빼면 `RevokedTicketCannotArm`이 실패한다. 지역 변경 시 자동 검색만 취소하지 않으면 `AreaChangeCancelsGuardedSearch`가 실패한다.
- 구매를 일반 검색으로 보내거나 다른 젬의 보상을 표시하면 `JobsMatchSelection`과 `ReservationRespectsOwner`가 각각 실패한다.
- `HandleResult`를 제거하면 거부된 두 작업을 남기고 일곱 번째 상태부터 멈춘다. `Done` 자기 루프만으로 감지할 수 없었던 정지를 `QueueProgress`가 검출한다.

전체 설정은 171,301개, 흐름 설정은 212개의 서로 다른 상태를 확인했다. 흐름 설정에는 자동 작업의 모드 변경과 보상 배정이 없다. 네이티브 키 송신과 직전 검사 사이의 시간, 무한한 신규 요청, 세대 번호 순환은 범위 밖이다.
