# ESC 대상과 열기 번호

| 코어 실행 | 모델 전이와 상태 | 관측값 |
| --- | --- | --- |
| `Surface::new`, `Scene::new` | `ShowItemMenu`, `CopyResult`, `PlaceMap`, `MapHookFailed`, `ShowEscapeWidget`, `EscapePlacementFailed` | `has_item_menu`와 해당 열기 번호의 `contains` |
| `Scene::escape(other_mode \|\| has_item_menu)` | `SurfaceEscape`, `EscapeDismiss`, `CloseEscapeWidget` | 대상 종류와 열기 번호. `m.escFront`와 실제 `raised` 순서를 대조한다. |
| 앞선 ESC 대상의 `Scene::contains` | `IgnoreSurface`, `StaleSurfaceKeepsOpening` | 같은 종류를 다시 연 경우와 열기 번호가 같지만 종류가 다른 경우를 모두 거절한다. |

`first`는 성유 창, `after`는 젬 링크·치트시트·가이드 선택, `never`는 알림이다. 기본 모드의 `AfterMenus`는 공유 메뉴가 없을 때만 받는다. 메뉴가 보인 뒤 휠이나 트리 모드로 전환한 상황은 `otherMode`로 구분한다. 키를 누르는 동안만 보이는 맵과 바깥 클릭 감시에 실패한 맵도 ESC 대상이다.

Rust에서 창 표시, 닫기, 열기 번호와 실패 조건은 입력으로 설정한다. ESC 대상은 코어 호출로 결정하고 다음 입력의 창 목록에서 그 대상만 뺀다. 메뉴 준비, 만능 키 누름과 복사 결과, 훅 설치, 실제 창 닫기는 모델의 전이다. 화면 캡처나 OS 창을 실행하지 않는다.
