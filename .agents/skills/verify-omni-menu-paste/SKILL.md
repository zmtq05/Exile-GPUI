---
name: verify-omni-menu-paste
description: "Check the Exile-GPUI Omni copy/capture/hold join, capture routing, search dismissal, and shared MenuWatch handoffs with TLC. Use when changing the files in the Coverage Record, or when changing how settings edits or finished async work reach the coordinator."
---

# Verify Omni, search, and menu dismissal

## Coverage Record

**Sync commit** `74a9590a`.

| Model behavior | Rust sources and entry points |
| --- | --- |
| Omni admission, restart, copy, capture and hold | `crates/app/src/app/mod.rs` (`accepts_action`, `OmniInput::submit`), `crates/app/src/app/coordinator/menu/mod.rs` (`drain_inputs`, `handle_hook`, `current_input`, `game_foreground`), `crates/app/src/omni/press.rs` (`decide_by`, `decide_screen`, `omni_effect`), `crates/app/src/app/coordinator/menu/omni_input.rs` (`handle_omni_input`), `crates/app/src/app/coordinator/menu/search.rs` (`handle_search_input`, `handle_worker_result`, `handle_paste_result`) |
| Capture ownership, results and epochs | `crates/app/src/omni/mod.rs` (`MenuState::reserve_capture_id`, `ForegroundEpoch`), `crates/app/src/app/windows.rs` (`Attached::in_foreground`, `start_calibration`), `crates/app/src/app/coordinator/calibration.rs` (`CalibrationPhase::take_reply`), `crates/app/src/app/coordinator/menu/calibration.rs` (`handle_calibration_reply`), `crates/app/src/app/pumps.rs` (hook foreground), `crates/app/src/app/coordinator/attachment.rs` |
| Search and item menu handoff | `crates/app/src/omni/mod.rs` (`CursorExit`, `SearchDismissal`), `crates/app/src/omni/search.rs` (`capture_result`), `crates/app/src/app/coordinator/menu/{effects,commands,mod,overlay_inputs}.rs`, `crates/app/src/app/coordinator/{panels,lifecycle}.rs`, `crates/app/src/app/item_menu.rs` |
| Map info and ESC widget | `crates/app/src/ui/map_info.rs` (`ClickWatch`, open/place/close), `crates/app/src/app/coordinator/menu/effects.rs` (`show_map_info`), `crates/app/src/app/coordinator/hold_view.rs` (`begin_hold_view`, `end_hold_view`, `sync_hold_view`), `crates/app/src/app/coordinator/overlays.rs` (`MapInfoOrigin`, `close_map_info`), `crates/app/src/app/menu_widget.rs` (open/place/close), `crates/app/src/app/coordinator/menu/overlay_inputs.rs` (`recall_map_info`, dismissal and widget input), `crates/platform/src/hook/{controls,keyboard,mouse}.rs` (`MenuWatch` and dismissal events) |

Map info has three origins. An Omni copy and a plain recall watch outside clicks and ESC. The hold view and a recall with `recall_hold` show the map only while the key is down, so they arm the shared watch without a rectangle and react only to ESC.

캡처 작업자와 결과 수신기는 `Attached`가 함께 보유한다. 명령을 다 처리한 뒤 도착해 있던 작업자 결과 한 건을 즉시 완료되는 타이머를 받은 `Inbox::wait`가 다음 회차에 넘긴다. 다음 회차의 종료·연결 검사 후 결과를 적용한다. 대기 중 명령과 결과가 동시에 준비되면 `Inbox::wait`는 명령부터 꺼낸다. 이 순서와 채널 종료는 Rust의 `commands_arriving_between_turns_do_not_starve_ready_workers`, `worker_results_do_not_reenter_the_command_queue`에서 확인한다. 명령 대기열이 한 번도 비지 않는 경우의 처리 기한은 보장하지 않는다.

## Properties

- `ItemMenuHookNotClobbered` requires a prepared watcher while an item menu waits and an active watcher once it is visible. A stale search guard could otherwise leave the menu waiting or unable to dismiss.
- `NoDoubleActivateHook` checks the activation fault marker on search activation and map placement. Search reposition updates the rectangle in place. Map reposition clears before rearming. A held map is armed once and keeps its watch when it moves. The model has no separate active-ID field for checking the native `MenuWatch::activate` precondition.
- `NoOverlayInBackground` requires the tracked menu, watch and join state to be cleared after foreground-loss handling. The live PID can change earlier than that cleanup.
- `InputGuardsHold` checks the fault marker for representative input guards and join decisions. `InputNeedsLiveForeground` checks the tracked foreground and live PID on accepted presses, copy and detection replies, hold results, item picks, map-links requests, map recall and the hold view.
- `OmniPressResetsJoin` checks that a press starts with fresh copy, capture and hold state or only closes an open search. `JoinInputsAcceptedOnce` catches duplicate copy and hold results.
- `JoinWaitsForCopy` catches resolution before copy arrives. `ClassifiedCopySelectsOutcome` checks item and map routing and catches search fallback on an unresolved item. `LongHoldSkipsSearch` catches search fallback on the empty-copy long branch of ShortLong. Purchase may close an open item menu there. `DirectScreenSkipsHold` requires a recognized passive tree, Betrayal or runeshaping screen to resolve on the empty copy without waiting for the hold and without opening search.
- `CaptureOwnership` checks that calibration excludes an Omni join and that capture fields belong to their requests. `MatchedCalibrationReplyConsumesRequest` checks that a state-changing matching reply clears the pending request, including after epoch invalidation. Detection requires a waiting press with the same ID and generation. Editor opening is outside the model.
- `CursorEntryBelongsToSearch` catches cursor-entry state surviving a search close. `SharedWatchHasOwner` checks prepared item and map watch ownership and keeps the search watch paired with its disarm guard. `HeldMapWatchesOnlyEscape` catches a held map that would close on a click to move or that ESC could not close. `HeldMapSurvivesOutsideClick` and `HeldMapClosesOnEscape` check the two dismissals themselves: a delivered click leaves the held map open, and ESC can always close it unless an ESC widget is in front. `EscapeTakesFrontWindow` keeps ESC away from a menu behind a widget raised after it.
- `FailedMapPreparationClearsHook` catches a watch left prepared after failure. `MapLinksRequiresMap` checks that the handoff starts with a map popup. `EscapePreparationRequiresClosedWidget` catches a new preparation replacing a shown ESC widget.
- TLC also checks types and deadlock.

## Run from a scratch copy

Copy `spec/*` into a fresh directory outside the checkout and run there with Java and `TLA2TOOLS` set.

```powershell
java -XX:+UseParallelGC -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config OmniMenuPaste.cfg OmniMenuPaste.tla
node --disable-warning=ExperimentalWarning "$statechartScript" OmniMenuPaste.tla --config OmniMenuPasteFlow.cfg --view view.mjs --out "$freshChartDirectory"
```

Set `$statechartScript` to the installed statechart skill's `scripts/statechart.ts`. For full analysis use `OmniMenuPaste.cfg`, which exceeds the 500-state chart budget. The flow config checks the shared invariants and properties applicable with `FlowOnly = TRUE`. No map window opens there, so its pass says nothing about held, recalled or copied maps. Only the full config checks the three held-map rules. It shows both copy and capture arrival orders, selection and shared-menu dismissal. Outside click and ESC dismissal have the same transition in this config, and foreground loss is disabled.

TLC 2.19 reached 3,825 distinct states at depth 11 in the full config and 10 at depth 6 in the flow config, and every configured rule passed. After any edit, rerun both configs. Mutate changed safety guards in isolated scratch copies and verify that TLC reports the expected invariant or action property before updating the sync commit.

Mutations confirmed on the full config:

| Break | Reported rule |
| --- | --- |
| Held map arms the mouse watch | `HeldMapWatchesOnlyEscape` |
| Outside click closes a held map despite its ESC-only watch | `HeldMapSurvivesOutsideClick` |
| ESC no longer closes a held map | `HeldMapClosesOnEscape` |
| The ESC widget takes ESC even behind a map raised later | `HeldMapClosesOnEscape` |
| ESC closes a menu behind the ESC widget | `EscapeTakesFrontWindow` |
| Held map arms again when it moves | `NoDoubleActivateHook` |
| Recall or hold view keeps the previous menu's watch | `SharedWatchHasOwner` |
| Recall or hold view skips the live PID check | `InputNeedsLiveForeground` |
| Recognized screen waits for the hold or falls back to search | `InputGuardsHold`, and `DirectScreenSkipsHold` once the matching check in `JoinDecision` is removed too |
| Search opens while the regex feature is off | `InputGuardsHold` |
| Long hold falls back to search | `LongHoldSkipsSearch` |
| Item menu opens without a prepared watch, or a late search disarm clears it | `ItemMenuHookNotClobbered` |
| A repeat press keeps the old hold result | `OmniPressResetsJoin` |

## Bounds

설정 변경과 비동기 결과가 Coordinator 반복문에서 처리되는 순서는 이 모델과 자동 시험이 다루지 않는다. 설정 창의 변경은 공유 셀에 표시만 남기지 말고 `Inbox` 명령으로 보낸다. 그래야 대기가 바로 깨고, 앞서 들어온 포커스 상실이나 종료와의 순서가 유지된다. 끝난 비동기 결과도 `MenuInput::Prices`처럼 같은 큐로 보내, 반복문에서 따로 확인하는 함수를 만들지 않는다. 따로 확인하면 이전 설정의 결과가 대기 중인 설정 변경보다 앞서 적용될 수 있다. 큐에 있는 동안 설정이 바뀔 수 있으므로 받는 쪽은 `handle_fetched_prices`처럼 요청할 때의 설정과 지금 설정을 비교한다.

메뉴 상태와 훅의 전달 시점을 다룬다. 단축키를 바꿀 때 기존 Omni 동작을 끝내는 처리와 획득 창의 숫자키 우선순위는 플랫폼의 훅 테스트와 `crates/core/src/input/scene.rs`의 `every_ordered_stack_of_three`에서 별도로 확인한다.

The model assumes every Omni hold event (Short, Long, Release) reaches the coordinator. Under a full hook queue, the `retry` part of `.agents/skills/verify-win32-hook-capture/` covers delivery and its order before the next press. The model uses one attached live game process, one replaceable Omni request, one shared item/search/map watch and an independent ESC watch. ID and epoch comparisons use equality classes. ID allocation order, wraparound, native HWND reuse, hook inbox scheduling and pixel geometry are outside the model. Coordinator input handling and its immediate menu effect share a transition. Worker copy/capture and hold events can arrive in either order. The copy result abstracts parsing. It omits the outcomes that open other panels: gem cutting, essence table, stash prices and anoints. Screen outcomes include the recognized passive tree, Betrayal and runeshaping screens only as far as they end the join and close the item menu. What those screens open, direct paste and the slot selection fallback are omitted. Search and map placement are abstracted to the outcomes relevant to arming or disarming a watch. Calibration starts with the shared menu slot empty and allows an independent ESC widget. The model omits editor state, target expiry and request failure. `Scene::escape` gives ESC to the window raised last. Stash prices, anoints and gem cutting can take ESC from a shared menu they were raised over. The model has only the ESC widget and the shared menu, so it allows ESC to reach the shared menu in that case too. The Rust tests `every_ordered_stack_of_three` and `escape_ids_tell_windows_and_reopened_windows_apart` and the hook tests cover which overlay ESC closes. A cheat sheet, the slot selection and gem links leave ESC to an open shared menu or tree whatever the order (`Escape::AfterMenus`). The ESC subflow begins at delivery of the long-press event under the default-mode precondition and abstracts native dragging, submenu selection and geometry. A wrong-ID item pick can look identical to a valid pick, and the action properties allow steps that leave all variables unchanged. For wheel paste and the purchase popup use `.agents/skills/wheel-paste-acquire/`.
