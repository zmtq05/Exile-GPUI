# 휠과 획득의 관측 범위

| Rust 실행 | 모델의 전이와 관측값 |
| --- | --- |
| `Entry::first`, `render` | `Pick`에서 처음 제출한 커서의 페이지와 수치, 렌더링 성공 여부를 비교한다. |
| `Entry::wheel`, `far_end`, `render` | `Adjacent`로 항목 안에서 이동할 수 있는지 확인한다. `Scroll` 또는 `SkipLongString`에서 방향을 고정하고 `Moved`와 제출 여부를 비교한다. 숫자 범위는 5부터 7까지다. 문자열 길이는 한글 250자와 251자를 쓴다. |
| `Scene::digit`, `DigitRow::first(1)` | `ShowPopup`, `GrantDigits`, `BeginHide`에서 구매 ID와 두 번째 숫자 및 조합 키의 소유 여부를 확인한다. 표시 실패 후 재시도와 닫기를 포함한다. |
| `acquire::plan`, `Candidate::reward_offer` | 같은 보상을 요청한 두 젬의 사전순 결과를 `ReserveGem`으로 재생한다. 각 젬의 실제 안내 행 수와 선택 가능한 보상을 모두 검사한다. 이전 청구자가 없거나 첫째·둘째·계획 밖의 젬인 경우, 이번 계획에서 이미 배정한 보상과 이전 청구를 구별한다. |

[소스 대조와 반례](AUDIT.md)에 모드 번호와 지역 변경의 경계를 기록했다. Rust 재생은 `context.guard = "free"`인 경로다. `Environment`는 작업자의 정상 전송, 수동 창 배치, 전경 재확인, 표시 확정과 닫기 요청에 한해 원본 액션을 진행한다. 해당 단계는 Rust 관측값을 소비하지 않는다. 앱과 Win32는 실행하지 않는다. 검색 항목 간 이동, 여러 창의 키 경합과 작업자 취소 경쟁은 이 트레이스의 범위 밖이다.
