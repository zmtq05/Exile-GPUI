---
name: wheel-paste-acquire
description: "Model-check Exile-GPUI search and vendor wheel paste, worker cancellation, acquire-popup presentation and input, and quest reward capacity. Use when changing Cursor, WheelSession, PasteState, PasteWorker, ShownPurchase, AcquireWindow, or Candidate::reward_offer."
---

# Wheel paste and acquire popup

## Promises

| TLC rule | What it protects |
| --- | --- |
| `GuideOffBlocksPurchase` | With the guide off from startup, no vendor job reaches the worker, no vendor wheel starts and no acquisition popup appears. |
| `AllowedPickAvailable` | An initial search can enqueue in either mode. With the guide on, an eligible vendor request can enqueue too. |
| `CursorWithinViewBounds` | Every pending or active cursor stays inside the entry snapshot that will render it, including the cursor used to skip oversized text. |
| `PendingHasJob` | Every pending request points to a modeled worker job or undelivered result. |
| `OnlyCurrentPasteResult` | Only a matching, current, successful paste can advance the wheel. |
| `NoCancelledSend` | At the modeled send decision, the target is foreground and the worker has not observed cancellation. |
| `NoStaleWheelClobber` | A delayed wheel-end leaves newer wheel state and unrelated direct pastes intact. |
| `NoDigitsWhileHidden` | 숨은 획득 창은 숫자키를 소유하지 않는다. 다른 표시 창의 우선순위는 Rust 검사에서 다룬다. |
| `NoStaleOrHiddenPurchaseCommit` | A current automatic acquisition is recorded once, after successful native presentation. |
| `OnlyCurrentPopupInput` | A checkbox edit belongs to the currently placed and confirmed popup, foreground epoch, view and area. |
| `CheckedMatchesAcquired` | A successful popup toggle keeps the checkbox and acquisition record in agreement while the confirmed popup is live. |
| `OfferReservedAtMostOnce` | Two outstanding gems cannot each reserve the same quest reward. Acquired and skipped gems do not consume capacity. |

## Coverage

Sync commit `38d4cf2c` (#204). The previous skill had no sync marker, so the comparison starts at `0aee57ba`.

- Previously `Pick` could enqueue any eligible vendor request. In #204, `PasteState::purchase` in `crates/app/src/omni/paste.rs` clears paste state and returns `Err(None)` before generating a regex when the guide is off. The `MenuEffect::Purchase` arm in `crates/app/src/app/coordinator/menu/effects.rs` submits only successful requests. See `disabled_guide_blocks_gem_purchase_in_town_and_hideout` in `crates/app/tests/logic/session.rs`. Lilly uses the manual popup path (`Purchase::auto_acquire`).

- `crates/core/src/search_strings.rs:68–98,424–502` defines the cursor, range, rendering and movement. `crates/app/src/paste.rs:922–939` moves against the retained selection. `crates/app/src/omni/paste.rs:219–372` clones the entry, queues snapshots, skips oversized text and processes outcomes.
- `crates/app/src/omni/mod.rs:271–285,399–409,425–448` covers view invalidation, foreground loss, wheel-end and pending state. `crates/app/src/omni/paste.rs:45–129,176–216` covers purchase snapshots, result matching and clearing on area changes or wheel-end. `crates/app/src/app/pumps.rs:576–592` invalidates before replacing the search list.
- `crates/app/src/paste.rs:288–321,408–488,573–675` covers worker admission, queued and executing job cancellation and successful delivery. `crates/app/src/app/coordinator/menu/mod.rs`의 `handle_hook`과 `menu/search.rs`의 `step_wheel`이 작업자와 전경 상태에 휠 세대를 전달한다. `crates/platform/src/hook/mode.rs:132–158` ends the hook token before publishing the notification.
- `crates/app/src/app/coordinator/menu/omni_input.rs:135–223` opens the window hidden, handles paste results, and forwards accepted checkbox edits. `crates/app/src/omni/paste.rs:15–41,131–173` checks freshness, presentation receipt, duplicate confirmation and input. `crates/app/src/app/coordinator/panels.rs:210–271` places, confirms and hides or closes the popup.
- `crates/app/src/ui/acquire_popup.rs`의 `change_visibility`는 `try_show` 성공 뒤와 숨기기 전에 코디네이터에 숫자키 수를 전달한다. `crates/app/src/app/coordinator/overlays.rs`의 `shared_digits`는 창고, 배치도, 지도, 치트시트, 획득 창 순으로 하나를 골라 게시한다. 모델은 획득 창의 표시, 키 소유, 전경 재확인을 구분한다. 다른 창과의 경합은 `layouts_keep_digits_while_shown_and_hand_them_back_on_release`가 검사한다. 드래그와 위치 저장은 모델 범위 밖이다.
- `crates/platform/src/hook/dispatch.rs`의 `DigitTarget`은 키를 누른 대상의 종류와 번호를 보존한다. `crates/app/src/app/pumps.rs`의 `hook_pump`가 전경 세대를 붙이고 `crates/app/src/app/coordinator/menu/mod.rs`의 `current_input`이 전경과 세대를 확인한다. `menu/overlay_inputs.rs`의 `handle_digit`은 획득 창 입력을 `menu/omni_input.rs`의 `handle_acquire_input`으로 전달한다. 두 파일은 `crates/app/src/app/coordinator` 아래 있다. 다른 창의 재개방, 창고 탭 교체, 사용자 이미지 목록 재정렬은 Rust 시험에서 다룬다.
- `crates/app/src/session/edits.rs:328–345,356–393` applies acquisition changes. `crates/core/src/acquire.rs:165–172,193–248,256–280,293–353` selects vendor targets and allocates one quest reward per offer.

## Run

Use $statechart with `spec/WheelPasteAcquire.tla` and `spec/view.mjs`. Use `spec/WheelPasteAcquire.cfg` for verification and `spec/WheelPasteAcquireFlow.cfg` for the bounded overview. The view folds steps that retain the same operator label. The shortest paths retain worker acceptance, send and initial placement.

Direct TLC from the repository root with `TLA2TOOLS` set to the JAR. The recorded run used TLC 2.19, revision `5a47802`, and Temurin 25.0.5.1. Exit 12 signals an invariant violation. The full and flow configurations exhausted their queues with no invariant violations.

```powershell
$wheelSpec = Resolve-Path .agents/skills/wheel-paste-acquire/spec
$wheelRun = Join-Path $env:TEMP ("wheel-paste-acquire-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $wheelRun | Out-Null
Copy-Item "$wheelSpec/*" $wheelRun
Push-Location $wheelRun
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config WheelPasteAcquire.cfg WheelPasteAcquire.tla
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config WheelPasteAcquireFlow.cfg WheelPasteAcquire.tla
} finally {
    Pop-Location
}
```

## Findings

- #204 mutation checks. In a scratch copy, replace the vendor guard in `Pick` with `FALSE` to violate `GuideOffBlocksPurchase` on the first pick. Replace it with `~context.guide` or `entry = "vendor"` to violate `AllowedPickAvailable` for search or enabled purchases respectively. Run Flow after each independent change and expect exit 12.

- **U-01 · `NoDigitsWhileHidden`.** Failed native show leaves digit ownership unset. Successful show publishes ownership after the native call. Hide revokes ownership first.
- **A-21 · `NoStaleOrHiddenPurchaseCommit`.** Failed native show produces no `ShownPurchase`. Foreground loss after a successful show revokes digits and hides the window before returning. The existing Rust tests cover failed presentation and digit ownership at the visibility edges. Live Win32 failure and in-game digit input [미검증].

- **C-12:** The wheel uses the original owned entry and search reload clears the foreground cursor. Mixing the old cursor with the new list would be model drift. See `omni/paste.rs:234–246,285–299,326–346` and `pumps.rs:576–585`.
- **A-20/W-15:** The foreground wheel, each pending wheel snapshot and the worker mode compare epochs. A wheel end preserves epoch-less direct requests. See `omni/paste.rs:205–216` and `paste.rs:319–321,590–598`.
- **U-03:** The coordinator applies the session edit first, then flips the view only for `Ok(true)`. Dropping the view update creates divergence in the mutation. `AcquireWindow::toggle` discards the fallible GPUI result, so failure would leave the session edit applied. Reachability of that failure on a live current window [미검증]. See `coordinator/menu/omni_input.rs:196–223` and `acquire_popup.rs:192–195,501–505`.

## Bounds and exclusions

Each run starts with the guide either enabled or disabled and holds that setting fixed. A rejected pick on an empty pipeline leaves state unchanged. The model excludes guide switches during a request, exact regex contents, notice rendering and search entry filtering.

Full runs separate search, purchase and offer scenarios. The search case admits three requests plus one extra scroll for overlapping old and new wheel epochs. The purchase case admits two requests. The outstanding work and result FIFO holds at most two requests. A scenario can have one list/view/area change or one foreground-loss episode. Strings use three entries with one oversized entry, vendor strings use two chunks, and the number template uses 5–6. The purchase case models one representative row, successful and failed initial creation/placement, native show outcomes, act 1 versus later acts and permission failure at edit time. The offer case models two candidates competing for a single offer with acquired/skipped exclusion. Flow omits changes, focus loss and offer allocation, and limits the outstanding FIFO to one.

The model represents cancellation with job flags, coalesces admission failures, and treats the final worker check and send decision as one step. It excludes the native check-to-send interval, wraparound, mixed search/vendor sequences, competing digit owners, real hook queue saturation, GPUI window update errors, drag geometry and persistence, and full PoB candidate ranking. Deadlock checking includes a wait action because the operator can stop providing input.

Run mutations only on scratch copies. The checks have detected cursor-bound removal, each of the three wheel-end guard changes, stale or failed result acceptance, pending removal omission, cancelled send, mismatched popup or foreground epoch input, a dropped checkbox acknowledgement, repeated confirmation, missing digit revocation, and both offer capacity guard changes. A synthetic boundary probe isolates input guards that overlap with scheduling guards. Compare each new counterexample to the source and replay it before moving the sync commit. Use $maintain-formal-verification-skill for later synchronization.
