---
name: slot-persistence
description: "TLC for SlotBank, Session edits/imports, SlotState format, deletion/reuse, enqueue_slots, SaveTracker acknowledgements, SaveQueue CSV retries and graceful_quit."
---

# Slot persistence

## Promises

| TLC rule | What it protects |
| --- | --- |
| `NoStaleImportApplied` | Only the current import request for the slot lifetime and reservation can apply. An older result could install the wrong build in a reused slot. |
| `RemovalNeverDeletesRecreatedSlot` | Checks that a drained removal does not supersede a replacement snapshot in the queue. Serial completion makes the disk-order flag unreachable. |
| `NoStaleSaveDoneAccepted` | A stale slot acknowledgement cannot change the slot's dirty or retry state or the accepted failure marker. `SlotSaveDoneUpdatesRetry` checks matching acknowledgements. |
| `CleanSlotMatchesDiskOrInFlight` | After an accepted write failure in the current slot epoch, a clean slot's current contents must be on disk, queued, running, or covered by the current write's result awaiting delivery. The foreground resolves that last case when it handles the acknowledgement. |
| `ShutdownDrainsAllFinalWrites` | At join with a resident slot, the last worker attempt must be the final generation: the shutdown snapshot, or the last queued write when an unchanged inactive slot is skipped. The remaining clauses mirror the join guards. A failed JSON write gets one retry and can remain unsaved; only failed CSV append work is written to a recovery file. |
| `PartialCsvResumesOnlyAtMatchingPrefix` | A retry uses a previously written byte offset only when the file still matches. Seeking past a mismatched prefix can skip bytes and corrupt a row. |
| `NoCsvResurrection` | 실패한 CSV 요청 뒤에 덮어쓰기나 삭제가 끼면 이후의 행 추가에 실패한 요청을 합치지 않는다. |
| `ExternalCsvRowPreserved` | 외부 추가로 기록된 행이 모델의 CSV 행 집합에 남는지 확인한다. |
| `OnlyUniqueNotesSurviveRead` | 중복된 키와 손상된 행은 메모를 저장하거나 재시도할 수 없다. 유효한 요청이 없으면 읽기에서 완료한다. |
| `StalePublishPreservesRows` | 읽은 뒤 다른 행이 추가되면 원본을 덮지 않고 유효한 메모만 재시도한다. |
| `SkippedCsvNoteNeverRetargeted` | 모델이 건너뛴 것으로 기록한 메모와 저장한 것으로 기록한 메모가 겹치지 않는지 확인한다. |
| `UniqueNewSlotReservation` | A vacant slot has at most one new-slot reservation per lifetime. |
| `CurrentImportHasToken` | A consumed import cannot remain current. |
| `VacantRetirementTracksRemoval` | A vacant retired slot keeps its removal marker until the removal reaches the queue. |
| `RetirementClearsRetry` | A replacement starts without the retired slot's retry state. |
| `WaitingRetryHasDirtyContents` | A retry waiting for its deadline has dirty contents to save. |
| `InFlightRetryBlocksLiveEnqueue` | An in-flight retry blocks another live enqueue, even after an edit. |
| `RunningGenerationPrecedesPending` | The pending operation has a newer generation than the running operation. |
| `SlotSaveDoneUpdatesRetry` | Stale results leave dirty and retry state unchanged. A matching result, including a removal, clears retry on success or marks the slot dirty and waiting on failure. |
| `SuccessfulSlotWriteReachesDisk` | A successful write result corresponds to the snapshot reaching disk. |
| `WorkerRetainsFailedSave` | An unsuperseded first failure of a write or a removal enters the worker retry bucket for the shutdown pass. |
| `FinalWriteFailureWasRetried` | 종료할 때 마지막 스냅샷이나 슬롯의 값이 디스크에 없으면 작업자가 재시도까지 마친 뒤다. 별도 사본에서 바뀐 비활성 슬롯을 종료 저장에서 빼면 위반한다. |
| `UnwrittenMapRowsReachRecovery` | 종료 재시도에 실패한 미저장 맵 행과 메모를 각각 복구한다. 확인된 완성 행은 제외한다. |
| `UnwrittenCampaignRowsReachRecovery` | 캠페인의 미저장 행을 별도로 복구한다. 확인한 완성 행은 제외한다. |
| `CleanResidentHasCopy` | 현재 슬롯이 깨끗하면 저장된 값, 진행 중인 스냅샷 또는 전달 대기 중인 현재 응답 중 하나가 있어야 한다. |
| `ShutdownRetryWasAttempted` | 종료 재시도가 실제 작업 완료를 거쳤고 슬롯의 마지막 세대와 일치한다. |
| `ShutdownProgress`, `FlowShutdownProgress` | 각 설정에서 작업이 계속 가능하면 진행한다는 가정 아래 종료 시작 후 작업자를 기다리고 남은 응답까지 비운다. |
| `CancellationPreservesSlot` | 가져오기 실패나 취소는 작업을 소비하고 슬롯의 저장 내용과 재시도 상태를 보존한다. |
| `SlotReadProtectsOriginal` | 읽지 못한 파일과 더 새 형식의 원본을 지키고 손상 파일을 보관한 경우에만 다시 쓰기를 허용한다. |
| `ReadOnlySlotSkipsUpdate` | 다시 읽은 파일이 쓰기 금지면 갱신 콜백도 실행하지 않는다. |
| `SlotSerializationFailureKeepsFile` | 직렬화 실패는 디스크를 바꾸지 않고 재시도할 수 있다. |
| `SwapCustody`, `SwapPreservesArrivals` | 비교 뒤 백업으로 옮긴 바이트를 다시 검사한다. 게시 중 생긴 파일은 덮어쓰지 않는다. |
| `SwapReturns`, `FlowSwapReturns`, `DuplicateNeverSaved` | 각 설정의 `Next` 또는 `FlowNext`에 포함된 후속 처리가 공정하면 비교를 통과한 시도는 반환 또는 중단에 이른다. 메모를 읽은 뒤 같은 키가 하나 더 생기면 재시도에서도 편집하지 않는다. |
| `BackupRespectsDestination`, `ExclusiveCreation` | 복구와 조건부 생성이 기존 파일을 보존한다. 목적지가 없고 백업 경로가 디렉터리면 실패한다. |
| `ShutdownRetryDispatchesOnce` | After queued work drains at shutdown, the retry step dispatches the work for the single retry pass. |
| `CompletedCsvWorkHasNoPendingEdits` | 유효한 메모가 대기 중인 묶음은 완료 상태가 될 수 없다. |
| `PartialAppendRetainsProgress` | 모델의 부분 쓰기 실패는 이미 쓴 바이트 위치를 보존한다. |
| `CsvAppendCarriesAddedRow` | 새 행을 받거나 대기 중인 추가 요청을 꺼낼 때 새 행을 쓰기 묶음에 포함한다. |
| `FailedCsvNotesRespectQueue` | 추가 요청을 합칠 때 유효한 메모를 유지하며, 중간에 교체 요청이 있으면 이전 메모를 버린다. |

## 저장 큐와 재시도

기준 커밋은 `9cef00be2d15`이다. `SaveQueue::enqueue`는 경로별 대기 요청을 병합한다. 채널에 경로를 한 번 넣고, 다음 요청은 그 순서를 유지한다. 작업자만 실패한 묶음을 소유한다. 채널을 닫으면 대기 경로를 모두 처리하고 실패한 덮어쓰기, 삭제, CSV 저장을 원래 세대 번호로 한 번 더 시도한다. 같은 경로에 새 요청이 오면 앞서 실패한 덮어쓰기나 삭제는 버린다. 종료 재시도에 실패하면 `save_csv_recovery`가 캠페인 미저장 행은 `campaign-runs-recovery-N.csv`에 쓴다. 맵 기록은 미저장 행에 그 판이 대기 중일 때 받은 수정만 반영해 `map-runs-recovery-N.csv`에 쓴다. 남은 수정은 시작 시각·지역 ID·메모를 `map-notes-recovery-N.json`에 따로 보존한다. 이 쓰기의 실패는 로그로만 남고 모델 밖이다. 모델은 행만 있는 묶음과 메모만 있는 묶음을 따로 다룬다. 둘이 섞인 묶음에서 메모를 어느 행에 붙일지 정하는 `CsvBatch::pending_edits`는 `recovery_*` Rust 시험에서 확인한다.

홈에서 바꾸는 테마와 글꼴은 설정 저장소에 맡긴다. 슬롯 스냅샷, 저장 응답 처리, 종료 시 대기와 CSV 부분 재시도는 그대로다.

전체 모델의 `QueueFollowingSave`는 메모 기록 중이나 실패 뒤에 같은 경로에 요청을 최대 두 번 더 보낸다. `TakeFollowingSave`는 덮어쓰기와 삭제를 같은 교체 요청으로 취급한다. `NoCsvResurrection`은 작업자가 재사용한 메모를 원래 요청 내역과 대조한다. 삭제 이력을 마지막 요청으로 덮는 대조 사본에서 7번째 상태에 위반한다. 주 흐름은 이 추가 순열을 생략한다. 여러 경로 사이의 순서는 Rust 시험에서 확인한다.

## CSV 메모 저장 검증

CSV 메모 경로는 `59d55676` 이후 변경까지 대조했다. `0caede05`에서 추가된 메모 편집, `b152e351`의 단일 행 확인, `89311421`의 건너뜀 알림, `dbbc1a8a`의 묶음 헤더 보존을 포함한다. 슬롯 수명과 종료는 기존 범위를 유지한다.

- `crates/app/src/app/coordinator/map_tracker.rs`의 `enqueue_map_runs`는 한 번에 완료 기록과 메모를 보낸다. 작업자가 행을 추가하고 `crates/core/src/map_tracker.rs`의 `apply_map_run_notes`가 9열 행과 콘텐츠·메모 칸이 없는 이전 7열 행을 한 번씩 읽는다. 7열 행에 메모를 쓰면 빠진 두 칸을 채운다. 시작 시각과 지역 ID가 일치하는 유효한 행이 하나인 경우에만 마지막 메모를 적용한다. UTF-8이 깨진 행은 중복 판정에만 쓰고 바이트를 그대로 둔다.
- `crates/app/src/save_queue.rs`의 `append_csv`는 완료 기록을 먼저 행으로 옮기고 파일에 쓴 행을 비운다. 그래서 백업 복원에 실패해도 행이 복구 파일로 간다. `save_map_notes`는 메모 대상이 없는 요청을 제외한다. `crates/core/src/state/store.rs`의 `save_atomic_if_matches`가 충돌을 반환하면 유효한 요청만 다음 묶음이나 종료 때 다시 시도한다. 중단 뒤 남은 백업 복원과 조건부 생성은 `RecoverDisplaced`와 `CreateIfAbsent`에서 대조한다.
- 모델은 처음부터 있는 한 행과 없는 한 행에 대한 메모, 메모 확인 중 외부 행 추가 한 번, 다음 기록에 따른 재시도와 종료 재시도를 다룬다. 메모 작업은 파일 비교와 게시를 한 단계로 본다. 별도 `Swap` 시나리오는 비교·원본 이동·재검사·배타적 게시와 한 번의 재시도를 다룬다. 백업 제거와 오류 후 복구 자체는 성공한다고 둔다. 열린 핸들로 계속하는 쓰기와 임의의 바이트 변경은 범위 밖이다.
- 별도 사본에서 `PublishCsvNotes`의 원본 비교를 없애면 다섯 번째 상태에서 외부 행을 잃는다. 현재는 `ReadCsvNotes`에서 부적합한 대상을 지운다. 중복 행이나 깨진 UTF-8을 가진 행은 `unsafeRows`로 묶는다. 해당 키를 남겨 두면 `OnlyUniqueNotesSurviveRead`가 실패한다.

## 슬롯 수명과 부분 쓰기

- `crates/app/tests/race_stress/slots.rs`는 가져오는 동안 슬롯 번호를 다시 쓸 때 `NoStaleImportApplied`와 `NoStaleSaveDoneAccepted`가 보호하는 경로를 가이드 갱신과 함께 실행한다.
- 모델에서 슬롯 하나의 파일 경로는 표시 순서와 무관하다. `Session::move_slot`으로 바꾼 순서는 종료 시 `RuntimeAppState::sync_slot_state`가 `AppState`에 복사한다. 이 별도 파일을 저장한 뒤 재시작해 슬롯 번호와 순서가 유지되는지는 `deleting_and_reusing_a_middle_slot_keeps_display_order_and_identity`가 확인한다.

- `crates/app/src/slots.rs`의 `SlotCell`은 내용과 가져오기 작업을 함께 보관한다. 빈 칸에 작업이 있으면 예약된 상태다. `SlotBank::take_import`는 일치하는 요청을 한 번만 꺼낸다. 슬롯 교체 때도 요청 번호는 계속 증가한다. 모델의 `slot.latest`는 대기 중인 요청 번호이고 토큰의 수명과 대상은 오류 검출에만 쓴다. 자동 선택과 창별 알림은 Rust 테스트로 확인한다.
- `crates/app/src/session/mod.rs`에서 같은 슬롯에 다시 가져오면 `SaveRetry`를 유지한다. 마지막 슬롯을 지우면 1번을 새로 만들고 `SlotBank::snapshots`가 일반 저장과 종료 저장 대상을 고른다. 종료할 때는 활성 슬롯과 바뀐 슬롯만 써서, 밖에서 되살린 다른 슬롯의 파일을 덮지 않는다. 가져오는 중이거나 쓰지 못한 슬롯이 있으면 `Session::slots_unsettled`가 자동 종료와 업데이트·게임 전환에 따른 자동 재시작을 미룬다(`auto_close_blocked`, `update_restart_blockers`, `allow_game_switch`). 이 조건은 모델 밖이며 Rust 시험과 코드 대조로 확인한다. 저장할 내용은 `RuntimeSlot::saved_state`가 만든다. 저장된 지역에 아직 처음 진입하지 않았으면 메모리의 시작 위치 대신 지역만 쓴다. 모델의 `slot.value`는 이 저장할 내용을 뜻한다. 슬롯이 하나뿐일 때 새 슬롯을 넣으면 `SlotBank::install_new`가 기존 슬롯도 저장 대상으로 표시한다. 저장 파일 없이 시작한 기본 슬롯이 파일 없이 남지 않게 하는 처리다. 설정을 읽지 못한 실행에서는 `SlotBank::protect_relocated`가 위치를 옮긴 슬롯을 읽기 전용으로 바꾼다. 모델은 쓸 수 있는 슬롯 경로 하나만 다루므로 두 처리는 Rust 시험에서 확인한다.
- `crates/app/src/app/startup.rs` (`enqueue_slots`) drains removals before requesting snapshots. `crates/app/src/save_queue.rs` (`SaveTracker`, `SaveQueue`) covers per-path generations, pending operation replacement, generation/epoch acknowledgement checks, worker drain, and the single retry pass.
- `crates/app/src/save_queue.rs` (`CsvBatch`, `PartialCsvWrite`, `write_csv_batch`) covers partial CSV writes. A matching file resumes at the byte offset and extends the payload with newly batched rows. If the prefix still matches but the file grew, retry only unfinished rows. Recovery also excludes verified complete rows. A different file or prefix restarts the append. An I/O error during the check fails the attempt and retains the partial batch.
- `crates/app/src/app/coordinator/lifecycle.rs` (`drain_save_and_notices`, `poll_campaign_timer`, `graceful_quit`) handles acknowledgements, wakes the save observer when an idle retry becomes due, and waits for the worker at quit. `SaveTracker::current_slot` checks generation and epoch. Rust can forward a current removal result after recreation and before the replacement snapshot is enqueued. Both matching removals and writes update retry state. The failure marker used to track write durability only records writes. `crates/app/src/app/mod.rs` (`enqueue_shutdown`) routes shutdown through `enqueue_slots(..., true)`.

## 슬롯 파일 형식 변경

`Load`는 슬롯 파일을 읽은 뒤의 쓰기 허용, 백업, 안내와 대표 값만 검사한다. 형식 1의 `null` 진행, 형식 2, UTF-8 BOM, 잘린 JSON, 중복 필드, 더 새 형식, 읽기·보관 실패를 구분한다. 앱의 `SlotBank::snapshots`는 처음 읽은 `writable`을 확인한다. 별도 코어 검사에서 `update_atomic`이 바뀐 파일을 다시 읽는지 확인한다. 이 검사는 모든 필드의 호환성을 보장하지 않는다. `SlotState`의 필드나 읽기 코드를 바꾸거나 지우기 전에 다음을 확인한다.

1. 앱이 쓰는 폴더(`%APPDATA%\Exile-GPUI`, `EXILE_GPUI_HOME`을 지정했다면 그 폴더) 아래에서 게임별 `state\slots\*.json`을 읽기 전용으로 연다. `%LOCALAPPDATA%\Exile-GPUI`는 실행 파일과 데모용 폴더이므로 여기 있는 슬롯으로 대신하지 않는다.
2. 형식 번호와 필드별 없음·`null`·값 있음만 출력한다. 캐릭터명과 PoB 원문을 비롯한 값은 출력하거나 픽스처에 옮기지 않는다.
3. 실제 파일에 있는 형태와 이전 코드가 저장할 수 있던 형태를 합성 값으로 만들어 읽기 시험에 넣는다. 읽지 못한 파일은 `.broken-*`로 옮겨지고 빈 슬롯으로 시작하므로, 쓰지 않는 듯한 읽기 코드도 이 확인 없이 지우지 않는다.

## Run

`bash tools/formal-traces/run.sh --negative slot-persistence`로 임시 파일의 저장 결과([Rust 시험](../../../crates/core/tests/formal_traces/slot_persistence.rs))를 재생한다.

Use /statechart to read each result for `spec/SlotPersistence.tla` with `spec/view.mjs`, writing outputs outside the repository. Use `spec/SlotPersistence.cfg` for verification and `spec/SlotPersistenceFlow.cfg` for the smaller visualization. The flow chart folds state-preserving steps and hides the quit arrow while a failed write awaits delivery.

Direct TLC from the repository root with `TLA2TOOLS` pointing to the JAR. The recorded run used TLC 2.19 (rev `5a47802`) and Temurin 25.0.5.1.

```powershell
$slotSpec = Resolve-Path .agents/skills/slot-persistence/spec
$slotRun = Join-Path $env:TEMP ("slot-persistence-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $slotRun | Out-Null
Copy-Item "$slotSpec/SlotPersistence.tla","$slotSpec/SlotPersistence.cfg" $slotRun
Push-Location $slotRun
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config SlotPersistence.cfg SlotPersistence.tla
} finally {
    Pop-Location
}
```

## Finding V-13

Before the fix, a failed write could leave the slot clean after its snapshot. A matching failure now restores `dirty` and sets a three-second retry deadline. The existing one-second coordinator tick can wake the save observer when a retry is due, even while the campaign timer is idle. Normal notifications respect the deadline and the in-flight retry. Only the first failure in a streak displays an error. An accepted success or a new slot epoch clears retry state. Shutdown bypasses the deadline for its final snapshot and logs failures after the worker joins.

The invariant keeps an accepted failure in scope across later write generations for the same epoch, including the shutdown join. If a later write finishes before its acknowledgement is delivered, its current completion covers the slot until foreground handling observes the result. An accepted failure clears that coverage and must restore `dirty`.

In scratch copies with only the dirty restoration removed, both configs violated `CleanSlotMatchesDiskOrInFlight` at the first failure acknowledgement. Live app reproduction [미검증].

## Bounds and maintenance

### 트레이스가 가정하는 것

- 코어 저장 API만 실행한다. 슬롯 큐 인계, 저장 응답과 종료 재시도의 순서는 모델이 정한다. 앱의 저장 큐가 `update_atomic`을 쓴다고 가정하지 않는다.
- 이름 변경 실패는 Linux에서만 일으킨다. 파일명 250바이트에 보관용 접미사를 붙여 파일시스템의 255바이트 제한을 넘긴다.
- 게시 직전의 중단은 시험이 원본을 백업 자리로 옮겨 재현한다. 코어 함수 안의 시스템 호출을 하나씩 관측하지는 않는다.

### 모델의 범위

Apart from the independent store API checks, the full config explores one writable slot path in each slot scenario, with up to two edits for generation overlap or one retirement and up to two import requests for slot reuse. Both configs use the TLC state constraint `BoundedGenerations`, which prunes live states above generation three for the full edit scenario, two for the flow edit scenario, and five for slot reuse. The actions have no generation cutoff. TLC explores shutdown from in-bound live states, with later live generations outside this check. Reuse includes both the immediate default replacement of the final slot at number 1 and recreation through a new-slot import. The worker can take the removal between the foreground's two enqueues. Delivery to the foreground is a separate FIFO event. An abrupt exit ends the model before final saves. The shutdown checks cover retry dispatch and the final slot attempt at a reached join. After stopping, `ShutdownProgress` checks eventual join and acknowledgement delivery under weak fairness of `Next`. `FlowShutdownProgress` uses `FlowNext`. Both check the completed retry separately from dispatch.

`RetryDue` abstracts the polling tick at or after the deadline. There is no fairness or elapsed-time guarantee for ticks and no model of notice rendering. Rust checks and source review cover the deadline and first-failure notice decision.

The partial-write scenario represents one path, a first failure at one representative byte offset, one optional newer row, and one shutdown retry pass. It samples identity, size, reopen, prefix and read-error outcomes. The full config includes same-path replacement requests in the note scenario. Multi-path scheduling, OS atomicity, arbitrary byte sequences, and game behavior are outside the model. The flow config restricts the schedule and inputs for presentation.

Scratch mutations verified that TLC detects accepting a retired or superseded import, enqueuing the snapshot before its old removal, ignoring the save generation, joining with queued work, resuming over a mismatched CSV prefix, dropping a failed write instead of retaining it, keeping an old failure after a newer request, joining without the shutdown retry, and skipping the map-row recovery file. When updating the skill, replay any new trace against the Rust code and rerun representative mutations. Move the sync commit forward only after confirming the model describes the new source. Use /maintain-formal-verification-skill for subsequent synchronization.
