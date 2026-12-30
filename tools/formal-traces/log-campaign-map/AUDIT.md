# 로그와 시간 기록 코드 대조

Rust 기준은 `2150aa53`이다. [실행한 core 전이](README.md)와 플랫폼·앱의 정적 대조를 구분한다. 원본 모델은 서로 독립인 시나리오를 사용한다.

| 소스 | 확인한 동작과 판정 |
| --- | --- |
| `core/log/tail`, `platform/log_reader` | `next_offset`과 `seek_tail`은 교체·잘림·검사 지점 불일치에서 부분 줄을 버린다. `read_chunk`는 줄 첫 바이트의 세대를 보존한다. `dispatch_chunk`가 멈춤 또는 세대 불일치 때 전송하지 않는지 `DispatchHonorsGeneration`으로 확인한다. 전송 직후 경쟁은 제외한다. |
| `core/log/parse`, `core/map_tracker` | `parse_line`의 지역 시드 유무와 이름만 있는 알림을 구분한다. `finish_active_generation`은 현재 판과 다르거나 이미 끝났으면 거부한다. `FinishRequest`에서 이때 맵, 기록 수, 완료 시드 목록이 변하지 않아야 한다. 로그 종료 시 `finish_active`는 수동 종료와 달리 시드를 넣지 않는다. |
| `core/timer`, `app/session/campaign`, `app/app/coordinator/tray` | `CampaignClock::sample`은 이전 표본이 전경일 때만 시간을 더한다. `MapClockFollowsPreviousFocus`와 `MapSamplePrimesNextInterval`이 전경 이탈과 복귀를 나누어 검사한다. `toggle_log_pause`는 멈추기 직전 한 번 정산하고 `sync_log_pause`가 리더를 갱신한다. |
| `app/app/coordinator/attachment`, `app/app/coordinator/map_tracker` | `LogCutoff::stop`은 읽기 종료 전후로 두 번 `replay`한다. 각각의 처리에서 늦은 지역 줄도 세션에 적용하되 분할 전에 종료 시각을 사용한다. 5초에 닫고 7초에 지역 줄이 온 경우를 `LateAreaSplitsAtCutoff`에 추가했다. |
| `app/app/coordinator/menu/logs`, `app/app/pumps` | `handle_session_log`와 `apply_sampled_log_event`에서 지역과 접속 줄의 시계 표본이 세션 반영보다 먼저다. 다른 연결의 로그는 표본 없이 전달한다. `campaignSampled`는 입력 시각을 넘겼다는 뜻이며 실제 시간 가산과 구별한다. |
| `app/app/mod`, `app/app/coordinator/settings_apply` | `Inbox::retain_commands`는 시작 시점의 개수까지만 검사한다. 로그 경로 변경 시 펌프를 버리고 `discard_log`와 `suspend_for_new_log`를 호출한다. `InspectNext`와 `ConnectLogin`은 순서와 보류를 따로 다룬다. |
| `app/session/guide`, `app/session/follow`, `app/session/mod`, `app/session/edits` | `apply_log`에서 이름에 따라 `follow_character`가 사본을 확정하거나 되돌린다. 활성 슬롯 삭제 시 `begin_login`, 수동 편집 시 `confirm_login`이다. `owns_character`는 미확정 캐릭터의 파티 사망을 구분하지 못한다. |
| `app/app/coordinator/mod`, `app/app/coordinator/lifecycle` | 세션 관찰자와 종료 경로의 `enqueue_campaign_runs`는 `take_campaign_runs`로 보류가 풀린 행만 큐에 넘긴다. `FinishedRunHasOneOutcome`은 행의 귀속을 검사한다. 디스크 반영은 별도 저장 모델의 범위다. |

## 활성 속성과 반례

`DrainProgress`는 상태 변화가 가능한 작업이 계속 남으면 언젠가 한 단계 진행한다는 약한 공정성 아래에서 완료된 로그 청크, 명령 검사, 종료 처리, 고정된 시간 재생이 비워지는지 검사한다. 대기 중 겹칠 수 있는 멈춤 전환과 새 명령에는 상한이 있다. 파일이 새 데이터를 보낸다거나 이름이 반드시 도착한다고 가정하지 않는다.

1차 감사에서 서로 다른 상태 9,218개를 방문했다. 시작 스캔과 원본 파일 재확인을 추가한 모델은 9,231개다. 전송 시 멈춤을 무시하거나, 과거 세대로 현재 판을 끝내거나, 전경 여부를 현재 표본만으로 계산하거나, 마감 뒤 시각을 그대로 쓰는 네 가지 변이를 모두 검출했다. `DepartureStep`을 제거하면 세 번째 상태에서 정지한다.

`MAX_FINISHED_SEEDED_INSTANCES`는 64다. `FinishCacheInOrder`는 연속한 시드를 종료한 건수에서 마지막 64개를 계산해 저장된 순서와 대조한다. `FinishCacheAtCapacity`는 보관 중인 시드가 막히고 밀려난 시드와 다른 지역의 같은 시드는 새 판을 열 수 있는지 검사한다. 용량을 63으로 줄이거나 가장 최근 항목을 버리면 각각 64번째와 65번째 종료에서 실패한다. 조회한 키를 맨 뒤로 옮기거나 지역을 무시하거나 보관 중인 두 번째 시드를 허용해도 실패한다. 로그 종료 시 완료 시드 집합에 추가하면 `LogCloseKeepsCache`가 실패한다. 이 경계 검사는 한 지역에서 차례로 수동 종료한 뒤 재진입을 시도하는 순서에 한정한다.

## 로그 반례의 도달 가능성

**세 반례 모두 합성 로그를 실제 코어에 넣어 재현했다.** 이름 반례 두 건이 성립하려면 이미 입력에 늦은 알림이 있어야 한다. 시드 없는 판은 수동 종료 뒤 새 판으로 열리지만 종료한 인스턴스에 돌아온 것인지는 판별할 수 없다. 세 건 모두 제품 코드의 결함으로 단정할 근거가 부족해 구현을 유지했다.

아래에서 A·B·C는 차례로 새로 생성된 맵, a·b·c는 그 맵에서 보냈다고 **가정한** 첫 이름 알림이다. T는 마을 생성, L은 로그인 연결, U는 시드를 읽지 못한 같은 지역·레벨, F는 현재 판의 세대로 요청한 수동 종료다. [원본 모델](../../../.agents/skills/log-campaign-map/spec/LogCampaignMap.tla#L488)을 임시 복사해 `INIT Init`, `NEXT Next`와 표의 `INVARIANT` 하나씩을 실행했다. 세 실행은 모두 해당 규칙 위반으로 종료 코드 12를 냈다. 상태 번호에는 초기 상태와 시나리오 선택이 포함된다. [기본 설정](../../../.agents/skills/log-campaign-map/spec/LogCampaignMap.cfg)은 그대로 유지했다.

| 진단 규칙 | 원본 TLC와 코어에서 확인한 경로 | 판정 |
| --- | --- | --- |
| `NameOriginAfterTown` | 6번째 상태의 최단 경로는 `A L B a`다. `ConnectLogin`과 `LeaveMap`이 모두 `nameAfterLeaving`을 세운다. 코어가 PoE2의 `G_Endgame_Town`을 [`Town`으로 분류하는지](../../../crates/core/src/map_tracker.rs#L444) 확인하고 `A T B a b`도 실행했다. | L과 T에서 A의 이름 대기가 지워지고 B가 열리면 새로 대기한다. a가 B의 표시 이름을 바꾸고 b는 무시된다. a가 이탈 전이나 이탈 직후 B보다 먼저 오면 b를 채택한다. 게임이 a를 B 뒤에 썼는지는 미확인이다. |
| `NameOriginAfterThirdGeneration` | 7번째 상태에서 `A B a C b`가 위반한다. B를 열 때 A의 대기 세대가 남아 a를 버리면서 대기를 소모한다. C가 새로 대기하므로 b가 C의 표시 이름을 바꾸고 c는 무시된다. | 세 생성과 세 알림이 각각 순서를 지키고 알림은 자신의 생성 뒤에 온다고 두었다. 가능한 다섯 순서 중 `A B a C b c` 한 경우에만 위반했다. 두 번의 지연이 모두 입력에 필요하다. |
| `FinishedUnseededInstanceNeverReopens` | 5번째 상태에서 `U F U`가 두 번째 판을 열었다. 기록 대기 행은 한 개다. `U U F`는 1세대 한 판만 끝냈고 시드가 같은 `A F A`는 재개하지 않았다. | 다시 여는 동작은 도달 가능하다. U는 같은 지역·레벨을 나타내는 추상 키다. 두 번째 U가 같은 게임 인스턴스였다는 주장은 이 키만으로 입증할 수 없다. |

세 맵의 다른 네 순서는 `A a B b C c`, `A B a b C c`, `A a B C b c`, `A B C a b c`다. 현재 세대의 알림을 채택하거나 기본 이름을 유지했다. 판 번호, 지역 ID, 이름, 알림으로 값이 바뀌었는지, 완료 수를 구별했다. 잘못 귀속된 이름은 [판을 마칠 때](../../../crates/core/src/map_tracker.rs#L1354) 기록의 `name`으로 복사될 수 있다. 이 실험은 디스크에 쓰지 않는다.

### 파서에서 확인할 수 있는 정보

- [`TailState::on_bytes`](../../../crates/core/src/log/tail.rs#L52)는 LF까지 기다려 CR을 제거하고 완성된 줄을 입력 순서대로 낸다. [`parse_line`](../../../crates/core/src/log/parse.rs#L101)은 헤더 뒤의 본문을 읽는다. `Connected to` 뒤 첫 대상에 `.login.`이 있으면 L이다. `[INFO Client 1] : 절벽에 진입했습니다.`에서 [`AreaEntered`](../../../crates/core/src/log/parse.rs#L193)에 남는 값은 이름뿐이다. 시각·지역 ID·시드·판 세대는 없다. 채팅과 마침표가 빠진 문장은 이 알림이 되지 않는다.
- [`parse_area`](../../../crates/core/src/log/parse.rs#L157)는 유효한 지역과 레벨 뒤에 ` with seed `와 십진수 `u64`가 오고 숫자 다음이 끝 또는 공백이면 시드를 읽는다. 시드가 없거나 `unavailable`, `42x`, `18446744073709551616`이면 생성은 전달하고 시드는 `None`이 된다.
- [`MapTracker::on_log`](../../../crates/core/src/map_tracker.rs#L1142)는 새 판에서 비어 있는 대기 세대만 채운다. 마을과 로그인은 이를 비우고, 이름 알림은 비교 전에 한 번 꺼낸다. 비교 대상은 대기 세대와 현재 판의 세대다. [데이터 팩 이름을 로그 이름으로 갱신하는 기존 계약](../../../crates/core/tests/core/map_tracker.rs#L225)도 있다. 이름 문자열 일치만 강제하면 이 갱신을 거부하고 같은 지역의 다른 인스턴스도 구분하지 못한다.
- [시드 없는 키](../../../crates/core/src/map_tracker.rs#L835)는 진행 중인 판의 지역과 레벨을 비교하는 데 쓴다. [`finish_active_generation`](../../../crates/core/src/map_tracker.rs#L1329)은 세대가 맞을 때만 종료하고 시드가 있는 키만 최대 64개 보관한다. [PoE2 데모](../../replay/poe2-maps.txt)에서 같은 맵의 시드는 101, 101, 202이고 진입 이름은 같다. [대조 실험](../../../crates/core/tests/formal_traces/log_campaign_map/stream.rs)은 첫 판을 끝내고 두 번째와 세 번째 방문을 각각 입력한다. 원본은 101만 막는다. 시드를 제거하거나 파싱에 실패하는 값으로 바꾸면 세 방문의 생성·진입 이벤트 쌍이 동일해지고 두 경우 모두 열린다. U를 무조건 캐시하면 원래 시드가 202였던 새 판까지 막게 된다.

### 이벤트가 전달되는 순서

| 구간 | 확인한 코드와 순서 |
| --- | --- |
| 읽기와 발행 | [단일 리더](../../../crates/platform/src/log_reader.rs#L58)가 [`dispatch_chunk`](../../../crates/platform/src/log_reader.rs#L316)에서 한 줄의 전송이 끝나야 다음 줄로 간다. 채널이 가득 차면 기다리고 취소 시 남은 줄을 버릴 수 있다. `LastLine`은 청크의 이벤트 뒤에 보낸다. |
| 펌프와 메뉴 | [연결별 채널과 펌프](../../../crates/app/src/app/coordinator/attachment.rs#L742)는 용량 1,024의 채널 하나를 쓴다. [`log_pump`](../../../crates/app/src/app/pumps.rs#L572)가 `recv` 후 `try_recv` 순서로 [무제한 메뉴 채널](../../../crates/app/src/app/coordinator/mod.rs#L405)에 보낸다. 강제 그리기는 다음 수신을 늦춘다. 로그 시각은 디버그 표시에 쓰며 정렬하지 않는다. [`async-channel`](../../../Cargo.lock#L272)과 [`concurrent-queue`](../../../Cargo.lock#L901)는 모두 2.5.0이다. 해당 버전의 송신은 큐의 뒤에 넣고 수신은 앞에서 꺼낸다. |
| 명령과 맵 | [`Inbox`](../../../crates/app/src/app/mod.rs#L514)는 이미 받은 `ready`의 앞부터 꺼낸다. 검사 시 남긴 명령은 채널에서 새로 받은 명령보다 앞에 둔다. [메뉴 루프](../../../crates/app/src/app/coordinator/menu/mod.rs#L182)는 [`handle_tracking_input`](../../../crates/app/src/app/coordinator/menu/logs.rs#L11)을 기다린다. [`track_input`](../../../crates/app/src/app/coordinator/map_tracker.rs#L584)이 세션보다 먼저 실행되며 추적이 켜져 있고 연결이 같고 멈추지 않았을 때 [생성·진입·로그인 이벤트를 그대로 넘긴다](../../../crates/app/src/app/coordinator/map_tracker.rs#L132). |
| 수동 종료 | [현재 판이 있으면](../../../crates/app/src/ui/map_tracker.rs#L1436) 시드나 이름 알림 없이도 종료 버튼이 표시된다. [첫 클릭](../../../crates/app/src/ui/map_tracker.rs#L367)에서 그 판의 세대를 [별도 명령으로 같은 메뉴에 보낸다](../../../crates/app/src/app/coordinator/map_tracker.rs#L495). [활성 창·전경·입력 세대 검사](../../../crates/app/src/app/coordinator/map_tracker.rs#L614)를 통과해야 [현재 판을 종료한다](../../../crates/app/src/app/coordinator/map_tracker.rs#L267). 일반 처리 중 F는 이미 메뉴에 든 두 번째 U를 추월할 수 없다. 두 번째 U가 아직 메뉴에 없다면 F를 먼저 넣을 수 있다. |

한 연결에서 같은 파일을 한 번 순차적으로 읽을 때 각 단계는 남은 로그의 상대 순서를 보존한다. 따라서 a가 B 전에 기록됐다면 둘 다 남는 한 B가 a보다 먼저 전달될 수 없다. 별도 복사본에서 리더 채널을 1칸과 2칸으로 줄여 대기가 생기도록 해도 32개 시나리오가 모두 끝났다. TLC가 확인한 상태는 각각 1,765개와 2,089개다.

정상 순서인 `A a T t B b`(t는 마을 이름), `A a L B b`, `A a B b C c`에서 각 줄을 남기거나 버리는 조합 160개를 확인했다. 어느 조합에도 각각의 반례에 필요한 `A T B a`, `A L B a`, `A B a C b` 순서가 남지 않았다. 이 확인에서는 줄이 가리키는 원래 방문을 고정했다.

[세대가 섞인 부분 줄](../../../crates/platform/src/log_reader.rs#L247), [재개 지점 이전의 줄](../../../crates/platform/src/log_reader.rs#L538), [경로 변경으로 버린 입력](../../../crates/app/src/app/coordinator/settings_apply.rs#L147)은 누락될 수 있다. [마감](../../../crates/app/src/app/coordinator/attachment.rs#L200)은 펌프 종료 전후 두 번 [대기 로그를 소비](../../../crates/app/src/app/coordinator/map_tracker.rs#L181)하고 늦은 줄은 지도에 반영하지 않는다. 마감의 `finish_active`는 완료 시드를 추가하지 않는다. `U F U`는 첫 U가 화면용 스냅샷에 반영된 뒤 해당 세대를 수동 종료하고 다음 U를 읽는 순서로 재현했다.

### 판정의 한계

순서 보존은 채택한 줄에만 적용한다. 생성 줄 누락, [파일 교체](../../../crates/platform/src/log_reader.rs#L587)나 [다시 읽기](../../../crates/platform/src/log_reader.rs#L215), 이름이 같은 다른 방문이 있으면 이름만으로 원래 발신 세대를 복원할 수 없다. 이미 읽은 줄이 파일 재작성으로 다시 입력될 수도 있다. 이 경우도 단일 큐가 두 줄의 순서를 뒤집었다는 근거가 되지 않는다.

저장소의 [데모 6개](../../replay/)를 코어로 읽으면 생성 50건이 모두 시드를 갖고 진입 알림 47건은 모두 생성 직후에 온다. [데모 도구](../../dummy-game.ps1#L315)와 [가이드 재생 로그 생성기](../../../crates/datapack-build/src/replay_log.rs#L36)도 생성 줄을 먼저 쓴다. [익명화한 1막](../../../crates/core/tests/fixtures/logs/act1_scene.txt)과 [빌드 도구의 표본](../../../crates/datapack-build/tests/fixtures/log_sample.txt)은 각각 생성 12건과 3건이고 진입·로그인은 없다. [익명화 도구](../../../crates/datapack-build/src/anonymize.rs#L140)가 두 이벤트를 버린다. 이 자료로 실제 게임에서의 지연 여부를 확정할 수 없다.

[로컬 분석기](LOCAL.md)는 실제 로그에서 생성·진입·로그인 순서와 시드 동일성을 비교할 수 있도록 실행별 번호를 매긴다. [합성 검사](test_map_log.py)에서 위 160개 누락 조합 가운데 `A T B b`, `A T t B b`, `A L B b`, `A B b C c`는 알림의 출처를 가리면 반례와 같은 순서였다. 네 경우 모두 팩의 이름과 대조하면 알림은 현재 맵과만 일치했다. 순서 일치와 이름 일치를 따로 기록하는 이유다.

[익명 JSON 재생](REPLAY.md)으로 위 160개 조합을 확인했다. 후보가 없는 156개는 TLC를 실행하지 않았다. 나머지 네 경우에서 팩 이름과 맞는 발신 세대를 가정하면 모두 진단 규칙을 통과했다. 알림을 지연시킨 `A T B a`, `A T t B a`, `A L B a`, `A B a C b`에서 같은 방식으로 비교하면 네 경우 모두 위반했다. 로그만으로는 그 가정이 실제로 성립했는지 판정할 수 없다.

### 후보 앞의 이름 대기

[합성 입력](synthetic-prefix-v1.json)의 첫 후보는 `A L B a`이며 그 앞에 X와 Y가 연달아 생성됐다. [코어](../../../crates/core/src/map_tracker.rs#L1181)는 X의 대기를 유지한다. [원본 모델](../../../.agents/skills/log-campaign-map/spec/LogCampaignMap.tla#L199)의 `nameAfterLeaving`은 첫 판 A가 자기 이름을 기다리다가 이탈해야 참이 된다. X의 대기를 복원하면 이 조건이 성립하지 않는다. A에서 온 알림으로 가정하면 B의 이름이 바뀌는 점은 같다.

[대조 검사](test_replay_map_log.py)는 세 후보의 첫 생성까지 같은 로그를 읽은 뒤 팩과 다른 이름을 즉시 보내기도 한다. Rust는 X의 대기가 남은 첫 후보에서 이름을 유지했다. 앞서 알림을 소비하거나 로그인으로 대기를 지운 두 후보에서는 이름을 바꿨다. 이 확인용 알림은 TLC에 넣는 JSON에 포함하지 않았다.

같은 합성 로그를 `--from-line`과 `--to-line`으로 잘라 단독 재생과 비교했다. 마을 이탈에서도 앞 판이 발신한 경우에만 판정이 달라진다. `A B a C b`에서는 X를 기다리든 A를 기다리든 B가 a를 버린다. `NameOriginAfterThirdGeneration`은 두 경우 모두 같은 판정을 내린다. 시드 없는 쌍에서는 첫 이벤트가 재입장이면 이전 대기를 지우며, 수동 종료 가정은 지정한 이벤트에만 적용한다.

[짧은 이력 검사](test_replay_map_log.py#L196)는 X 생성 후 아홉 종류의 이벤트를 0~3회 조합한다. 새 시드, 같은 시드, 로그인, 마을, 부가 지역, 은신처, 같은 이름, 공백 이름, 다른 이름을 사용한다. 각 이력 뒤에 A를 열어 서로 다른 두 입력을 만든다. 첫 입력은 A 직후 팩에 없는 이름을 보내 Rust의 이름 변경 여부를 확인한다. 두 번째 입력은 `A L B a`로 이어지며 이 입력의 익명 JSON만 TLC에 넘긴다. 820개 중 728개에서 Rust가 이름을 변경했고, 나머지 92개에서는 이전 대기가 남았다. 이 92개에서만 a의 발신을 A로 가정한 진단 결과가 단독 재생과 달랐다.

Linux에서는 코어의 바이트 처리·파서·맵 추적기를 실행했다. Windows 리더와 GPUI는 소스와 전달 모델로 대조했다. `bash tools/formal-traces/run.sh --negative log-campaign-map`으로 [동일한 재생 검사](README.md)를 실행할 수 있다.

## 2차 대조에서 확인한 시작 읽기

[시작 스캔](../../../crates/core/src/log/tail.rs#L99)은 64 KiB 블록을 뒤에서 읽는다. 블록 **사이**에서만 취소 여부를 묻는다. 같은 블록에서 짧게 읽으면 남은 길이만 다시 요청하고, 0바이트와 I/O 오류를 구분한다. [호출부](../../../crates/platform/src/log_reader.rs#L471)는 성공한 경우에만 꼬리를 넘긴다.

`497dead0`에서 `scan_startup`은 줄 관찰자 없이 `scan_startup_with_lines`를 호출한다. Windows 리더는 관찰자를 사용해 접속한 게임의 시작 지역도 찾는다. [로그 펌프](../../../crates/app/src/app/pumps.rs#L605)는 `InitialArea`를 [가이드 복원](../../../crates/app/src/session/guide.rs#L247)에만 쓴다. 이 메시지는 맵 추적기에 이름 대기를 추가하지 않는다. 코어 트레이스는 관찰자가 없는 경로를 실행한다.

패치 표시가 경계에 걸친 65,552바이트를 사용했다. 마지막 블록을 읽고 취소한 경우와 앞 블록에서 3바이트를 읽고 EOF 또는 오류를 받은 경우 모두 다음 호출은 처음부터 다시 읽었다. 성공 후 같은 파일에 이어 쓰면 로그인 줄이 완성됐다. [파일 교체나 축소](../../../crates/core/src/log/tail.rs#L42) 뒤에는 위치가 0이었고 같은 뒷부분만으로는 로그인을 인식하지 않았다.

`BlockHandoff`는 실패 뒤 열린 꼬리를 남긴 변이를 검출했다. 부분 읽기에서 반환을 막으면 `BlockScanReturns`가 실패했다. 약한 공정성 아래 시작한 시도가 끝나는지를 확인한다. 재시도를 무한히 실패해도 언젠가 성공한다는 가정은 두지 않았다. 파일 시스템과 작업자 스케줄링은 이 코어 시험 밖이다.

`BlockAlternatives`는 부분 읽기 뒤 EOF만 사라져도 실패한다. 성공 뒤 파일을 교체하거나 줄였는데 이전 위치와 미완성 줄을 모두 유지하는 변이도 검출한다. 결과의 위치와 줄이 서로 맞는지만 검사하면 이 두 오류를 구별할 수 없다.

교체와 축소는 둘 다 읽기 위치를 0으로 돌린다. 위치와 줄 수만 비교했을 때는 `Next`에서 파일 교체 경로만 삭제해도 TLC가 통과했다. 두 경우 모두 같은 27바이트를 읽힌 다음 처음 파일의 식별자를 다시 `next_offset`에 넘겼다. 교체했다면 파일이 다시 달라지므로 0, 축소했다면 같은 파일이므로 27, 계속 이어 읽었다면 65,579가 된다. `BlockAlternatives`가 교체 경로 누락을, `BlockHandoff`가 잘못된 복귀 위치를, `BlockScanReturns`가 재확인 단계 누락을 검출했다. 파일 식별자는 테스트가 지정한 입력이다.
