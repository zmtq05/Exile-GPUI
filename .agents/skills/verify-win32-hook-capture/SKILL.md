---
name: verify-win32-hook-capture
description: "TLC for Win32 hook input, MenuWatch locking, Dispatcher and calibration keys, wheel routing, Scene publication, gem links, paged notes, Omni EventRetry and WgcCapturer shutdown."
---

# Verify Win32 Hook MenuWatch, Key Disposition, Wheel, Calibration Keys, Omni Retry, and WGC Session

## Promises

The spec has twelve independent parts (`part` in `Win32HookCapture.tla`). TLC explores the sum of their state spaces. Each behavioral check concerns one part. `TypeOK` checks variable types across all twelve.

- **menu — `NoTornMenuWatchRect`, `OutsideClickClosesWatchedMenuOnly`:** `MenuWatch::outside` never accepts a `PhysicalRect` published for a different active ID. A held map publishes and moves its rect but never dismisses on outside clicks; a menu that prepared the watch always does. *Harm:* clicks inside a repositioned search menu dismiss it.
- **key — `KeyDispositionExclusive`, `KeyRepeatPreservesHeldDisposition`, `KeyUpHandsOffOverlap`**. 슬롯과 누름 전달 기록이 일치해야 한다. 같은 출처의 반복 눌림은 기존 판정을 유지한다. 먼저 누른 키를 떼면 이미 게임에 넘긴 반대 출처에 슬롯을 넘기고 겹침 기록을 비운다. `OtherSourceRecorded`와 `KeyRecovery`는 반대 출처의 입력을 독립 표본과 비교하고 전경 복귀와 훅 복구를 구분한다.
- **menu**의 `MenuCleanupRespectsOwner`는 이전 창이 뒤늦게 감시를 해제해도 새 창의 활성 ID, 준비 요청과 영역이 남는지 확인한다. 숨기기는 준비 요청을 유지하고 닫기는 자기 요청도 해제한다.
- **note**의 `NoteWheelDelivery`는 대기 중인 휠 입력이 게시 당시와 같은 창과 탭에만 전달되는지 검사한다. 제목만 바꾸면 입력은 유효하다.
- **stash**. 게임 전경에서 Ctrl만 누른 창고 휠은 Default·Wheel 모드에서 일반 휠보다 먼저 처리한다. `StashWheelRouting` checks the installed hook with stash enabled and matching tracked and physical Ctrl, then one blocking condition at a time. `StashDeltaAccounting` checks signed half and whole detents. A partial input is consumed without queuing an arrow. `StashRejectionKeepsOrClearsRemainder` checks that losing Ctrl clears the remainder while a held arrow or full queue preserves it. Arrow reversal and replay are outside this bound.
- **wgc — `NoWgcFrameAfterClosed`, `WgcUncheckedSelectionAborts`:** a closed flag sampled by the check after frame selection prevents return of a new or cached frame. A capture that exits selection without reaching the checked phase must discard the session and cache.
- **wheel — `NoModifiedWheelConsumed`, `ModifiedWheelKeepsWheelMode`, `PlainWheelConsumedInWheelMode`, `PopupWheelPasses`, `WheelEventRequiresConsumption`, `WheelExitResetsMode`:** after the stash route is excluded, a modified wheel passes through. The mode check compares the current mode to the passed modified wheel's snapshot while that snapshot remains. With admission available and a nonzero delta, a recorded plain-wheel verdict in hooked `Mode::Wheel` must be consumed unless the pointer is over a scrollable acquire popup or the front Anoints window (paged notes above it do not count in Wheel mode), which keep the wheel in both modes, and every dispatched wheel event requires a consumed verdict. A button ending Wheel or a loss of foreground resets Wheel to Default.
- **wheel — `BusySceneUsesLastRead`:** while `set_scene` holds the write lock, the last scene that a mouse or keyboard callback read decides the wheel. The wheel neither falls through to the game nor uses a guess. *Harm:* a wheel over a paged note or an open gem-links window scrolls the game while a window moves.
- **wheel — `FrontWindowPasses`, `NotePlainWheelTurnsPage`, `LinksPlainWheelStepsSets`, `LinksScrollInsidePasses`, `SceneOffPasses`, `SceneEventOnlyInDefault`, `SceneEventRequiresActiveSample`, `SceneOffReleasesHook`, `SceneOnKeepsHook`, `FailedInstallMeansNoHook`:** a gem-links or note event requires a true flag sample and a consumed verdict. A front window that keeps its wheel, a scrolling gem-links window under the pointer, a modifier, and a scene without sets or a paged note each let the wheel pass. A plain wheel over a paged note in front turns its page; elsewhere it steps the gem sets. After publication and `WM_SYNC_MENUS` processing, a foreground Default mode whose scene needs the mouse keeps the hook unless installation failed. A later sync or watchdog retry can restore it. `SceneOffReleasesHook`은 메뉴·창고 하위 탭 감시와 누른 트리 버튼이 없을 때만 적용한다.
- **cal — `NoStaleCalibrationSwallow`, `CalibrationPressReachesOverlay`:** 보정의 새 Enter·Esc는 화면을 읽었고 빠른 메모가 받지 않을 때만 보정이 받는다. 메모 종료 단축키는 방향키도 우선한다. 모델의 cal_active는 이 조건을 포함한다.
- **cal — `CalibrationGameKeyUpPasses`, `CalibrationSaveDoesNotRepeat`, `CalibrationOwnerStable`**. 뗌 검사는 게임에 넘긴 눌림을 보정 슬롯이 소유한 경우를 오류로 기록한다. 소유권 불변식이 이 조합을 금지하며, 모델에 독립적인 뗌 반환값은 없다. 보정 저장은 최초 눌림에서만 실행한다. 실제 눌림과 소유자는 일치해야 하며 재진입으로 뗌을 기록했을 때만 해제 뒤에도 이전 소유자가 남을 수 있다.
- **retry — `OmniEndNotLost`, `OmniEndBeforeNextPress`, `OmniLongBeforeEnd`, `OmniRetrySlotsSuffice`, `OmniFlushPreservesEvents`, `OmniDeadlineQueuesLong`:** after the key is up, the Short or Release stays queued or retained until the coordinator clears `omni_down`. 휠 모드가 Long 전에 판정을 취소하면 일반 뗌은 아무것도 보내지 않는다. 진입 시 `cancel_pending_omni`가 대기를 비우고, 아직 받지 않은 누름은 모드 토큰이 달라져 무시한다. `PendingCanceled`와 `StalePressIgnored`가 이 조건을 검사한다. A press that already sent Long keeps its Release in Wheel mode. The coordinator may drop a press whose `mode_ticket` is stale, but never that press's Short or Release. The receipt checks flag a new press before the previous one ends or a Long received after its ending. One Short/Long slot and one Release slot suffice. Flushing from the watchdog or while passing a new press preserves the outstanding events in order without duplicates. A deadline appends one Long to the outstanding events even when the channel is full. `RetryBeforeOther` checks that an ordinary event cannot overtake a retained completion.
- **picture**. 두 키의 기한이 겹치면 가이드 그림부터 보낸다. 한 칸에 둘 다 넣을 수 없을 때 `Long`은 재전송하지 않는다. `PictureCustody`와 `PictureOrder`는 이미 전달한 열기와 보류한 닫기, 뒤늦은 짧은 뗌, 키별 취소, 새 누름을 구분한다. `PictureReleaseProgress`는 수신과 재전송이 계속 가능하면 무한히 미루지 않는다는 가정 아래 두 키가 각자 닫히는지 검사한다.
- **hold, gate, worker**. `HoldDisposition`은 타이머 뒤 늦게 도착한 탭과 취소, `GateSafety`는 휠 전송 거절과 간격, `WorkerSafety`는 중단 이후의 전송과 합류 순서를 검사한다.
- **menu, wgc**. `OwnerOnly`는 나중에 열린 창이 오래된 해제 요청으로 사라지지 않게 한다. `WgcCacheSafety`는 풀 또는 프레임 크기 변경, 장치 손실과 클라이언트 크기 오류를 구분한다.
- **활성**. `ServiceProgress`는 `Next`에 포함되고 계속 가능한 결과 처리를 무한히 미루지 않을 때 보류한 종료 키, 화면 동기화, 보정 뗌, 프레임 선택과 워커 합류가 끝나는지 검사한다.

## Coverage Record

- **Sync commit:** `9cef00be2d15`.
- Scene::digit은 숫자 키와 문자 키를 받는 창을 구분한다. 창별 키 우선순위는 Rust에서 검사한다. MenuWatch 잠금과 키 차단, 휠 전달과 만능 키 종료 재시도는 같다.
- **Covered code:**
  - `crates/platform/src/hook/controls.rs`: `set_scene`, `read_scene`, `key_scene`, `MenuWatch`. `MapInfoWindow::place`는 누르는 동안 열린 맵 정보를 `activate(id, None)`으로 바깥 클릭 감시 없이 활성화한 뒤 `update_rect`로 가리는 영역을 게시한다. 두 호출은 창을 표시하기 전에 끝나고, 이동할 때도 영역을 먼저 게시한다. `deactivate_owner`는 소유자가 같은 활성 ID만 지운다. `clear_owner`는 그 뒤 준비 요청의 소유자를 따로 대조한다. `closing_active_menu_keeps_next_preparation`은 다음 창을 준비한 뒤 이전 창을 닫는 순서를 확인한다.
  - `crates/app/src/app/coordinator/panels.rs`는 `ui/notepad.rs`의 `QolModel::note_wheel_id`로 창 열기 번호에 `wheel_revision`을 더한다. `save`가 여러 페이지인 고정 탭의 인덱스 목록을 바꿀 때만 이 값을 올린다. `menu/mod.rs`의 `handle_hook`이 현재 번호를 다시 확인한다. `crates/app/tests/race_stress/pinned_notes.rs`에서 고정 해제, 제목 변경, 다시 열기와 한 페이지로 줄이기를 확인한다.
  - `crates/core/src/input/scene.rs`: `Scene::wheel`, `needs_mouse`, `passes_during_paste`. The model includes a paged note above Anoints and a fixed acquire popup; `every_ordered_stack_of_three` checks the stacking order.
  - `crates/platform/src/hook/thread.rs`: `HookHandle::set_scene` posts `WM_SYNC_MENUS` after the flag toggles. `watch_stash_tabs`도 하위 탭 감시 ID가 바뀌면 같은 메시지를 보낸다. `EVENT_SYSTEM_DESKTOPSWITCH`는 전경 알림과 별도로 받는다.
  - `crates/platform/src/hook/mouse.rs`: `wheel_watch_needs_mouse`, `overlay_needs_mouse`, `remove_mouse_hook` and the Default and Wheel mode wheel branches of `handle_mouse`.
  - `crates/platform/src/hook/mode.rs`: `mouse_watchdog`, `sync_mode_at`.
  - `crates/platform/src/hook/foreground.rs`: `reinstall`, `set_foreground_with`, `reconcile_input`, `reconcile_keyboard`. 일반 전경 전환과 중복 알림은 차단한 누름을 보존하고 데스크톱 전환·훅 복구는 놓친 뗌을 정리한다.
  - `crates/platform/src/hook/keyboard.rs`의 `calibration_key`는 최초 눌림의 보정 ID를 확인한다. `drain_missed_keys`는 재진입 중 게임에 넘긴 누름과 마지막 뗌을 출처별로 복구한다. 다음 입력, 타이머 판정, 물리 상태 확인 전에 실행한다. 새 저장·취소는 Scene을 읽었을 때만 받고, 메모 입력과 종료 단축키가 우선한다. `handle_key`와 `emit_deadlines`도 읽은 화면을 `State::scene`에 남긴다(`KeyReadsScene`).
  - `crates/platform/src/hook/dispatch.rs`의 `KeySlot`, `Press`, `accepts_source`, `missed_key`, `calibration_press`, `on_key`, `cancel_key`, `reconcile_key`, `seed_held_keys`가 논리 키 슬롯마다 동작을 맡은 출처와 겹쳐서 누른 출처를 관리한다. `EventRetry`의 `emit`, `flush`, `accepts_input`은 `OmniHold`와 `OmniRelease`를 재전송한다. Seeded는 첫 관측 이벤트에서 출처를 정한다. 같은 VK_RETURN으로 추정한 반대 Enter만 해제한다.
  - `crates/platform/src/hook/keyboard.rs`: the trailing Omni Release after a retained Long in `handle_key`, and the Long from `emit_deadlines`. `Dispatcher::cancel_omni`, called from `State::observe_mode` in `state.rs` and from `on_key`, resets `KeyMachine` (`crates/core/src/input/machine.rs`) unless Long has fired. `foreground.rs` `watchdog` flushes `EventRetry`. `handle_omni_input` in `menu/omni_input.rs` forwards to `track_omni` in `app/coordinator/overlays.rs`. `handle_hook` in `menu/mod.rs` drops a Press or Pending with a stale `mode_ticket` before it reaches `omni_down` and delivers every Long, Short and Release. 전경 이탈 시 end_omni가 누름 상태와 에센스 표를 함께 정리한다.
  - `crates/platform/src/capture/wgc.rs`: `Session::check_open`, `try_next_frame`, `capture`, `capture_region`. `poll_for_frame`은 기한 뒤 한 번 더 조회한다. 프레임 선택 순서는 Rust 테스트가 검사한다.
  - `crates/app/src/app/coordinator/panels.rs` (`publish_scene`, `scene`, `shown_scene`) publishes every shown window. `GemLinksWindow::wheel` in `crates/app/src/ui/gem_links.rs` says whether sets step.
  - `crates/app/src/capture_worker.rs`의 `request_stop`, `perform`, `Pending::drop`, `CaptureWorker::drop`을 접수부터 합류까지 대조한다. `crates/platform/src/hook/wheel.rs`의 `try_wheel`은 2틱을 임계값으로 한 별도 상태에서 대조한다.
- **Files:** `spec/Win32HookCapture.tla`, `spec/Win32HookCapture.cfg` (full), `spec/Win32HookCaptureFlow.cfg` (chart, calibration and Default-mode wheel with off/fixed gem links; modifiers, contention, front windows, install failure, and foreground changes disabled), `spec/labels.mjs` (Korean labels), `spec/view.mjs` (flow chart view), `spec/view-full.mjs` (full view, nothing hidden).

Move the sync commit forward only after confirming that the spec still describes the covered code at the new commit.

## How to Run

On Linux, run this model (or omit the skill name to check all models) from the repository root with Java, curl and GNU coreutils:

```bash
bash tools/check-formal-models.sh verify-win32-hook-capture
```

The script checks the SHA-256 digest of the TLA+ tools v1.7.4 release before it runs TLC. For an offline run, set `TLA2TOOLS` to a local copy of the same JAR. The check covers the modeled transitions, not the Rust implementation or a running Windows session.

On Windows, copy the spec and both configs to a temporary directory and run each config there. To generate a statechart, use `view-full.mjs` with the full config or `view.mjs` with the flow config.

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config Win32HookCapture.cfg Win32HookCapture.tla
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config Win32HookCaptureFlow.cfg Win32HookCapture.tla
```

Java 21에서 `bash tools/formal-traces/run.sh --negative verify-win32-hook-capture`로 키 판정과 휠 대상([Rust 시험](../../../crates/core/tests/formal_traces/verify_win32_hook_capture.rs))을 재생한다. `FixedPopupKeepsSetStepping`은 스크롤하지 않는 획득함 아래의 세트 넘김을 확인한다. `OmniReleaseSequence`는 일반·복구한 뗌의 큐와 재전송 순서를 검사한다.

## Findings

흐름 설정은 Wheel 모드를 제외한다. `ReconcilePress`는 보정과 일반 키에 같은 규칙을 적용한다. 훅 공백 중 처음 관측한 누름은 게임에 맡긴다. `RtRelease(TRUE)`는 놓친 Omni 뗌을 복구할 때 `Release`만 보낸다. 코어 시나리오 28개에서 두 키의 취소, 부분 전송과 재진입까지 재생했다.

- **Omni ending loss fixed (2026-12-19).** `Completion` had no Omni kind, so with a full queue the Short/Release of a consumed Omni press was dropped and `omni_down` stayed set. A Long that could not be sent also suppressed its trailing Release. `Completion::OmniHold` and `Completion::OmniRelease` now retain them, and the trailing Release follows a retained Long.

- **V-2 fixed.** `set_scene` writes the scene before the flag, on opening and on closing. A callback that sampled the old active flag before close reads the new scene and passes the wheel. The model separates the flag and lock updates and allows the in-flight flag read.
- 보정 중에 누른 Esc를 물리 상태로 복구할 때 일반 키 표에도 기록하면, 키를 뗀 뒤 다음 Esc가 게임으로 빠졌다. `Press::Calibration`이 같은 슬롯을 쓰며, 모든 키 뗌은 그 슬롯을 비운다. `cal_game_down`은 최초 눌림의 실제 전달 경로를 별도로 기록한다.

## Mutations (each caught, then dropped)

- 한 키의 대기 중인 닫기를 없애면 `PictureCustody`가 실패한다. 같은 기한의 순서를 바꾸거나 뗌과 동시에 보낸 열기가 실패했는데도 닫기를 추가하면 `PictureOrder`, 재전송을 없애면 `PictureReleaseProgress`가 실패한다.
- 메모 아래의 성유 창을 붙여넣기 모드에서 건너뛰면 `PopupWheelPasses`가 위반된다.

- `update_rect` turns on `dismiss_outside`, `deactivate` clears the request instead of the ID, `outside` ignores `dismiss_outside`, or `outside` never answers -> `OutsideClickClosesWatchedMenuOnly`.
- A key callback reads the scene without storing it in `State::scene` -> `BusySceneUsesLastRead` (checked alone; `PopupWheelPasses` fails first with the full config).
- `handle_hook` drops Short and Release along with a stale press -> `OmniEndNotLost`.
- 겹친 키를 먼저 놓은 뒤 두 번째 입력까지 지우거나 재진입 중 통과한 반복을 앱 몫으로 두면 `KeyDispositionExclusive`가 실패한다. 재진입 중 게임에 넘긴 Enter 누름을 보정이 계속 보유하면 `CalibrationOwnerStable`이 실패한다. 세 사본이 모두 TLC 종료 코드 12를 냈다.

- 훅 공백 중 처음 본 키를 빈 슬롯으로 남기거나, 보정 키를 뗀 뒤에도 슬롯을 게임 소유로 남기면 `CalibrationOwnerStable`이 위반된다.
- 복구 시 이미 잡은 키를 게임에 넘기거나, 게임에도 전달한 단축키를 취소할 때 뗌을 차단하면 `KeyDispositionExclusive`가 위반된다.
- 복구한 Omni 뗌을 버리면 `OmniEndNotLost`가 위반된다. 위 다섯 변형을 별도 사본에서 실행했고 각각 TLC 종료 코드 12를 확인했다.
- `KeyDown`은 누르기 전 슬롯이 차 있으면 `repeatPulse`를 뒤집는다. `take_key`의 `is_fresh` 검사를 생략한 경우를 재현하려고 모델 사본에서 판정 조건 `IF key_press = "up"`만 `IF TRUE`로 바꿨다. 전체 설정에서 두 번째 `KeyDown`이 `consume/hook`을 `observe/game`으로 바꿔 `KeyRepeatPreservesHeldDisposition`이 위반됐다(TLC 종료 코드 13).
- 큐가 가득 차 게임에 넘긴 키를 `Press::Blocked`로 남기면 `KeyDispositionExclusive`가 위반된다.
- `cancel_omni` resets the machine after Long (the code before `67b86cb2`) or leaves the deadline armed -> `OmniEndNotLost`.
- 활성 ID나 준비 요청을 소유자 확인 없이 지우면 `MenuCleanupRespectsOwner`가 실패한다. 메모의 열기 번호나 탭 변경 횟수를 빼거나 모든 휠을 거부하면 `NoteWheelDelivery`가 실패한다.
- `MenuWatch::activate` keeps the old rect when it gets `None` -> `NoTornMenuWatchRect`.
- A busy scene lock passes the wheel (the rule before `Scene`), or `read_scene` never refreshes its cache -> `BusySceneUsesLastRead`. Checked with that invariant alone; with the full config `NotePlainWheelTurnsPage` or `PopupWheelPasses` fails first.
- `Scene::wheel` ignores front windows -> `FrontWindowPasses`, or skips the note -> `NotePlainWheelTurnsPage`. The Wheel branch ignores `passes_during_paste` -> `PopupWheelPasses`.
- The Default branch ignores `modifier_bits()` in `handle_mouse` -> `NoModifiedWheelConsumed`.
- The flag stays on after close -> `SceneOffReleasesHook`. No `WM_SYNC_MENUS` after a toggle -> `SceneOnKeepsHook`.
- Letting `WgcCheckOpen` accept a closed session violates `NoWgcFrameAfterClosed`.
- `MenuWatch::outside` reads the ID before acquiring the guard -> `NoTornMenuWatchRect`.
- `Emit` drops unsent Omni endings (the code before the fix) -> `OmniDeadlineQueuesLong`; with the two `Omni*` action properties removed, `OmniEndNotLost`.
- Trailing Release only after a sent Long (the old `emit_action(..) &&` guard) -> `OmniEndNotLost`.
- `RtPress` checks only queue room without flushing first -> `OmniRetrySlotsSuffice`; checked alone, `OmniEndBeforeNextPress`.
- `Flush` sends the newest retained event first -> `OmniFlushPreservesEvents`; with the two `Omni*` action properties removed, `OmniEndNotLost`; checked alone, `OmniLongBeforeEnd`.

## Bounds and Exclusions

### 트레이스가 가정하는 것

- 시각은 시작 틱에 대한 부호 있는 오프셋이다. 기한 `-1`은 대기 중인 타이머가 없다는 뜻이다.
- 채널은 한 칸이다. `keep`은 채널을 그대로 두고, `busy`는 빈 칸을 다른 이벤트로 채우고, `drain`은 수신과 재전송을 마친다. 코어가 반환한 `Long`도 큐에서 거절될 수 있으므로 Win32의 전달 결과로 보지 않는다.
- 게시 잠금, 마우스 훅 설치와 모드 전환은 환경 단계다. Win32 콜백, 이벤트 큐와 WGC 캡처는 실행하지 않는다.
- 가이드 그림과 배치도 키(`on_hold_event`)는 타이머가 100ms에 먼저 열었어도 99ms에 뗀 입력이 늦게 도착하면 `Short`를 반환한다. 101ms의 뗌은 `Release`다. Omni 키(`on_event`)는 타이머가 `Long`을 반환한 뒤의 뗌에 아무것도 반환하지 않고, 플랫폼이 `Release`를 따로 보낸다.

### 모델의 범위


- **Modeled:** MenuWatch lock interleavings (IDs 1..2, reposition, deactivation that keeps the request, clear during read, held map activation and coverage updates, one active owner with a possible pending successor), single-key `Dispatcher` disposition, one Omni key through a one-slot hook queue with unrelated events, deadline Long, Short / Long + Release / Immediate Release at key-up, Wheel-mode cancellation before Long, watchdog flush, coordinator receipt and a dropped stale press, `Mode::Wheel` enter/end with modifiers, scene lock/flag publication with `WM_SYNC_MENUS`, foreground loss/return, watchdog resync, failed install on the `WM_SYNC_MENUS` path, `try_read` contention while the scene is written, scene reads by key callbacks, one paged note, acquire popup, Anoints panel or other window in front of the gem-links window, one calibration Save key with a single calibration id through recovery, repeat and release, deferred re-entrant release, WGC closed vs select/check/return.
- `menu`는 창 1이 활성인 동안 창 2의 준비를 허용한다. 이 경우 창 1을 먼저 닫는다. `clear_owner`의 두 비교·교환 사이에는 훅의 읽기와 준비 확인만 끼어들 수 있다.
- `note`는 전경 검사를 통과한 보이는 패널에서 페이지를 넘길 수 있는 첫 대상과 대기 이벤트 한 건을 다룬다. 대상 교체, 제목 변경, 창 재열기를 한 번씩 허용하고 화면 게시가 늦어질 수 있다. 다른 인덱스, 페이지 경계, 저장 실패와 숨김 중 수신은 제외한다. `stash`는 델타 0과 ±60, ±120만 사용한다.
- `picture`는 전경을 유지하고 일시정지하지 않은 동안 두 키의 타이머를 다룬다. 기한을 지나는 순서와 한 칸 채널의 수신, 다른 이벤트의 점유를 입력으로 준다. 전송과 수신을 한 번씩 나누되 같은 콜백 도중에 수신자가 자리를 비우는 경우는 생략한다. 화면이 실제로 그려지는지는 검사하지 않는다.
- 모델은 출처 두 개가 겹치는 논리 키 슬롯 하나를 다룬다. 한/영·한자는 스캔 코드가 같은 오른쪽 Alt·Ctrl과 별도 슬롯을 쓴다. 왼쪽·오른쪽 수정키, 여러 스캔의 동시 입력, 실제 메시지 큐와 재진입 순서는 Rust 시험으로 대조한다. 키를 떼고 새로 누르는 동안 훅이 끊겨 기록도 없으면 물리 상태 한 번으로 두 누름을 구별할 수 없다.
- 숫자, 글쇠, ESC의 주인은 `controls.rs`의 `key_scene`이 준 `Scene` 한 장에서 정한다. `Scene::digit`은 그 조합을 받을 수 있는 맨 앞 창을 고르고, 배치도(`DigitTarget::takes_modifiers`)만 수정키를 누른 숫자를 받는다. `Dispatcher`는 1~9와 배치도가 쓰는 `Q`·`E`·`R`만 가로채고(`DigitRow::from_scan`) 단축키가 있는 수정키 조합은 단축키에 맡긴다. 최초 누름 때의 대상을 `HookEvent::Digit`으로 돌려준다. 쓰는 중이면 새 누름은 게임에 넘기고, 이미 막은 키의 뗌과 ESC 기한은 마지막으로 읽은 장면(`State::scene`)으로 끝낸다. 커서 조회 전 잠금을 놓는다. `tests.rs`에서 창 교체, 잠금 경합, 훅 재시작 없이 새 단축키 설정 적용, 여러 일반 단축키와 섞인 기한 처리 순서, Esc와 보정 명령 재시도를 검사한다. 이미 확정된 Esc는 재설정 뒤에도 전달하고 전경을 잃으면 버린다. 이 동작들은 모델 범위 밖이다. `KeyCancel`은 점유 중인 슬롯의 취소만 추상화하며 기존 전달 대상을 유지한다. 배치도 숫자는 그 창을 연 GuideHint 또는 ZoneLayout의 길게 누름이 유지될 때만 가로챈다.
- `keyboard.rs`의 `text_press`는 모델에 전용 동작이 없다. 키 판정만 `KeyDown("blocked", "hook")`과 `KeyDown("passed", "game")`에 포함된다. 기본 모드에서 `Scene::text`는 휠을 통과시키는 창과 페이지를 넘기는 고정 메모를 제외하고 커서 아래 맨 앞의 치트시트·성유 검색칸에 글쇠를 보낸다. 빠른 메모는 검색칸보다 먼저, 모드와 커서에 상관없이 받는다. 숫자패드의 숫자와 소수점도 받으며 탐색 키와 Ctrl 조합은 게임에 넘긴다. 적고 있는 칸은 더 앞에 있는 창의 숫자와 ESC보다 먼저다(`a_field_being_typed_in_takes_digits_and_escape_before_the_front_window`). 둘 다 게임이 전경일 때 새로 누른 키만 `take_key`로 `Press::Text(target)`에 두어 뗌까지 막고, 큐가 가득 차면 게임에 넘긴다. 막은 Backspace는 자동 반복도 보낸다. 글쇠 입력은 마우스 훅을 설치하거나 제거하지 않는다. `tests.rs`의 `search_field_*`와 `quick_note_*`가 이 동작을 검사한다. 오른쪽 Alt와 스캔을 공유하는 한/영 입력의 반복은 Alt를 설정하지 않는다.
- 빠른 메모에서 0x138 한/영은 별도 슬롯으로 뗌까지 막는다. 다른 한/영 전용 키는 뗌이 없을 수 있어 누름만 막고 슬롯에 기록하지 않는다. 후자에는 `KeyDispositionExclusive`가 적용되지 않는다.
- **Not covered:** stash clicks and bookmark keys under a covering window (`Controls::stash_uncovered`, `MenuWatch::covers`; `covered_stash_does_not_receive_clicks_or_item_keys`), whether a held map's rect is published before its window is shown, a requested menu, a foreground stash sub-tab watch and a held tree button, which also keep the mouse hook installed, window rects and raise order (`crates/platform/src/window.rs` tests), the scenes that `retired_scenes` keeps so that the callback never frees one (`a_scene_the_callback_drops_is_still_owned_by_the_publisher`), memory ordering below `SeqCst`, `WH_MOUSE_LL` timeout eviction timing, `Mode::Tree` wheel, real-time `WheelGate` idle expiry, tree drag recovery (`CancelDrag`), `EventRetry` back-pressure outside Omni endings and the two picture releases (foreground, mode, drag, tree and gem-cut completions), Omni bound to two keys, foreground loss during an Omni press (`Dispatcher::reset` drops the ending and `Foreground(false)` clears the app side), the foreground filter in `accepts_action`, failed install on foreground return, `EnterWheel` or the watchdog's replacement of a silent hook, the gap between final publication and the sync post, a lost key-up with no re-entrant notification or input recovery, incorrect async key-state samples or virtual-key aliases, several calibration ids, adjust keys' repeat emission, the GPUI side of `step_set`, and the WGC closed callback after `check_open` (accepted linearization point).

## Interpreting Failures & Updating

- Replay any TLC counterexample against the covered files, one action per code step.
- Use `/maintain-formal-verification-skill` whenever `hook/` or `capture/wgc.rs` changes.
