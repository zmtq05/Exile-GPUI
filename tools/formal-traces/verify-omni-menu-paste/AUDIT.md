# 만능 키, 메뉴와 붙여넣기 코드 대조

`2150aa53`에서 지정한 26개 경로를 읽었다. [코어 실행 30건](README.md)은 화면 목록과 입력 대상 판정을 재생한다. 다음 표의 앱, 워커, OS 동작은 소스와 모델로 대조했다.

| 경로 | 구현과 검증 범위 |
| --- | --- |
| `app/app/mod`, `app/app/coordinator/menu/mod` | `accepts_action`과 `game_foreground`가 연결, 활성 세대와 실제 전경을 확인한다. `handle_hook`은 누름과 대기에 모드 번호를 확인한다. `OmniTarget::validate`는 구매·즉시 붙여넣기에 지역과 모드, 구매에 현재 프로필까지 검사한다. ESC 닫기는 전경이 바뀌었어도 `scene.contains`로 현재 대상을 찾는다. |
| `app/app/coordinator/menu/omni_input`, `app/omni/press` | `handle_omni_input`이 맵과 트리를 먼저 닫고, 검색이나 링크가 이미 열려 있으면 닫기만 한다. `Press`는 링크가 없는 경우를 다룬다. `decide_by`와 `decide_screen`에서 아이템, 빈 복사, 젬, 특수 화면과 길게 누르기 순서를 확인했다. `omni_effect`가 완료된 캡처 문맥을 검사한다. 오류 응답이어도 구매는 가능하다. |
| `app/omni/search`, `app/app/coordinator/menu/effects` | `capture_result`는 활성 목록의 표시 가능 항목이 0개면 안내, 1개면 `PasteNow`, 여러 개면 검색 메뉴를 선택한다. `single`과 `EffectMatchesTarget`이 한 건의 즉시 붙여넣기와 구매 시 기존 메뉴와 감시의 유지 여부를 검사한다. 효과를 적용하기 전 차단과 제출 이후의 실패는 구분한다. 실제 휠과 전송은 [휠 감사](../wheel-paste-acquire/AUDIT.md)에서 다룬다. |
| `app/omni/mod`, `app/app/coordinator/menu/search` | `pick_search_opening`은 번호가 맞으면 문맥을 얻기 전에 메뉴를 닫는다. 항목 선택과 제목줄 닫기는 세대와 열기 번호를 모두 확인한다. `sync_search_dismissal`은 배치 실패와 훅 준비 실패를 구분한다. `handle_worker_result`는 보정 응답을 먼저 분배하고 나머지 감지와 복사 응답에는 전경, 세대와 요청 번호를 검사한다. `StaleReply`에 중복과 지연 도착을 추가했다. |
| `app/app/coordinator/calibration`, `app/app/coordinator/menu/calibration` | `take_reply`는 번호가 같은 만료 요청도 소비한다. `handle_calibration_reply`는 캡처 종류, 유효 기한, 현재 대상, 화면 문맥과 크기를 확인한다. `MatchedCalibrationReplyConsumesRequest`는 수신까지 검사한다. 편집기 생성은 범위 밖이다. |
| `app/app/coordinator/attachment`, `app/app/pumps`, `app/app/coordinator/lifecycle` | `hook_pump`가 전경 이탈 세대를 먼저 바꾼다. `detach_game`은 캡처와 떠 있는 창을 정리한다. `run`은 연결 확인 후 `drain_inputs`에 앞 회차의 완료 결과를 전달한다. `Inbox::wait`가 명령을 우선한다. `CursorExit::left`는 좌표가 없으면 진입 상태를 유지하고 처음 나갈 때 검색을 닫는다. |
| `app/app/coordinator/menu/commands`, `app/app/item_menu`, `app/app/coordinator/menu/overlay_inputs` | 긴 채팅 매크로는 기존 메뉴들을 닫고 아이템 감시를 준비한다. `take_dismissed_item_menu`는 만능 키 누름과 전경 이탈 때 준비 중인 창도 닫는다. `sync_item_menu_placement`는 측정 뒤 감시를 켜고 표시한다. `handle_item_menu_pick`은 배치, 창 ID, 범위 안의 행, 전경과 세대를 확인한다. `RejectedPick`은 검색에 이 행 검사를 적용하지 않는다. |
| `app/app/windows`, `app/app/coordinator/overlays`, `app/app/coordinator/hold_view` | `show_map_info`가 이전 맵과 아이템을 먼저 닫는다. `finish_map_info_open`은 열기 성공 뒤에 검색을 해제하고, 다시 보기라면 만능 키도 취소한다. `FailedRecall`은 실패 시 검색, 커서 진입과 요청을 유지한다. `ready_hold_views`가 링크·대기 중인 붙여넣기·휠·맵 부재를 거른다. `end_hold_view`는 직접 다시 연 맵을 닫지 않는다. |
| `app/ui/map_info`, `app/app/menu_widget`, `app/app/coordinator/panels` | `MapInfoWindow::place`는 누르고 보는 맵의 감시를 한 번만 켠다. 다시 배치한 일반 맵은 재준비한다. `OpenMenuWidget::place`에는 기본 모드가 필요하다. `scene`은 고정 검색창이 열기 번호를 잃으면 ESC를 끈다. 링크가 없거나 게임이 뒤로 간 경우에도 유효한 링크 요청은 맵부터 닫는다. |
| `platform/hook/controls`, `platform/hook/keyboard`, `platform/hook/mouse`, `core/input/scene` | `MenuWatch`의 번호, 영역과 바깥 클릭 설정을 함께 읽는다. 왼쪽 누름은 공유 메뉴, 다른 버튼도 빠른 메뉴의 바깥 클릭을 보낸다. `Scene::escape`는 맨 앞에서부터 찾는다. 누를 때에는 모드와 메뉴가 영향을 주고 기한과 수신 시에는 `escape(false)`로 다시 확인한다. `DeadlineOwner`가 이 차이를 검사한다. `StashUncovered`는 이미 게시한 화면의 영역만 검사한다. 게시 전 네이티브 감시는 [훅 감사](../verify-win32-hook-capture/AUDIT.md)에서 다룬다. |

## 반례와 활성 조건

- 영역이나 현재 구매 프로필 확인을 빼면 잘못된 효과가 기존 메뉴를 닫는다. 항목 인덱스·창 번호·캡처 ID 누락, 중복 복사, 오래된 맵 링크 수락도 검출했다. 거부한 입력은 `ignored`만 바뀐다.
- 검색 유지 실패, 휠 도중 맵 미리보기, 배치 전 아이템 위에 빠른 메뉴 열기, 기한에 앞쪽 젬 링크 무시, 빠른 메뉴 아래 창고 클릭 허용을 각각 검사했다. 링크가 없을 때 창을 그대로 남기면 상태 변화가 없어 동작 속성만으로 잡기 어렵다. `LinkFallbackAvailable`은 실제 닫기 전이의 존재도 검사한다.
- `JoinProgress`는 복사를 받거나 취소될 때까지, 이후 남은 캡처·누름 판정이나 취소까지, 전경 이탈 후 정리까지를 나누어 검사한다. 계속 가능한 서비스는 결국 실행된다고 가정한다. 새 누름이 이전 요청을 대체할 수 있다. 복사 처리를 없애면 메뉴 준비와 배치 실패를 반복하는 순환이 나온다. 나머지 응답 처리나 전경 정리를 없애도 무한 정지 반례가 나온다. 명령 폭주, 응답하지 않는 워커, 사용자가 키를 놓지 않는 경우의 기한은 보장하지 않는다.

## 2차 감사에서 확인한 ESC 전달

`hook/keyboard.rs::handle_key`가 누를 때 `scene.escape(menus_open)`으로 대상을 잡고 `Dispatcher::widget_escape`가 입력을 받아야 `HookEvent::Close(id)`를 보낸다. `coordinator/menu/mod.rs::close_surface`는 받는 순간 `scene.contains(id)`만 요구한다. 전경 PID가 바뀌거나 다른 창이 올라와도 같은 ID라면 닫는다. `panels.rs::scene`이 검색창에 현재 열기 번호를 부여하고 `MenuState::close_search_opening`이 번호를 다시 확인한다.

각 종류마다 두 번 열고 ESC 입력을 두 건까지 보류한다. [메뉴 큐](../../../crates/app/src/app/coordinator/mod.rs#L405)의 길이는 제한이 없다. 이 모델에서 접수를 거절하는 주체는 [훅](../../../crates/platform/src/hook/dispatch.rs#L430)이다. 같은 키를 한 번 놓고 다시 누르면 먼저 보낸 닫기가 처리되기 전에도 두 번째 요청이 들어올 수 있다. 두 건이 쌓이면 순서대로 비운 뒤 새 입력 묶음을 받는다. 무제한 연타나 다른 발신자와의 상대 순서는 제외한다.

두 번째 대상을 첫 번째로 덮어쓰거나 첫 번째 처리 후 두 번째까지 버리면 `DelayTargetOnly`가 실패한다. 번호 비교를 없애거나 현재 맨 앞 창인지 또는 게임 전경인지를 추가로 요구하면 `DelayTargetOnly`가 실패한다. 처음 실험에서는 전달 동작을 전이 목록에서 빼도 그 동작을 공정성 가정에 남겨 반례가 없었다. `DelayReturns`가 실제 전이 목록에 있는 전달에만 공정성을 적용하도록 고쳤다. 같은 변형에서 무한 정지 반례를 확인했다. 전경 정리까지 실행하면 큐의 요청도 관찰할 창이 없어 검사 구간을 마친다.

`JoinProgress`의 복사·캡처·전경 정리에도 실제 `Next`의 전이만 공정성 조건에 넣었다. 복사 정의를 그대로 두고 `ImmediateNext`에서 호출만 지우면 이전에는 통과했지만 변경 후에는 흐름 설정에서도 정지 반례가 나온다.

`DelayNext` 내부에 전달이 있어도 상위 `Next`가 대기 중인 ESC 처리를 막으면 창이 닫히지 않는다. `DelayReturns`의 공정성을 최종 `Next`에 한정해 대기 중에 정지만 허용하는 변형도 검출했다.
