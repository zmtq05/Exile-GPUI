---
name: verify-omni-menu-paste
description: "Check the Exile-GPUI Omni copy/capture/hold join, capture routing, search dismissal, and shared MenuWatch handoffs with TLC. Use when changing the files in the Coverage Record, or when changing how settings edits or finished async work reach the coordinator."
---

# Verify Omni, search, and menu dismissal

## Coverage Record

**Sync commit** `bc679617`.

| Model behavior | Rust sources and entry points |
| --- | --- |
| Omni admission, restart, copy, capture and hold | `crates/app/src/app/mod.rs` (`accepts_action`, `OmniInput::submit`), `crates/app/src/app/coordinator/menu/mod.rs` (`drain_inputs`, `handle_hook`, `game_foreground`), `crates/app/src/omni/press.rs` (`decide_by`, `decide_screen`, `omni_effect`), `crates/app/src/app/coordinator/menu/omni_input.rs` (`handle_omni_input`), `crates/app/src/app/coordinator/menu/search.rs` (`handle_search_input`, `handle_worker_result`, `handle_paste_result`) |
| Capture ownership, results and epochs | `crates/app/src/omni/mod.rs` (`MenuState::reserve_capture_id`, `ForegroundEpoch`), `crates/app/src/app/windows.rs` (`Attached::in_foreground`, `start_calibration`), `crates/app/src/app/coordinator/calibration.rs` (`CalibrationPhase::take_reply`), `crates/app/src/app/coordinator/menu/calibration.rs` (`handle_calibration_reply`), `crates/app/src/app/pumps.rs` (hook foreground), `crates/app/src/app/coordinator/attachment.rs` |
| Search and item menu handoff | `crates/app/src/omni/mod.rs` (`CursorExit`, `SearchDismissal`), `crates/app/src/omni/search.rs` (`capture_result`), `crates/app/src/app/coordinator/menu/{effects,commands,mod,overlay_inputs}.rs`, `crates/app/src/app/coordinator/{panels,lifecycle}.rs`, `crates/app/src/app/item_menu.rs` |
| Map info and ESC widget | `crates/app/src/ui/map_info.rs` (`ClickWatch`, open/place/close), `crates/app/src/app/menu_widget.rs` (open/place/close), `crates/app/src/app/coordinator/menu/overlay_inputs.rs` (dismissal and widget input), `crates/platform/src/hook/{controls,keyboard,mouse}.rs` (`MenuWatch` and dismissal events) |

`cdb951c` changed the implementation of two existing promises. It drops the search guard through `close_search` before preparing the chat menu, and updates the active search rectangle via `update_item_menu_rect`. The later `12ebcdf` controls refactor retained separate item and ESC watchers. Gem-link and anoints changes move the out-of-scope outcomes of `decide_by` and do not change the modeled join. `21514e9` adds map rank interaction while retaining the outside-click watcher lifecycle.

캡처 작업자와 결과 수신기는 `Attached`가 함께 보유한다. 명령을 다 처리한 뒤 도착해 있던 작업자 결과 한 건을 즉시 완료되는 타이머를 받은 `Inbox::wait`가 다음 회차에 넘긴다. 다음 회차의 종료·연결 검사 후 결과를 적용한다. 대기 중 명령과 결과가 동시에 준비되면 `Inbox::wait`는 명령부터 꺼낸다. 이 순서와 채널 종료는 Rust의 `commands_arriving_between_turns_do_not_starve_ready_workers`, `worker_results_do_not_reenter_the_command_queue`에서 확인한다. 명령 대기열이 한 번도 비지 않는 경우의 처리 기한은 보장하지 않는다.

## Properties

- `ItemMenuHookNotClobbered` requires a prepared watcher while an item menu waits and an active watcher once it is visible. A stale search guard could otherwise leave the menu waiting or unable to dismiss.
- `NoDoubleActivateHook` checks the activation fault marker on search activation and map placement. Search reposition updates the rectangle in place. Map reposition clears before rearming. The model has no separate active-ID field for checking the native `MenuWatch::activate` precondition.
- `NoOverlayInBackground` requires the tracked menu, watch and join state to be cleared after foreground-loss handling. The live PID can change earlier than that cleanup.
- `InputGuardsHold` checks the fault marker for representative input guards and join decisions. `InputNeedsLiveForeground` checks the tracked foreground and live PID on accepted presses, copy and detection replies, hold results, item picks and map-links requests.
- `OmniPressResetsJoin` checks that a press starts with fresh copy, capture and hold state or only closes an open search. `JoinInputsAcceptedOnce` catches duplicate copy and hold results.
- `JoinWaitsForCopy` catches resolution before copy arrives. `ClassifiedCopySelectsOutcome` checks item and map routing and catches search fallback on an unresolved item. `LongHoldSkipsSearch` catches search fallback on the empty-copy long branch of ShortLong.
- `CaptureOwnership` checks that calibration excludes an Omni join and that capture fields belong to their requests. `MatchedCalibrationReplyConsumesRequest` checks that a state-changing matching reply clears the pending request, including after epoch invalidation. Detection requires a waiting press with the same ID and generation. Editor opening is outside the model.
- `CursorEntryBelongsToSearch` catches cursor-entry state surviving a search close. `SharedWatchHasOwner` checks prepared item and active map watch ownership and keeps the search watch paired with its disarm guard.
- `FailedMapPreparationClearsHook` catches a watch left prepared after failure. `MapLinksRequiresMap` checks that the handoff starts with a map popup. `EscapePreparationRequiresClosedWidget` catches a new preparation replacing a shown ESC widget.
- TLC also checks types and deadlock.

## Run from a scratch copy

Copy `spec/*` into a fresh directory outside the checkout and run there with Java and `TLA2TOOLS` set.

```powershell
java -XX:+UseParallelGC -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config OmniMenuPaste.cfg OmniMenuPaste.tla
node --disable-warning=ExperimentalWarning "$statechartScript" OmniMenuPaste.tla --config OmniMenuPasteFlow.cfg --view view.mjs --out "$freshChartDirectory"
```

Set `$statechartScript` to the installed statechart skill's `scripts/statechart.ts`. For full analysis use `OmniMenuPaste.cfg`, which exceeds the 500-state chart budget. The flow config checks the shared invariants and properties applicable with `FlowOnly = TRUE`. It shows both copy and capture arrival orders, selection and shared-menu dismissal. Outside click and ESC dismissal have the same transition in this config, and foreground loss is disabled.

TLC 2.19 reached 509 distinct states at depth 8 in the full config and 10 at depth 6 in the flow config, and every configured rule passed. After any edit, rerun both configs. Mutate changed safety guards in isolated scratch copies and verify that TLC reports the expected invariant or action property before updating the sync commit.

## Bounds

설정 변경과 비동기 결과가 Coordinator 반복문에서 처리되는 순서는 이 모델과 자동 시험이 다루지 않는다. 설정 창의 변경은 공유 셀에 표시만 남기지 말고 `Inbox` 명령으로 보낸다. 그래야 대기가 바로 깨고, 앞서 들어온 포커스 상실이나 종료와의 순서가 유지된다. `poll_rune_prices`처럼 끝난 비동기 결과를 직접 확인하는 함수는 `Inbox::next`가 대기 명령이 없을 때만 주는 `InboxDrained`를 인자로 받게 한다. 그러면 대기 명령을 처리하기 전에 부르는 코드가 컴파일되지 않는다. 먼저 호출하면 이전 설정의 결과가 대기 중인 설정 변경보다 앞서 적용된다.

메뉴 상태와 훅의 전달 시점을 다룬다. 단축키를 바꿀 때 기존 Omni 동작을 끝내는 처리와 획득 창의 숫자키 우선순위는 플랫폼의 훅 테스트와 앱의 `shared_digits` 테스트에서 별도로 확인한다.

The model assumes every Omni hold event (Short, Long, Release) reaches the coordinator. Under a full hook queue, the `retry` part of `.agents/skills/verify-win32-hook-capture/` covers delivery and its order before the next press. The model uses one attached live game process, one replaceable Omni request, one shared item/search/map watch and an independent ESC watch. ID and epoch comparisons use equality classes. ID allocation order, wraparound, native HWND reuse, hook inbox scheduling and pixel geometry are outside the model. Coordinator input handling and its immediate menu effect share a transition. Worker copy/capture and hold events can arrive in either order. The copy result abstracts parsing, and screen outcomes omit passive-tree and direct-paste execution. Search and map placement are abstracted to the outcomes relevant to arming or disarming a watch. Calibration starts with the shared menu slot empty and allows an independent ESC widget. The model omits editor state, target expiry and request failure. The ESC subflow begins at delivery of the long-press event under the default-mode precondition and abstracts native dragging, submenu selection and geometry. A wrong-ID item pick can look identical to a valid pick, and the action properties allow steps that leave all variables unchanged. For wheel paste and the purchase popup use `.agents/skills/wheel-paste-acquire/`.
