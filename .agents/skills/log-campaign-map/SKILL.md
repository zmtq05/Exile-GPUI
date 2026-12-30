---
name: log-campaign-map
description: "TLC for LogReader/TailState framing, campaign timing, login and held runs, pause/replay, MapTracker area identity, respawn and attribution."
---

# Log, Campaign Timer, and Map Tracker

기준 커밋은 `9cef00be2d15`이다. 다시 동기화할 때는 `/maintain-formal-verification-skill`로 Rust 전이를 먼저 확인한다.

`ActiveMap::continues_active_run`이 같은 판으로 보는 재진입·사망 후 부활·성역 방 이동 조건은 `MapGenerationTracksRun`과 `NewSeedKeepsRunOnlyInPlace`에 대응한다. `crates/app/tests/race_stress/logs.rs`는 반복해서 로그를 멈추고 재생할 때 맵 기록과 캠페인 구간이 중복되지 않는지 검사한다.

## Run

Use `spec/LogCampaignMap.tla` and `spec/view.mjs` with `/statechart` to inspect invariant results and traces. The model exceeds the 500-state chart budget, so the command draws only the path of a broken rule. Run TLC in a fresh temporary directory with `TLA2TOOLS` set to the TLC jar (verified with TLC 2.19 and Temurin Java 25).

```powershell
$spec = Join-Path $PWD '.agents/skills/log-campaign-map/spec'
$metadata = Join-Path $env:TEMP ("log-campaign-map-tlc-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $metadata | Out-Null
Copy-Item -LiteralPath "$spec/LogCampaignMap.tla","$spec/LogCampaignMap.cfg" -Destination $metadata
Push-Location -LiteralPath $metadata
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config LogCampaignMap.cfg LogCampaignMap.tla
} finally {
    Pop-Location
}
```

For a mutation check, use a scratch config with `INIT Init`, `NEXT Next`, and an `INVARIANT` or `PROPERTY` entry naming the rule under test. Apply one mutation at a time.

## Coverage

| Source | Modeled behavior |
| --- | --- |
| `crates/platform/src/log_reader.rs`와 `crates/core/src/log/tail.rs` | 부분 줄의 첫 바이트 세대가 유지되는지, 줄바꿈에서 부분 줄을 비우고 세대가 섞인 줄을 버리는지 검사한다. 재개를 요청한 때의 파일 끝(`ResumePoint`)을 새 경계로 삼고, 그 자리가 줄 중간이면 멈춤 세대로 표시한다. 파일 교체와 재개 위치, 종료 시 로그와 맵 메모의 처리 순서는 Rust 테스트가 다룬다. 8 KiB를 넘는 파일에서는 처음 4 KiB와 읽은 끝 4 KiB가 모두 그대로인 중간 재작성을 놓칠 수 있다. |
| `crates/core/src/map_tracker.rs` | Checks run identity on re-entry, replacement, a PoE2 respawn with a new seed, and the next PoE1 sanctum room, plus location and clock state, cached seeded finishes, and name-latch handling across up to three runs. Checks reminder history reset and the first eligible reminder, plus finished-row enqueueing on replacement and manual finish. Rust caches the latest 64 finished seeded instances in FIFO order. A visit to a cached completed instance settles and suspends the retained run. A login line (`LoginServerConnected`) also suspends it without a session pause, and so does a changed log path (`suspend_for_new_log`). The seeded cache scenario uses two keys and does not reach eviction. |
| `crates/core/src/timer.rs`, `crates/app/src/session/campaign.rs`, and `crates/app/src/app/coordinator/tray.rs` | Campaign start, manual stop and resume, act advance, final completion, direct core elapse, foreground priming, and the tray log pause. The live model checks the pause toggle and flags credit during pause or across resume. The two fixed replay traces check elapsed time and splits, and paused replay states must have no primed sample. Outside the model, a start-area guide pause stops the campaign clock and blocks both toggle and reset until the guide resumes. 가이드 타이머 전환은 그릴 때의 화면 세대와 현재 세대가 같을 때만 시간을 샘플링한다. 이전 슬롯의 입력은 무시한다. |
| `crates/core/src/log/parse.rs`(`LogEvent::character`), `crates/app/src/session/guide.rs`(`apply_log`), `crates/app/src/session/follow.rs`, `crates/app/src/session/campaign.rs`, `crates/app/src/app/coordinator/mod.rs`와 `lifecycle.rs`(`enqueue_campaign_runs`) | 접속 줄, 로그 연결, 로그 멈춤 해제, 활성 슬롯 삭제 때 시작하는 `Login`의 진행 사본과 그동안 끝난 캠페인(`finished`)을 다룬다. 다른 슬롯의 캐릭터 이름이 나오면 버리고, 이 슬롯의 이름, 직접 고치기, 다음 접속, 종료에서는 한 번 기록하고 완주를 알린다. 이름 없이 얻은 영구 보상을 이름이 나온 슬롯으로 옮기는 일도 Rust 시험에서 확인한다. 사본에 담는 값과 되돌린 진행의 재배치, 이름이 겹치는 슬롯, 슬롯 전환을 끈 설정은 Rust 시험에서 확인한다. |
| `crates/app/src/app/coordinator/map_tracker.rs`, `crates/app/src/app/coordinator/attachment.rs`, `crates/app/src/app/coordinator/menu/logs.rs`, `crates/app/src/app/pumps.rs` | `LogCutoff::replay`의 대표 입력 한 건에 대해 지도 반영, 세션 로그 처리, 캠페인 표본 전달, 입력 보관 여부를 확인한다. 다른 연결의 전경 알림과 마감 뒤의 토글은 보관한다. 같은 재생에서 순서대로 반영하는 맵 메모 수정은 Rust 시험이 다룬다. 일시정지 중 액트 분할과 재개 후 전경 표본은 별도 순서로 검사한다. |
| `crates/app/src/app/mod.rs`, `crates/app/src/app/coordinator/settings_apply.rs` | `Inbox::retain_commands`은 이미 받은 닫기 명령과 대기 중인 로그·설정 적용을 구분한다. 검사 중 도착한 게임 전환 요청이 이전 명령을 추월하거나 같은 검사에서 소비되지 않는지 확인한다. |

## Findings

TLC가 상태 8,662개를 생성하고 서로 다른 1,585개를 검사했다. 깊이는 12다. 설정된 규칙 37개가 모두 통과했다.

| Rule | Behavior checked and mutation |
| --- | --- |
| `CampaignClockHonorsLogPause` | Checks the recorded credit flag for samples during pause or across resume. Bypass the pause gate in `CampaignForeground`, or preserve priming on pause in `CampaignLogPause`. |
| `CampaignReplayHonorsCutoff` | 늦거나 다른 연결의 표본을 캠페인 시계에 넘기지 않는다. `campaignSampled`에서 `beforeClose`를 빼면 실패한다. |
| `MapReplayHonorsCutoff` | 마감 뒤의 로그와 일시정지 중인 로그는 지도에 반영하지 않는다. `beforeClose`에서 `late`를 빼면 실패한다. |
| `ReplayConsumesSessionLogs` | `drained` 상태에서 대표 로그의 세션 반영 여부와 다른 연결의 전경 알림 및 늦은 토글의 보관 여부를 확인한다. `retained`에 로그를 남기거나 늦은 토글을 빼면 실패한다. |
| `InboxPreservesOrder` | 닫기와 설정 적용 뒤에 게임 전환을 처리한다. `InspectNext`에서 남겨 둘 명령을 맨 앞에 넣으면 실패한다. |
| `CoreTimerRejectsInactiveElapse` | Direct elapse leaves the accumulated amount unchanged before start and after finish. `CoreElapse` is reachable in both inactive states; changing its inactive delta from zero to one violates this action property. |
| `FinishedSeededMapNeverReopens` | Checks the recorded fresh-run reopen flag. Clear `completed` on each fresh generation, or bypass membership in `suppressed`. `CompletedKeyIsNeverActive` checks the active key against the finish cache. |
| `NameLatchMatchesCurrentRun` | Checks the mismatch flag recorded by `EnterName`. Bypass the generation comparison in `EnterName`. `NameNoticeConsumesMatchingLatch` checks the actual modeled name update against the previous latch. |
| `CachedVisitSuspendsRetainedRun` | Visiting a cached finished instance suspends the retained run. Remove the Outside transition or preserve the running and primed clock. |
| `CampaignReplayHonorsQueuedPause` | The pause/split trace records 2 seconds total with a split at 2. The pause/resume trace records 6 seconds total with a split at 3. Skip the pause, skip the resume, or accept the toggle observed after cutoff. |
| `PartialLineKeepsGeneration` | 부분 줄에 바이트를 더 붙일 때는 세대를 유지하고, 재개할 때 파일이 줄 중간에서 끝나면(`reader.open`) 멈춤 세대의 줄을 남기고, 아니면 비운다. `ToggleReader`에서 재개한 세대로 표시하거나, 읽던 줄을 그대로 두거나, 줄 표시를 늘 지우면 실패한다. |
| `DelimiterConsumesPartialLine` | 줄바꿈에서 부분 줄을 비우고 세대가 섞인 줄은 청크로 내보내지 않는다. |
| `MapLocationMatchesClock` | The clock runs in the map. Outside, it is stopped and unprimed. A paused or finished run cannot be inside. |
| `OutsideRunHasNoNameLatch` | Suspending a retained run clears its name latch. |
| `CompletedKeyIsNeverActive` | A key in the seeded finish cache cannot become active. |
| `MapGenerationTracksRun` | A new run advances the generation. Re-entry, a PoE2 respawn, and the next sanctum room keep it. |
| `NewSeedKeepsRunOnlyInPlace` | 같은 지역의 새 시드는 PoE2 맵에서 죽은 직후이거나 PoE1 성역 안에 있을 때만 같은 판이다. `Reseeded`에서 죽음 조건이나 성역의 위치 조건을 빼면 실패한다. |
| `LoginSuspendsRun` | 접속 줄은 시계와 이름 대기를 멈추고 판과 기록 줄은 그대로 둔다. `ConnectLogin`이 시계를 두면 `MapLocationMatchesClock`이 실패한다. |
| `MapCsvTracksRetiredRuns` | Replacing or finishing an active run queues one row. Opening the first run or re-entering queues none. |
| `MapEntryMaintainsNameLatch` | Revisits clear the latch. A fresh run preserves an outstanding latch or arms an empty one. |
| `NameNoticeConsumesMatchingLatch` | Handling a notice consumes the latch. A name update requires the previous latch to match the run. |
| `MapEntryPrimesStoppedClock` | The modeled foreground entry primes a newly started map clock. |
| `MapReminderFollowsRun` | A fresh run clears reminder history. The first eligible portal reminder, abstracted in the exit step, is queued and recorded. |
| `MapPauseSetsPaused` | Suspending the map tracker records the pause. |
| `CampaignCommandsSetClock` | Start and stop set the campaign clock to the commanded state. |
| `CampaignAreaRespectsProgress` | Area events leave a stopped campaign unchanged. The modeled finish event completes only from the final act. |
| `StoppedCampaignHasNoSample` | Stopping or completing the campaign leaves no primed sample. |
| `CampaignPauseFlipsState` | The tracker pause command toggles the campaign session flag. |
| `PausedDepartureHasNoSample` | 일시정지 중인 마감 재생 상태에는 준비된 표본이 없다. |
| `InspectedLogsAreNotRetained` | 검사에서 소비한 로그는 준비 큐에 남지 않는다. |
| `UnnamedRunIsHeld` | 사본이 있는 동안 끝난 캠페인은 저장하지 않는다. `FinishRun`이 바로 정산하면 실패한다. |
| `SwitchDiscardsHeldRun` | 다른 슬롯의 캐릭터로 바뀌면 보류한 기록을 저장하지 않는다. `ReadOtherName`이 정산하면 실패한다. |
| `OwnRunDroppedOnlyOnMisreadName` | 버리는 기록은 다른 캐릭터가 끝낸 것이거나, 다른 슬롯에 등록된 파티원의 이름을 접속한 캐릭터로 잘못 읽은 때의 것뿐이다. 다음 접속 때 `Settled`를 빼면 실패한다. |
| `FinishedRunHasOneOutcome` | 끝난 캠페인은 보류, 기록, 버림 가운데 한 곳에만 있다. 종료할 때 보류분을 비우면 실패한다. |

`NoClockTickWhileInactiveOrPaused` and `CachedSeededInstanceStaysClosed` check flags set by modeled actions. The clock flag does not measure credited time. `NoCrossGenerationPartialLine` records a real cross-generation partial at the delimiter, and `DelimiterConsumesPartialLine` checks that the old bytes are discarded before dispatch. The cached-key invariant also checks active-key exclusion directly.

## Known limitations

`scan_startup_with_lines`는 완성된 줄을 최신순으로 읽는다. `log_reader.rs`는 연결한 PID와 시작 시각으로 지역을 거르고 같은 PID의 로그인이나 웹 루트에서 이전 지역 찾기를 멈춘다. `InitialArea`는 실시간 이벤트보다 먼저 전달된다. 이 초기 검색과 PoE1 가이드 복원은 `reader`의 세대별 줄 분리 범위 밖이다. `log_reader.rs`의 `startup_*`, `incomplete_startup_area_is_delivered_only_when_the_line_finishes`와 `app/tests/startup_and_reload.rs`의 `poe1_guide_*`에서 확인한다.

`AwaitingNameMatchesCurrentRun` is excluded from the default config. `AreaEntered` carries only a localized name. The data pack maps area IDs to English and Korean names, which are shared across instances of the same area. A matching name therefore cannot establish the seed or run generation. The latch comparison only guards the generation that armed the latch. It can accept a delayed name when a fresh latch is present.

- `NameOriginAfterTown` fails on A generated, leave for town, B generated, then A's late name. The town transition clears A's latch and B arms a new one.
- `NameOriginAfterThirdGeneration` fails on A generated, B generated, discard A's late name, C generated, then B's late name. Discarding A's name consumes the outstanding latch and C arms a new one.

Each origin rule reproduces its counterexample with exit 12 when run separately. The natural in-game delivery order remains unverified.

`FinishedUnseededInstanceNeverReopens` is explicitly excluded in the default config. Re-enabling it alone reproduces the counterexample with exit 12. The parser supplies area and level plus an optional seed. A generation for the same area and level with no seed can describe either an old instance or a new one. The tracker still allows it to open a run.

`finish_active_generation`은 마지막 시드만 끝낸 목록에 넣는다. 죽음이나 성역 방 이동으로 시드가 바뀐 판을 끝낸 뒤 이전 시드의 지역 줄이 다시 나오면 새 판이 열린다. 게임이 바뀐 시드의 지역을 다시 만들지 않는다고 가정하며, 이 가정은 [미검증]이다.

파티원의 사망은 `Session::owns_character`가 거른다. 내 캐릭터를 아직 모르면 파티원의 사망도 PoE2의 죽은 상태를 만든다. 모델은 내 사망만 다룬다.

`follow_character`는 레벨업, 사망, 보상 줄의 이름이 접속한 캐릭터의 것인지 알 수 없다. 파티원의 이름이 다른 슬롯에 등록돼 있으면 접속한 캐릭터의 슬롯을 떠나고 보류한 캠페인 기록도 버린다. 이 슬롯에 등록된 이름을 파티원이 쓰면 다른 캐릭터의 보류한 기록이 저장된다. 모델은 두 경우를 모두 허용하고, 그 밖의 이유로 내 기록을 버리지 않는지만 검사한다. 게임에서 실제로 일어나는지는 [미검증]이다.

The model leaves tail-reset execution, pause-time dispatch eligibility, map sample credit and foreground-loss effects, and cutoff input processing counts unchecked.

## Bounds

명령 순서 시나리오는 이미 받은 명령 한 개, 대기 중인 입력 두 개, 다른 생산자가 검사 시작 이후 보내는 요청 한 개로 한정한다. 작업자 결과와 빈 채널, 로그 파일 교체는 Rust 시험에서 확인한다.

The model runs independent scenarios with up to three map runs, two seeded keys, one reseeded key for the respawn and sanctum scenarios, one seedless key, two finished campaigns in the login scenario, one reader pause/resume cycle, and one representative cutoff input or a fixed FIFO pause/split or pause/resume trace per teardown. The name scenario allows up to three successive fresh generations and intervening town visits, with at most one first name notice per generation. Notice origin is trace metadata. Clock samples abstract intervals with recent input, including a foreground-loss edge. The model abstracts matching Finish Current commands and eligible mechanics. The chart groups map, outside, and paused locations with a retained run under Map run open.

Review the Rust source for side-area configuration, timer settings and save state, idle deadline arithmetic, startup scanning, oversized lines, channel backpressure, check-to-send races, exact rotating-file I/O, stale UI actions, full FIFO teardown ordering, and durable CSV writes.
