use exile_core::{
    geometry::PhysicalRect,
    input::scene::{Scene, Surface, SurfaceId, SurfaceKind},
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
                    Escape(..) | Stale => unreachable!(),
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
            Stale => {
                let id = old.unwrap();
                let scene = Scene::new(shown.clone());
                trace.step("Stale", (role(id.kind), id.opening), scene.contains(id));
            }
        }
    }
    trace
}

#[test]
fn verify_omni_menu_paste() {
    let esc = Escape(None, false);
    export(
        "verify-omni-menu-paste",
        [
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
        ],
    );
}
