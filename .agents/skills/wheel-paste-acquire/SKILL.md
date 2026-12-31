---
name: wheel-paste-acquire
description: "TLC for Cursor, WheelSession, search/vendor PasteState, PasteWorker cancellation, ShownPurchase, AcquireWindow and Candidate::reward_offer capacity."
---

# Wheel paste and acquire popup

## Promises

| TLC rule | What it protects |
| --- | --- |
| `JobsMatchSelection` | A purchase job retains its kind, and IDs progress in queue order. |
| `AreaChangeCancelsGuardedSearch`, `RevokedTicketCannotSend`, `RevokedTicketCannotArm` | A changed area cancels live automatic search. An invalid mode ticket blocks a send or a later wheel activation. |
| `CaptureCurrentPopup`, `EditRequiresVisibleReceipt` | Input carries the displayed ID and focus epoch. Only a current, confirmed popup can commit an edit. |
| `ReservationRespectsOwner` | An excluded gem can show its own claimed reward and cannot show a reward claimed by another gem. |
| `PopupCustody`, `ReentryKeepsReceipt` | 최초 배치 뒤 실측 결과와 같은 창의 표시 확인을 보존한다. 게시하지 않은 창에 스크롤을 남기거나 재표시 때 다시 획득하면 실패한다. |
| `PresentationReturns` | 약한 공정성 아래 창 표시 호출이 끝난다. 게시한 뒤 자동 획득에 실패한 창은 입력을 회수하고 닫혀야 한다. |
| `QueueProgress` | With weak fairness for worker and UI steps in `Next`, every bounded queue drains, including canceled jobs. |
| `GuideOffBlocksPurchase` | With the guide off or paused from startup, no vendor job reaches the worker, no vendor wheel starts and no acquisition popup appears. |
| `AllowedPickAvailable` | An initial pick can allocate request ID 1 in the search scenario and in the guide-enabled vendor scenario. |
| `CursorWithinViewBounds` | Every pending or active cursor stays inside the entry snapshot that will render it, including the cursor used to skip oversized text. |
| `PendingHasJob` | Every pending request points to a modeled worker job or undelivered result. |
| `OnlyCurrentPasteResult`, `WheelResultMatchesSnapshot` | A result that installs a wheel must match a current successful request and copy its selection. A direct result that starts a wheel gets a fresh epoch. A scroll keeps its epoch. |
| `ModeTicketControlsWheel`, `PurchasePopupAvailable` | 첫 붙여넣기가 끝난 뒤 모드 번호가 바뀌면 휠을 시작하지 않는다. 휠 진입이 거절돼도 이번 구매의 획득 창을 준비할 수 있다. |
| `NoCancelledSend` | The send action must leave the worker violation flag clear. Its guard and violation flag both read the modeled foreground and job cancel flag. |
| `InvalidJobsAreCancelled`, `ReloadCancelsLiveJobs` | Focus loss cancels live paste jobs, area changes cancel old vendor jobs, and a view change, reload or map recall cancels already submitted work. |
| `NoStaleWheelClobber`, `WheelEndKeepsOtherSnapshots`, `WheelEndCancelsSelectedJobs` | Wheel-end clears ended wheel and pending snapshots, preserves newer wheel and skip state and direct pending requests, and checks which worker jobs it cancels. |
| `EndedHookStaysDisarmed` | A token with an outstanding end notification cannot still be armed. |
| `PublishedDigitsIdentifyPopup` | 게시와 표시 단계에서만 전경을 확인한 획득 창의 고유 번호가 숫자 키를 받는다. |
| `NoDigitsWhileHidden` | 숨은 획득 창은 숫자키를 소유하지 않는다. 다른 표시 창의 우선순위는 Rust 검사에서 다룬다. |
| `NoStaleOrHiddenPurchaseCommit`, `AutomaticAcquisitionRequiresFocus`, `AutomaticAcquisitionHasConfirmation` | The purchase violation flag records attempted stale, hidden or repeated automatic commits. An automatic acquisition requires a current presentation that was still in the foreground after the native show, with its digits already published, and an acquired automatic popup must carry its confirmation mark. |
| `OnlyCurrentPopupInput` | The input violation flag compares the popup, foreground epoch, view and area for edits the model accepts. It shares those checks with input admission. |
| `PopupMatchesPurchaseResult`, `RequestsReplacePopup` | New popup backing carries the ID of the current successful initial purchase. A submitted request issues a fresh pending ID and retires prior backing. Direct picks reset the wheel, record whether the hook was in its default mode, and track purchase context. Scroll submissions update the worker epoch and reset the skip cursor. |
| `WheelGoesRound` | An armed wheel never stops at an end. In either direction it reaches the next page of the visible entries, and an entry with no visible neighbour goes round inside itself. |
| `ScrollFollowsSelection`, `QueuedSnapshotsCanRender`, `SkipBelongsToWheel`, `LatestRejectionClearsSkip` | Wheel movement takes one modeled page from the retained position, in the page order that `Ring` writes out separately from `Step`. Oversized pages stay out of worker snapshots and can only be skipped on a live wheel. Rejecting the latest pending request clears the skip. |
| `InvalidationClearsSnapshots`, `FocusLossInvalidatesInput`, `FocusRecoveryRequiresCleanup` | View and purchase-area changes discard local snapshots and popup backing. A map recall discards the snapshots and keeps the popup. A focus loss invalidates queued input, and pending work must be cleared before focus recovery. |
| `CheckedMatchesAcquired` | A successful popup toggle keeps the checkbox and acquisition record in agreement while the confirmed popup is live. |
| `OfferAvailableToEligibleGem`, `ExcludedGemPreservesOffer` | 미사용 보상은 선택할 수 있고, 건너뛰거나 이미 얻은 젬은 남은 보상을 소비하지 않는다. |
| `OfferReservedAtMostOnce` | The shared reservation count cannot reach two, also when the guide already recorded the reward. Each attempt is modeled with an acquired/skipped exclusion flag. |

## Coverage

Sync commit `9cef00be2d15`.

DigitRow::first(count)가 정하는 1~9번 선택 범위와 획득 창의 키 등록·회수 시점은 같다. 문자 키만 받는 앞 창이 뒷 창의 숫자 키를 가리지 않는지는 Rust에서 검사한다.

- Before `38d4cf2c` (#204), `Pick` could enqueue any eligible vendor request. Now `PasteState::purchase` in `crates/app/src/omni/paste.rs` clears paste state and returns `Err(None)` before generating a regex when the guide is off or paused (`Session::guide_paused`, until a character's slot is chosen). The `MenuEffect::Purchase` arm in `crates/app/src/app/coordinator/menu/effects.rs` submits only successful requests. See `disabled_guide_blocks_gem_purchase_in_town_and_hideout` in `crates/app/tests/logic/session.rs` and `paused_guide_blocks_gem_purchase_until_the_same_slot_is_reselected` in `crates/app/src/app/tests/guide_and_slots.rs`. Lilly uses the manual popup path (`Purchase::auto_acquire`). 구매 제출 전에 `OmniTarget::validate`가 지역 세대와 모드를 검사한다.

- `crates/core/src/search_strings.rs` (`Cursor`, `NumberRange`, `Entry::first`, `far_end`, `render`, `wheel`) defines the cursor, range, rendering and movement inside one entry. `crates/app/src/paste.rs` (`WheelSession::step_search`, `next_visible`) moves against the retained selection, goes round the visible entries of the list, and goes round inside an entry that has no visible neighbour (`Step`). `crates/app/src/omni/paste.rs` (`pick`, `pick_generated`, `pick_snapshot`, `request`, `step_in_context`, `outcome_in_context`) clones the entry, queues snapshots, skips oversized text and processes outcomes.
- `crates/app/src/omni/mod.rs` (`sync_view_generation`, `invalidate`, `on_hook_event`, `Pending`, `PasteState`) covers view invalidation, foreground loss, wheel-end and pending state. `crates/app/src/omni/paste.rs` (`purchase`, `ready_purchase`, `complete`, `sync_popup`, `clear`, `end_wheel`) covers purchase snapshots, result matching and clearing on area changes or wheel-end. `crates/app/src/app/pumps.rs` (`apply_search_reload`) invalidates before replacing the search list. `finish_map_info_open`은 맵 창을 열면 대기 검색과 휠 세션을 지운다. 직접 다시 열면 `cancel_view_requests`로 게임 복사와 첫 전송을 포함한 검색·구매 작업을 취소하고(`RecallMap`), 다른 경로는 해당 세대의 휠 작업만 취소한다(모델 밖).
- `PasteState::set_mode_ticket`은 전송 때 모드 번호를 보관한다. `menu/omni_input.rs`의 `handle_paste_outcome`은 `wheel_ticket`을 읽고 `complete`로 구매 결과를 반영한 뒤 `start_wheel`을 호출한다. `hook/thread.rs`의 `enter_wheel`은 `mode.rs`의 `enter_from_default`로 번호를 대조한다. Esc가 휠 세대를 바꾸지 않아도 이 대조가 실패하면 휠을 지운다. Rust의 `late_paste_after_escape_does_not_restore_wheel`과 `late_paste_after_escape_cannot_enter_wheel`이 두 단계를 확인한다.
- `crates/app/src/paste.rs` (`State::cancel`, `State::set_wheel_mode`, `PasteWorker::enqueue`, `cancel_wheel`, `cancel_view_requests`, `set_foreground`, `sync_purchase_area`, `process`, `perform`) covers worker admission, queued and executing job cancellation and successful delivery. The worker keeps every unfinished job in one FIFO queue, including the one it is running. Each job owns its cancel flag. `crates/app/src/app/coordinator/menu/mod.rs`의 `handle_hook`과 `menu/search.rs`의 `step_wheel`이 작업자와 전경 상태에 휠 세대를 전달한다. `crates/platform/src/hook/mode.rs` (`end_mode`) ends the hook token before publishing the notification. 자동 검색과 구매는 `submit_omni`로 누를 때의 모드 번호를 전달해 키를 누르기 전에 다시 확인한다. 지역 변경은 제출한 자동 검색도 취소한다.
- `crates/app/src/app/coordinator/menu/omni_input.rs` (`handle_paste_outcome`, `handle_acquire_input`) opens the window hidden, handles paste results, and forwards accepted checkbox edits. `crates/app/src/omni/paste.rs` (`Purchase::current`, `ShownPurchase::present`, `popup_shown`, `toggle`) checks freshness, presentation receipt, duplicate confirmation and input. `crates/app/src/app/coordinator/panels.rs` (`sync_panels`) places, confirms and hides or closes the popup.
- `crates/app/src/app/coordinator/panels.rs`의 `place_acquire`는 `try_show`가 성공하면 획득을 처리하기 전에 `Scene`을 게시한다. `popup_shown`에 넘길 `ShownPurchase`는 `UnpublishedPurchase::publish`로만 얻는다. 전경은 창을 띄운 직후 `ShownPurchase::present`가 한 번 더 확인하고(`RecheckFront`), 게시한 뒤에는 다시 확인하지 않는다. `crates/app/src/app/coordinator/overlays.rs`의 `hide_acquire`와 `close_acquire`는 획득 창을 뺀 `Scene`을 게시한 뒤 창을 숨긴다. `crates/core/src/input/scene.rs`의 `Scene::digit`은 그 조합을 받을 수 있는 창 중 가장 나중에 올린 창을 고르고, 그 창에 없는 번호는 게임에 넘긴다. 모델은 획득 창의 표시, 키 소유, 전경 재확인을 구분한다. 다른 창과의 경합은 `layouts_keep_digits_while_shown_and_hand_them_back_on_release`가 검사한다. 드래그와 위치 저장은 모델 범위 밖이다.
- `crates/platform/src/hook/dispatch.rs`의 `DigitTarget`은 키를 누른 대상의 종류와 번호를 보존한다. `crates/app/src/app/pumps.rs`의 `hook_pump`가 전경 세대를 붙이고 `crates/app/src/app/coordinator/menu/mod.rs`의 `current_input`이 전경과 세대를 확인한다. `menu/overlay_inputs.rs`의 `handle_digit`은 획득 창 입력을 `menu/omni_input.rs`의 `handle_acquire_input`으로 전달한다. 두 파일은 `crates/app/src/app/coordinator` 아래 있다. 다른 창의 재개방, 창고 탭 교체, 사용자 이미지 목록 재정렬은 Rust 시험에서 다룬다. 획득 창은 활성 모아 보기와 지역 배치도에 예약된 단독 숫자 키를 표시하지 않는다.
- `crates/app/src/session/edits.rs` (`acquire_purchases`, `toggle_purchase`, `apply_acquisition_edit`, `set_gem_acquired`) applies acquisition changes. `crates/core/src/acquire.rs` (`vendor_targets`, `lilly_targets`, `Candidate::reward_offer`, `plan`) selects vendor targets and allocates one quest reward per offer. `plan` starts from the offers in `SlotState::claimed_rewards`, which `Session::navigate` in `crates/app/src/session/guide.rs` records when the guide passes a reward. A gem the player marks by hand claims nothing.

## Run

`bash tools/formal-traces/run.sh --negative wheel-paste-acquire`로 검색어, 키 입력, 획득 계획의 관측값([Rust 시험](../../../crates/core/tests/formal_traces/wheel_paste_acquire.rs))을 재생한다.

Use $statechart with `spec/WheelPasteAcquire.tla` and `spec/view.mjs`. Use `spec/WheelPasteAcquire.cfg` for verification and `spec/WheelPasteAcquireFlow.cfg` for the bounded overview. The view folds steps that retain the same operator label. The shortest paths retain worker acceptance, send and initial placement.

Direct TLC from the repository root with `TLA2TOOLS` set to the JAR. Exit 12 signals an invariant violation and exit 13 an action-property violation.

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

- **U-01 · `NoDigitsWhileHidden`.** Failed native show leaves digit ownership unset. Successful show publishes ownership after the native call and the second foreground check. Hide revokes ownership first.
- **A-21 · `NoStaleOrHiddenPurchaseCommit`.** Failed native show produces no `ShownPurchase`. Foreground loss right after a successful show hides the window before any digit is published. In a scratch copy, dropping the condition in `RecheckFront`, or letting `ConfirmPopup` run from `inFront`, violates `AutomaticAcquisitionRequiresFocus`. The existing Rust tests cover failed presentation and digit ownership at the visibility edges. Live Win32 failure and in-game digit input [미검증].

- **Wheel round trip.** In a scratch copy, make `Step` stay put at the last page, make it stop at the ends of the list only, enter the entry above through `First`, or wrap a lone entry to `First` instead of `FarEnd`. Each violates `WheelGoesRound` in 5 states. With that rule removed, the `First` change violates `ScrollFollowsSelection`. Keeping the old entry on a skipped position or an installed result violates `CursorWithinViewBounds`.
- **Map recall.** In a scratch copy, remove the cancellation from `RecallMap` or limit it to wheel jobs to violate `ReloadCancelsLiveJobs`. Keeping the snapshots violates `InvalidationClearsSnapshots`.
- **C-12:** The wheel uses the original owned entry and search reload clears the foreground cursor. Mixing the old cursor with the new list would be model drift. See `PasteState::pick`, `step_in_context` and `outcome_in_context` in `omni/paste.rs` and `apply_search_reload` in `pumps.rs`.
- 휠 모드에서 새 요청의 번호를 유효하다고 처리하면 `RequestsReplacePopup`이 실패한다. 첫 결과에서 모드 번호 검사를 빼거나 정상 번호를 거부하면 `ModeTicketControlsWheel`이 실패한다. 번호가 달라졌다고 구매 창 준비까지 막으면 `PurchasePopupAvailable`이 실패한다.
- **A-20/W-15:** The foreground wheel, each pending wheel snapshot and the worker mode compare epochs. A wheel end preserves epoch-less direct requests. See `PasteState::end_wheel` in `omni/paste.rs` and `wheel_epoch_ended` and `PasteWorker::cancel_wheel` in `paste.rs`.
- **U-03:** The coordinator applies the session edit first, then flips the view only for `Ok(true)`. Dropping the view update creates divergence in the mutation. `AcquireWindow::toggle` discards the fallible GPUI result, so failure would leave the session edit applied. Reachability of that failure on a live current window [미검증]. See `handle_acquire_input` in `coordinator/menu/omni_input.rs` and `toggle_row` and `AcquireWindow::toggle` in `acquire_popup.rs`.

## Bounds and exclusions

### 트레이스가 가정하는 것

- `CursorView`가 모델의 세 논리 페이지를 입력의 물리 위치로 바꾼다. 빈 줄이 섞인 입력에서는 0부터 세어 1, 3, 6번 줄이 1/3, 2/3, 3/3이다.
- `context.guard = "free"`인 경로만 재생한다. 작업자 전송, 배치와 재배치, 전경 변경, 표시 확정과 닫기 요청은 `Environment`가 진행하며 Rust 관측값을 쓰지 않는다.
- 항목 사이의 이동, 여러 창의 키 경합과 작업자 취소 경쟁은 트레이스에 없다. 실측, 전경과 편집의 결과는 시험이 정한 조건이다.

### 모델의 범위

Each run starts with the guide either enabled or disabled (off or paused) and holds that setting fixed. A pause during a run is not modeled. `handle_session_log` answers it by opening the slot selector, and `SlotOverlay::open` clears the paste state and the popup. A rejected pick on an empty pipeline leaves state unchanged. The model excludes guide switches during a request, exact regex contents, notice rendering and search entry filtering.

Full runs separate search, purchase and offer scenarios. The search case admits three requests plus one extra scroll for overlapping old and new wheel epochs. The purchase case caps direct picks at two and also allows wheel requests within the overall request bound. The outstanding work and result FIFO holds at most two requests. A scenario can have one list/view/area change, one map recall or one foreground-loss episode. A search pick starts on a string entry of three pages with one oversized page or on a number template of 5–7 that starts at 6. The two are either both visible in one list or each alone. Vendor strings use two chunks. Entries with a single page, longer lists and visibility that changes during a wheel are outside the model. The purchase case models one representative row, successful and failed initial creation/placement, native show outcomes, act 1 versus later acts and permission failure at edit time. The offer case models attempts to reserve one offer through a shared counter and an acquired/skipped exclusion flag. It identifies two competing gems and a prior claimant outside the plan. The separate guarded mode scenario admits one direct job, so invalidation can overlap acceptance, send or a waiting result. Flow omits mode guards, changes, focus loss and offer allocation, and limits the outstanding FIFO to one.

자동 요청은 `RevokeTicket`에서 같은 모드 번호를 무효화한다. 전송 전이면 작업자가 전송을 거절하고, 전송 뒤라면 성공 결과를 받아도 휠을 열지 않는다. 다른 요청은 전송과 첫 성공 결과 처리 사이에 `ExpireModeTicket`으로 번호가 바뀔 수 있다. 훅을 사용할 수 있고 젬 링크 창은 닫혀 있다고 가정한다. `ticketValid`는 기본 모드에서 받은 번호가 아직 유효한지를 나타낸다. 휠 모드에서 받은 번호로는 다시 진입할 수 없다. 원자 연산 내부와 창 생성 대기 중의 순서는 검사하지 않는다. 흐름 설정에서는 모드 번호를 유지한다.

The model represents cancellation with job flags, coalesces admission failures, and treats the final worker check and send decision as one step. `SearchAreaChanged` cancels a live automatic search on area change. It excludes the native check-to-send interval, focus loss between the second foreground check and the acquisition edit as a violation, wraparound, mixed search/vendor sequences, competing digit owners, real hook queue saturation, GPUI window update errors, drag geometry and persistence, and full PoB candidate ranking. The always-enabled `Done` action represents waiting, so TLC deadlock checking cannot distinguish an idle operator from a stalled pipeline.

The model does not count repeated writes that leave an already-acquired row unchanged. `QueueProgress` concerns submitted jobs and results. It does not require the native window to appear.

Run mutations only on scratch copies. The checks have detected cursor-bound removal, each of the three wheel-end guard changes, stale or failed result acceptance, pending removal omission, cancelled send, mismatched popup or foreground epoch input, a dropped checkbox acknowledgement, repeated confirmation, missing digit revocation, and both offer capacity guard changes. A synthetic boundary probe isolates input guards that overlap with scheduling guards. Compare each new counterexample to the source and replay it before moving the sync commit. Use $maintain-formal-verification-skill for later synchronization.
