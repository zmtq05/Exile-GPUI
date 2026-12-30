use std::collections::VecDeque;

use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    input::scene::{Escape as EscapePolicy, Scene, Surface, SurfaceId, SurfaceKind},
};

use super::{Trace, export};

use Step::*;
use SurfaceKind::*;

#[derive(Clone, Copy)]
enum Step {
    Show(SurfaceKind, u64),
    Held,
    WithoutHook,
    FailedWidget,
    Escape(Option<SurfaceKind>, bool),
    Deadline(Option<SurfaceKind>, bool),
    Covered(i32, i32),
    Dormant,
    Stale,
}

fn surface(kind: SurfaceKind, opening: u64, raised: u64) -> Surface {
    Surface::new(
        SurfaceId { kind, opening },
        PhysicalRect {
            x: 1,
            y: 1,
            width: 20,
            height: 20,
        },
        raised,
        true,
    )
}

fn role(kind: SurfaceKind) -> &'static str {
    match kind {
        MapInfo => "map",
        Search => "search",
        ItemMenu => "item",
        MenuWidget => "widget",
        GemLinks | CheatSheet | GuideSelect => "after",
        Anoints | GemCut | Stash => "first",
        Guide | StickyNote | Notice | MapTracker | PobNotes | Acquire | Essence | Layout
        | QuickNote | Calibration | Alarm => "never",
    }
}

fn scene(name: &'static str, steps: &[Step]) -> Trace {
    let mut trace = Trace::new(name);
    let mut shown: Vec<Surface> = Vec::new();
    let mut old = None;
    for (index, step) in steps.iter().copied().enumerate() {
        let raised = index as u64 + 1;
        match step {
            Show(..) | Held | WithoutHook | FailedWidget => {
                let (kind, opening, op) = match step {
                    Show(kind, id) => (kind, id, role(kind)),
                    Held => (MapInfo, 1, "held"),
                    WithoutHook => (MapInfo, 1, "noHook"),
                    FailedWidget => (MenuWidget, 1, "failed"),
                    Escape(..) | Deadline(..) | Covered(..) | Dormant | Stale => unreachable!(),
                };
                let window = surface(kind, opening, raised);
                if op != "failed" {
                    shown.insert(0, window);
                }
                let scene = Scene::new(shown.clone());
                trace.step(
                    "Publish",
                    (op, opening),
                    (scene.has_item_menu(), scene.contains(window.id)),
                );
            }
            Escape(extra, other_mode) => {
                let mut stack = shown.clone();
                if let Some(kind) = extra {
                    stack.push(surface(kind, 9, raised));
                }
                let scene = Scene::new(stack);
                let menu = scene.has_item_menu();
                let target = scene.escape(other_mode || menu);
                trace.step(
                    "Escape",
                    (extra.map_or("none", role), other_mode),
                    (
                        menu,
                        target.map_or("none", |id| role(id.kind)),
                        target.map_or(0, |id| id.opening),
                        target.is_some_and(|id| scene.contains(id)),
                    ),
                );
                if let Some(id) = target {
                    shown.retain(|s| s.id != id);
                    old = Some(id);
                }
            }
            Deadline(extra, eligible) => {
                let mut stack = shown.clone();
                if let Some(kind) = extra {
                    stack.push(surface(kind, 9, raised));
                }
                let target = Scene::new(stack).escape(false);
                trace.step(
                    "Deadline",
                    (extra.map_or("none", role), eligible),
                    (
                        target.map_or("none", |id| role(id.kind)),
                        target.map_or(0, |id| id.opening),
                        eligible && target.is_none(),
                    ),
                );
            }
            Covered(x, y) => {
                let scene = Scene::new(shown.clone());
                trace.step(
                    "Covered",
                    (x, y),
                    scene.stash_uncovered(PhysicalPoint { x, y }),
                );
            }
            Dormant => {
                let mut stack = shown.clone();
                let mut fixed = surface(Search, 9, raised);
                fixed.escape = EscapePolicy::Never;
                stack.push(fixed);
                let scene = Scene::new(stack);
                let menu = scene.has_item_menu();
                let target = scene.escape(menu);
                trace.step(
                    "Dormant",
                    fixed.id.opening,
                    (
                        scene.contains(fixed.id),
                        menu,
                        target.map_or("none", |id| role(id.kind)),
                        target.map_or(0, |id| id.opening),
                    ),
                );
            }
            Stale => {
                let id = old.unwrap();
                let scene = Scene::new(shown.clone());
                trace.step("Stale", (role(id.kind), id.opening), scene.contains(id));
            }
        }
    }
    trace
}

#[derive(Clone, Copy)]
enum Delivery {
    Raise(SurfaceKind, u64, bool),
    Withdraw(SurfaceKind, u64),
    Press(bool),
    PidLost,
    Receive,
}

fn stack_view(scene: &Scene) -> (bool, &'static str, u64) {
    let menu = scene.has_item_menu();
    let target = scene.escape(menu);
    (
        menu,
        target.map_or("none", |id| role(id.kind)),
        target.map_or(0, |id| id.opening),
    )
}

fn delayed(name: &str, steps: &[Delivery]) -> Trace {
    use Delivery::*;
    let mut trace = Trace::new(name);
    let mut shown = Vec::new();
    let mut queued = VecDeque::new();
    for (index, &event) in steps.iter().enumerate() {
        match event {
            Raise(kind, opening, armed) => {
                shown.push(surface(kind, opening, index as u64 + 1));
                trace.step(
                    "DelayShow",
                    (role(kind), opening, armed),
                    stack_view(&Scene::new(shown.clone())),
                );
            }
            Withdraw(kind, opening) => {
                let id = SurfaceId { kind, opening };
                assert!(Scene::new(shown.clone()).contains(id));
                shown.retain(|s| s.id != id);
                trace.step(
                    "DelayWithdraw",
                    (role(kind), opening),
                    stack_view(&Scene::new(shown.clone())),
                );
            }
            Press(admit) => {
                assert!(queued.len() < 2);
                let scene = Scene::new(shown.clone());
                let id = scene.escape(scene.has_item_menu()).expect("visible target");
                if admit {
                    queued.push_back(id);
                }
                trace.step("DelayPress", admit, stack_view(&scene));
            }
            PidLost => trace.step("DelayPidLost", "", stack_view(&Scene::new(shown.clone()))),
            Receive => {
                let id = queued.pop_front().expect("admitted ESC");
                let before = Scene::new(shown.clone());
                let present = before.contains(id);
                if present {
                    shown.retain(|s| s.id != id);
                }
                trace.step(
                    "DelayDeliver",
                    (role(id.kind), id.opening),
                    (
                        present,
                        stack_view(&before),
                        stack_view(&Scene::new(shown.clone())),
                    ),
                );
            }
        }
    }
    assert!(queued.is_empty());
    trace
}

#[test]
fn verify_omni_menu_paste() {
    use Delivery::*;
    let esc = Escape(None, false);
    export(
        "verify-omni-menu-paste",
        [
            delayed(
                "delay_search_behind_widget",
                &[
                    Raise(Search, 1, true),
                    Press(true),
                    Raise(MenuWidget, 1, true),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_widget_behind_map",
                &[
                    Raise(MenuWidget, 1, true),
                    Press(true),
                    Raise(MapInfo, 1, false),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_search_again",
                &[
                    Raise(Search, 1, false),
                    Press(true),
                    Withdraw(Search, 1),
                    Raise(Search, 2, true),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_widget_again",
                &[
                    Raise(MenuWidget, 1, true),
                    Press(true),
                    Withdraw(MenuWidget, 1),
                    Raise(MenuWidget, 2, true),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_same_number",
                &[
                    Raise(Search, 1, true),
                    Press(true),
                    Withdraw(Search, 1),
                    Raise(MapInfo, 1, true),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_cancelled",
                &[
                    Raise(MapInfo, 1, false),
                    Press(true),
                    Withdraw(MapInfo, 1),
                    Receive,
                    Raise(MapInfo, 2, true),
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_two_owners",
                &[
                    Raise(Search, 1, false),
                    Press(true),
                    Raise(MenuWidget, 1, true),
                    Press(true),
                    Receive,
                    Receive,
                    Raise(Search, 2, true),
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_duplicate",
                &[
                    Raise(MapInfo, 1, true),
                    Press(true),
                    Press(true),
                    Receive,
                    Raise(MapInfo, 2, false),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_second_rejected",
                &[
                    Raise(MenuWidget, 1, true),
                    Press(true),
                    Raise(MapInfo, 1, false),
                    Press(false),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            delayed(
                "delay_first_stale",
                &[
                    Raise(Search, 1, true),
                    Press(true),
                    Withdraw(Search, 1),
                    Raise(Search, 2, true),
                    Press(true),
                    Receive,
                    Receive,
                ],
            ),
            delayed(
                "delay_pid_lost",
                &[Raise(Search, 1, true), Press(true), PidLost, Receive],
            ),
            delayed(
                "delay_rejected",
                &[
                    Raise(MenuWidget, 1, true),
                    Raise(MapInfo, 1, false),
                    Press(false),
                    Press(true),
                    Receive,
                    Press(true),
                    Receive,
                ],
            ),
            scene("item", &[Show(ItemMenu, 1), esc, esc]),
            scene(
                "search_reopened",
                &[Show(Search, 1), esc, Show(Search, 2), Stale, esc],
            ),
            scene(
                "kind_changed",
                &[Show(Search, 1), esc, Show(MapInfo, 1), Stale, esc],
            ),
            scene(
                "widget_first",
                &[Show(MapInfo, 1), Show(MenuWidget, 2), esc, esc],
            ),
            scene(
                "map_first",
                &[Show(MenuWidget, 1), Show(MapInfo, 2), esc, esc],
            ),
            scene("held", &[Held, esc]),
            scene("failed_watch", &[WithoutHook, esc]),
            scene("retry", &[FailedWidget, esc, Show(MenuWidget, 2), esc]),
            scene(
                "after_menus",
                &[
                    Show(Search, 1),
                    Escape(Some(GemLinks), false),
                    Escape(Some(CheatSheet), false),
                ],
            ),
            scene(
                "other_mode",
                &[
                    Escape(Some(GuideSelect), true),
                    Escape(Some(GuideSelect), false),
                ],
            ),
            scene(
                "first",
                &[Show(MapInfo, 1), Escape(Some(Anoints), false), esc],
            ),
            scene("never", &[Show(ItemMenu, 1), Escape(Some(Notice), false)]),
            scene(
                "deadline_retry",
                &[
                    Deadline(None, false),
                    Deadline(None, true),
                    FailedWidget,
                    Deadline(Some(Notice), true),
                    Show(MenuWidget, 1),
                    esc,
                ],
            ),
            scene(
                "late_escape",
                &[
                    Show(MapInfo, 1),
                    Deadline(Some(GemLinks), true),
                    Escape(Some(GemLinks), false),
                    Deadline(Some(GuideSelect), true),
                ],
            ),
            scene(
                "new_window",
                &[
                    Show(ItemMenu, 1),
                    Deadline(None, true),
                    esc,
                    Deadline(Some(Anoints), true),
                ],
            ),
            scene(
                "covered_held_map",
                &[
                    Held,
                    Covered(1, 1),
                    Covered(20, 20),
                    Covered(21, 20),
                    Covered(20, 21),
                    esc,
                    Covered(1, 1),
                ],
            ),
            scene(
                "covered_widget",
                &[
                    Show(Search, 1),
                    Show(MenuWidget, 1),
                    Covered(0, 1),
                    Covered(1, 1),
                    esc,
                    Covered(1, 1),
                    esc,
                    Covered(1, 1),
                ],
            ),
            scene(
                "search_between_openings",
                &[
                    Show(Search, 1),
                    esc,
                    Dormant,
                    Stale,
                    Show(MenuWidget, 1),
                    Dormant,
                    esc,
                ],
            ),
        ],
    );
}
