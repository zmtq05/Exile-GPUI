# 오버레이 코드 대조

Rust 기준은 `2150aa53`이다. 제품 경로의 창 인수, 실제 사각형 확인, 창 소유와 표시, 이동 예약, 트레이 갱신을 소스와 대조했다. Linux에서 GPUI나 네이티브 창을 실행하지 않았다.

| 소스 | 동작과 모델의 관계 |
| --- | --- |
| `platform/window` | `adopt`의 필수 단계와 장식인 `square_frame`을 구별한다. `place`는 같은 HWND를 덮어쓴다. `hide`와 `forget` 모두 `cancel_move`를 부른다. `HideBeforeFlush`를 추가하고 `ReplacementPossible`로 교체 가능성을 직접 확인한다. `flush_deferred`의 `take` 이후 `place_now` 호출만 검증하며 네이티브 성공은 가정하지 않는다. |
| `app/overlay` | `request_place`와 `schedule_flush`는 예약 비트를 먼저 지우고 대기열을 꺼낸다. `QueueDuringFlush`로 후속 요청이 현재 배치와 섞이지 않는지 확인한다. `measure_placement_with_retry`는 불일치·측정 실패를 한 번 더 재고 `TransientPlacement::place`는 보이는 창의 실측 실패를 숨김과 구분한다. |
| `app/app/coordinator/mod`, `app/app/coordinator/panels`, `app/app/windows` | `start`는 숨겨서 연 뒤 인수한다. `sync_panels`에서 `show_panel`은 전경을 재검사한다. 이미 보이는 고정 패널은 `place_panel`이 실패하면 `sync_fixed_windows`가 숨긴다. `FixedMove`와 `NextTick`으로 실패 후 표시 상태와 재측정을 추가했다. |
| `app/ui/anoints`, `app/ui/cheatsheets`, `app/ui/map_tracker`, `app/ui/notepad` | `place_in_foreground`를 쓰는 `Anoints`와 `Alarm`은 최초 배치 전과 표시 직전에 전경을 확인한다. 성유의 창 두 개 중 하나만 추적한다. |
| `app/ui/gem_cut`, `app/ui/gem_links`, `app/ui/toast` | `Gem`과 `Notice`는 `place`로 최초 표시를 결정한다. `ToastTimed`와 `ToastPrompt`는 `NoticeWindows::present`의 배치 후 전경 검사, 알림 종류별 다섯 번째 실패 처리와 일괄 숨김까지 검사한다. |
| `app/ui/essence_table`, `app/ui/rune_ninja`, `app/ui/guide_hint`, `app/ui/lab`, `app/ui/stash_ninja` | `check_initial_overlay_placement`를 직접 호출하거나 `try_initial_show`를 거친다. `OneShot`은 실패한 창을 닫는다. 후속 폭 변경이나 가격 창 간 순서는 제외한다. |
| `app/app/coordinator/overlays`, `app/app/coordinator/qol`, `app/app/coordinator/lifecycle`, `app/app/coordinator/tray` | `apply_qol_settings`가 대기·보유를 취소할 수 있다. `run`은 패널 동기화 뒤 `sync_tray`를 호출한다. `menu_state`는 연결 시 소유 상태를 쓰므로 `ReconcileTray`는 숨겨진 창에도 닫기 메뉴를 허용한다. |
| `app/tray` | `TooltipStatus::sync`는 상태와 게임이 모두 같고 실패 후 5초 미만일 때만 재시도를 미룬다. 마지막 성공 값으로 돌아오면 재시도 기록을 지운다. `SetTooltip`은 호출 여부와 결과를 따로 남긴다. |

## 활성 속성과 반례

`PlacementProgress`는 상태를 바꾸는 다음 단계가 계속 가능하면 언젠가 실행된다는 약한 공정성을 전제한다. 첫 실측 실패 후 재측정과 예약된 배치 처리의 완료를 검사한다. 요청 두 건, 처리 중 추가 요청 한 건 이내다. 실제 시계 진행이나 창 표시 성공을 요구하지 않는다. 후속 요청은 예약 코드가 처리할 수 있는 경계 사례이며, 특정 네이티브 콜백에서 항상 발생한다는 뜻은 아니다.

전체 설정은 4,562개, 최초 표시 흐름은 240개의 서로 다른 상태를 방문했다. 흐름 설정은 이동·재시도 틱·트레이 툴팁·지연 대기열·여러 알림 처리를 제외한다. 사본을 한 번에 한 곳씩 바꿔 다음 반례를 얻었다.

- 두 번째 요청을 버리면 `ReplacementPossible`, 숨김 뒤 요청을 남기면 `HiddenCancelsMove`, 고정 패널 이동 실패를 무시하면 `FixedMoveRequiresMatch`가 위반된다.
- 대기 중 같은 키를 재호출하면 `NoEarlyTooltipRetry`, 게임을 무시하고 상태만 비교하면 세 번째 상태에서 `TooltipRetryPolicy`가 실패한다.
- `FlushRetry`를 정지로 바꾸면 전경을 잃은 뒤 일곱 번째 상태부터 멈추는 실행을 `PlacementProgress`가 거부한다.

## 2차 감사에서 확인한 알림 수명

- `app/src/session/mod.rs::UiNotice::is_transient`는 버튼이 없거나 설정 바로 가기 하나인 경우다. 응답을 기다리는 알림은 다섯 번 실패해도 남고 만료 시각이 없다. `ui/toast.rs::Entry::record_open_failure`의 5 이상은 5로 묶었다.
- `NoticeQueue::push`가 같은 키를 바꾸면 ID가 달라지고 시각과 실패 수가 초기화된다. 교체 전 창이 아직 보일 수 있다. `NoticeWindows::choose`는 보이는 창을 확인하고 `NoticeQueue::choose`는 현재 ID와 액션을 다시 확인한다. 두 세대에서 취소, 재등록과 늦은 클릭을 비교한다.
- `sync`는 기한이 된 항목을 만료시키고 창 크기가 달라졌거나 유효하지 않은 ID의 창을 먼저 닫는다. 재생성 실패도 센다. `present`는 배치할 곳이 없으면 숨기고, 배치 직후 전경을 잃으면 먼저 보인 창까지 숨긴다. 이때 실패 수와 만료 시각은 그대로다. 전경 유지 시 처음 표시한 순간에만 기한을 정한다. 표시 중 위로 올리기 실패나 기한이 이미 있는 항목의 재배치 실패는 횟수에 넣지 않는다. 위로 올리기 실패는 `TransientPlacement::Hidden`으로 기록한다. `toast.visible`은 `is_visible()`이 보고하는 값으로, 그때 운영체제가 실제로 창을 숨겼는지는 알 수 없다.
- [기한 비교](../../../crates/app/src/ui/toast.rs#L401)에서는 현재 시각이 기한보다 작을 때만 항목을 유지한다. `ToastSample`은 [동기화 시작](../../../crates/app/src/ui/toast.rs#L724)에서 기한 없음, 직전, 정각, 직후를 구별한다. 그 시각을 처리할 때까지 다른 동기화나 클릭이 끼어들지 않는다. `ToastExpires`는 정각이나 직후라면 전경이 아니어도 해당 항목과 창을 정리한 뒤 반환하는지 확인한다. 정각에도 남기는 변이는 이 속성에, 직전에 지우는 변이는 `ToastQueuePolicy`에 걸렸다.
- `ToastReturns`는 진행 중인 한 번의 호출을 계속 처리한다는 전제다. `ToastResolves`는 기한을 정하거나 실패 횟수를 셀 기회가 계속 주어질 때만 일시 알림의 대기가 풀리는지 확인한다. 실제 시계, 다시 전경이 될 때까지의 시간, 다른 창의 알림 내용과 사용자 응답은 가정하지 않는다.
- 이전 ID 허용, 응답 대기 항목 삭제, 기한 재설정, 만료 분기 제거, 다른 창 숨김 생략, 전경 재검사 무시, 올리기 실패 무시는 안전성 반례다. 숨김을 막거나 계속 실패해도 횟수를 올리지 않으면 각각 `ToastReturns`, `ToastResolves`가 위반된다.
