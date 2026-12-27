---
name: clipboard-transactions
description: "Model-check Exile-GPUI's clipboard transactions with TLA+/TLC: snapshot, private publish, synthetic Ctrl+V/Ctrl+C delivery to the game, held-key release, conditional restore, game-copy polling, and TextInput delayed cut/paste revision checks. Use when changing crates/platform/src/clipboard/{mod,win32,transaction,snapshot}.rs, crates/platform/src/send.rs, crates/app/src/paste.rs, the clipboard parts of crates/app/src/ui/text_input.rs, or any new caller of set_private_text*/restore_if_*."
---

# Clipboard transactions (XB-8)

## Promises and harm

| Invariant | Promise | Harm if broken |
|---|---|---|
| `NeverClobberExternalClipboard` | Our publish, rollback, or restore never destroys a clipboard value that another process, `TextInput` `write_text`, or the app's PoB copy wrote after our snapshot. A queued `PasteWorker::write` never destroys one written after the player asked for it. | The user's fresh copy (or a copied PoB code) silently turns back into the old clipboard content, or into a map summary or item level. |
| `NoDuplicatePasteAfterDelivery` | The payload key (V or C) reaches the game at most once per request. Once V reached the game, `perform` reports `Done`, even if the run was later cancelled or blocked. | The game gets the paste twice, or the UI reports a failure for text the game already received. |
| `CancelledCopyReportsCancelled` | A copy that was cancelled before `process` classified it always reports `CopyCancelled`, even when the copy itself succeeded or failed. | A copy cancelled by leaving the game still opens a menu for the item, or shows a copy error. |
| `NoStuckSyntheticKeys` | When a key run returns (`restoring`, `polling`, `reading`, `done`), no key this run pressed is still down. | Ctrl stays down in the game, so later user input becomes Ctrl+key shortcuts. |
| `NoStaleClipboardEdit` | A delayed `TextInput` cut or paste result is applied only while focus is kept and the revision still matches. Each queued paste follows the previous insertion or newline. | Cut deletes the wrong range, or paste inserts into text the user has already changed. |

## Coverage record

- **Sync commit:** `7bdb5598`
- 텍스트 입력의 색과 포커스 표시만 바뀌었다. 붙여넣기와 잘라내기의 버전 확인, 비공개 게시와 조건부 복구 순서는 같다.
- **Covered code → model action:**
  - `crates/platform/src/clipboard/snapshot.rs` `Saved::capture_between`, `capture_open` (private content → `Saved::private()`) → `Save`
  - `crates/platform/src/clipboard/transaction.rs` `set_private_text_if_sequence`, `replace`, `roll_back` → `Publish`; `restore_if_unchanged`, `is_current_text`, `restore_when_current` → `PasteRestoreGuard` / `PasteRestore`; `restore_if_sequence` → `CopyRestore`; `restore_saved` → `RestoreSaved`
  - `crates/platform/src/clipboard/win32.rs` `Clipboard::finish_write` (close, relock, owner + handle check, `OUR_SEQUENCE` store) → `FinishWrite`; `finish_restore` (close, relock, owner check, number or `None`) → `FinishRestore`
  - `crates/platform/src/clipboard/mod.rs` `OUR_WRITE`, `OUR_SEQUENCE`, `is_our_current_write`, `matches_write_sequence`, `read_text_with_sequence` → `ourWrite`, `ourSeq`, `PasteRestoreGuard`, `CopyRead`
  - `crates/platform/src/send.rs` `run_steps` (키 누름 직전에 수정키가 눌려 있으면 취소하며, `RequestCancel`과 결과가 같다), `release_held` (`is_final_release`, `RELEASE_RETRIES`), `run_paste` (`sent_v`), `run_copy` (`sent_c`) → `SendStep`, `SendDone`, `Release`
  - `crates/app/src/paste.rs` `publish`, `perform` (`delivered` before `Blocked` before `cancel`), `perform_copy` (`seq0`, `observed_seq`, owner == game pid or ownerless item text while the game is foreground, `CopyReject`, `wait_copy` retry), `process` (reads `cancel` after the run: a delivered paste stays `Done`, a cancelled copy is always `CopyCancelled`), `retry_restore`, `Win32Backend::send` / `send_copy` `still_ok`, `PasteWorker::set_foreground` → `Publish`, `PasteResult`, `CopyGate`, `CopyPoll`, `CopyRead`, `FinishCopy`, `StillOk`, `LoseForeground`, `RequestCancel`. `cancel_view_requests`는 복사·검색·구매만 취소한다. 자동 검색·구매의 `current` 검사가 거짓이 되는 것도 `RequestCancel`로 본다. 복원 실패는 취소·복사 결과와 별도로 알린다.
  - `crates/app/src/paste.rs` `PasteWorker::write` (number read at the click), `State::advance_writes` (called after the capture, publish, and restore), `perform_write` → `ClickWrite`, `QueueWrite`, `AdvanceWrites`, `WriteSave`, `WritePublish`
  - `crates/app/src/app/slots.rs` `CharacterEvent::CopyPob` (`set_private_text_if_sequence` on the background executor) → `PobWrite`
  - `crates/app/src/ui/text_input.rs` `TextInputClipboard`, `copy_selection(cut)` after the joined-line check, `paste` / `finish_paste`, `watch_clipboard_focus`, `clipboard_edit_is_current`, `notify_edit`, `edit` / `insert` / `fitting` (a result that does not fit leaves the text and the revision alone) → `TiStart`, `TiUserEdit`, `TiBlur`, `TiWorker`, `TiApply`
- **Spec:** `.agents/skills/clipboard-transactions/spec/ClipboardTransactions.tla`
- **Configs:** `spec/ClipboardTransactions.cfg` (all three scenarios, 195,505 states), `spec/ClipboardTransactionsFlow.cfg` (paste and text only, no PoB writer or queued write, 1,185 states, the smaller config)
- **View:** `spec/view.mjs`

Move the sync commit forward only after you confirm that the spec still describes every covered function at the new commit.

## Does my change touch this?

Yes if the diff changes any covered function above, the order of checks in `perform` / `perform_copy` / `publish`, the `still_ok` closures, what `Saved::capture_open` treats as private, the `OUR_WRITE` / `OUR_SEQUENCE` stores, which numbers `advance_writes` follows, or adds a new caller that writes the clipboard while a paste may be in flight.

## How to run

Read every result with the pstack `/statechart` skill. Point it at `spec/ClipboardTransactions.tla` with `spec/view.mjs` and a new `--out` folder outside the repo. Run it once on the default config, which checks every rule but is too large to draw, and once with `spec/ClipboardTransactionsFlow.cfg`. Flow is also over the 500-state chart budget. To draw the chart, use a scratch copy of the Flow config with `Scenarios = {"paste"}` and `ExtWrites = 0` (264 states).

Direct TLC check (`tla2tools.jar` 2.19, Temurin Java 25), from the repo root:

```powershell
Set-Location .agents/skills/clipboard-transactions/spec
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -metadir "$env:TEMP\clipboard-transactions-tlc" -config ClipboardTransactions.cfg ClipboardTransactions.tla
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -metadir "$env:TEMP\clipboard-transactions-flow" -config ClipboardTransactionsFlow.cfg ClipboardTransactions.tla
```

Run TLC from the `spec` folder: given a full path with `-config`, TLC 2.19 reports `File not found`. Keep `-metadir` outside the repo so no `states/` folder lands in the checkout. Expected result at the sync commit: `No error has been found`, 195,505 distinct states at depth 21 for the default config and 1,185 for Flow.

## Status at sync commit

All six rules (`TypeOK` plus the five above) and TLC deadlock checking pass. Flow has no copy scenario, so only the default config checks `CancelledCopyReportsCancelled`. No counterexample against the real code.

Guard mutations, each a one-line change to the spec, run with the default config:

| Mutation (code it mirrors) | Result |
|---|---|
| Restore without any guard (`restore_saved` without `restore_when_current` / `is_current_text`) | `NeverClobberExternalClipboard` fails in 8 states |
| Publish without the saved-sequence check (`set_private_text_if_sequence` ignores `saved_seq`) | `NeverClobberExternalClipboard` fails in 4 states: save, foreign write, publish |
| Queued write ignores the number it was asked at (`perform_write` without `expected != opened`), or publishes without the saved-sequence check | `NeverClobberExternalClipboard` fails in 7 states |
| The number is read again when the request is queued | `NeverClobberExternalClipboard` fails in 7 states |
| `advance_writes` moves every queued write, not only those in `from` | `NeverClobberExternalClipboard` fails in 8 states |
| `finish_restore` returns the number without the owner check | `NeverClobberExternalClipboard` fails in 13 states: a foreign write lands in the close/relock gap, and the queued write follows its number |
| Copy read accepts any owned content (no `owner == Some(pid)`) | `NeverClobberExternalClipboard` fails |
| Ownerless content accepted without the item check (`looks_like_kakao_item`) | `NeverClobberExternalClipboard` fails: an ownerless foreign write lands after our Ctrl+C and the restore overwrites it |
| Ownerless item text accepted without the foreground check | passes. Within the model the foreground check is a second guard; it only narrows the time in which another program's write could be taken for the game's. |
| `ForeignOwnerlessItems = TRUE` (another program writes PoE item text with no owner window) | `NeverClobberExternalClipboard` fails. Known limit: the code cannot tell such a write from Kakao PoE1's own ownerless copy, so a write of that kind between our Ctrl+C and the read is restored over. |
| Restore guarded only by the identity marker (no sequence, no text compare) | `NeverClobberExternalClipboard` fails: the PoB copy overwrites the global `OUR_WRITE`, so its identity matches |
| Restore without the sequence checks, identity and text compare kept | passes. Within the model, identity plus text compare already block every foreign writer, so the sequence check is a second guard. |
| Cancel returns without `release_held` | `NoStuckSyntheticKeys` fails in 6 states |
| `process` ignores `cancel` when it classifies a copy (`FinishCopy(o) == Finish(o)`) | `CancelledCopyReportsCancelled` fails |
| `perform` checks `cancel` before `delivered` | `NoDuplicatePasteAfterDelivery` fails: V delivered, then focus lost, reported `Cancelled` |
| `clipboard_edit_is_current` without the revision check | `NoStaleClipboardEdit` fails in 5 states |
| `clipboard_edit_is_current` without the focus check, and no revision bump from `watch_clipboard_focus` | `NoStaleClipboardEdit` fails in 5 states |
| `PermanentReleaseFailure = TRUE` (SendInput key-up fails on every retry) | `NoStuckSyntheticKeys` fails. The code only logs `키 뗌을 확인하지 못했습니다`, which is a known environment limit, not a code bug. |

Known behaviour that the model shows but does not assert: `Saved::capture_open` treats any non-public content as private, including the app's own PoB copy (`CanIncludeInClipboardHistory = 0`). A game paste right after "PoB 복사" therefore ends with an empty clipboard, not the PoB code (`Save` sets `snap = "empty"`). [미검증 in game]

## Bounds and assumptions

- Kakao PoE1 writes item text with no owner window (`GetClipboardOwner` == NULL; owner report 2026-12-19). `GameWrite` is owned by the game or ownerless item text. `ExtWrite` is owned by another process or ownerless text that does not start with the Kakao item header (`아이템 종류:`, `아이템 희귀도:`, name, then a `--------` line). `ForeignOwnerlessItems = FALSE` in both configs assumes no other program writes ownerless PoE item text in the short wait after our Ctrl+C.
- One request per behaviour: `paste` (search / purchase `perform`), `copy` (`perform_copy`), or `text`. At most one `Request::Write` waits behind it. Foreign writes ≤ 1, PoB writes ≤ 1, text edits ≤ 1, one blur.
- Key steps are reduced to the payload chord Ctrl↓ V|C↓ V|C↑ Ctrl↑. The Ctrl+F / Delete prefix of `paste_steps` uses the same `run_steps` code.
- The model treats each `Clipboard::open()` section as one atomic step, because the OS lock excludes other writers. The close/relock gaps in `finish_write` and `finish_restore` are separate steps, so foreign writes can land in them.
- Identity plus text compare are modeled as "current content is our write object". Sequence numbers increase by one per write, and by one more when a capture reads delay-rendered content while a write waits.
- `release_held` retries are collapsed into one step that succeeds unless `PermanentReleaseFailure`.
- **Not covered:** `perform_chat` / `ChatRun::Stranded { v_down_sent }` (shares `run_steps`, not modeled). A game that disconnects during the send: `process` then reports `InputBlocked` as `Cancelled`, checked by `a_block_from_a_game_that_is_gone_does_not_warn_about_elevation` in `crates/app/tests/paste.rs`. The paste queue, wheel mode changes, and purchase-area cancellation (seen only as `cancel`). Timing: the 120 ms sleep, polling deadlines, and when the game actually reads the clipboard after V↓. A foreign write between `still_ok` and `SendInput(V↓)` can make the game paste foreign text, and nothing here checks that. A queued write that is skipped although only the worker changed the clipboard: the player sees `WriteSkipped` and loses nothing. Two queued writes, or one queued behind a chat command. `hold_lcontrol` / `release_lcontrol`. IME composition, ordered reads, failed paste warnings and deferred Enter in `TextInput`. Which colours a multi-line paste restores: `CopiedText` keeps the last copied text with its clipboard sequence, and `insert_pasted` uses it only when both the sequence and the text match, so a stale record can lose colours but cannot insert other text.

## Reading a failure

1. Use `/statechart` to get the shortest path and replay it against the covered functions one action at a time.
2. If the real code cannot take a step, the model has drifted. Fix the action and cite the code line. Never weaken an invariant to pass.
3. If the real code can take every step, it is a bug. Report it with the path in code terms, for example "`Save` → `ExtWrite` → `Publish` overwrites the new copy". Do not change product code unless asked.
4. For an intended behaviour change, update the action, rerun both configs and the mutation table rows you touched, then move the sync commit. Use `/maintain-formal-verification-skill` for routine resyncs.
