---
name: verify-omni-menu-paste
description: "TLC for Omni copy/capture/hold, capture routing, search dismissal, MenuWatch handoffs and coordinator delivery of settings and async results."
---

# Verify Omni, search, and menu dismissal

## Coverage Record

**Sync commit** `9cef00be2d15`.

빠른 메뉴 배치와 맵 정보 문구는 만능 키의 복사·캡처·길게 누르기 판정이나 공유 MenuWatch를 넘겨주는 순서를 바꾸지 않는다. `ScenePriority`는 공유 메뉴와 빠른 메뉴, 앞에 놓인 창 한 개의 ESC 우선순위를 검사한다.

| Model behavior | Rust sources and entry points |
| --- | --- |
| Omni admission, restart, copy, capture and hold | `crates/app/src/app/mod.rs` (`accepts_action`, `OmniInput::submit`, `OmniTarget::capture`, `OmniTarget::validate`), `crates/app/src/app/coordinator/menu/mod.rs` (`drain_inputs`, `handle_hook`, `current_input`, `starts_action`, `action_foreground`), `crates/app/src/app/coordinator/mod.rs` (`foreground_game`), `crates/app/src/omni/press.rs` (`decide_by`, `decide_screen`, `omni_effect`), `crates/app/src/app/coordinator/menu/omni_input.rs` (`handle_omni_input`, `resolve_omni`), `crates/app/src/app/coordinator/menu/search.rs` (`handle_search_input`, `handle_worker_result`, `handle_paste_result`) 복사만 해도 훅에서 누른 모드 번호와 처리 시점의 지역 세대를 보관한다. 모드나 지역이 바뀌면 젬 세공 입력·즉시 붙여넣기·구매를 취소하고 아이템 조회는 유지한다. 구매는 현재 구매 가능 지역에서만 허용하고, 막힌 구매는 아이템 메뉴도 닫지 않는다. |
| Capture ownership, results and epochs | `crates/app/src/omni/mod.rs` (`MenuState::reserve_capture_id`, `ForegroundEpoch`), `crates/app/src/app/windows.rs` (`Attached::in_foreground`, `start_calibration`), `crates/app/src/app/coordinator/calibration.rs` (`CalibrationPhase::take_reply`), `crates/app/src/app/coordinator/menu/calibration.rs` (`handle_calibration_reply`), `crates/app/src/app/pumps.rs` (hook foreground), `crates/app/src/app/coordinator/attachment.rs` |
| Search and item menu handoff | `crates/app/src/omni/mod.rs` (`CursorExit`, `SearchDismissal`, `MenuState::pick_search_opening`, `sync_search_dismissal`), `crates/app/src/omni/search.rs` (`capture_result`), `crates/app/src/app/coordinator/menu/{effects,commands,mod,overlay_inputs}.rs`, `crates/app/src/app/coordinator/{panels,lifecycle}.rs`, `crates/app/src/app/item_menu.rs`, `MenuWatch::deactivate_owner`, `MenuWatch::clear_owner`. 검색 항목·도구·제목줄 닫기는 열기 번호와 전경 세대를 확인한다. 트레이 보정은 열기 번호를 쓰지 않는다. |
| Map info and ESC widget | `crates/app/src/ui/map_info.rs` (`ClickWatch`, open/watch/place/close), `crates/app/src/app/coordinator/menu/effects.rs` (`show_map_info`), `crates/app/src/app/coordinator/hold_view.rs` (`ready_hold_views`, `begin_hold_view`, `end_hold_view`, `sync_hold_view`), `crates/app/src/app/coordinator/overlays.rs` (`MapInfoOrigin`, `close_map_info`), `crates/app/src/app/menu_widget.rs` (open/place/close), `crates/app/src/app/coordinator/menu/mod.rs` (`close_surface`, quick menu key and long ESC in `handle_hook`), `crates/core/src/input/scene.rs` (`Scene::escape`), `crates/app/src/app/coordinator/menu/overlay_inputs.rs` (`recall_map_info`, `open_menu_widget`, dismissal and widget input), `crates/platform/src/hook/{controls,keyboard,mouse}.rs` (`MenuWatch` and dismissal events), `app/windows.rs::finish_map_info_open`. 맵을 열면 검색 감시를 해제하고 휠 작업을 취소한 뒤 맵 감시를 준비한다. 직접 다시 열면 처리 중인 만능 키 입력(`RecallClearsJoin`), 대기 중인 게임 복사와 첫 검색·구매 붙여넣기도 취소한다. 실패하면 검색과 휠을 유지한다. |

Map info has three origins. An Omni copy and a plain recall watch outside clicks and ESC. The hold view and a recall with `recall_hold` show the map only while the key is down, so they dismiss only on ESC or release. While the window is still hidden, `MapInfoWindow::place` activates the shared watch without a rectangle, which turns outside-click dismissal off, and then sets the rectangle that covers the stash. The hold view skips the map while an item menu, gem links, search or map is open.

캡처 작업자와 결과 수신기는 `Attached`가 함께 보유한다. 명령을 다 처리한 뒤 도착해 있던 작업자 결과 한 건을 즉시 완료되는 타이머를 받은 `Inbox::wait`가 다음 회차에 넘긴다. 다음 회차의 종료·연결 검사 후 결과를 적용한다. 대기 중 명령과 결과가 동시에 준비되면 `Inbox::wait`는 명령부터 꺼낸다. 이 순서와 채널 종료는 Rust의 `commands_arriving_between_turns_do_not_starve_ready_workers`, `worker_results_do_not_reenter_the_command_queue`에서 확인한다. 명령 대기열이 한 번도 비지 않는 경우의 처리 기한은 보장하지 않는다.

## Properties

- `ItemMenuHookNotClobbered` requires a prepared watcher while an item menu waits and an active watcher once it is visible. A stale search guard could otherwise leave the menu waiting or unable to dismiss.
- `NoDoubleActivateHook` checks the activation fault marker on search activation and map placement. 검색 이동에 성공하면 활성 감시 영역만 바꾼다. 배치에 실패하면 준비는 남기고 감시만 중지한다. 다시 보이면 같은 번호로 활성화한다. 표시 요청 취소나 훅 설치 실패 때 준비를 해제한다. 보이는 검색과 맵 정보는 마우스 감시 없이도 ESC로 닫는다. Map reposition clears before rearming. A held map is armed once and keeps its watch when it moves. `m.hook`은 코디네이터가 넘겨주는 메뉴 종류와 준비·활성 단계를 나타낸다. `hook/thread.rs`가 넘긴 창 ID로 `hook/controls.rs`가 활성 감시와 준비 요청을 각각 해제하는 과정은 `verify-win32-hook-capture`의 `menu`에서 검사한다.
- `NoOverlayInBackground` requires the tracked menu, watch and join state to be cleared after foreground-loss handling. The live PID can change earlier than that cleanup.
- `InputGuardsHold` checks the fault marker for representative input guards and join decisions. `InputNeedsLiveForeground` checks the tracked foreground and live PID on accepted presses, copy and detection replies, hold results, item picks, map-links requests, map recall and the hold view.
- `OmniPressResetsJoin` checks that a press starts with fresh copy, capture and hold state or only closes an open search. `JoinInputsAcceptedOnce` catches duplicate copy and hold results.
- `JoinWaitsForCopy` catches resolution before copy arrives. `ClassifiedCopySelectsOutcome` checks item and map routing and catches search fallback on an unresolved item. `LongHoldSkipsSearch` catches search fallback on the empty-copy long branch of ShortLong. 유효한 긴 누름은 구매를 선택할 수 있다. 누른 뒤 모드나 지역이 바뀌면(`change`) 캡처 결과와 상관없이 구매 효과를 버리고 열린 메뉴를 그대로 둔다. 패시브 트리는 모드가 바뀐 때만 창을 닫기 전에 무시한다. 배신과 룬형성 화면은 그대로 열린 메뉴를 닫고, 정규식 검색도 연다. 캡처한 화면이 지금 게임 창과 다르면(`contextOK`) 셋 다 버린다(`InputGuardsHold`). `DirectScreenSkipsHold` requires a recognized passive tree, Betrayal or runeshaping screen to resolve on the empty copy without waiting for the hold and without opening search.
- `CaptureOwnership` checks that calibration excludes an Omni join and that capture fields belong to their requests. `MatchedCalibrationReplyConsumesRequest` checks that a state-changing matching reply clears the pending request, including after epoch invalidation. Detection requires a waiting press with the same ID and generation. Editor opening is outside the model.
- `CursorEntryBelongsToSearch` catches cursor-entry state surviving a search close. `SharedWatchHasOwner` checks prepared item and map watch ownership and keeps the search watch paired with its disarm guard. `HeldMapWatchesOnlyEscape` catches a held map that would close on a click to move or that ESC could not close. `HeldMapSurvivesOutsideClick` and `VisibleMenuClosesOnEscape` check that outside clicks leave a held map open and ESC closes a visible menu unless the ESC widget is in front. `EscapeTakesFrontWindow` keeps ESC away from a menu behind a widget raised after it.
- `FailedMapPreparationClearsHook` catches a watch left prepared after failure. `MapLinksRequiresMap` checks that the handoff starts with a map popup. `EscapePreparationRequiresClosedWidget` catches a new preparation replacing a shown ESC widget. `WidgetOpensWithoutItemMenu` checks that opening the ESC widget closes an item menu first. `HoldViewKeepsOpenMenu` checks that a hold-view attempt leaves an open menu in place. `holdAttempt` records each request so the blocked branch is an observed transition rather than stuttering.
- `EffectMatchesTarget`은 검색 한 건의 즉시 붙여넣기와 구매 효과를 구분한다. 구매는 현재 프로필도 맞아야 한다. `RejectedInputPreservesState`는 늦은 응답과 잘못된 선택이 메뉴 및 대기 상태를 바꾸지 않는지 검사한다.
- `FailedRecallKeepsSearch`, `ReadingBlocksPreview`, `LinkFallbackAvailable`, `LinkFallbackClosesMap`은 실패한 맵 열기, 미리보기가 가리는 창, 맵 링크가 없거나 전경을 잃었을 때의 닫기를 검사한다.
- `LongEscapeRespectsScene`과 `ScenePriority`는 ESC 기한과 수신 시 앞 창을 다시 확인하고 맨 앞 젬 링크에도 우선권을 준다. 겹친 메뉴가 게시된 뒤의 창고 가림도 검사한다.
- `JoinProgress`는 복사와 나머지 캡처·누름 판정, 전경 이탈 정리가 `Next`에서 계속 가능하면 결국 처리되는 조건에서 각 대기가 끝나는지 검사한다. 새 누름은 진행 중인 요청을 교체할 수 있다.
- TLC also checks types and deadlock.

- `DelayOwnership`과 `DelayTargetOnly`는 ESC를 누를 때 선택한 종류와 열기 번호를 수신까지 보존한다. 맨 앞 창이 바뀌거나 전경 PID가 달라져도 기존 대상만 닫는다. 같은 창을 다시 열었거나 종류만 달라도 닫지 않는다. `DelayReturns`는 실제로 선택 가능한 전달을 무한히 미루지 않으면 요청이 처리되거나 전경 정리가 끝나는지 검사한다.
- `StaleSurfaceKeepsOpening`은 이전 창에 보낸 닫기 요청이 공유 메뉴나 위젯을 닫지 않는지 검사한다. `m.ignored`는 오래된 닫기, 대상이 없는 ESC, 누르고 있는 맵의 바깥 클릭을 처리할 때 바뀐다. 실제 창 상태가 그대로여도 이 전이를 검사한다.

## Run from a scratch copy

Java 21에서 `bash tools/formal-traces/run.sh --negative verify-omni-menu-paste`로 ESC 대상과 열기 번호([Rust 시험](../../../crates/core/tests/formal_traces/verify_omni_menu_paste.rs))를 재생한다.

Copy `spec/*` into a fresh directory outside the checkout and run there with Java and `TLA2TOOLS` set.

```powershell
java -XX:+UseParallelGC -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config OmniMenuPaste.cfg OmniMenuPaste.tla
node --disable-warning=ExperimentalWarning "$statechartScript" OmniMenuPaste.tla --config OmniMenuPasteFlow.cfg --view view.mjs --out "$freshChartDirectory"
```

Set `$statechartScript` to the installed statechart skill's `scripts/statechart.ts`. For full analysis use `OmniMenuPaste.cfg`, which exceeds the 500-state chart budget. The flow config checks the shared invariants and properties applicable with `FlowOnly = TRUE`. No map window opens there, so its pass says nothing about held, recalled or copied maps. Only the full config checks the held-map and visible-menu rules. It shows both copy and capture arrival orders, selection and shared-menu dismissal. ESC can close a visible search before mouse activation. Foreground loss is disabled.

After any edit, rerun both configs. Mutate changed safety guards in isolated scratch copies and verify that TLC reports the expected invariant or action property before updating the sync commit.

Mutations confirmed on the full config:

| Break | Reported rule |
| --- | --- |
| Stale paste or purchase closes an item menu | `EffectMatchesTarget` |
| Wrong item index or stale map link changes a window | `RejectedInputPreservesState` |
| Failed recall clears search or a preview interrupts wheel paste | `FailedRecallKeepsSearch`, `ReadingBlocksPreview` |
| Link request with no entries silently leaves the map open | `LinkFallbackAvailable` |
| Long ESC replaces a hidden item menu | `LongEscapeRespectsScene` |
| Deadline overlooks a front gem link or a widget passes a stash click | `ScenePriority` |
| Remove copy, remaining response service or foreground cleanup | `JoinProgress` |
| 전달할 열기 번호를 누락 | `DelayOwnership` |
| 현재 앞 창이나 전경 PID로 재판정, 원래 열기 번호 무시 또는 다시 열 때 교체 | `DelayTargetOnly` |
| 전달 정의는 남겨 두고 실제 전이에서 제거 | `DelayReturns` |
| Stale opening dismissed as the current one | `StaleSurfaceKeepsOpening` |
| Held map arms the mouse watch | `HeldMapWatchesOnlyEscape` |
| Outside click closes a held map despite its ESC-only watch | `HeldMapSurvivesOutsideClick` |
| ESC no longer closes a held map | `VisibleMenuClosesOnEscape` |
| The ESC widget takes ESC even behind a map raised later | `VisibleMenuClosesOnEscape` |
| ESC closes a menu behind the ESC widget | `EscapeTakesFrontWindow` |
| Held map arms again when it moves | `NoDoubleActivateHook` |
| Recall keeps the previous menu's watch | `SharedWatchHasOwner` |
| Recall or hold view skips the live PID check | `InputNeedsLiveForeground` |
| Recognized screen waits for the hold or falls back to search | `InputGuardsHold`, and `DirectScreenSkipsHold` once the matching check in `JoinDecision` is removed too |
| Search opens while the regex feature is off | `InputGuardsHold` |
| Long hold falls back to search | `LongHoldSkipsSearch` |
| Item menu opens without a prepared watch, or a late search disarm clears it | `ItemMenuHookNotClobbered` |
| The quick menu key opens the widget over an item menu | `WidgetOpensWithoutItemMenu` |
| Removing the no-open-menu guard lets a hold attempt replace an item menu | `HoldViewKeepsOpenMenu` |
| A purchase with a stale mode or area closes the item menu | `InputGuardsHold` |
| A Betrayal or runeshaping screen is dropped after a mode change, or a tree after an area change | `InputGuardsHold` |
| A tree from an older mode closes the item menu | `InputGuardsHold` |
| A repeat press keeps the old hold result | `OmniPressResetsJoin` |

## Bounds

### 트레이스가 가정하는 것

- 창의 표시, 닫기, 열기 번호와 실패 조건은 시험이 정한 입력이다. ESC 대상은 `Scene`이 고르고, 다음 입력에서 그 대상만 창 목록에서 뺀다. 화면 캡처나 실제 창은 실행하지 않는다.
- 두 번째 ESC는 자동 반복이 아니라 한 번 뗐다가 다시 누른 입력이다.
- 클릭 감시 설치 실패와 ESC 접수 거절은 서로 독립된 입력이다. 전경 PID가 바뀐 뒤 창을 정리하기 전에 ESC가 도착하는 경우도 따로 넣는다.
- `Covered` 시험은 상호작용할 수 있는 창들을 같은 자리에 겹쳐 놓는다. TLC가 좌표로 안팎을 따로 판정한다.

### 모델의 범위

별도 `DelayInit`은 검색, 맵 정보와 빠른 메뉴를 각각 두 번까지 열고 ESC 두 건의 접수와 전달을 나눈다. 같은 창의 중복 요청, 순서가 다른 창 두 곳, 두 번째 거절과 첫 번째 요청의 만료를 포함한다. 검색과 맵은 클릭 감시가 없어도 ESC로 닫을 수 있다. 전경 정리 전에 PID만 바뀌는 경우도 검사한다. `Scene`에서 실제 대상을 고르고 존재 여부를 확인하는 12개 지연 시나리오를 포함해 30개를 재생한다. 실제 훅 큐와 창 생성은 실행하지 않는다.

`crates/app/tests/race_stress/omni.rs`는 전경 이탈 뒤의 복사·캡처 결과를 확인한다. `omni_private.rs`는 이전 Esc와 휠 종료, 시세 응답이 다시 연 검색에 도착하는 순서를 바꿔 본다. 실제 대기열과 시세 캐시 갱신은 이 모델의 `InputNeedsLiveForeground`와 `StaleDismiss` 범위 밖이다.

설정 변경과 비동기 결과가 Coordinator 반복문에서 처리되는 순서는 이 모델과 자동 시험이 다루지 않는다. 설정 창의 변경은 공유 셀에 표시만 남기지 말고 `Inbox` 명령으로 보낸다. 그래야 대기가 바로 깨고, 앞서 들어온 포커스 상실이나 종료와의 순서가 유지된다. 끝난 비동기 결과도 `MenuInput::Prices`처럼 같은 큐로 보내, 반복문에서 따로 확인하는 함수를 만들지 않는다. 따로 확인하면 이전 설정의 결과가 대기 중인 설정 변경보다 앞서 적용될 수 있다. 큐에 있는 동안 설정이 바뀔 수 있으므로 받는 쪽은 `handle_fetched_prices`처럼 요청할 때의 설정과 지금 설정을 비교한다.

메뉴 상태와 훅의 전달 시점을 다룬다. 단축키를 바꿀 때 기존 Omni 동작을 끝내는 처리와 획득 창의 숫자키 우선순위는 플랫폼의 훅 테스트와 `crates/core/src/input/scene.rs`의 `every_ordered_stack_of_three`에서 별도로 확인한다.

The model assumes every Omni hold event (Short, Long, Release) reaches the coordinator. Under a full hook queue, the `retry` part of `.agents/skills/verify-win32-hook-capture/` covers delivery and its order before the next press. The model uses one attached live game process, one replaceable Omni request, one shared item/search/map watch and an independent ESC watch. ID and epoch comparisons use equality classes. ID allocation order, wraparound, native HWND reuse, hook inbox scheduling and pixel geometry are outside the model. Coordinator input handling and its immediate menu effect share a transition. Worker copy/capture and hold events can arrive in either order. The copy result abstracts parsing. It omits the outcomes that open other panels: gem cutting, essence table, stash prices and anoints. Screen outcomes include the recognized passive tree, Betrayal and runeshaping screens only as far as they end the join and close the item menu. What those screens open and the slot selection fallback are omitted. PasteNow is checked up to its effect on the item menu. Clipboard submission and the actual paste are outside this model. Search and map placement are abstracted to the outcomes relevant to arming or disarming a watch. The hold view samples gem links, pending paste, wheel and availability at admission. Stash coverage assumes overlapping interactive rectangles already published to Scene. Native updates between publications are outside this check. The hook test `covered_stash_does_not_receive_clicks_or_item_keys` checks this for a visible menu and a held map. The universal search key, which cancels the join and opens or closes search, is omitted. Calibration starts with the shared menu slot empty and allows an independent ESC widget. The model omits editor state, target expiry and request failure. `Scene::escape` gives ESC to the window raised last. Stash prices, anoints and gem cutting can take ESC from a shared menu they were raised over. `EscapeOwner` checks an additional front surface by its ESC policy. The model keeps state only for the ESC widget and shared menu. It leaves the lifetime of that additional surface to the environment. The Rust tests `every_ordered_stack_of_three` and `escape_ids_tell_windows_and_reopened_windows_apart` and the hook tests cover which overlay ESC closes. A cheat sheet, the slot selection and gem links leave ESC to an open shared menu or tree whatever the order (`Escape::AfterMenus`). The ESC subflow begins at delivery of the long-press event under the default-mode precondition and abstracts native dragging, submenu selection and geometry. Rejected picks toggle `ignored`. Action properties allow stuttering, so the link fallback is also checked for enabledness. For wheel paste and the purchase popup use `.agents/skills/wheel-paste-acquire/`. 모드와 지역 변경에 따른 입력 취소 및 맵 열기 실패 시 검색 유지는 모델에서 검사한다. 휠 취소 호출은 앱 소스와 대조했다.
