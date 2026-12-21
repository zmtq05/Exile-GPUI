---
name: log-campaign-map
description: "Check Exile-GPUI log framing, campaign timing, and map-run identity with TLA+ and TLC. Use when changing LogReader or TailState, campaign timing, tracker pause and replay, or MapTracker area identity and name attribution."
---

# Log, Campaign Timer, and Map Tracker

기준 커밋은 `8428269a`다. 같은 워크트리에서 변경한 세션 일시정지와 연결 종료 처리도 대조했다. 다시 동기화할 때는 `/maintain-formal-verification-skill`로 Rust 전이를 먼저 확인한다.

## Run

Use `spec/LogCampaignMap.tla` and `spec/view.mjs` with `/statechart` to inspect invariant results and traces. Run TLC in a fresh temporary directory with `TLA2TOOLS` set to the TLC jar (verified with TLC 2.19 and Temurin Java 25).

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

TLC exits 12 on the first invariant violation. For a mutation check, use a scratch config with `INIT Init`, `NEXT Next`, and one `INVARIANT` line naming the rule under test. Apply one mutation at a time.

## Coverage

| Source | Modeled behavior |
| --- | --- |
| `crates/platform/src/log_reader.rs`와 `crates/core/src/log/tail.rs` | 일시정지 세대, 재개 시 프레이밍과 전달, 초기화 시 미완성 줄 폐기를 검사한다. 파일 교체 판정은 Rust 테스트가 다룬다. 8 KiB를 넘는 파일에서는 처음 4 KiB와 읽은 끝 4 KiB가 모두 그대로인 중간 재작성을 놓칠 수 있다. |
| `crates/core/src/map_tracker.rs` | Same-key re-entry, replacement by a different key, clock stop and re-entry, manual finish, cached seeded finishes, a generation-bound name latch, three successive fresh maps with delayed names and town visits, reminders, and CSV draining. Rust caches the latest 64 finished seeded instances in FIFO order. A visit to a cached completed instance settles and suspends the retained run. The seeded cache scenario uses two keys and does not reach eviction. |
| `crates/core/src/timer.rs`, `crates/app/src/session/campaign.rs`, and `crates/app/src/app/coordinator/tray.rs` | Campaign start, manual stop and resume, act advance, final completion, direct core elapse, foreground priming, and the tray log pause. The pause closes the current sample interval. Samples during pause cannot accrue time or prime a new interval. Outside the model, a start-area guide pause stops the campaign clock and blocks both toggle and reset until the guide resumes. |
| `crates/app/src/app/coordinator/map_tracker.rs`, `crates/app/src/app/coordinator/attachment.rs`, `crates/app/src/app/coordinator/menu/logs.rs`, `crates/app/src/app/pumps.rs` | 연결을 닫기 전후에 `LogCutoff::replay`가 각 입력을 한 번씩 처리한다. 지도와 캠페인이 세션의 일시정지 상태를 공유한다. 늦은 로그는 세션에만 반영한다. 다른 연결의 전경 알림과 마감 뒤의 토글은 보관한다. 일시정지 중 액트 분할과 재개 후 전경 표본은 별도 순서로 검사한다. |
| `crates/app/src/app/mod.rs`, `crates/app/src/app/coordinator/settings_apply.rs` | `Inbox::retain_tracking`은 이미 받은 닫기 명령과 대기 중인 로그·설정 적용을 구분한다. 검사 중 도착한 게임 전환 요청이 이전 명령을 추월하거나 같은 검사에서 소비되지 않는지 확인한다. |

## Findings

TLC가 상태 2,300개를 생성하고 서로 다른 582개를 검사했다. 깊이 12에서 설정된 불변식 13개가 모두 통과했다. 아래에는 각 규칙을 깨뜨리는 변형을 적었다.

| Invariant | Behavior checked and mutation |
| --- | --- |
| `CampaignClockHonorsLogPause` | Samples accrue no time during the tray pause or across resume. Bypass the pause gate in `CampaignForeground`, or preserve priming on pause in `CampaignLogPause`. |
| `CampaignReplayHonorsCutoff` | 늦거나 다른 연결의 표본을 캠페인 시계에 넘기지 않는다. `campaignSampled`에서 `beforeClose`를 빼면 실패한다. |
| `MapReplayHonorsCutoff` | 마감 뒤의 로그와 일시정지 중인 로그는 지도에 반영하지 않는다. `beforeClose`에서 `late`를 빼면 실패한다. |
| `ReplayConsumesSessionLogs` | 로그 재처리나 늦은 토글 유실을 막는다. `retained`에 로그를 남기거나 늦은 토글을 빼면 실패한다. |
| `InboxPreservesOrder` | 닫기와 설정 적용 뒤에 게임 전환을 처리한다. `InspectNext`에서 남겨 둘 명령을 맨 앞에 넣으면 실패한다. |
| `CoreTimerRejectsInactiveElapse` | Direct elapse rejects both unstarted and finished timers. Remove either timer-state check in `CoreElapse`. |
| `FinishedSeededMapNeverReopens` | A manually finished seeded map stays closed across other runs within the cache window. Clear `completed` on each fresh generation, or bypass membership in `suppressed`. |
| `NameLatchMatchesCurrentRun` | An accepted name must have a latch for the current generation. Bypass the generation comparison in `EnterName`. |
| `CachedVisitSuspendsRetainedRun` | Visiting a cached finished instance suspends the retained run. Remove the Outside transition or preserve the running and primed clock. |
| `CampaignReplayHonorsQueuedPause` | The pause/split trace records 2 seconds total with a split at 2. The pause/resume trace records 6 seconds total with a split at 3. Skip the pause, skip the resume, or accept the toggle observed after cutoff. |

`NoClockTickWhileInactiveOrPaused`, `NoCrossGenerationPartialLine`, and `CachedSeededInstanceStaysClosed` also passed with the updated model.

## Known limitations

`AwaitingNameMatchesCurrentRun` is excluded from the default config. `AreaEntered` carries only a localized name. The data pack maps area IDs to English and Korean names, which are shared across instances of the same area. A matching name therefore cannot establish the seed or run generation. The latch comparison only guards the generation that armed the latch. It can accept a delayed name when a fresh latch is present.

- `NameOriginAfterTown` fails on A generated, leave for town, B generated, then A's late name. The town transition clears A's latch and B arms a new one.
- `NameOriginAfterThirdGeneration` fails on A generated, B generated, discard A's late name, C generated, then B's late name. Discarding A's name consumes the outstanding latch and C arms a new one.

Each origin rule reproduces its counterexample with exit 12 when run separately. The natural in-game delivery order remains unverified.

`FinishedUnseededInstanceNeverReopens` is explicitly excluded in the default config. Re-enabling it alone reproduces the counterexample with exit 12. The parser supplies area and level plus an optional seed. A generation for the same area and level with no seed can describe either an old instance or a new one. The tracker still allows it to open a run.

## Bounds

명령 순서 시나리오는 이미 받은 명령 한 개, 대기 중인 입력 두 개, 다른 생산자가 검사 시작 이후 보내는 요청 한 개로 한정한다. 작업자 결과와 빈 채널, 로그 파일 교체는 Rust 시험에서 확인한다.

The model runs independent scenarios with up to three map runs, two seeded keys, one seedless key, one reader pause/resume cycle, and one representative cutoff input or a fixed FIFO pause/split or pause/resume trace per teardown. The name scenario allows up to three successive fresh generations and intervening town visits, with at most one first name notice per generation. Notice origin is trace metadata. Clock samples abstract intervals with recent input, including a foreground-loss edge. The model abstracts matching Finish Current commands and eligible mechanics. The chart groups map, outside, and paused locations with a retained run under Map run open.

Review the Rust source for side-area configuration, timer settings and save state, idle deadline arithmetic, startup scanning, oversized lines, channel backpressure, check-to-send races, exact rotating-file I/O, stale UI actions, full FIFO teardown ordering, and durable CSV writes.
