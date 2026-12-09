---- MODULE OmniMenuPaste ----
(*
 * Formal model of Exile-GPUI's primary user flow:
 *   Omni-key 3-way join -> SearchMenu / ItemMenu + shared Win32 MenuWatch (item_menu)
 *
 * Synced to HEAD d175a05 (plus uncommitted working tree):
 *   - crates/app/src/omni/mod.rs (MenuState, CursorExit, SearchDismissal, CaptureState)
 *   - crates/app/src/omni/press.rs (OmniPress, OmniJoin, decide_by)
 *   - crates/app/src/app/coordinator/menu/effects.rs (MenuEffect::Open, ItemMenu)
 *   - crates/app/src/app/coordinator/menu/commands.rs:270-279 (handle_chat_macro_action)
 *   - crates/app/src/app/coordinator/panels.rs:322-343, 415-436 (sync_panels)
 *   - crates/platform/src/hook/controls.rs:39-85 (MenuWatch::activate debug_assert_eq!(id, 0))
 *)
EXTENDS Naturals

VARIABLES
    fg,               \* Game window is foreground (ForegroundEpoch advances on FALSE)
    omni,             \* "idle" | "waiting"
    copy,             \* "none" | "item" | "empty"
    capture,          \* "none" | "screen"
    search_open,      \* MenuState.open.is_some()
    search_dismissal, \* "none" | "prepared" | "active" (Drop -> hook.clear_item_menu)
    item_menu,        \* "closed" | "waiting" | "shown" (overlays.item_menu)
    hook_slot,        \* "idle" | "prep_search" | "act_search" | "prep_item" | "act_item"
    double_activate   \* TRUE if hook.activate_item_menu called while hook id /= 0

vars == <<fg, omni, copy, capture, search_open, search_dismissal, item_menu, hook_slot, double_activate>>

TypeOK ==
    /\ fg \in BOOLEAN
    /\ omni \in {"idle", "waiting"}
    /\ copy \in {"none", "item", "empty"}
    /\ capture \in {"none", "screen"}
    /\ search_open \in BOOLEAN
    /\ search_dismissal \in {"none", "prepared", "active"}
    /\ item_menu \in {"closed", "waiting", "shown"}
    /\ hook_slot \in {"idle", "prep_search", "act_search", "prep_item", "act_item"}
    /\ double_activate \in BOOLEAN

Init ==
    /\ fg = TRUE
    /\ omni = "idle"
    /\ copy = "none"
    /\ capture = "none"
    /\ search_open = FALSE
    /\ search_dismissal = "none"
    /\ item_menu = "closed"
    /\ hook_slot = "idle"
    /\ double_activate = FALSE

\* User presses Omni key while game is foreground (route_omni_press -> close_menu_for_omni + take_dismissed_item_menu)
PressOmni ==
    /\ fg
    /\ omni = "idle"
    /\ ~search_open
    /\ item_menu = "closed"
    /\ search_dismissal = "none"
    /\ omni' = "waiting"
    /\ copy' = "none"
    /\ capture' = "none"
    /\ UNCHANGED <<fg, search_open, search_dismissal, item_menu, hook_slot, double_activate>>

\* Clipboard worker returns item text (omni_copy)
CopyArrivesItem ==
    /\ fg
    /\ omni = "waiting"
    /\ copy = "none"
    /\ copy' = "item"
    /\ UNCHANGED <<fg, omni, capture, search_open, search_dismissal, item_menu, hook_slot, double_activate>>

\* Clipboard worker returns empty / non-item (omni_copy)
CopyArrivesEmpty ==
    /\ fg
    /\ omni = "waiting"
    /\ copy = "none"
    /\ copy' = "empty"
    /\ UNCHANGED <<fg, omni, capture, search_open, search_dismissal, item_menu, hook_slot, double_activate>>

\* Screen capture worker returns detection result (omni_capture)
CaptureArrives ==
    /\ fg
    /\ omni = "waiting"
    /\ capture = "none"
    /\ capture' = "screen"
    /\ UNCHANGED <<fg, omni, copy, search_open, search_dismissal, item_menu, hook_slot, double_activate>>

\* Omni join resolves to ItemMenu (decide_by -> MenuEffect::ItemMenu)
\* effects.rs:79 calls menu_state.close_search() BEFORE OpenItemMenu::open_links.
ResolveItemMenu ==
    /\ fg
    /\ omni = "waiting"
    /\ copy = "item"
    /\ omni' = "idle"
    /\ copy' = "none"
    /\ capture' = "none"
    /\ search_open' = FALSE
    /\ search_dismissal' = "none"
    /\ item_menu' = "waiting"
    /\ hook_slot' = "prep_item"
    /\ UNCHANGED <<fg, double_activate>>

\* Omni join resolves to SearchMenu (decide_screen -> MenuEffect::Open)
\* effects.rs:68 closes item_menu, effects.rs:154 calls hook.prepare_item_menu + prepare_search_dismissal.
ResolveSearchMenu ==
    /\ fg
    /\ omni = "waiting"
    /\ copy = "empty"
    /\ capture = "screen"
    /\ omni' = "idle"
    /\ copy' = "none"
    /\ capture' = "none"
    /\ search_open' = TRUE
    /\ search_dismissal' = "prepared"
    /\ item_menu' = "closed"
    /\ hook_slot' = "prep_search"
    /\ UNCHANGED <<fg, double_activate>>

\* sync_panels activates prepared SearchMenu dismissal (panels.rs:325-331)
ActivateSearchDismissal ==
    /\ fg
    /\ search_open
    /\ search_dismissal = "prepared"
    /\ hook_slot = "prep_search"
    /\ search_dismissal' = "active"
    /\ hook_slot' = "act_search"
    /\ UNCHANGED <<fg, omni, copy, capture, search_open, item_menu, double_activate>>

\* sync_panels repositions an already-active SearchMenu (panels.rs:334-336)
\* Calls hook.update_item_menu_rect(id, rect) (seqlock in-place update, no double activate).
RepositionActiveSearch ==
    /\ fg
    /\ search_open
    /\ search_dismissal = "active"
    /\ hook_slot = "act_search"
    /\ UNCHANGED <<fg, omni, copy, capture, search_open, search_dismissal, item_menu, hook_slot, double_activate>>

\* User clicks outside SearchMenu or closes cleanly (close_search -> exit.reset -> Drop clears hook)
CloseSearchClean ==
    /\ search_open
    /\ ~double_activate
    /\ search_open' = FALSE
    /\ search_dismissal' = "none"
    /\ hook_slot' = IF search_dismissal /= "none" THEN "idle" ELSE hook_slot
    /\ UNCHANGED <<fg, omni, copy, capture, item_menu, double_activate>>

\* User long-presses ChatMacro while SearchMenu is open (commands.rs:270-271):
\* Calls self.menu_state.close_search() FIRST (dropping SearchDismissal -> hook.clear_item_menu),
\* then OpenItemMenu::open_commands prepares the shared hook slot for item_menu.
OpenChatMacroMenu ==
    /\ fg
    /\ search_open
    /\ ~double_activate
    /\ search_open' = FALSE
    /\ search_dismissal' = "none"
    /\ item_menu' = "waiting"
    /\ hook_slot' = "prep_item"
    /\ UNCHANGED <<fg, omni, copy, capture, double_activate>>

\* sync_panels runs when !shown.search (panels.rs:341-343):
\* Calls disarm_search_dismissal(), whose Drop guard calls hook.clear_item_menu() unconditionally!
SyncPanelsDisarmStaleSearch ==
    /\ ~search_open
    /\ search_dismissal /= "none"
    /\ search_dismissal' = "none"
    /\ hook_slot' = "idle"
    /\ UNCHANGED <<fg, omni, copy, capture, search_open, item_menu, double_activate>>

\* sync_panels finishes placing OpenItemMenu once hook_slot = "prep_item" (panels.rs:415-426)
ShowItemMenu ==
    /\ fg
    /\ item_menu = "waiting"
    /\ hook_slot = "prep_item"
    /\ item_menu' = "shown"
    /\ hook_slot' = "act_item"
    /\ UNCHANGED <<fg, omni, copy, capture, search_open, search_dismissal, double_activate>>

\* User picks or dismisses OpenItemMenu (commands.rs:286 / panels.rs:434)
CloseItemMenu ==
    /\ item_menu = "shown"
    /\ item_menu' = "closed"
    /\ hook_slot' = "idle"
    /\ UNCHANGED <<fg, omni, copy, capture, search_open, search_dismissal, double_activate>>

\* Game loses foreground (on_hook_event(Foreground(false)) + sync_panels)
LoseForeground ==
    /\ fg
    /\ fg' = FALSE
    /\ omni' = "idle"
    /\ copy' = "none"
    /\ capture' = "none"
    /\ search_open' = FALSE
    /\ search_dismissal' = "none"
    /\ item_menu' = "closed"
    /\ hook_slot' = "idle"
    /\ UNCHANGED double_activate

\* Game regains foreground
GainForeground ==
    /\ ~fg
    /\ fg' = TRUE
    /\ UNCHANGED <<omni, copy, capture, search_open, search_dismissal, item_menu, hook_slot, double_activate>>

Next ==
    \/ PressOmni
    \/ CopyArrivesItem
    \/ CopyArrivesEmpty
    \/ CaptureArrives
    \/ ResolveItemMenu
    \/ ResolveSearchMenu
    \/ ActivateSearchDismissal
    \/ RepositionActiveSearch
    \/ CloseSearchClean
    \/ OpenChatMacroMenu
    \/ SyncPanelsDisarmStaleSearch
    \/ ShowItemMenu
    \/ CloseItemMenu
    \/ LoseForeground
    \/ GainForeground

Spec == Init /\ [][Next]_vars

\* --- Invariants (promises to the user) ---

\* An open/waiting ItemMenu must never have its shared Win32 mouse-hook watcher wiped out.
ItemMenuHookNotClobbered ==
    (item_menu \in {"waiting", "shown"}) => (hook_slot \in {"prep_item", "act_item"})

\* MenuWatch::activate must never be called while id /= 0 (controls.rs:70 debug_assert_eq!).
NoDoubleActivateHook ==
    ~double_activate

\* No overlay menu or in-flight omni join remains active while game is in background.
NoOverlayInBackground ==
    ~fg => (~search_open /\ item_menu = "closed" /\ omni = "idle" /\ hook_slot = "idle")

====
