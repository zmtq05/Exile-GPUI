---
name: verify-coordinator-lifecycle
description: "TLC for coordinator attachment, AutoCloseTimer liveness, settings calibration handoff and queued overlay cleanup."
---

# Verify Coordinator Lifecycle, Auto-Close, and Calibration Handoff

## Promise and Harm

- **Promise 1 (`NeverQuitWhileAttachedOrBlocked`):** The model forbids auto-close before the first attachment, during attachment, while settings are open, a slot import runs, a slot save has failed or a note or alarm save is pending or failed, and while slot selection is open.
- **Promise 2 (`NeverQuitWhileProcessAlive`):** Even if the game window handle temporarily disappears (fullscreen reset, hook failure), the app never auto-closes while `game::is_process_running()` is true. It searches only the executable names in the game list.
  - *Harm if broken:* The overlay exits mid-play or destroys unsaved settings/slot imports.
- **Promise 3 (`NoPendingOpenWhileDetached`):** After `detach_game`, the representative overlay slot is closed, with no queued open request. `SlotSelectionNeedsGame` requires the slot selection to be closed too.
- **Promise 4 (`SettingsNotHiddenWithoutBlocked`):** While the originating Settings window is still tracked during handoff, it blocks auto-close.
- **Promise 5 (`EarlyLiveProbeResetsCountdown`, `EligibleLiveProbeCanResetAndRecord`):** The action property checks a live early sample under the timer's own eligibility condition. The invariant starts from the independent inputs (probe interval ready and hook lockout, restart failure or process monitoring active) and requires a detached, unblocked timer tick that resets the countdown, records the live sample and preserves the probing mode.
- `HookBudgetExhaustionSetsReconnectBlock` and `RestartFailureSetsLatch` check that the modeled hook budget exhaustion and game-switch spawn failure steps set their respective reliability flags.
- `EditorExcludesSlotSelection` forbids starting a full-client capture or opening the editor while slot selection is open. A detection test may still run then.
- `AttachedTimerIsReset` forbids a pending countdown while attached. `BlockedOrLiveExpiryTickResetsCountdown` checks that a tick observing a blocker or a live process at expiry clears the countdown. `QuitRequiresExpiredCountdown` requires an expired countdown at auto-close.

## 설정 창 교체와 보정 종료

- `settings_hidden_by_cal`은 보정을 요청한 창이 여전히 현재 창임을 뜻한다. 실제 HWND의 가시성은 관찰하지 않는다. `CloseSettings`는 창 소실과 닫기를 함께 나타낸다. 슬롯 가져오기와 저장 실패, 설정 창 열림, 메모·알람 저장 대기와 실패를 한 비트로 추상화하므로 이후 `OpenSettings`로 생긴 차단 요인은 교체 창일 수 있다고 본다.
- `SettingsDoor::open`, `finish_close`, `Coordinator::request_settings_calibration`, `poll_settings_calibration`, `handle_calibration_test`, `restore_calibration_settings`가 대조 대상이다. 전경 대기 후 전체 캡처만 편집을 열 수 있다. 슬롯 선택이 열려 있으면 전체 캡처를 시작하지 않는다. `SettingsHandoff::check_slots`는 요청할 때와 전경 대기가 끝날 때 두 번 확인한다. 모델은 뒤의 확인만 다루며, 감지 시험 요청은 슬롯 선택 중에도 받는다. 보정이 시작된 뒤에는 `guide_select_allowed`와 `open_for_missing_pob`이 슬롯 선택을 열지 않는다. 감지 시험은 `test`에서 바로 끝난다. `restore`는 연결이 끊겨 작업을 취소한 뒤 인계 정리가 남은 단계다. 복원은 최초 창에 한정한다. 게임이 전경에서 벗어났다면 설정 창을 활성화하지 않는다. 모델은 수신 창만 추적한다.
- `FinishOrAbortCalibration`은 대기·캡처 기한 만료, 실패, 취소와 편집 종료를 묶는다. `CalibrationOnlyToOriginalWindow`는 공용 전달 기록 `cal_delivery`에 교체 창이 남는 것을 금지한다. 이 기록으로는 복원과 감지 결과 전달의 누락을 각각 관찰할 수 없다. `TestNeverOpensEditor`는 시험에서 편집으로 바로 넘어가는 전이를 금지하고, `EditorRequiresCaptureStage`는 편집 진입에 전체 캡처 단계를 요구한다. 실제 시간, 결과 내용, 창 전환 성공, 반드시 복원된다는 보장은 범위 밖이다.
- 전체 구성의 TLC 검사에서 4,179개 상태를 생성해 고유 상태 758개, 깊이 19까지 확인했다. 전체 상태 수가 상태도 도구의 한도 500개를 넘으므로 전체 검사 결과는 `report.md`에서 본다.
- 변형 검사에서 `EndHandoff`의 `publish`를 `deliverResult`로 바꾸거나 별도로 `restore`를 `blocked`로 바꾸면 원래 창을 닫고 다시 연 뒤 각각 전달 대상 불변식이 깨졌다. `AdvanceCalibration`의 허용 단계에 `test`를 추가하면 편집 전이 속성이 실패했다. ID가 같은 캡처라도 화면 크기·배율·HDR이 바뀌면 결과를 거부하는 검사는 Rust에서 수행한다.

## Coverage Record

- **Sync commit:** `9cef00be2d15`
- `Coordinator::auto_close_blocked`는 `ExitKind::AutoClose`로 설정·메모 저장 상태를 확인하고 설정 창과 슬롯 선택 창, `Session::slots_unsettled()`도 검사한다. 모델은 슬롯 선택 창을 `slots_open`으로, 나머지 사유를 `blocked`로 묶는다. 게임 내 빠른 메모 초안만으로는 자동 종료를 막지 않는다.
- `detach_game`은 대기 중인 오버레이 요청을 취소하고 창을 숨기거나 닫은 뒤 `LogCutoff::stop`을 기다린다. 그 뒤 슬롯 선택 창을 닫는다. 모델은 이 동안 다른 코디네이터 명령이 끼어들지 않는다고 보고 연결 해제를 한 단계로 처리한다. 이전 게임의 입력이 다시 연 창에 도착하는 경로는 `crates/app/tests/race_stress/attachment.rs`에서 확인한다.
- 외부에서 설정 화면을 지정하면 찾기를 닫고 같은 창에서 전환한다. 보정할 때 돌려줄 창, 게임 연결, 자동 종료와 정리 순서는 같다. 중복 실행 알림과 트레이 입력 사이의 순서는 모델 밖이다.
- **Covered files:**
  - `crates/app/src/app/coordinator/lifecycle.rs` (`AutoCloseTimer`, `auto_close_blocked`, blocker and attachment reliability sampling in `run`, `close_transient_overlays`)
  - `crates/app/src/app/coordinator/attachment.rs` (`record_hook_exit`, `blocks_reliable_attachment`, `poll_attachment`, `detach_game`, `allow_game_switch`, `restart_for_game_switch`, `attach_game`). `settings_apply.rs` (`apply_saved_settings`) also calls `detach_game` when the attached executable leaves the game list
  - `crates/app/src/app/pumps.rs` (`HookFeedback::exited_at`, `hook_pump`)
  - `crates/app/src/app/coordinator/calibration.rs` (`CalibrationPhase`, `ready_to_restore_settings`, `take_settings_for_activation`, `SettingsCalibration::window`, `SettingsCalibrationStage::expired`)
  - `crates/app/src/app/coordinator/menu/calibration.rs` (`request_settings_calibration`, `poll_settings_calibration`, `handle_calibration_test`, `restore_calibration_settings`)
  - `crates/app/src/app/settings_door.rs` (`open`, `finish_close`)
  - `crates/app/src/app/slots.rs` (`SlotOverlay`, `guide_select_allowed`, `open_for_missing_pob`)
  - `crates/app/src/app/coordinator/overlays.rs`, `qol.rs`, `map_tracker.rs`, `tray.rs`, `panels.rs`, `hold_view.rs`, `menu/overlay_inputs.rs`, `menu/mod.rs` (representative `OverlaySlot<W>` queue, open, cancellation and close)
- **Spec:** `.agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.tla`
- **Config:** `.agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.cfg`
- **View:** `.agents/skills/verify-coordinator-lifecycle/spec/view.mjs`
- **Mutations verified:**

| Break | Reported rule |
| --- | --- |
| Capture starts, or slot selection opens during calibration, without the slot check | `EditorExcludesSlotSelection` |
| Detach keeps slot selection open | `SlotSelectionNeedsGame` |
| Detach keeps a queued overlay request | `NoPendingOpenWhileDetached` |
| Timer ignores the blockers | `BlockedOrLiveExpiryTickResetsCountdown` |
| Expiry skips the final process check | `NeverQuitWhileProcessAlive` |
| Early probe ignores reconnect lockout or restart failure | `EligibleLiveProbeCanResetAndRecord` |

Move the sync commit forward only after confirming that `CoordinatorLifecycle.tla` still describes the covered files at the new commit.

## How to Run

Use /statechart to review TLC results with the supplied view. Write chart output to a fresh scratch directory outside the repo.

Run direct TLC from the repo root with `TLA2TOOLS` pointing to `tla2tools.jar` v1.7.4 and Temurin Java 25 on PATH.

```powershell
$spec = (Resolve-Path '.agents/skills/verify-coordinator-lifecycle/spec').Path
$scratch = Join-Path ([IO.Path]::GetTempPath()) ('coordinator-tlc-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $scratch -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath "$spec/CoordinatorLifecycle.tla","$spec/CoordinatorLifecycle.cfg" -Destination $scratch
Push-Location $scratch
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config CoordinatorLifecycle.cfg CoordinatorLifecycle.tla
} finally {
    Pop-Location
}
```

## Bounds and Exclusions

- **Verified:** Bounded 2-tick auto-close countdown, window-detach vs process-exit distinction, shared auto-close blocker + calibration handoff hiding/restoring, slot selection against calibration and detach, and representative `OverlaySlot<W>` (`closed | queued | open`) clearing on detach.
- **Abstractions:** Attachment folds in the next timer observation. The model assumes enabled auto-close. Probe eligibility becomes available on an abstract elapsed-interval step or when the last sample is cleared. The hook lockout transition assumes the restart budget was exhausted. Settings, slot imports, failed slot saves and pending or failed note and alarm saves share one blocker until the last cause clears. Slot selection is separate. The overlay slot represents successful opens and shared lifecycle transitions across cheatsheets, anoints, map tracker, and alarm. Opening and closing the alarm or map tracker by holding a key, and opening the cheatsheet from the Betrayal screen, are the same open and close transitions.
- **Open gap:** A successful settings open that fails to set the blocker is invisible because opening and blocking share one bit.
- **Not covered:** Calibration started from the tray or the search menu, wall-clock durations, Win32 window or focus failures, native handle reuse and OS event ordering, per-overlay enablement and open failures, alarm persistence, slot import locking, hook restart arithmetic, a failed anoint stock save (it does not block auto-close), and main-loop menu input delivery. Calibration restoration is a modeled transition with no liveness property.
- **Chart detail:** The view folds both attachment failure flags, probe eligibility, process polling, countdown ticks, blocker changes, calibration progress and overlay changes during the handoff into their surrounding chart states.

## 게임 전환 중 이미 받은 입력

`attachment.rs`는 게임이 바뀌면 `GameSwitch` 요청을 기존 메뉴 큐에 넣는다. `menu/mod.rs`가 앞선 설정 입력을 처리한 뒤 `restart_for_game_switch`를 부른다. `allow_game_switch`에서 슬롯 가져오기와 저장 실패, 설정 창의 미저장 편집과 붙여넣기 대기(꺼 둔 기능 포함), 설정 적용, 메모·알람 저장 대기와 실패, 게임 내 빠른 메모 입력 여부를 확인하고 허용될 때만 새 프로세스를 시작한다. 설정이 이미 재시작을 시작했다면 그 요청을 따른다. 보류한 전환은 다음 게임 검색에서 다시 확인한다.

`game_switch_keeps_the_received_input_and_earlier_messages_before_restart`는 큐 순서를, `settings_restart_owns_the_switch_while_saving_and_after_launch`는 창을 닫은 상태의 저장과 재시작을 검사한다. 공통 재시작 조건은 `verify-settings-persistence`의 `SafeExternalRestart`에서 다룬다. 실제 게임 변경과 자식 프로세스 실행은 [미검증]이다.

## Interpreting Failures & Updating

- Replay any counterexample against `AutoCloseTimer::should_quit` and `Coordinator::poll_settings_calibration` / `detach_game`.
- If a change intentionally alters auto-close or handoff rules, update `CoordinatorLifecycle.tla` and re-run `/statechart` (or invoke `/maintain-formal-verification-skill`).
