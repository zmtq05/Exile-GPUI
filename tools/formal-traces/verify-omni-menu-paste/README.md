# ESC 대상과 열기 번호

| 코어 실행 | 모델 전이와 상태 | 관측값 |
| --- | --- | --- |
| `Surface::new`, `Scene::new` | `ShowItemMenu`, `CopyResult`, `PlaceMap`, `MapHookFailed`, `ShowEscapeWidget`, `EscapePlacementFailed` | `has_item_menu`와 해당 열기 번호의 `contains` |
| `Scene::escape(other_mode \|\| has_item_menu)` | `SurfaceEscape`, `EscapeDismiss`, `CloseEscapeWidget` | 대상 종류와 열기 번호. `m.escFront`와 실제 `raised` 순서를 대조한다. |
| `Scene::escape(false)` | `DeadlineOwner`, `LongEscape` | 기한에 앞쪽의 젬 링크가 ESC 대상이 되면 빠른 메뉴를 열 수 없다. 모드 변경 시도와 배치 실패 후 재시도도 재생한다. |
| `Scene::stash_uncovered` | `StashUncovered`, `IgnoreSurface` | 같은 사각형에 겹친 창, 왼쪽 위와 오른쪽 아래 경계, 누르고 있는 맵을 닫은 뒤의 차단 여부 |
| 열기 번호가 없는 검색창의 `Escape::Never` | `EscapeOwner(m, "never", FALSE)` | 검색을 다시 열기 전까지 표시가 남아도 공유 메뉴와 ESC 대상에서 제외한다. |
| 누를 때와 수신할 때의 `Scene::escape`, `Scene::contains` | `DelayShow`, `DelayPress`, `DelayWithdraw`, `DelayDeliver` | 수신 직전의 전체 ID 일치 여부와 전달 전후의 공유 메뉴 유무, 앞 창의 종류와 열기 번호 |
| 앞선 ESC 대상의 `Scene::contains` | `IgnoreSurface`, `StaleSurfaceKeepsOpening` | 같은 종류를 다시 연 경우와 열기 번호가 같지만 종류가 다른 경우를 모두 거절한다. |

`first`는 성유 창, `after`는 젬 링크·치트시트·가이드 선택, `never`는 알림이다. 기본 모드의 `AfterMenus`는 공유 메뉴가 없을 때만 받는다. 메뉴가 보인 뒤 휠이나 트리 모드로 전환한 상황은 `otherMode`로 구분한다. 키를 누르는 동안만 보이는 맵과 바깥 클릭 감시에 실패한 맵도 ESC 대상이다.

Rust에서 창 표시, 닫기, 열기 번호와 실패 조건은 입력으로 설정한다. ESC 대상은 코어 호출로 결정하고 다음 입력의 창 목록에서 그 대상만 뺀다. 메뉴 준비, 만능 키 누름과 복사 결과, 훅 설치, 실제 창 닫기는 모델의 전이다. 화면 캡처나 OS 창을 실행하지 않는다.

`Covered`는 모두 상호작용 가능한 창을 (1, 1)에 20×20 크기로 겹쳐 놓는다. TLC가 좌표로 영역 안팎을 독립적으로 판정한다. `Dormant`와 `Covered`는 창을 바꾸지 않고 `ignored`만 뒤집어 표본을 구분한다. [코드 대조와 활성 조건](AUDIT.md)에 OS 경계와 추가 검사를 정리했다.

## ESC가 대기하는 동안 창이 바뀔 때

`delay_search_behind_widget`과 `delay_widget_behind_map`은 다른 창이 앞에 올라온 뒤에도 처음 고른 창이 있으면 그 창만 닫는다. `delay_search_again`, `delay_widget_again`, `delay_same_number`는 종류 또는 열기 번호가 다른 창을 보존한다. `delay_cancelled`는 먼저 닫은 맵의 메시지를 무시하고 다음 맵을 연다.

클릭 감시 설치 실패와 ESC 전송 거절은 독립 입력이다. `delay_rejected`는 클릭 감시가 없는 맵에서 ESC 접수를 한 번 거절한 뒤 다시 시도한다. `delay_pid_lost`는 누름과 전달 사이에 전경 PID가 바뀌고 창 정리는 아직 실행되지 않은 경우다. 두 경우 모두 실제 판정은 core의 `Scene`에서 읽는다. 큐와 전경, 창을 닫아 다음 장면을 만드는 동작은 시험 입력과 모델에 속한다.

두 번째 누름은 자동 반복이 아니라 한 번 뗐다가 다시 누른 입력이다. `delay_two_owners`는 검색과 빠른 메뉴의 순서를, `delay_duplicate`는 같은 맵을 두 번 닫을 때 새로 연 맵이 남는지 확인한다. `delay_first_stale`은 앞선 요청이 만료돼도 뒤의 요청이 유효한 경우다. `delay_second_rejected`는 두 번째 입력이 훅에서 거절돼도 첫 요청이 살아 있는지 검사한다. 첫 요청 처리 뒤에는 보류한 ID를 앞에 두고 장면에서 존재 여부를 다시 읽는다.
