---
name: overlay-pipeline
description: "TLC for overlay.rs, HWND creation and adoption, deferred and transient window placement, PanelVisibility, first show, tray labels and tooltip retries."
---

# Overlay pipeline

Source baseline `9cef00be2d15`. See the [source audit and counterexamples](../../../tools/formal-traces/overlay-pipeline/AUDIT.md). Recheck the source-to-model mapping before advancing it.

맵 기록 창은 최초 배치 영역의 위쪽을 유지하고 내용에 맞춰 높이만 줄인다. 위치 계산은 Rust 테스트에서 확인한다. 중복 실행 시 설정 열기와 화면별 크기 변경은 숨긴 창을 인수한 뒤 측정하고 배치를 미뤘다가 처음 표시하는 순서나 트레이 갱신 재시도를 바꾸지 않는다.

## Promises

| TLC rule | What it protects |
| --- | --- |
| `AdoptBeforePlacement` | Product windows enter the first placement path only after native initialization succeeds. |
| `FirstPlacementInForeground` | A panel that samples live foreground at entry skips placement if the game is already behind another app. |
| `RetriedMismatch` | A mismatched or unreadable rectangle in the `measured` phase requires two placement attempts. `PlacementProgress` checks that the retry runs under fair dispatch. |
| `VerifiedPlacementBeforeShow` | The first show uses the requested physical rectangle. A misplaced overlay can cover the wrong part of the game. |
| `RetryFailedMove`, `SkipVerifiedMove` | A에서 B로 이동한 창에 A나 B를 다시 요청하면, 마지막 실측이 요청과 일치할 때만 배치를 생략한다. 읽기에 실패하면 두 위치 모두 다시 시도한다. |
| `LiveForegroundBeforeShow` | The first show uses the live foreground at the last decision point. A topmost overlay can otherwise appear above another app. |
| `ConfirmedMeansVisible` | A confirmed first show implies visibility. |
| `OneShotOwnsOnlyShownWindow` | A one-shot opener that does not show its window closes it. Dropping the handle alone leaves a hidden GPUI window behind. |
| `VisibleBeforeReposition` | A hidden window cannot enter the visible-window move path after a failed first show. |
| `TrayReflectsOwnedWindow` | At the modeled reconciliation result, the tray offers the owned window's close action. Skipping placement at the entry foreground check is outside this reconciliation path, and the rule does not require reconciliation to run. |
| `NoQueuedPlacementAfterClose`, `NoOldPlacementOnReusedHwnd` | Closing removes the old placement while it is still in TLS. A later scheduled flush must not move a replacement with that old rectangle. |
| `LastRequestWins`, `PendingPlacementIsScheduled` | A recorded placement uses the latest recorded request, and a pending TLS entry has a scheduled drain in the `request_place` scenario. |
| `ScheduledPlacementRetainsRequest` | A scheduled drain for an open window retains its latest recorded rectangle in TLS until take or close. |
| `TakePreservesPendingRectangle` | Taking the TLS queue transfers its pending rectangle to the local batch. |
| `AppliedBatchMatchesTakenBatch` | The drain passes the taken rectangle to the placement call. Native success is outside this check. |
| `NoEarlyTooltipRetry` | Rejects a tooltip call during recorded backoff for the same status/game key. |
| `ReplacementPossible`, `HiddenCancelsMove`, `SecondDrainKeepsFirstBatch` | The second request must be possible, hiding cancels the queued move, and a request during drain stays in the new queue. |
| `FixedMoveRequiresMatch` | A fixed panel remains visible after a move only on a verified match. |
| `TooltipRetryEnabled`, `TooltipRetryPolicy` | A failed retry is possible at the deadline. A new game bypasses backoff. Returning to the shown key clears it without another call. |
| `PlacementProgress` | With weakly fair dispatch, the retry reaches a measurement and a scheduled queue drains. |
| `ToastState`, `ToastQueuePolicy` | Replacing a key resets the deadline and failure count. Only a visible current ID with a listed action consumes the entry. The fifth failure drops a transient entry and keeps a prompt. |
| `ToastPresentationPolicy` | Losing foreground after placement hides the batch before accounting. A failed raise marks the target hidden without charging another open. |
| `ToastReturns`, `ToastResolves`, `ToastExpires` | Serviced batches return. A deadline sampled at or after expiry retires the entry and its window even if the game is no longer in front. With continued eligible attempts, a transient entry eventually gets a deadline or leaves the queue. |

## Coverage

- `crates/platform/src/window.rs` (`DEFERRED`, `adopt`, `square_frame`, `place`, `has_deferred`, `flush_deferred`, `place_now`, `forget`, `cancel_move`, `outer_rect`, `try_show`, `try_show_at`, `hide`) covers the thread-local queue, native style and subclass adoption, queue replacement and draining, close/hide cleanup, physical rectangle reads, and topmost show failure. The model abstracts the native call outcomes. The same calls keep the `OVERLAYS` table (kind, input mode and raise order) that the input scene reads. The model leaves it out; `shown_surfaces_follow_raises_moves_and_hiding` tests it. `try_show_at` can also place a replacement stash window behind windows raised later; `a_window_that_takes_over_a_place_is_really_there` tests that order.
- `crates/app/src/overlay.rs` (`open_hidden`, `open_hidden_overlay`, `open_subscribed`, `OverlayWindow::adopt`, `adopt_overlay`, `place_overlay_and_measure`, `check_initial_overlay_placement`, `try_initial_show`, `close_window`, `request_place`, `schedule_flush`) covers hidden creation, native adoption, the one retry after measurement, close cleanup, and scheduled drains. `open_hidden`이 끝나면 `OverlayWindow::adopt`가 네이티브 창을 설정하고 실패 시 닫는다. 예제 `overlay_check.rs`의 `open_overlay`도 이 순서를 따르지만 실측 일치와 전경을 확인하지 않고 표시하므로 제품의 최초 표시 검사에서 제외한다.
- `crates/app/src/app/coordinator/mod.rs` (`start`), `crates/app/src/app/coordinator/panels.rs` (`sync_panels`), and `crates/app/src/app/windows.rs` (`panel_visibility`, `PanelVisibility::sync_fixed_windows`, `show_panel`, `place_panel`, `confirm_panel_placement`, `Attached::in_foreground`) cover fixed-panel startup, cached foreground, desired versus applied visibility, and the separate live check used for transient panels.
- The `OneShot` profile covers openers that adopt, place, check, and show in one call, with a single attempt. Any other result closes the window. The passive stash price overlay and its separate interactive regex button (`ui/stash_ninja.rs`), guide pictures (`ui/guide_hint.rs`), and the Lab layout (`ui/lab.rs`) use `try_initial_show`. The rune price windows (`ui/rune_ninja.rs`, `open`) and the essence table (`ui/essence_table.rs`, `open`) inline the same order with `check_initial_overlay_placement`.
- `StashNinjaWindow::show`는 정규식 버튼 준비를 기다린 뒤 시세 창과 버튼을 차례로 표시한다. `OneShot`은 한 창씩 검사한다. 준비 중 시세 창이 숨겨져 있는지는 `regex_has_a_native_target_before_the_first_poll`이 확인한다.
- `close_window`와 `WM_NCDESTROY`에서 호출하는 `window::forget`은 모두 `ForgetOnClose`에 대응한다. 네이티브 소멸 때 등록과 예약 배치를 함께 지우는지는 `native_destroy_forgets_overlay_and_deferred_placement`가 확인한다. 고정 메모의 휠 대상 교체는 `verify-win32-hook-capture`가 다룬다.
- `crates/app/src/overlay.rs`의 `TransientPlacement`를 성유·치트시트·맵 기록(`Anoints`), 알람(`Alarm`), 젬 링크·젬 세공(`Gem`), 알림(`Notice`)이 공유한다. `Anoints`와 `Alarm`은 배치 전에도 전경을 확인한다. 모든 경로가 최초 표시 직전 실측과 전경을 확인하며, 이동 후 실측이 없으면 보이는 상태만 유지한다. 성유는 조합 창과 재고 줄 두 창이 저마다 `TransientPlacement`를 가지며, 모델은 그중 한 창을 다룬다.
- `crates/app/src/ui/toast.rs`의 `NoticeWindows::sync`, `present`, `choose`와 `NoticeQueue`를 대조한다. `Notice`는 창 하나의 측정을, 전체 설정의 `ToastTimed`와 `ToastPrompt`는 두 세대의 같은 키와 먼저 표시한 다른 알림의 숨김을 검사한다. `UiNotice::is_transient`는 설정 바로 가기만 있는 경우도 포함한다. 치트시트의 숫자 키 영역은 Rust 테스트로 따로 검사한다. 커서 위 여백을 쓰는 툴팁, 치트시트 검색 허용 모드와 빠른 메모 우선권, 배치된 맵 정보의 호버 전 숫자 차단, 젬 링크 교체 전 휠 반환은 Rust 테스트로 확인한다.
- `crates/app/src/app/coordinator/panels.rs` (`toggle_anoints`, `open_anoints`, `close_anoints`, `open_cheatsheet`), `coordinator/lifecycle.rs` (`run`), `coordinator/overlays.rs` (`OverlaySlot::menu_state`), `coordinator/tray.rs` (`sync_tray`), `coordinator/qol.rs` (`apply_qol_settings`), and `crates/app/src/tray.rs` (`TrayStatus`, `OverlayMenuState`, `Tray::sync`, `Tray::set_status`, `TooltipStatus::sync`) cover tray updates. Overlay actions use changing labels derived from ownership. The debug and pinned-notepad checkmarks report toggles or eligibility, and the notepad toggle is the saved `notepad_visible`. The status line is updated independently of the tooltip, whose success and retry state is keyed by status and game.

## Run

Use $statechart on `spec/OverlayPipeline.tla` with `spec/OverlayPipelineFlow.cfg` and `spec/view.mjs`. Copy the inputs into scratch and use a fresh output directory. The flow config shows first show for six product profiles (`MoveProfiles = {}`). The full config also checks visible moves, deferred placement and close, calls during tooltip backoff, and the two toast profiles. The flow config excludes `Deferred` and `Tooltip`, so its `NoQueuedPlacementAfterClose`, `NoOldPlacementOnReusedHwnd`, `LastRequestWins`, and `NoEarlyTooltipRetry` checks cannot fail there.

Run direct TLC from the repository root with `TLA2TOOLS` set. TLC 2.19 (rev `5a47802`) and Temurin 25.0.5.1 were used. `-continue` drains the queue despite invariant violations and can exit zero with findings. Read invariant and property errors as well as the exit code.

```powershell
$overlaySpec = Resolve-Path .agents/skills/overlay-pipeline/spec
$overlayRun = Join-Path $env:TEMP ("overlay-pipeline-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $overlayRun | Out-Null
Copy-Item "$overlaySpec/OverlayPipeline.tla","$overlaySpec/OverlayPipeline.cfg" $overlayRun
Push-Location $overlayRun
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -continue -config OverlayPipeline.cfg OverlayPipeline.tla
} finally {
    Pop-Location
}
```

## Findings

- **ConfirmedMeansVisible.** The model records confirmation and visibility from the same native show result. In the full config, a retained hidden window may retry on one eligible tick. `NextTick` resets both attempts and measurement.
- **LiveForegroundBeforeShow.** Fixed panels use cached foreground for desired visibility, measure placement, then sample live foreground immediately before the native show. If focus was lost, the show callback returns false and leaves the panel eligible to retry. See `panels.rs` (`sync_panels`) and `windows.rs` (`show_panel`, `confirm_panel_placement`).
- **VerifiedPlacementBeforeShow.** A final mismatch or unreadable rectangle defers first show. In scratch, allowing `Gem` through `CanShow` without a match reproduces the six-transition violation after `FlushRetry`.
- **`RetryFailedMove`와 `SkipVerifiedMove`**. 별도 사본에서 실측 실패 후 A를 기억시키면 `RetryFailedMove`가, 성공한 위치도 버리면 `SkipVerifiedMove`가 위반된다. 두 실행 모두 TLC 종료 코드 12를 확인했다. Java 21로 전체 설정에서 서로 다른 상태 4,562개, 흐름 설정에서 240개를 탐색했다.
- **`OneShotOwnsOnlyShownWindow`.** In scratch, keeping the window after a failed adoption, a skipped show, or a failed show violates it. Letting `OneShot` through `CanShow` without a match violates `VerifiedPlacementBeforeShow`, and `SkipLiveCheck = {"OneShot"}` violates `LiveForegroundBeforeShow`.

Both TLC configurations passed with `SkipLiveCheck = {}`. In a scratch config, set `SkipLiveCheck = {"Fixed"}` to reproduce the six-transition `LiveForegroundBeforeShow` counterexample in either configuration. In-game focus changes and native show failures [미검증].

The product tray close label can legitimately appear before native visibility because it represents ownership, including after a failed measurement. The pinned-notepad and debug checkmarks correspond to toggles, so treating them as direct window observations introduces a false invariant. The draft's arbitrary close between batch take and apply also introduces a schedule absent from the normal single-thread drain. Synchronous native callbacks can occur during the drain, but no in-scope path was found that destroys and recreates a later batch member from those callbacks. The local vector has no generation check. Reentrant destruction and reuse require separate evidence.

## Bounds and maintenance

The batch checks foreground before opening, at presentation entry and after placement. `toast.peer` abstracts a preceding visible placement. The target may be omitted, reopened after resize or raised again. The fifth failure represents all later counts. Only the first deadline and the due input are modeled. Persistent prompts may stay indefinitely. The chart uses the first-show flow only. The six product profiles cover one initial tick. The full model adds at most one more eligible tick for retained windows. Each tick allows one live foreground loss and up to two rectangle outcomes. A tray reconciliation ends the scenario. They start with an eligible layout and a valid nonzero rectangle. `OneShot` checks foreground before the rectangle, so a lost foreground returns without an error even when the placement also failed. Both results close the window, and the model does not tell them apart. The foreground check and immediate show represent the last decision point together.

For `Anoints`, `Alarm`, `Gem`, and `Notice`, the full model allows one move from A toward B after a successful first show. For `Anoints` and `Alarm`, that move and tray reconciliation branch from `showReturned`. `Reposition` abstracts the final measurement after any immediate correction. `s.cached` holds A, B, another measured rectangle, or `none` after a failed read. `RepeatRequest` explores the placement decision for a refresh requesting A or B. The window stays visible and foreground remains eligible. Completing the refresh move, further moves, hide/raise, Alt and hook handling, layout timing, OS focus changes between sampling and show, and coordinator scheduling are outside the bound. `FixedMove` covers a moved visible fixed panel, where a mismatch hides the panel. Moves of a shown one-shot window remain outside the bound. They include the asynchronous essence table resize (`place_now`) and the rune badge widening (`request_place` without a measurement).

These windows have their own show paths and are not modeled: map info (`ui/map_info.rs`), the item menu (`app/item_menu.rs`), the quick menu (`app/menu_widget.rs`), the gem purchase popup (`ui/acquire_popup.rs`), the tree diagram and its header (`ui/tree_view/window.rs`), and the settings and startup windows. The tree diagram can return after Alt at a mismatched rectangle and correct it on a later tick, and the purchase popup measures only its first placement.

`Deferred` explores two requests to one numeric HWND, a hide or close before drain, and one optional reuse before drain. The second request may arrive during the first drain, which schedules a second drain. Multiple HWNDs, reentrant destruction, duplicate-task scheduling and native handle allocation are outside this scenario. `Tooltip` models one changed key and one follow-up sync before or at the deadline. It includes a new game and reverting to the shown key. Status priority, native tooltip contents, and wall time are outside the state space. The flow view folds equal-label transitions and terminal stutter. It preserves the focus-loss step on the shortest path.

Mutate scratch copies one at a time and check the affected rule. Replay the source path when covered code changes and update the model to match.
