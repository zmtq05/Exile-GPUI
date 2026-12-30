---- MODULE Win32HookCapture ----
(*
 *   - "menu":  hook::MenuWatch owner cleanup, RwLock rect publication and outside,
 *              including panels.rs search_repositioned -> hook.update_item_menu_rect and
 *              map_info.rs held map activation and coverage updates
 *   - "note": queued NotepadWheel across target changes and reopens (panels.rs,
 *             ui/notepad.rs and menu/mod.rs)
 *   - "key":   논리 키 슬롯별 Press와 최초 눌림을 전달한 대상 (dispatch.rs)
 *   - "wgc":   WgcCapturer closed flag vs frame/cached-frame return (capture/wgc.rs)
 *   - "stash": Ctrl+wheel routing before normal wheel handling (mouse.rs, dispatch.rs, keyboard.rs)
 *   - "wheel": Mode::Wheel modified-wheel pass-through and the Mode::Default wheel decided by
 *              one published Scene (core input/scene.rs Scene::wheel, needs_mouse, passes_during_paste;
 *              controls.rs and thread.rs set_scene, controls.rs read_scene and key_scene,
 *              keyboard.rs handle_key / emit_deadlines,
 *              mouse.rs overlay_needs_mouse / wheel_watch_needs_mouse / remove_mouse_hook / handle_mouse, mode.rs sync_mode_at / mouse_watchdog, foreground.rs)
 *   - "cal":   보정 키 소유권 (keyboard.rs, dispatch.rs의 Press::Calibration)
 *   - "retry": EventRetry for a consumed Omni press under a full hook queue
 *              (dispatch.rs Completion::OmniHold/OmniRelease, EventRetry::emit/flush,
 *              accepts_input, cancel_omni; keyboard.rs trailing Omni Release, emit_deadlines
 *              Long; state.rs observe_mode; foreground.rs watchdog flush; consumer
 *              omni_input.rs omni_down, menu/mod.rs handle_hook dropping a stale press)
 *
 * `part` picks one part per behavior, so TLC explores the
 * sum of the parts instead of their product. Every invariant reads one part only, so a
 * state that breaks it in the product projects to a reachable state of that part alone.
 *)
EXTENDS Integers, Sequences

CONSTANTS
    Parts,
    Modes,           \* subset of {"Default", "Wheel"} reachable by the wheel part
    WatchSet,        \* gem-links window in a scene: subset of {"off", "fixed", "scroll"}; must
                     \* contain "off". "scroll" is Wheel::Sets { takes: true }.
    UseModifiers,    \* Ctrl/Shift/Alt/Win toggles
    UseContention,   \* read_scene's try_read() may lose to set_scene's write
    UseFront,        \* 메모, 획득함, 성유 창 등 앞 창을 포함한다.
    UseInstallFail,  \* SetWindowsHookExW may fail in sync_mode_at
    UseForeground    \* game foreground may change

VARIABLES
    part, stash, repeatPulse, note, mw_cleanup, detail,
    \* mw_rect는 사각형을 발행한 메뉴 ID다. 0이면 영역이 없다(None).
    \* mw_write_id는 쓰기 잠금을 놓기 전에 게시할 ID다.
    mw_next_id, mw_requested, mw_ready, mw_id, mw_lock, mw_rect, mw_version, mw_write_id,
    mw_reader_id, torn_rect_observed,
    mw_dismiss,          \* MenuRect::dismiss_outside: a click outside the rect closes the menu
    wrong_dismissal,      \* ghost: an outside click closed a held map or left a watched menu open
    \* Dispatcher single-key disposition
    key_press, key_delivery, key_other, otherSeen, \* 현재 소유자와 게임에 넘긴 반대 출처의 눌림.
    \* WGC capture session
    wgc_session,         \* "none" | "active"
    wgc_closed,          \* Session::closed (set by GraphicsCaptureItem::Closed)
    wgc_cache,           \* Session::previous holds a cached frame
    wgc_pc,              \* "idle" | "selected" | "checked" : WgcCapturer::capture_region progress
    wgc_result,
    wgc_frame,           \* select_capture_frame returned a new frame
    wgc_passed_closed,   \* the post-select check point was passed while closed was set
    wgc_stale_returned,  \* a frame was returned after passing the check point while closed
    \* Mode::Wheel / Mode::Default wheel disposition
    wh_mode,             \* "Default" | "Wheel" (Mode::Tree is out of scope here)
    wh_mods,             \* Dispatcher::modifier_bits() != 0
    wh_fg,               \* State::game_foreground
    wh_hook,             \* State::mouse_hook.is_some()
    wh_sync_pending,     \* WM_SYNC_MENUS posted by set_scene, not yet handled
    wh_install_failed,   \* a wanted hook is missing because SetWindowsHookExW failed
    sc_shown,            \* Controls::scene RwLock content
    sc_active,           \* Controls::scene_active AtomicBool
    sc_writer,           \* set_scene phase: "idle" | "write" (holds the write lock)
                         \* | "flag" (scene written, flag not yet)
    sc_cache,            \* State::scene, what read_scene falls back to when the lock is busy.
                         \* Mouse and keyboard callbacks both refresh it.
    sc_seen,             \* the scene the last successful read returned (ghost)
    wh_modified_emitted, \* a modified wheel produced a MouseEvent
    wh_last,             \* "none" | "consumed" | "passed" : last WM_MOUSEWHEEL verdict
    wh_last_mods, wh_last_mode, wh_last_hooked,
    wh_last_spot,        \* pointer: over the "front" window, the gem "links" window or "bare"
    wh_last_scene,       \* the scene that must decide the last WM_MOUSEWHEEL: the published
                         \* one, or the last one read when the lock was busy (ghost)
    wh_last_active,      \* scene_active seen by the last WM_MOUSEWHEEL
    wh_last_event,       \* "none" | "wheel" | "links" | "note"
    wh_last_contended,
    \* Calibration key (one slot, a Save key: Enter)
    cal_release_pending, \* a re-entrant release will be drained at the next callback
    cal_active,          \* 보정 ID가 있고 게임이 전경이며 읽은 화면에서 빠른 메모가 받지 않는 경우
    cal_phys,            \* the key is physically held
    cal_pressed,         \* up, passed(Seeded 포함), calibration. 빠른 메모가 받은 키는 key에서 확인한다.
    cal_game_down,       \* the initial down of the current physical hold passed to the game
    cal_game_up_eaten,   \* the last transition consumed an up paired with a game down
    cal_last,            \* "none" | "consumed" | "passed" : verdict of the last key-down
    cal_last_fresh,      \* the last key-down was a new physical press, not auto-repeat
    cal_last_active,     \* calibration was active at the last key-down
    cal_last_emitted,    \* the last key-down emitted HookEvent::Calibration
    \* EventRetry for one Omni key (queue capacity RtCap)
    rt_queue,            \* hook event channel contents (oldest first)
    rt_pending,          \* EventRetry::completions holding Omni endings (oldest first)
    rt_key,              \* "up" | "owned" (consumed, latched) | "canceled" (consumed, but
                         \* cancel_omni reset the machine) | "passed" (went to the game)
    rt_long,             \* the deadline already emitted Omni Long for this press
    rt_silent,           \* the last consumed press was canceled and has sent no ending
    rt_prev_silent,      \* rt_silent of the consumed press before that one
    rt_app_down,         \* Press/Pending에서 설정하고 Short/Release로 해제한다. 전경 이탈 시 해제는 모델 밖이다.
    rt_table,            \* the coordinator received Long for the current press (essence table)
    rt_open,             \* the coordinator received a press and no ending for it yet (ghost; also
                         \* set by a press it dropped, which leaves omni_down alone)
    rt_press_while_down, \* the coordinator received a press before the previous press ended
    rt_long_after_end    \* the coordinator received Long after that press had ended

menu_vars == <<mw_cleanup, mw_next_id, mw_requested, mw_ready, mw_id, mw_lock, mw_rect,
               mw_version, mw_write_id, mw_reader_id, torn_rect_observed, mw_dismiss, wrong_dismissal>>
key_vars == <<key_press, key_delivery, key_other, otherSeen>>
wgc_vars == <<wgc_result, wgc_session, wgc_closed, wgc_cache, wgc_pc, wgc_frame, wgc_passed_closed,
              wgc_stale_returned>>
scene_vars == <<sc_shown, sc_active, sc_writer, sc_cache, sc_seen>>
wheel_vars == <<wh_mode, wh_mods, wh_fg, wh_hook, wh_sync_pending, wh_install_failed,
                scene_vars, wh_modified_emitted,
                wh_last, wh_last_mods, wh_last_mode, wh_last_hooked, wh_last_spot,
                wh_last_scene, wh_last_active, wh_last_event, wh_last_contended>>
cal_vars == <<cal_release_pending, cal_active, cal_phys, cal_pressed, cal_game_down,
              cal_game_up_eaten, cal_last, cal_last_fresh, cal_last_active, cal_last_emitted>>
rt_vars == <<rt_queue, rt_pending, rt_key, rt_long, rt_silent, rt_prev_silent, rt_app_down,
             rt_table, rt_open, rt_press_while_down, rt_long_after_end>>
primary == <<part, note, stash, repeatPulse, menu_vars, key_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>
vars == <<primary, detail>>

\* "note" is a paged pinned
\* note, "popup" a scrollable acquire popup, "anoints" the oil panel, "takes" other wheel owners.
Scene(sets, front) == [sets |-> sets, front |-> front]
NoWindows == Scene("off", "none")
Scenes == {Scene(w, "none") : w \in WatchSet}
          \cup (IF UseFront
                THEN {Scene("off", "note"), Scene("fixed", "note"), Scene("fixed", "popup"),
                      Scene("fixed", "anoints"), Scene("fixed", "takes"),
                      Scene("fixed", "cover"), Scene("fixed", "stack")}
                ELSE {})
Spots == {"bare"} \cup (IF "scroll" \in WatchSet THEN {"links"} ELSE {})
         \cup (IF UseFront THEN {"front"} ELSE {})

\* Scene::needs_mouse
NeedsMouse(scene) == scene.sets /= "off" \/ scene.front \in {"note", "stack"}

PastePasses(scene, spot) ==
    spot = "front" /\ scene.front \in {"popup", "anoints", "stack"}

\* Scene::wheel: the front window under the pointer decides; otherwise the gem sets step.
SceneWheel(scene, spot) ==
    IF spot = "front" /\ scene.front \in {"note", "stack"} THEN "note"
    ELSE IF spot = "front" /\ scene.front \in {"popup", "anoints", "takes"} THEN "none"
    ELSE IF spot = "links" /\ scene.sets = "scroll" THEN "none"
    ELSE IF scene.sets /= "off" THEN "links" ELSE "none"

MenuScope == part = "menu" /\ UNCHANGED <<part, note, stash, repeatPulse, key_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>
NoCleanup == [owner |-> 0, step |-> "idle"]
MenuHookFrame == MenuScope /\ UNCHANGED mw_cleanup
MenuFrame == MenuHookFrame /\ mw_cleanup = NoCleanup
KeyScope == part = "key" /\ UNCHANGED <<part, note, stash, menu_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>
KeyFrame == KeyScope /\ UNCHANGED repeatPulse
WgcFrame == part = "wgc" /\ UNCHANGED <<part, note, stash, repeatPulse, menu_vars, key_vars, wheel_vars, cal_vars, rt_vars>>
WheelFrame == part = "wheel" /\ UNCHANGED <<part, note, stash, repeatPulse, menu_vars, key_vars, wgc_vars, cal_vars, rt_vars>>
CalFrame == part = "cal" /\ UNCHANGED <<part, note, stash, repeatPulse, menu_vars, key_vars, wgc_vars, wheel_vars, rt_vars>>
RetryFrame == part = "retry" /\ UNCHANGED <<part, note, stash, repeatPulse, menu_vars, key_vars, wgc_vars, wheel_vars, cal_vars>>

RtCap == 1
RtEvents == {"press", "stale", "short", "long", "release", "other"}
\* Completion::of: the Omni events EventRetry keeps when the queue is full.
OmniEnding == {"short", "long", "release"}
\* Events that end the press for the coordinator (omni_input.rs clears omni_down).
OmniEnd == {"short", "release"}


StashCases == {"default", "wheel", "tree", "background", "disabled",
               "otherMods", "physicalMismatch", "arrowHeld", "full"}
Deltas == {-120, -60, 0, 60, 120}
EmptyStash == [sample |-> "default", delta |-> 0, before |-> 0, remainder |-> 0,
               consumed |-> FALSE, steps |-> 0]

EmptyHold == [state |-> "idle", phase |-> "none", release |-> FALSE, replay |-> FALSE]
EmptyGate == [age |-> 2, ready |-> FALSE, throttled |-> FALSE, consumed |-> FALSE, sent |-> FALSE]
EmptyWorker == [state |-> "ready", closed |-> FALSE, sent |-> FALSE, failed |-> FALSE]
Pictures == 1..2
Vacant == <<"free", 0>>
NoOutput == <<"none", "none">>
PictureInit == [keys |-> <<"idle", "idle">>, raw |-> NoOutput,
                channel |-> Vacant, pending |-> <<>>, opened |-> {}]

PictureType ==
    /\ detail.keys \in [Pictures -> {"idle", "waiting", "open"}]
    /\ detail.raw \in [Pictures -> {"none", "long", "short", "release"}]
    /\ detail.channel \in {Vacant, <<"other", 0>>} \cup ({"long", "release"} \X Pictures)
    /\ detail.pending \in Seq(Pictures) /\ Len(detail.pending) <= 2
    /\ detail.opened \subseteq Pictures

PictureReady == detail.channel = Vacant /\ detail.pending = <<>>
PictureDown(i) ==
    /\ detail.keys[i] = "idle" /\ PictureReady
    /\ detail' = [detail EXCEPT !.keys[i] = "waiting", !.raw = NoOutput]

FlushPicture(s) ==
    IF s.channel = Vacant /\ s.pending # <<>>
    THEN [s EXCEPT !.channel = <<"release", Head(s.pending)>>, !.pending = Tail(@)]
    ELSE s

PictureTick(due) ==
    LET fired == {i \in due : detail.keys[i] = "waiting"}
        first == IF 1 \in fired THEN 1 ELSE 2
        s == IF fired = {} THEN detail ELSE FlushPicture(detail)
    IN detail' = [s EXCEPT
            !.keys = [i \in Pictures |-> IF i \in fired THEN "open" ELSE s.keys[i]],
            !.raw = [i \in Pictures |-> IF i \in fired THEN "long" ELSE "none"],
            !.channel = IF fired # {} /\ @ = Vacant THEN <<"long", first>> ELSE @]

PictureEnd(i, mode) ==
    /\ detail.keys[i] # "idle"
    /\ LET open == detail.keys[i] = "open"
           raw == CASE mode = "tap" -> "short"
                    [] open -> "release"
                    [] mode = "cancel" -> "none"
                    [] OTHER -> "long"
           s == IF open \/ raw = "long" THEN FlushPicture(detail) ELSE detail
           paired == raw = "long" /\ s.channel = Vacant
       IN detail' = [s EXCEPT !.keys[i] = "idle", !.raw = [NoOutput EXCEPT ![i] = raw],
            !.channel = IF paired THEN <<"long", i>>
                        ELSE IF open /\ @ = Vacant THEN <<"release", i>> ELSE @,
            !.pending = IF paired \/ (open /\ s.channel # Vacant) THEN Append(@, i) ELSE @]

PictureOther ==
    /\ PictureReady
    /\ detail' = [detail EXCEPT !.channel = <<"other", 0>>]
PictureConsume ==
    /\ detail.channel # Vacant
    /\ LET i == detail.channel[2]
       IN detail' = [detail EXCEPT !.channel = Vacant,
            !.opened = CASE detail.channel[1] = "long" -> @ \cup {i}
                         [] detail.channel[1] = "release" -> @ \ {i}
                         [] OTHER -> @]
PictureRetry ==
    /\ detail.channel = Vacant /\ detail.pending # <<>>
    /\ detail' = FlushPicture(detail)
PictureService == PictureRetry \/ PictureConsume
PictureNext ==
    \/ \E i \in Pictures: PictureDown(i) \/ \E mode \in {"tap", "up", "cancel"}: PictureEnd(i, mode)
    \/ \E due \in SUBSET Pictures: PictureTick(due)
    \/ PictureOther \/ PictureService

Closing(i) ==
    detail.channel = <<"release", i>> \/ \E j \in 1..Len(detail.pending): detail.pending[j] = i
PictureCustody ==
    part = "picture" =>
        /\ \A i \in Pictures:
             /\ (Closing(i) => detail.keys[i] = "idle")
             /\ (detail.keys[i] = "idle" /\ (i \in detail.opened \/ detail.channel = <<"long", i>>)
                  => Closing(i))
             /\ Len(SelectSeq(detail.pending, LAMBDA k: k = i)) +
                (IF detail.channel = <<"release", i>> THEN 1 ELSE 0) <= 1

PictureOrder ==
    [][part = "picture" =>
        /\ (detail.channel = Vacant /\ detail.pending # <<>> /\ detail'.channel # Vacant =>
              detail'.channel = <<"release", Head(detail.pending)>>)
        /\ (PictureReady /\ detail'.raw = <<"long", "long">> /\ detail.keys = <<"waiting", "waiting">>
             => detail'.channel = <<"long", 1>>)
        /\ (\A i \in Pictures: detail.keys[i] # "idle" /\ detail'.keys[i] = "idle" =>
              Closing(i)' = (detail.keys[i] = "open" \/ (detail'.raw[i] = "long" /\ PictureReady)))
        /\ (PictureConsume => \A i \in Pictures:
              (i \in detail'.opened) = (detail.channel = <<"long", i>> \/
                  (i \in detail.opened /\ detail.channel # <<"release", i>>)))]_vars

DetailInit(p) ==
    CASE p = "hold" -> EmptyHold
      [] p = "picture" -> PictureInit
      [] p = "gate" -> EmptyGate
      [] p = "worker" -> EmptyWorker
      [] OTHER -> [state |-> "off"]

DetailType ==
    CASE part = "hold" ->
           /\ detail.state \in {"idle", "waiting", "open"}
           /\ detail.phase \in {"none", "short", "long", "release"}
           /\ detail.release \in BOOLEAN /\ detail.replay \in BOOLEAN
      [] part = "picture" -> PictureType
      [] part = "gate" ->
           /\ detail.age \in 0..2 /\ detail.ready \in BOOLEAN /\ detail.throttled \in BOOLEAN
           /\ detail.consumed \in BOOLEAN /\ detail.sent \in BOOLEAN
      [] part = "worker" ->
           /\ detail.state \in {"ready", "queued", "running", "return", "exited", "joined"}
           /\ detail.closed \in BOOLEAN /\ detail.sent \in BOOLEAN /\ detail.failed \in BOOLEAN
      [] OTHER -> detail.state = "off"

HoldDown ==
    /\ part = "hold"
    /\ detail' = [EmptyHold EXCEPT !.state = IF detail.state = "idle" THEN "waiting" ELSE detail.state]

HoldTimer(due) ==
    /\ part = "hold"
    /\ LET fires == detail.state = "waiting" /\ due
       IN detail' = [EmptyHold EXCEPT !.state = IF fires THEN "open" ELSE detail.state,
                        !.phase = IF fires THEN "long" ELSE "none"]

HoldUp(due, foreground) ==
    /\ part = "hold"
    /\ LET phase == CASE detail.state = "idle" -> "none"
                      [] ~due -> "short"
                      [] detail.state = "open" -> "release"
                      [] OTHER -> "long"
       IN detail' = [EmptyHold EXCEPT !.phase = phase,
                      !.release = detail.state = "open" \/ phase = "long",
                      !.replay = foreground /\ phase = "short"]

HoldCancel ==
    /\ part = "hold"
    /\ detail' = IF detail.state = "open"
                 THEN [EmptyHold EXCEPT !.phase = "release", !.release = TRUE]
                 ELSE EmptyHold

HoldNext ==
    \/ HoldDown \/ HoldCancel
    \/ \E due \in BOOLEAN: HoldTimer(due) \/ \E fg \in BOOLEAN: HoldUp(due, fg)

HoldDisposition ==
    [][ part = "hold" =>
         /\ HoldCancel => (detail'.release = (detail.state = "open") /\ ~detail'.replay)
         /\ \A due, fg \in BOOLEAN: HoldUp(due, fg) =>
              /\ detail'.state = "idle"
              /\ detail'.release = (detail.state = "open" \/ (detail.state = "waiting" /\ due))
              /\ detail'.replay = (fg /\ detail.state # "idle" /\ ~due)
              /\ detail.state # "idle" /\ ~due => detail'.phase = "short"
              /\ detail.state = "open" /\ due => detail'.phase = "release"
    ]_vars

GateStep(elapsed, ready) ==
    /\ part = "gate"
    /\ LET age == detail.age + elapsed
           limited == age < 2
           sent == ready /\ ~limited
       IN detail' = [age |-> IF sent THEN 0 ELSE IF limited THEN age ELSE 2,
                     ready |-> ready, throttled |-> limited, consumed |-> IF limited THEN ready ELSE sent,
                     sent |-> sent]

GateNext == \E elapsed \in 0..2, ready \in BOOLEAN: GateStep(elapsed, ready)

GateSafety ==
    [][ part = "gate" =>
         \A elapsed \in 0..2, ready \in BOOLEAN: GateStep(elapsed, ready) =>
            /\ detail'.consumed = ready
            /\ detail'.sent = (ready /\ detail.age + elapsed >= 2)
            /\ detail'.throttled = (detail.age + elapsed < 2)
            /\ IF detail'.sent THEN detail'.age = 0
               ELSE detail'.age = (IF detail.age + elapsed > 2 THEN 2 ELSE detail.age + elapsed)
    ]_vars

WorkerSubmit ==
    /\ ~detail.closed /\ detail.state = "ready"
    /\ detail' = [detail EXCEPT !.state = "queued"]
WorkerStart ==
    /\ ~detail.closed /\ detail.state = "queued"
    /\ detail' = [detail EXCEPT !.state = "running"]
WorkerReturn ==
    /\ detail.state = "running"
    /\ detail' = [detail EXCEPT !.state = "return"]
WorkerSend ==
    /\ detail.state = "return" /\ ~detail.closed
    /\ detail' = [detail EXCEPT !.state = "ready", !.sent = TRUE]
WorkerPanic ==
    /\ detail.state \in {"queued", "running"}
    /\ detail' = [detail EXCEPT !.closed = TRUE, !.failed = ~detail.closed, !.state = "exited"]
WorkerStop ==
    /\ ~detail.closed
    /\ detail' = [detail EXCEPT !.closed = TRUE]
WorkerJoin ==
    /\ detail.closed /\ detail.state \notin {"running", "joined"}
    /\ detail' = [detail EXCEPT !.state = "joined"]
ServiceWorker == WorkerReturn \/ WorkerJoin
WorkerNext ==
    \/ WorkerSubmit \/ WorkerStart \/ WorkerSend \/ WorkerPanic \/ WorkerStop \/ ServiceWorker
    \/ detail.state = "joined" /\ UNCHANGED detail

WorkerSafety ==
    [][ part = "worker" =>
         /\ detail.closed => detail'.closed /\ UNCHANGED <<detail.sent, detail.failed>>
         /\ detail'.state = "joined" => detail'.closed
         /\ detail.state = "running" => detail'.state # "joined"
         /\ WorkerPanic /\ ~detail.closed => detail'.failed
         /\ WorkerSend => detail'.sent /\ ~detail.closed
    ]_vars

NoteScene(opening, revision, target) ==
    [id |-> opening + revision, opening |-> opening, target |-> target]
NoNoteEvent == NoteScene(0, 0, 0)
NoteScenes == [id : 1..3, opening : 1..2, target : 1..2]

TypeOK ==
    /\ DetailType
    /\ note \in [opening : 1..2, revision : 0..1, target : 1..2, renamed : BOOLEAN,
                 published : NoteScenes, queued : NoteScenes \cup {NoNoteEvent}, turned : 0..2]
    /\ mw_cleanup \in {NoCleanup} \cup [owner : 1..2, step : {"hide", "close", "request"}]
    /\ repeatPulse \in BOOLEAN
    /\ stash.sample \in StashCases /\ stash.delta \in Deltas
    /\ stash.before \in -119..119 /\ stash.remainder \in -119..119
    /\ stash.consumed \in BOOLEAN /\ stash.steps \in 0..1
    /\ part \in Parts
    /\ mw_next_id \in 1..2
    /\ mw_requested \in 0..2 /\ mw_ready \in 0..2 /\ mw_id \in 0..2
    /\ mw_lock \in {"free", "read", "write"}
    /\ mw_rect \in 0..2 /\ mw_version \in 0..2
    /\ mw_write_id \in 0..2
    /\ mw_reader_id \in 0..2 /\ torn_rect_observed \in BOOLEAN
    /\ mw_dismiss \in BOOLEAN /\ wrong_dismissal \in BOOLEAN
    /\ key_press \in {"up", "passed", "blocked", "consume", "observe", "escape", "calibration"}
    /\ key_delivery \in {"up", "game", "hook"} /\ key_other \in BOOLEAN /\ otherSeen \in BOOLEAN
    /\ wgc_session \in {"none", "active"}
    /\ wgc_closed \in BOOLEAN /\ wgc_cache \in BOOLEAN
    /\ wgc_pc \in {"idle", "selected", "checked"}
    /\ wgc_result \in {"none", "new", "cached", "timeout", "size", "format", "resize", "invalid"}
    /\ wgc_frame \in BOOLEAN /\ wgc_passed_closed \in BOOLEAN /\ wgc_stale_returned \in BOOLEAN
    /\ wh_mode \in {"Default", "Wheel"}
    /\ wh_mods \in BOOLEAN /\ wh_fg \in BOOLEAN /\ wh_hook \in BOOLEAN
    /\ wh_sync_pending \in BOOLEAN /\ wh_install_failed \in BOOLEAN
    /\ sc_shown \in Scenes /\ sc_active \in BOOLEAN /\ sc_writer \in {"idle", "write", "flag"}
    /\ sc_cache \in Scenes /\ sc_seen \in Scenes
    /\ wh_modified_emitted \in BOOLEAN
    /\ wh_last \in {"none", "consumed", "passed"}
    /\ wh_last_mods \in BOOLEAN /\ wh_last_mode \in {"Default", "Wheel"}
    /\ wh_last_hooked \in BOOLEAN /\ wh_last_spot \in Spots
    /\ wh_last_scene \in Scenes /\ wh_last_active \in BOOLEAN
    /\ wh_last_event \in {"none", "wheel", "links", "note"}
    /\ wh_last_contended \in BOOLEAN
    /\ cal_release_pending \in BOOLEAN /\ cal_active \in BOOLEAN /\ cal_phys \in BOOLEAN
    /\ cal_pressed \in {"up", "passed", "calibration"}
    /\ cal_game_down \in BOOLEAN /\ cal_game_up_eaten \in BOOLEAN
    /\ cal_last \in {"none", "consumed", "passed"}
    /\ cal_last_fresh \in BOOLEAN /\ cal_last_active \in BOOLEAN /\ cal_last_emitted \in BOOLEAN
    /\ rt_queue \in Seq(RtEvents) /\ Len(rt_queue) <= RtCap
    /\ rt_pending \in Seq(OmniEnding) /\ Len(rt_pending) <= 2
    /\ rt_key \in {"up", "owned", "canceled", "passed"}
    /\ rt_long \in BOOLEAN /\ rt_silent \in BOOLEAN /\ rt_prev_silent \in BOOLEAN
    /\ rt_app_down \in BOOLEAN /\ rt_table \in BOOLEAN /\ rt_open \in BOOLEAN
    /\ rt_press_while_down \in BOOLEAN /\ rt_long_after_end \in BOOLEAN

Init ==
    /\ note = [opening |-> 1, revision |-> 0, target |-> 1, renamed |-> FALSE,
               published |-> NoteScene(1, 0, 1), queued |-> NoNoteEvent, turned |-> 0]
    /\ mw_cleanup = NoCleanup
    /\ stash = EmptyStash /\ repeatPulse = FALSE
    /\ part \in Parts
    /\ detail = DetailInit(part)
    /\ mw_next_id = 1
    /\ mw_requested = 0 /\ mw_ready = 0 /\ mw_id = 0
    /\ mw_lock = "free" /\ mw_rect = 0 /\ mw_version = 0
    /\ mw_write_id = 0 /\ mw_reader_id = 0 /\ torn_rect_observed = FALSE
    /\ mw_dismiss = FALSE /\ wrong_dismissal = FALSE
    /\ key_press = "up" /\ key_delivery = "up" /\ key_other = FALSE /\ otherSeen = FALSE
    /\ wgc_result = "none" /\ wgc_session = "none" /\ wgc_closed = FALSE /\ wgc_cache = FALSE /\ wgc_pc = "idle"
    /\ wgc_frame = FALSE /\ wgc_passed_closed = FALSE /\ wgc_stale_returned = FALSE
    /\ wh_mode = "Default" /\ wh_mods = FALSE /\ wh_fg = TRUE /\ wh_hook = FALSE
    /\ wh_sync_pending = FALSE /\ wh_install_failed = FALSE
    /\ sc_shown = NoWindows /\ sc_active = FALSE /\ sc_writer = "idle"
    /\ sc_cache = NoWindows /\ sc_seen = NoWindows
    /\ wh_modified_emitted = FALSE
    /\ wh_last = "none" /\ wh_last_mods = FALSE /\ wh_last_mode = "Default"
    /\ wh_last_hooked = FALSE /\ wh_last_spot = "bare" /\ wh_last_scene = NoWindows
    /\ wh_last_active = FALSE /\ wh_last_event = "none" /\ wh_last_contended = FALSE
    /\ cal_release_pending = FALSE /\ cal_active = FALSE /\ cal_phys = FALSE /\ cal_pressed = "up"
    /\ cal_game_down = FALSE /\ cal_game_up_eaten = FALSE
    /\ cal_last = "none" /\ cal_last_fresh = FALSE /\ cal_last_active = FALSE
    /\ cal_last_emitted = FALSE
    /\ rt_queue = <<>> /\ rt_pending = <<>> /\ rt_key = "up" /\ rt_long = FALSE
    /\ rt_silent = FALSE /\ rt_prev_silent = FALSE /\ rt_app_down = FALSE /\ rt_table = FALSE
    /\ rt_open = FALSE /\ rt_press_while_down = FALSE /\ rt_long_after_end = FALSE

\* ---------------------------------------------------------------------------
\* 쓰기 중 try_read 실패는 관찰 상태를 바꾸지 않는다.
PrepareMenu ==
    /\ MenuFrame
    /\ mw_lock # "write"
    /\ (mw_requested = 0 /\ mw_id = 0) \/ mw_requested = 1
    /\ mw_requested' = mw_next_id
    /\ mw_next_id' = IF mw_next_id < 2 THEN 2 ELSE mw_next_id
    /\ UNCHANGED <<mw_ready, mw_id, mw_lock, mw_rect, mw_version, mw_write_id, mw_reader_id,
                   torn_rect_observed, mw_dismiss, wrong_dismissal>>

HookConfirmReady ==
    /\ MenuHookFrame
    /\ mw_requested # 0
    /\ mw_ready' = mw_requested
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_id, mw_lock, mw_rect, mw_version, mw_write_id,
                   mw_reader_id, torn_rect_observed, mw_dismiss, wrong_dismissal>>

\* MenuWatch::activate with a rect, then MenuWatch::update_rect for the same ID.
WriteRect ==
    /\ MenuFrame
    /\ mw_lock = "free"
    /\ mw_requested # 0 /\ mw_ready = mw_requested
    /\ mw_id = 0 \/ (mw_id = mw_requested /\ mw_version = 1)
    /\ mw_lock' = "write"
    /\ mw_rect' = mw_requested
    /\ mw_version' = IF mw_id = 0 THEN 1 ELSE 2
    /\ mw_dismiss' = IF mw_id = 0 THEN TRUE ELSE mw_dismiss
    /\ mw_write_id' = mw_requested
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_reader_id, torn_rect_observed, wrong_dismissal>>

\* MenuWatch::activate(id, None): a held map-info window takes Esc but ignores clicks
\* outside it (map_info.rs), so it neither prepares the watch nor waits for the mouse hook.
\* Its rect follows in a separate MenuWatch::update_rect (WriteHeldRect).
ActivateWithoutRect ==
    /\ MenuFrame
    /\ mw_lock = "free"
    /\ mw_requested = 0 /\ mw_id = 0
    /\ mw_lock' = "write"
    /\ mw_rect' = 0
    /\ mw_version' = 0
    /\ mw_dismiss' = FALSE
    /\ mw_write_id' = mw_next_id
    /\ mw_next_id' = IF mw_next_id < 2 THEN 2 ELSE mw_next_id
    /\ UNCHANGED <<mw_requested, mw_ready, mw_id, mw_reader_id, torn_rect_observed, wrong_dismissal>>

\* Held maps publish bounds before showing and update them on a move. update_rect keeps
\* dismiss_outside as activate set it.
WriteHeldRect ==
    /\ MenuFrame
    /\ mw_lock = "free" /\ mw_requested = 0 /\ mw_id # 0 /\ mw_version < 2
    /\ mw_lock' = "write" /\ mw_write_id' = mw_id
    /\ mw_rect' = mw_id /\ mw_version' = mw_version + 1
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_reader_id, torn_rect_observed,
                   mw_dismiss, wrong_dismissal>>

PublishMenu ==
    /\ MenuFrame
    /\ mw_lock = "write"
    /\ mw_id' = mw_write_id /\ mw_lock' = "free" /\ mw_write_id' = 0
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_rect, mw_version, mw_reader_id, torn_rect_observed,
                   mw_dismiss, wrong_dismissal>>

BeginCleanup ==
    /\ MenuScope
    /\ mw_lock # "write" /\ mw_cleanup = NoCleanup
    /\ \E owner \in 1..(IF mw_id # 0 THEN mw_id ELSE mw_requested), step \in {"hide", "close"} :
        /\ step = "close" \/ (mw_id # 0 /\ mw_requested # 0)
        /\ mw_cleanup' = [owner |-> owner, step |-> step]
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_lock, mw_rect, mw_version,
                   mw_write_id, mw_reader_id, torn_rect_observed, mw_dismiss, wrong_dismissal>>

DeactivateMenu ==
    /\ MenuScope
    /\ mw_cleanup.step \in {"hide", "close"}
    /\ mw_id' = IF mw_id = mw_cleanup.owner THEN 0 ELSE mw_id
    /\ mw_cleanup' = IF mw_cleanup.step = "hide" THEN NoCleanup
                     ELSE [mw_cleanup EXCEPT !.step = "request"]
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_lock, mw_rect, mw_version, mw_write_id,
                   mw_reader_id, torn_rect_observed, mw_dismiss, wrong_dismissal>>

ClearMenu ==
    /\ MenuScope
    /\ mw_cleanup.step = "request"
    /\ mw_requested' = IF mw_requested = mw_cleanup.owner THEN 0 ELSE mw_requested
    /\ mw_cleanup' = NoCleanup
    /\ UNCHANGED <<mw_next_id, mw_id, mw_ready, mw_lock, mw_rect, mw_version, mw_write_id,
                   mw_reader_id, torn_rect_observed, mw_dismiss, wrong_dismissal>>

\* What MenuWatch::outside answers for a click outside the rect: mouse.rs closes that menu.
OutsideCloses == mw_id # 0 /\ mw_dismiss /\ mw_rect # 0

\* MenuWatch::outside. MenuWatch::covers loads the ID before the guard, but it uses the ID only
\* to see that some menu is active and answers from the current bounds.
ReadMenu ==
    /\ MenuHookFrame
    /\ mw_lock = "free"
    /\ wrong_dismissal' = (wrong_dismissal
           \/ OutsideCloses # (mw_id # 0 /\ mw_rect # 0 /\ mw_requested # 0))
    /\ mw_lock' = "read" /\ mw_reader_id' = mw_id
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_rect, mw_version, mw_write_id, torn_rect_observed,
                   mw_dismiss>>

\* A menu without a rect yields no hit-test result.
FinishRead ==
    /\ MenuHookFrame
    /\ mw_lock = "read"
    /\ torn_rect_observed' = (torn_rect_observed
           \/ (mw_reader_id # 0 /\ mw_rect # 0 /\ mw_reader_id # mw_rect))
    /\ mw_lock' = "free" /\ mw_reader_id' = 0
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_rect, mw_version, mw_write_id, mw_dismiss, wrong_dismissal>>

MenuNext ==
    \/ PrepareMenu \/ HookConfirmReady \/ WriteRect \/ ActivateWithoutRect \/ WriteHeldRect \/ PublishMenu
    \/ BeginCleanup \/ DeactivateMenu \/ ClearMenu \/ ReadMenu \/ FinishRead

OwnerOnly ==
    [][(mw_cleanup # NoCleanup /\ mw_cleanup' # mw_cleanup) =>
        /\ mw_id' = (IF mw_id = mw_cleanup.owner THEN 0 ELSE mw_id)
        /\ mw_requested' = (IF mw_cleanup.step = "request" /\ mw_requested = mw_cleanup.owner
                            THEN 0 ELSE mw_requested)
        /\ UNCHANGED <<mw_rect, mw_dismiss, mw_ready>>]_vars

\* ---------------------------------------------------------------------------
\* 훅 복구 중 처음 본 누름은 passed로 추상화한다. 일반 창 전환에서 차단된 누름은 유지한다.
ReconcilePress(press, down) ==
    IF ~down THEN "up" ELSE IF press = "up" THEN "passed" ELSE press

\* "blocked"는 검색칸과 빠른 메모의 글쇠, 북마크 키, 숫자 키, 오버레이를 닫는 Esc도 뜻한다.
KeyDown(press, recipient) ==
    /\ KeyScope
    /\ repeatPulse' = IF key_press # "up" THEN ~repeatPulse ELSE repeatPulse
    /\ IF key_press = "up"
       THEN /\ key_press' = press
            /\ key_delivery' = recipient
            /\ UNCHANGED <<key_other, otherSeen>>
       ELSE UNCHANGED key_vars

\* 판정을 취소해도 반복과 뗌의 전달 대상은 유지한다.
KeyCancel ==
    /\ KeyFrame
    /\ key_press \in {"consume", "observe", "escape"}
    /\ key_press' = IF key_press = "observe" THEN "passed" ELSE "blocked"
    /\ UNCHANGED <<key_delivery, key_other, otherSeen>>

\* 먼저 누른 쪽이 동작을 맡는다. 반대 출처는 반복과 뗌까지 게임으로 보낸다.
KeyOverlap(down) ==
    /\ KeyFrame
    /\ key_press /= "up"
    /\ otherSeen' = down
    /\ key_other' = down
    /\ UNCHANGED <<key_press, key_delivery>>

KeyPassedDuringReentry ==
    /\ KeyFrame
    /\ key_press' = "passed"
    /\ key_delivery' = "game"
    /\ UNCHANGED <<key_other, otherSeen>>

KeyUp ==
    /\ KeyFrame
    /\ key_press /= "up"
    /\ key_press' = IF key_other THEN "passed" ELSE "up"
    /\ key_delivery' = IF key_other THEN "game" ELSE "up"
    /\ key_other' = FALSE /\ otherSeen' = FALSE

\* GetAsyncKeyState가 차단한 누름을 보지 못해도 일반 전경 복귀는 누름을 유지한다.
ReconcileMissing(recovery) ==
    /\ KeyFrame
    /\ IF ~recovery /\ key_delivery = "hook" THEN UNCHANGED key_vars
       ELSE /\ key_press' = "up" /\ key_delivery' = "up"
            /\ key_other' = FALSE /\ otherSeen' = FALSE

KeyReconcileHeld ==
    /\ KeyFrame
    /\ key_press' = ReconcilePress(key_press, TRUE)
    /\ key_delivery' = IF key_delivery = "up" THEN "game" ELSE key_delivery
    /\ UNCHANGED <<key_other, otherSeen>>

KeyRecovery ==
    [][ part = "key" =>
          /\ ReconcileMissing(TRUE) => key_delivery' = "up" /\ ~key_other'
          /\ ReconcileMissing(FALSE) /\ key_delivery = "hook" => UNCHANGED key_vars
          /\ \A down \in BOOLEAN: KeyOverlap(down) =>
                /\ key_other' = down
                /\ UNCHANGED <<key_press, key_delivery>> ]_vars
OtherSourceRecorded == key_other = otherSeen

KeyNext ==
    \/ KeyDown("consume", "hook") \/ KeyDown("observe", "game")
    \/ KeyDown("blocked", "hook") \/ KeyDown("passed", "game")
    \/ KeyDown("escape", "hook") \/ KeyDown("calibration", "hook")
    \/ KeyCancel \/ KeyUp \/ KeyReconcileHeld \/ KeyPassedDuringReentry
    \/ \E b \in BOOLEAN: KeyOverlap(b) \/ ReconcileMissing(b)

\* ---------------------------------------------------------------------------
\* WGC session closed flag vs capture (wgc.rs)

\* capture_region -> bind: a new Session with closed = false, no cache.
WgcBind ==
    /\ WgcFrame
    /\ wgc_session = "none" /\ wgc_pc = "idle"
    /\ wgc_session' = "active" /\ wgc_result' = "none"
    /\ wgc_closed' = FALSE /\ wgc_cache' = FALSE
    /\ UNCHANGED <<wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* GraphicsCaptureItem::Closed handler registered by bind, any time.
WgcItemClosed ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ ~wgc_closed
    /\ wgc_closed' = TRUE /\ UNCHANGED wgc_result
    /\ UNCHANGED <<wgc_session, wgc_cache, wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* capture_with_timing: a closed session is dropped before capture_region.
WgcCaptureDropClosed ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ wgc_pc = "idle" /\ wgc_closed
    /\ wgc_result' = "invalid"
    /\ wgc_session' = "none" /\ wgc_cache' = FALSE
    /\ UNCHANGED <<wgc_closed, wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* select_capture_frame polls try_next_frame -> check_open.
\* Closed -> RO_E_CLOSED -> is_session_invalid -> session = None (capture_with_timing).
WgcSelect ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ wgc_pc = "idle"
    /\ wgc_result' = IF wgc_closed THEN "invalid" ELSE "none"
    /\ IF wgc_closed
       THEN /\ wgc_session' = "none" /\ wgc_cache' = FALSE
            /\ UNCHANGED <<wgc_pc, wgc_frame>>
       ELSE /\ wgc_pc' = "selected" /\ wgc_frame' \in BOOLEAN
            /\ UNCHANGED <<wgc_session, wgc_cache>>
    /\ UNCHANGED <<wgc_closed, wgc_passed_closed, wgc_stale_returned>>

\* session.check_open()? after selection (capture_region).
WgcCheckOpen ==
    /\ WgcFrame
    /\ wgc_pc = "selected"
    /\ wgc_result' = IF wgc_closed THEN "invalid" ELSE "none"
    /\ IF wgc_closed
       THEN /\ wgc_session' = "none" /\ wgc_cache' = FALSE /\ wgc_pc' = "idle"
            /\ wgc_frame' = FALSE
            /\ UNCHANGED wgc_passed_closed
       ELSE /\ wgc_pc' = "checked" /\ wgc_passed_closed' = wgc_closed
            /\ UNCHANGED <<wgc_session, wgc_cache, wgc_frame>>
    /\ UNCHANGED <<wgc_closed, wgc_stale_returned>>

\* New frame copied into previous (capture_region), or the deadline path returns the
\* cached frame; with no cache validate_cached_client_size times out.
WgcReturn ==
    /\ WgcFrame
    /\ wgc_pc = "checked"
    /\ wgc_pc' = "idle" /\ wgc_frame' = FALSE
    /\ wgc_result' \in (IF wgc_frame THEN {"new", "size", "format"}
                       ELSE IF wgc_cache THEN {"cached", "size"} ELSE {"timeout"})
    /\ wgc_cache' = (wgc_cache \/ wgc_result' = "new")
    /\ wgc_stale_returned' = (wgc_stale_returned \/ (wgc_result' \in {"new", "cached"} /\ wgc_passed_closed))
    /\ UNCHANGED <<wgc_session, wgc_closed, wgc_passed_closed>>

WgcResize ==
    /\ WgcFrame /\ wgc_pc = "checked"
    /\ wgc_pc' = "idle" /\ wgc_result' = "resize" /\ wgc_cache' = FALSE /\ wgc_frame' = FALSE
    /\ UNCHANGED <<wgc_session, wgc_closed, wgc_passed_closed, wgc_stale_returned>>

WgcInvalidate ==
    /\ WgcFrame /\ wgc_session = "active"
    /\ wgc_session' = "none" /\ wgc_pc' = "idle" /\ wgc_result' = "invalid"
    /\ wgc_cache' = FALSE /\ wgc_frame' = FALSE
    /\ UNCHANGED <<wgc_closed, wgc_passed_closed, wgc_stale_returned>>

ServiceWgc == WgcCheckOpen \/ WgcReturn \/ WgcResize \/ WgcInvalidate

WgcNext ==
    \/ WgcBind \/ WgcItemClosed \/ WgcCaptureDropClosed \/ WgcSelect \/ ServiceWgc

WgcCacheSafety ==
    [][ part = "wgc" =>
         /\ wgc_session' = "none" => ~wgc_cache' /\ ~wgc_frame'
         /\ wgc_pc = "checked" /\ wgc_pc' = "idle" =>
             CASE wgc_result' = "resize" -> ~wgc_cache' /\ ~wgc_frame'
               [] wgc_result' = "invalid" -> wgc_session' = "none"
               [] wgc_result' = "cached" -> ~wgc_frame /\ wgc_cache /\ wgc_cache'
               [] wgc_result' = "new" -> wgc_frame /\ wgc_cache'
               [] wgc_result' = "timeout" -> ~wgc_frame /\ ~wgc_cache /\ ~wgc_cache'
               [] wgc_result' = "format" -> wgc_frame /\ UNCHANGED wgc_cache
               [] OTHER -> wgc_result' = "size" /\ (wgc_frame \/ wgc_cache) /\ UNCHANGED wgc_cache
    ]_vars

\* ---------------------------------------------------------------------------
\* Mode::Wheel / Mode::Default scene wheel (mouse.rs handle_mouse)
\* WheelGate throttling is abstracted away: a plain wheel that reaches the gate in
\* Mode::Wheel is consumed. Every non-input step clears the snapshot.

ClearLast ==
    /\ wh_last' = "none" /\ wh_last_mods' = FALSE /\ wh_last_mode' = "Default"
    /\ wh_last_hooked' = FALSE /\ wh_last_spot' = "bare" /\ wh_last_scene' = NoWindows
    /\ wh_last_active' = FALSE /\ wh_last_event' = "none" /\ wh_last_contended' = FALSE

\* mouse.rs wheel_watch_needs_mouse reads the flag, never the RwLock.
WatchNeedsMouse(fg, active) == fg /\ active

\* 메뉴·창고 하위 탭 감시와 누른 트리 버튼을 제외한다. 이때 Wheel은 항상, Default는 전경 Scene이 요구할 때만 훅을 유지한다.
HookWanted(mode, fg, active) == mode = "Wheel" \/ WatchNeedsMouse(fg, active)

EnterWheel ==
    /\ WheelFrame
    /\ "Wheel" \in Modes
    /\ wh_mode = "Default"
    /\ wh_mode' = "Wheel"
    /\ wh_hook' = TRUE
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending,
                   scene_vars>>

\* A mouse button (mouse.rs) or an exit key (keyboard.rs verdict.ends_mode) in Mode::Wheel
\* -> end_mode -> remove_mouse_hook.
EndWheel ==
    /\ WheelFrame
    /\ wh_mode = "Wheel"
    /\ wh_mode' = "Default"
    /\ wh_hook' = (wh_hook /\ WatchNeedsMouse(wh_fg, sc_active))
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending,
                   scene_vars, wh_install_failed>>

ToggleModifier ==
    /\ WheelFrame
    /\ UseModifiers
    /\ wh_mods' = ~wh_mods
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_modified_emitted, wh_fg, wh_hook, wh_sync_pending,
                   scene_vars, wh_install_failed>>

\* foreground.rs set_foreground_with.
ForegroundChange ==
    /\ WheelFrame
    /\ UseForeground
    /\ wh_fg' = ~wh_fg
    /\ IF wh_fg
       THEN /\ wh_mode' = "Default"
            /\ wh_hook' = FALSE
       ELSE /\ wh_hook' = HookWanted(wh_mode, TRUE, sc_active)
            /\ UNCHANGED wh_mode
    /\ wh_install_failed' = (wh_install_failed /\ wh_fg)
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_sync_pending, scene_vars>>

\* Controls::set_scene writes the scene and then the flag, on opening and on closing.
\* An unchanged scene is a stutter step.
BeginSceneWrite ==
    /\ WheelFrame
    /\ UseContention
    /\ sc_writer = "idle"
    /\ sc_writer' = "write"
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook, wh_sync_pending,
                   wh_install_failed, sc_shown, sc_active, sc_cache, sc_seen>>

WriteScene ==
    /\ WheelFrame
    /\ sc_writer = (IF UseContention THEN "write" ELSE "idle")
    /\ sc_shown' \in Scenes \ {sc_shown}
    /\ sc_writer' = "flag"
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook, wh_sync_pending,
                   wh_install_failed, sc_active, sc_cache, sc_seen>>

\* HookHandle::set_scene posts WM_SYNC_MENUS only when the flag toggles.
PublishSceneFlag ==
    /\ WheelFrame
    /\ sc_writer = "flag"
    /\ sc_active' = NeedsMouse(sc_shown)
    /\ wh_sync_pending' = (wh_sync_pending \/ sc_active' /= sc_active)
    /\ sc_writer' = "idle"
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook, wh_install_failed,
                   sc_shown, sc_cache, sc_seen>>

\* Hook thread handles WM_SYNC_MENUS -> sync_mode -> sync_mode_at.
SyncMode ==
    /\ WheelFrame
    /\ wh_sync_pending
    /\ wh_sync_pending' = FALSE
    /\ wh_hook' = HookWanted(wh_mode, wh_fg, sc_active)
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, scene_vars>>

\* sync_mode_at needs a new hook but SetWindowsHookExW fails.
SyncHookFail ==
    /\ WheelFrame
    /\ UseInstallFail
    /\ wh_sync_pending
    /\ ~wh_hook
    /\ HookWanted(wh_mode, wh_fg, sc_active)
    /\ wh_sync_pending' = FALSE
    /\ wh_install_failed' = TRUE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook,
                   scene_vars>>

\* mode.rs mouse_watchdog. A failed retry is a stutter step.
WatchdogReinstall ==
    /\ WheelFrame
    /\ wh_hook /= HookWanted(wh_mode, wh_fg, sc_active)
    /\ wh_hook' = HookWanted(wh_mode, wh_fg, sc_active)
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending,
                   scene_vars>>

\* handle_key and emit_deadlines read the same scene into the same cache (State::scene). While
\* set_scene holds the write lock a key press gets no scene and keeps the cache. The cache only
\* matters under contention.
KeyReadsScene ==
    /\ WheelFrame
    /\ UseContention
    /\ sc_writer /= "write" /\ sc_cache /= sc_shown
    /\ sc_cache' = sc_shown /\ sc_seen' = sc_shown
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook, wh_sync_pending,
                   wh_install_failed, sc_shown, sc_active, sc_writer>>

\* The callback enters on the flag and then reads the scene. An in-flight callback may
\* still have sampled TRUE before close. While set_scene holds the write lock try_read()
\* fails, and read_scene answers with the last scene it read. Mode::Wheel reads the scene
\* for a scrollable acquire popup or the front Anoints window (passes_during_paste).
WheelInput ==
    WheelFrame /\
    \E spot \in Spots,
       active \in (IF NeedsMouse(sc_shown) THEN {sc_active} ELSE BOOLEAN) :
        LET hooked == wh_hook /\ wh_fg
            contended == sc_writer = "write"
            reads == hooked /\ (wh_mode = "Wheel" \/ (active /\ ~wh_mods))
            used == IF contended THEN sc_cache ELSE sc_shown
            event == IF ~hooked \/ wh_mods THEN "none"
                     ELSE IF wh_mode = "Wheel"
                          THEN IF PastePasses(used, spot) THEN "none" ELSE "wheel"
                          ELSE IF active THEN SceneWheel(used, spot) ELSE "none"
        IN
        /\ wh_last' = IF event /= "none" THEN "consumed" ELSE "passed"
        /\ wh_last_event' = event
        /\ wh_last_mods' = wh_mods
        /\ wh_last_mode' = wh_mode
        /\ wh_last_hooked' = hooked
        /\ wh_last_spot' = spot
        /\ wh_last_scene' = IF contended THEN sc_seen ELSE sc_shown
        /\ wh_last_active' = active
        /\ wh_last_contended' = contended
        /\ sc_cache' = IF reads THEN used ELSE sc_cache
        /\ sc_seen' = IF reads /\ ~contended THEN sc_shown ELSE sc_seen
        /\ wh_modified_emitted' = (wh_modified_emitted \/ (wh_mods /\ event /= "none"))
        /\ UNCHANGED <<wh_mode, wh_mods, wh_fg, wh_hook, wh_sync_pending,
                       sc_shown, sc_active, sc_writer, wh_install_failed>>

WheelNext ==
    \/ EnterWheel \/ EndWheel \/ ToggleModifier \/ ForegroundChange
    \/ BeginSceneWrite \/ WriteScene \/ PublishSceneFlag
    \/ SyncMode \/ SyncHookFail \/ WatchdogReinstall \/ KeyReadsScene
    \/ WheelInput

\* ---------------------------------------------------------------------------
\* 보정 저장 키의 반복과 뗌 (keyboard.rs, dispatch.rs)

ClearCal ==
    /\ cal_last' = "none" /\ cal_last_fresh' = FALSE
    /\ cal_last_active' = FALSE /\ cal_last_emitted' = FALSE

\* HookHandle::watch_calibration(Some/None) preserves ownership of held keys.
CalToggle ==
    /\ CalFrame
    /\ cal_active' = ~cal_active
    /\ ClearCal
    /\ cal_game_up_eaten' = FALSE
    /\ UNCHANGED <<cal_phys, cal_pressed, cal_release_pending, cal_game_down>>

\* 보정 가능 여부는 메모가 받는 키를 제외하고 계산한다. 이미 잡은 키는 주인을 유지한다.
CalKeyDown ==
    CalFrame /\
    LET repeat == cal_pressed /= "up" /\ ~cal_release_pending
        owner == IF ~repeat
                 THEN (IF cal_active THEN "calibration" ELSE "passed")
                 ELSE cal_pressed
    IN
    /\ cal_phys' = TRUE
    /\ cal_pressed' = owner
    /\ cal_release_pending' = FALSE
    /\ cal_game_down' = IF cal_phys THEN cal_game_down ELSE owner = "passed"
    /\ cal_game_up_eaten' = FALSE
    /\ cal_last' = IF owner = "calibration" THEN "consumed" ELSE "passed"
    /\ cal_last_fresh' = ~cal_phys
    /\ cal_last_active' = cal_active
    /\ cal_last_emitted' = (cal_active /\ owner = "calibration" /\ ~repeat)
    /\ UNCHANGED cal_active

\* 키를 떼면 일반 키와 같은 슬롯을 비운다.
CalKeyUp ==
    /\ CalFrame
    /\ cal_phys
    /\ cal_phys' = FALSE
    /\ cal_pressed' = "up"
    /\ cal_release_pending' = FALSE
    /\ cal_game_up_eaten' = (cal_game_down /\ cal_pressed = "calibration")
    /\ cal_game_down' = FALSE
    /\ ClearCal
    /\ UNCHANGED cal_active

\* 재진입 중 게임이 받은 누름은 다음 판정 전에 복구한다. 반복이어도 뗌은 게임 몫이다.
CalKeyDownLost ==
    /\ CalFrame
    /\ cal_phys' = TRUE
    /\ cal_pressed' = "passed"
    /\ cal_release_pending' = FALSE
    /\ cal_game_down' = TRUE
    /\ cal_game_up_eaten' = FALSE
    /\ ClearCal
    /\ UNCHANGED cal_active

\* A re-entrant key-up records a release even when State is already borrowed.
CalKeyUpLost ==
    /\ CalFrame
    /\ cal_phys
    /\ cal_phys' = FALSE
    /\ cal_release_pending' = TRUE
    /\ cal_game_down' = FALSE
    /\ cal_game_up_eaten' = FALSE
    /\ ClearCal
    /\ UNCHANGED <<cal_active, cal_pressed>>

\* 재진입 때 기록한 뗌을 먼저 적용한다. 복구 시 처음 관측한 누름은 게임 몫이다.
CalRecover ==
    /\ CalFrame
    /\ cal_active' \in BOOLEAN
    /\ cal_phys' \in BOOLEAN
    /\ cal_pressed' = ReconcilePress(IF cal_release_pending THEN "up" ELSE cal_pressed, cal_phys')
    /\ cal_release_pending' = FALSE
    /\ cal_game_down' = (cal_phys' /\ (~cal_phys \/ cal_game_down))
    /\ cal_game_up_eaten' = FALSE
    /\ ClearCal

CalNext == CalToggle \/ CalKeyDown \/ CalKeyDownLost \/ CalKeyUp \/ CalKeyUpLost \/ CalRecover

\* ---------------------------------------------------------------------------
\* EventRetry and one Omni key (dispatch.rs EventRetry, keyboard.rs handle_key)

\* EventRetry::flush: send retained events oldest first until the queue is full.
RECURSIVE Flush(_, _)
Flush(q, p) ==
    IF p = <<>> \/ Len(q) >= RtCap THEN <<q, p>>
    ELSE Flush(Append(q, Head(p)), Tail(p))

\* EventRetry::emit: flush first; a new event goes out only behind every retained one.
\* An unsent Omni ending is retained; any other unsent event is dropped (overflow).
Emit(q, p, e) ==
    LET f == Flush(q, p) IN
    IF f[2] = <<>> /\ Len(f[1]) < RtCap THEN <<Append(f[1], e), f[2]>>
    ELSE <<f[1], IF e \in OmniEnding THEN Append(f[2], e) ELSE f[2]>>

\* keyboard.rs: Long and its trailing Release from one key-up. The Release follows
\* even when Long was only retained.
Emit2(q, p, e1, e2) ==
    LET a == Emit(q, p, e1) IN Emit(a[1], a[2], e2)

\* An unrelated hook event (DismissItemMenu, wheel, ...) takes the free slot.
RtOther ==
    /\ RetryFrame
    /\ Len(rt_queue) < RtCap
    /\ LET r == Emit(rt_queue, rt_pending, "other") IN
       rt_queue' = r[1] /\ rt_pending' = r[2]
    /\ UNCHANGED <<rt_key, rt_long, rt_silent, rt_prev_silent, rt_app_down,
                   rt_table, rt_open, rt_press_while_down, rt_long_after_end>>

RetryBeforeOther ==
    [][ part = "retry" /\ rt_pending # <<>> /\ RtOther =>
         (rt_queue' = <<Head(rt_pending)>> /\ rt_pending' = Tail(rt_pending)) ]_vars

\* A new Omni down: accepts_input consumes it only after every retained event is sent
\* and a slot is still free; otherwise the key goes to the game.
RtPress ==
    /\ RetryFrame
    /\ rt_key = "up"
    /\ LET f == Flush(rt_queue, rt_pending) IN
       IF f[2] = <<>> /\ Len(f[1]) < RtCap
       THEN /\ rt_queue' = Append(f[1], "press")
            /\ rt_pending' = f[2]
            /\ rt_key' = "owned"
            /\ rt_silent' = FALSE /\ rt_prev_silent' = rt_silent
       ELSE /\ rt_queue' = f[1]
            /\ rt_pending' = f[2]
            /\ rt_key' = "passed"
            /\ UNCHANGED <<rt_silent, rt_prev_silent>>
    /\ rt_long' = FALSE
    /\ UNCHANGED <<rt_app_down, rt_table, rt_open, rt_press_while_down, rt_long_after_end>>

\* state.rs observe_mode (new Wheel epoch) or on_key in Mode::Wheel -> cancel_omni.
\* A machine that already fired Long keeps its state so that the key-up sends Release.
RtWheelCancel ==
    /\ RetryFrame
    /\ rt_key = "owned" /\ ~rt_long
    /\ rt_key' = "canceled"
    /\ rt_silent' = TRUE
    /\ rt_app_down' = FALSE
    /\ rt_queue' = IF rt_queue = <<"press">> THEN <<"stale">> ELSE rt_queue
    /\ UNCHANGED <<rt_pending, rt_long, rt_prev_silent, rt_table,
                   rt_open, rt_press_while_down, rt_long_after_end>>

RtCancelBeforeReceipt ==
    /\ RetryFrame
    /\ rt_app_down /\ ~rt_table
    /\ \E i \in 1..Len(rt_queue \o rt_pending): (rt_queue \o rt_pending)[i] = "long"
    /\ rt_app_down' = FALSE
    /\ UNCHANGED <<rt_queue, rt_pending, rt_key, rt_long, rt_silent, rt_prev_silent, rt_table,
                   rt_open, rt_press_while_down, rt_long_after_end>>

\* emit_deadlines: the Omni long-press deadline (ShortLong profile).
RtDeadline ==
    /\ RetryFrame
    /\ rt_key = "owned" /\ ~rt_long
    /\ LET r == Emit(rt_queue, rt_pending, "long") IN
       rt_queue' = r[1] /\ rt_pending' = r[2]
    /\ rt_long' = TRUE
    /\ UNCHANGED <<rt_key, rt_silent, rt_prev_silent, rt_app_down, rt_table,
                   rt_open, rt_press_while_down, rt_long_after_end>>

\* 정상 뗌과 달리 물리 상태로 복구한 뗌은 짧게 누르기를 실행하지 않는다.
\* 휠 모드가 판정을 취소한 키는 정상 뗌에서 아무것도 보내지 않고, 복구한 뗌은 Release를 보낸다.
RtRelease(recovered) ==
    /\ RetryFrame
    /\ rt_key /= "up"
    /\ IF rt_key = "passed" \/ (rt_key = "canceled" /\ ~recovered)
       THEN UNCHANGED <<rt_queue, rt_pending>>
       ELSE \E r \in IF recovered \/ rt_long
                     THEN {Emit(rt_queue, rt_pending, "release")}
                     ELSE {Emit(rt_queue, rt_pending, "short"),
                           Emit(rt_queue, rt_pending, "release"),
                           Emit2(rt_queue, rt_pending, "long", "release")}:
                /\ rt_queue' = r[1] /\ rt_pending' = r[2]
    /\ rt_silent' = (rt_silent /\ ~(rt_key = "canceled" /\ recovered))
    /\ rt_key' = "up"
    /\ rt_long' = FALSE
    /\ UNCHANGED <<rt_prev_silent, rt_app_down, rt_table, rt_open, rt_press_while_down, rt_long_after_end>>

\* foreground.rs watchdog: EventRetry::flush.
RtWatchdog ==
    /\ RetryFrame
    /\ rt_pending /= <<>>
    /\ LET f == Flush(rt_queue, rt_pending) IN
       rt_queue' = f[1] /\ rt_pending' = f[2]
    /\ UNCHANGED <<rt_key, rt_long, rt_silent, rt_prev_silent, rt_app_down, rt_table,
                   rt_open, rt_press_while_down, rt_long_after_end>>

\* The coordinator receives the oldest event (omni_input.rs handle_omni_input). handle_hook
\* (menu/mod.rs) drops a Press or Pending whose mode_ticket is no longer current, for example
\* after ESC, but still delivers that press's Long and endings. The mode may change at any time.
\* A Long opens the essence table only while omni_down is set.
RtConsume ==
    /\ RetryFrame
    /\ rt_queue /= <<>>
    /\ \E stale \in BOOLEAN :
       LET e == Head(rt_queue)
           press == e \in {"press", "stale"}
           starts == press /\ ~stale
       IN
       /\ stale => press
       /\ e = "stale" => stale
       /\ rt_queue' = Tail(rt_queue)
       /\ rt_app_down' = IF starts THEN TRUE
                         ELSE IF e \in OmniEnd THEN FALSE ELSE rt_app_down
       /\ rt_table' = IF e = "long" THEN rt_app_down
                      ELSE IF starts \/ e \in OmniEnd THEN FALSE ELSE rt_table
       /\ rt_open' = IF press THEN TRUE ELSE IF e \in OmniEnd THEN FALSE ELSE rt_open
       /\ rt_press_while_down' = (rt_press_while_down
              \/ (press /\ rt_open /\ ~rt_prev_silent))
       /\ rt_long_after_end' = (rt_long_after_end \/ (e = "long" /\ ~rt_open))
    /\ UNCHANGED <<rt_pending, rt_key, rt_long, rt_silent, rt_prev_silent>>

RtIgnored(input) ==
    /\ part = "retry"
    /\ CASE input = "repeat" -> rt_key # "up"
         [] input = "early" -> rt_key = "owned" /\ ~rt_long
         [] input = "timer" -> rt_key # "owned" \/ rt_long
         [] input = "stray" -> rt_key = "up"
    /\ UNCHANGED vars

ServiceRetry == RtWatchdog \/ RtConsume

RetryNext == RtOther \/ RtPress \/ RtWheelCancel \/ RtCancelBeforeReceipt \/ RtDeadline \/ RtRelease(FALSE) \/ RtRelease(TRUE)
             \/ ServiceRetry
             \/ \E input \in {"repeat", "early", "timer", "stray"}: RtIgnored(input)

\* ---------------------------------------------------------------------------

\* Each input samples an installed hook with either all prerequisites met
\* (Default or Wheel) or one blocking condition. Tree has its own wheel handler.
StashInput ==
    /\ part = "stash"
    /\ UNCHANGED <<part, note, repeatPulse, menu_vars, key_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>
    /\ \E sample \in StashCases, delta \in Deltas :
        LET routed == sample \notin {"tree", "background", "disabled", "otherMods"}
            accept == routed /\ sample \notin {"physicalMismatch", "arrowHeld", "full"} /\ delta # 0
            total == stash.remainder + delta
            magnitude == IF total < 0 THEN -total ELSE total
            \* Rust's signed remainder follows the dividend.
            rest == IF total < 0 THEN -(magnitude % 120) ELSE magnitude % 120
        IN stash' = [sample |-> sample, delta |-> delta, before |-> stash.remainder,
                     consumed |-> accept, steps |-> IF accept THEN magnitude \div 120 ELSE 0,
                     remainder |-> IF sample \in {"physicalMismatch", "otherMods", "background", "disabled"}
                                   THEN 0 ELSE IF accept THEN rest ELSE stash.remainder]

StashWheelRouting ==
    stash.consumed <=> (stash.sample \in {"default", "wheel"} /\ stash.delta # 0)

StashDeltaAccounting ==
    IF stash.consumed
    THEN LET total == stash.before + stash.delta
         IN total = stash.remainder + (IF total < 0 THEN -120 ELSE 120) * stash.steps
            /\ (stash.steps = 1 <=> (total >= 120 \/ total <= -120))
    ELSE stash.steps = 0

StashRejectionKeepsOrClearsRemainder ==
    /\ (stash.sample \in {"physicalMismatch", "otherMods"} => stash.remainder = 0)
    /\ (stash.sample \in {"arrowHeld", "full"} => stash.remainder = stash.before)

SaveNote(target) ==
    /\ IF target = note.target THEN ~note.renamed ELSE note.target = 1
    /\ note' = [note EXCEPT !.target = target,
                            !.revision = IF target # note.target THEN @ + 1 ELSE @,
                            !.renamed = @ \/ target = note.target]

NoteNext ==
    /\ part = "note"
    /\ UNCHANGED <<part, stash, repeatPulse, menu_vars, key_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>
    /\ LET current == NoteScene(note.opening, note.revision, note.target)
       IN \/ \E target \in 1..2 : SaveNote(target)
          \/ /\ note.opening = 1
             /\ note' = [note EXCEPT !.opening = 2]
          \/ /\ note.published # current
             /\ note' = [note EXCEPT !.published = current]
          \/ /\ note.queued = NoNoteEvent
             /\ note' = [note EXCEPT !.queued = note.published]
          \/ /\ note.queued # NoNoteEvent
             /\ note' = [note EXCEPT !.queued = NoNoteEvent,
                                     !.turned = IF note.queued.id = current.id THEN note.target ELSE 0]

Next ==
    \/ /\ NoteNext \/ StashInput \/ MenuNext \/ KeyNext \/ WgcNext \/ WheelNext \/ CalNext \/ RetryNext
       /\ UNCHANGED detail
    \/ /\ UNCHANGED primary
       /\ \/ part = "hold" /\ HoldNext
          \/ part = "picture" /\ PictureNext
          \/ part = "gate" /\ GateNext
          \/ part = "worker" /\ WorkerNext

Spec == Init /\ [][Next]_vars

\* ---------------------------------------------------------------------------
\* Invariants

NoteWheelDelivery ==
    [][(note.queued # NoNoteEvent /\ note'.queued = NoNoteEvent) =>
        note'.turned = IF note.queued.target = note.target /\ note.queued.opening = note.opening
                       THEN note.queued.target ELSE 0]_vars

MenuCleanupRespectsOwner ==
    [][(mw_cleanup # NoCleanup /\ mw_cleanup' # mw_cleanup) =>
        /\ IF mw_cleanup.step = "close"
           THEN mw_cleanup' = [mw_cleanup EXCEPT !.step = "request"]
           ELSE mw_cleanup' = NoCleanup
        /\ (mw_id # mw_cleanup.owner => UNCHANGED mw_id)
        /\ (mw_requested # mw_cleanup.owner => UNCHANGED mw_requested)
        /\ IF mw_cleanup.step = "request"
           THEN /\ UNCHANGED mw_id
                /\ mw_requested' # mw_cleanup.owner
           ELSE /\ UNCHANGED mw_requested
                /\ mw_id' # mw_cleanup.owner
        /\ UNCHANGED <<mw_rect, mw_dismiss>>]_vars

NoTornMenuWatchRect ==
    ~torn_rect_observed

\* A menu that asked for the click watch closes on an outside click, and no other does. A held map
\* never asks, and publishing or moving its rect must not turn dismissal on.
OutsideClickClosesWatchedMenuOnly ==
    /\ mw_id # 0 => (mw_dismiss <=> mw_requested # 0)
    /\ ~wrong_dismissal

\* 키를 뗄 때까지 처음 전달한 쪽과 Press::consumed의 판정이 일치해야 한다.
KeyDispositionExclusive ==
    /\ (key_other => key_press /= "up")
    /\ (key_delivery = "up" <=> key_press = "up")
    /\ (key_delivery = "game" <=> key_press \in {"passed", "observe"})
    /\ (key_delivery = "hook" <=> key_press \in {"blocked", "consume", "escape", "calibration"})

\* 반복 눌림은 키를 게임에 넘겼는지 다시 판정하지 않는다.
KeyRepeatPreservesHeldDisposition ==
    [][(repeatPulse' # repeatPulse) => (key_delivery # "up" /\ UNCHANGED key_vars)]_vars

\* 먼저 누른 키를 떼면 게임에 넘긴 반대 출처만 남고 겹침 기록은 비운다.
KeyUpHandsOffOverlap ==
    [][KeyUp =>
        (~key_other' /\ (key_other => key_delivery' = "game"))]_vars

\* A frame is never returned after the capture passed its open check on a closed session.
NoWgcFrameAfterClosed ==
    ~wgc_stale_returned

\* Leaving frame selection without passing the open check discards the session and cache.
WgcUncheckedSelectionAborts ==
    [][(part = "wgc" /\ wgc_pc = "selected" /\ wgc_pc' = "idle") =>
        (wgc_session' = "none" /\ ~wgc_cache')]_vars

NoModifiedWheelConsumed ==
    /\ (wh_last = "consumed" => ~wh_last_mods)
    /\ ~wh_modified_emitted

ModifiedWheelKeepsWheelMode ==
    (wh_last = "passed" /\ wh_last_mods /\ wh_last_mode = "Wheel") => wh_mode = "Wheel"

OverPopup ==
    wh_last_spot = "front" /\ (wh_last_scene.front \in {"popup", "anoints"} \/
         (wh_last_mode = "Wheel" /\ wh_last_scene.front = "stack"))

PlainWheelConsumedInWheelMode ==
    (wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Wheel" /\ ~wh_last_mods
     /\ ~OverPopup)
        => wh_last = "consumed"

\* The scrollable acquire popup and front Anoints window keep their wheel in both modes.
PopupWheelPasses ==
    (wh_last /= "none" /\ OverPopup) => wh_last = "passed"

\* A wheel over a front window that keeps its wheel belongs to that window, not to the note or
\* the gem-links sets behind it.
FrontWindowPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_spot = "front"
     /\ wh_last_scene.front = "takes")
        => wh_last = "passed"

\* A button ending Wheel or a foreground loss resets Wheel even if the hook stays installed.
WheelExitResetsMode ==
    [][(EndWheel \/ (part = "wheel" /\ wh_mode = "Wheel" /\ wh_fg /\ ~wh_fg')) =>
        wh_mode' = "Default"]_vars

\* A dispatched wheel event must suppress the original wheel input.
WheelEventRequiresConsumption ==
    (wh_last_event /= "none") => wh_last = "consumed"

LinksScrollInsidePasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_scene.sets = "scroll"
     /\ wh_last_spot = "links")
        => wh_last = "passed"

\* Without a multi-set gem-links window or paged note, Mode::Default never takes the wheel.
SceneOffPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ ~NeedsMouse(wh_last_scene))
        => wh_last = "passed"

\* Mode::Default, hook on, flag on and no modifier: the scene alone decides.
SceneDecides ==
    /\ wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Default"
    /\ wh_last_active /\ ~wh_last_mods

\* A plain wheel outside every front window, and outside a scrolling gem-links window, steps
\* the sets exactly once.
LinksPlainWheelStepsSets ==
    (SceneDecides /\ wh_last_scene.sets /= "off"
     /\ ~(wh_last_scene.sets = "scroll" /\ wh_last_spot = "links")
     /\ ~(wh_last_spot = "front" /\ wh_last_scene.front /= "none"))
        => (wh_last = "consumed" /\ wh_last_event = "links")

\* A plain wheel over the paged note in front turns its page, with or without gem links.
NotePlainWheelTurnsPage ==
    (SceneDecides /\ wh_last_spot = "front" /\ wh_last_scene.front \in {"note", "stack"})
        => (wh_last = "consumed" /\ wh_last_event = "note")

FixedPopupKeepsSetStepping ==
    (SceneDecides /\ wh_last_spot = "front" /\ wh_last_scene.front = "cover")
        => wh_last_event = "links" /\ wh_last = "consumed"

\* A busy lock neither passes the wheel nor guesses: the last scene read decides.
BusySceneUsesLastRead ==
    (SceneDecides /\ wh_last_contended)
        => wh_last_event = SceneWheel(wh_last_scene, wh_last_spot)

SceneEventOnlyInDefault ==
    (wh_last_event \in {"links", "note"} => wh_last_mode = "Default")
    /\ (wh_last_event = "wheel" => wh_last_mode = "Wheel")

\* A callback that sampled the flag off cannot dispatch a links or note event.
SceneEventRequiresActiveSample ==
    (wh_last_event \in {"links", "note"}) => wh_last_active

\* 같은 전제에서 Scene이 마우스를 요구하지 않으면 WM_SYNC_MENUS 처리 후 Default 훅이 없다.
SceneOffReleasesHook ==
    (sc_writer = "idle" /\ ~wh_sync_pending /\ wh_mode = "Default" /\ ~NeedsMouse(sc_shown))
        => ~wh_hook

\* After set_scene publishes gem-links sets or a paged note and is synced, the hook stays while the game is
\* foreground, except between a failed install and the mouse_watchdog retry.
SceneOnKeepsHook ==
    (sc_writer = "idle" /\ ~wh_sync_pending /\ ~wh_install_failed /\ wh_fg /\ NeedsMouse(sc_shown))
        => wh_hook

FailedInstallMeansNoHook ==
    wh_install_failed => ~wh_hook

\* A new physical press while calibration is inactive reaches the game.
NoStaleCalibrationSwallow ==
    (cal_last = "consumed" /\ cal_last_fresh) => cal_last_active

\* A new physical press while calibration is active goes to the overlay and fires once.
CalibrationPressReachesOverlay ==
    (cal_last /= "none" /\ cal_last_fresh /\ cal_last_active)
        => (cal_last = "consumed" /\ cal_last_emitted)

CalibrationGameKeyUpPasses == ~cal_game_up_eaten

CalibrationSaveDoesNotRepeat == cal_last_emitted => cal_last_fresh

\* 재진입으로 뗌을 기록한 동안만 해제된 키의 소유자가 남을 수 있다.
CalibrationOwnerStable ==
    /\ (cal_phys => cal_pressed = (IF cal_game_down THEN "passed" ELSE "calibration"))
    /\ (~cal_phys /\ ~cal_release_pending => cal_pressed = "up")

HasEnd(s) == \E i \in 1..Len(s) : s[i] \in OmniEnd
HasLong(s) == \E i \in 1..Len(s) : s[i] = "long"

\* Once a received key-up ends the consumed Omni press, its Short or Release is queued,
\* retained, or has already cleared omni_down: a received end event is never lost.
\* The table may stay open while that end event waits in the queue or retry slots.
PendingCanceled == rt_silent => ~rt_app_down /\ ~rt_table
StalePressIgnored ==
    [][ part = "retry" /\ rt_queue = <<"stale">> /\ RtConsume =>
          UNCHANGED <<rt_app_down, rt_table>> ]_vars
OmniEndNotLost ==
    (rt_key /= "owned" /\ ~HasEnd(rt_queue) /\ ~HasEnd(rt_pending)) =>
        /\ ~rt_table /\ ~HasLong(rt_queue) /\ ~HasLong(rt_pending)
        /\ (rt_app_down => rt_silent)

\* The coordinator sees the previous press end before the next press starts, unless
\* Wheel mode canceled the previous press before Long.
OmniEndBeforeNextPress == ~rt_press_while_down

\* A retained Long reaches the coordinator before the Release that follows it.
OmniLongBeforeEnd == ~rt_long_after_end

\* Flushing moves events into the channel without duplicating, dropping, or reordering them.
OmniFlushPreservesEvents ==
    [][(RtWatchdog \/ (RtPress /\ rt_key' = "passed")) =>
        (rt_queue' \o rt_pending' = rt_queue \o rt_pending)]_vars

\* A deadline adds one Long behind existing events, retaining it when the channel is full.
OmniDeadlineQueuesLong ==
    [][RtDeadline =>
        (rt_queue' \o rt_pending' = Append(rt_queue \o rt_pending, "long"))]_vars

OmniReleaseSequence ==
    [][ (RtRelease(FALSE) \/ RtRelease(TRUE)) =>
          LET before == rt_queue \o rt_pending
              after == rt_queue' \o rt_pending'
          IN /\ rt_key' = "up" /\ ~rt_long'
             /\ RtRelease(TRUE) /\ rt_key # "passed" => after = Append(before, "release")
             /\ rt_key = "passed" => after = before
             /\ rt_key = "canceled" =>
                  after = (IF rt_silent' THEN before ELSE Append(before, "release"))
             /\ rt_key = "owned" =>
                  IF rt_long THEN after = Append(before, "release")
                  ELSE after \in {Append(before, "short"), Append(before, "release"),
                                  before \o <<"long", "release">>} ]_vars

\* OMNI_ENDINGS: at most one Short/Long and one Release wait, so per-kind dedupe
\* (discard_completion) never drops a needed ending.
OmniRetrySlotsSuffice ==
    /\ Len(SelectSeq(rt_pending, LAMBDA e : e = "release")) <= 1
    /\ Len(SelectSeq(rt_pending, LAMBDA e : e \in {"short", "long"})) <= 1


AwaitingService ==
    CASE part = "retry" -> HasEnd(rt_queue) \/ HasEnd(rt_pending)
      [] part = "wheel" -> wh_sync_pending
      [] part = "wgc" -> wgc_pc # "idle"
      [] part = "worker" -> detail.closed /\ detail.state # "joined"
      [] part = "cal" -> cal_release_pending
      [] OTHER -> FALSE

Service ==
    /\ AwaitingService
    /\ \/ /\ UNCHANGED detail
          /\ \/ part = "retry" /\ ServiceRetry
             \/ part = "wheel" /\ (SyncMode \/ SyncHookFail)
             \/ part = "wgc" /\ ServiceWgc
             \/ part = "cal" /\ CalRecover
       \/ part = "worker" /\ UNCHANGED primary /\ ServiceWorker

PictureReleaseProgress ==
    WF_vars(part = "picture" /\ PictureService /\ Next) =>
        \A i \in Pictures: (part = "picture" /\ Closing(i))
           ~> (part = "picture" /\ ~Closing(i) /\ i \notin detail.opened)

ServiceProgress == WF_vars(Service /\ Next) => (AwaitingService ~> ~AwaitingService)
====
