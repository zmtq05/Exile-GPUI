use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    input::{
        Action, ActionKey, ActionPhase, KeyMachine, RawKey,
        scene::{Scene, Surface, SurfaceId, SurfaceKind, Wheel, WheelTo},
    },
};

use super::{Trace, export};

use Event::*;

#[derive(Clone, Copy)]
enum Event {
    Down(i32),
    Up(i32),
    Deadline(i32),
    Reset,
}

fn key(name: &'static str, start: u32, events: &[Event]) -> Trace {
    machine(name, ActionKey::Omni, start, events)
}

fn machine(name: &'static str, key: ActionKey, start: u32, events: &[Event]) -> Trace {
    let mut trace = Trace::new(name);
    let mut machine = KeyMachine::new(key, 100);
    let hold = key != ActionKey::Omni;
    for &event in events {
        let (op, offset, action) = match event {
            Down(t) if hold => (
                "HoldDown",
                t,
                machine.on_hold_event(RawKey::Down, start.wrapping_add_signed(t)),
            ),
            Up(t) if hold => (
                "HoldUp",
                t,
                machine.on_hold_event(RawKey::Up, start.wrapping_add_signed(t)),
            ),
            Down(t) => (
                "Down",
                t,
                machine.on_event(RawKey::Down, start.wrapping_add_signed(t)),
            ),
            Up(t) => (
                "Up",
                t,
                machine.on_event(RawKey::Up, start.wrapping_add_signed(t)),
            ),
            Deadline(t) => (
                if hold { "HoldTimer" } else { "Deadline" },
                t,
                machine.on_deadline(start.wrapping_add_signed(t)),
            ),
            Reset if hold => ("HoldCancel", 0, machine.cancel_hold()),
            Reset => {
                machine.reset();
                ("Reset", 0, None)
            }
        };
        let phase = raw_phase(key, action);
        let due = machine
            .deadline()
            .map_or(-1, |t| t.wrapping_sub(start) as i32);
        trace.step(op, offset, (phase, due, machine.is_hold_open()));
    }
    trace
}

fn raw_phase(key: ActionKey, action: Option<Action>) -> &'static str {
    match action {
        Some(Action { key: k, phase }) if k == key => match phase {
            ActionPhase::Long => "long",
            ActionPhase::Short => "short",
            ActionPhase::Release if key != ActionKey::Omni => "release",
            ActionPhase::Press | ActionPhase::Release | ActionPhase::Pending => {
                panic!("unexpected phase {phase:?}")
            }
        },
        None => "none",
        unexpected => panic!("unexpected raw machine action {unexpected:?}"),
    }
}

#[derive(Clone, Copy)]
enum Picture {
    Start(usize, i32),
    Tick(i32),
    End(usize, i32),
    Cancel(usize),
}

fn pictures(name: &str, events: &[(Picture, &str)]) -> Trace {
    use Picture::*;
    let mut trace = Trace::new(name);
    let mut pair =
        [ActionKey::GuideHint, ActionKey::ZoneLayout].map(|key| KeyMachine::new(key, 100));
    let start = u32::MAX - 50;
    // Queue pressure and drains are replay inputs. Only KeyMachine outputs
    // and each machine's deadline and open flag are observations.
    for &(event, queue) in events {
        let mut actions = [None, None];
        let (op, index, time) = match event {
            Start(i, t) => {
                actions[i - 1] =
                    pair[i - 1].on_hold_event(RawKey::Down, start.wrapping_add_signed(t));
                ("PictureDown", i, t)
            }
            Tick(t) => {
                actions = pair
                    .each_mut()
                    .map(|m| m.on_deadline(start.wrapping_add_signed(t)));
                ("PictureTick", 0, t)
            }
            End(i, t) => {
                actions[i - 1] =
                    pair[i - 1].on_hold_event(RawKey::Up, start.wrapping_add_signed(t));
                ("PictureUp", i, t)
            }
            Cancel(i) => {
                actions[i - 1] = pair[i - 1].cancel_hold();
                ("PictureCancel", i, 0)
            }
        };
        let phases = [0, 1].map(|i| raw_phase(pair[i].key(), actions[i]));
        let states = pair.each_ref().map(|m| {
            let due = m.deadline().map_or(-1, |t| t.wrapping_sub(start) as i32);
            (due, m.is_hold_open())
        });
        trace.step(op, (index, time, queue), (phases, states));
    }
    trace
}

fn surface(kind: SurfaceKind, raised: u64, wheel: Wheel) -> Surface {
    let mut s = Surface::new(
        SurfaceId {
            kind,
            opening: raised,
        },
        PhysicalRect {
            x: 10,
            y: 10,
            width: 10,
            height: 10,
        },
        raised,
        true,
    );
    s.wheel = wheel;
    s
}

fn wheel(name: &'static str, sets: &'static str, front: &'static str, spot: &'static str) -> Trace {
    let mut windows = Vec::new();
    if sets != "off" {
        windows.push(surface(
            SurfaceKind::GemLinks,
            1,
            Wheel::Sets {
                takes: sets == "scroll",
            },
        ));
    }
    match front {
        "popup" => windows.push(surface(SurfaceKind::Acquire, 2, Wheel::Takes)),
        "cover" => windows.push(surface(SurfaceKind::Acquire, 2, Wheel::Covers)),
        "takes" => windows.push(surface(SurfaceKind::Search, 2, Wheel::Takes)),
        "anoints" | "stack" => windows.push(surface(SurfaceKind::Anoints, 2, Wheel::Takes)),
        "note" | "none" => {}
        _ => panic!("unknown surface"),
    }
    if matches!(front, "note" | "stack") {
        windows.push(surface(
            SurfaceKind::StickyNote,
            3,
            Wheel::Note { index: 4 },
        ));
    }
    windows.reverse();
    let scene = Scene::new(windows);
    let mut trace = Trace::new(name);
    trace.step("PublishScene", (sets, front), scene.needs_mouse());
    let point = PhysicalPoint {
        x: if spot == "bare" { 20 } else { 10 },
        y: 10,
    };
    let event = match scene.wheel(point) {
        WheelTo::Pass => "none",
        WheelTo::Note { id, index } => {
            assert_eq!(
                (id.kind, id.opening, index),
                (SurfaceKind::StickyNote, 3, 4)
            );
            "note"
        }
        WheelTo::Sets(id) => {
            assert_eq!((id.kind, id.opening), (SurfaceKind::GemLinks, 1));
            "links"
        }
    };
    trace.step("WheelInput", spot, event);
    trace.step("PasteInput", spot, scene.passes_during_paste(point, false));
    trace
}

#[test]
fn verify_win32_hook_capture() {
    use Picture::*;
    export(
        "verify-win32-hook-capture",
        [
            key("at_threshold", 1000, &[Down(0), Up(100)]),
            key("before_threshold", 1000, &[Down(0), Deadline(99), Up(99)]),
            key("backwards", 1000, &[Down(0), Deadline(-1), Up(-1)]),
            key(
                "wrap",
                u32::MAX - 50,
                &[Down(0), Deadline(99), Deadline(100), Up(111)],
            ),
            key(
                "repeat",
                1000,
                &[
                    Down(0),
                    Down(75),
                    Deadline(100),
                    Down(101),
                    Deadline(200),
                    Up(220),
                ],
            ),
            key("cancel", 1000, &[Down(0), Reset, Deadline(101), Up(110)]),
            key("spurious", 1000, &[Up(0), Deadline(101)]),
            key("retry", 1000, &[Down(0), Up(120), Down(200), Up(220)]),
            machine(
                "hold_late_short",
                ActionKey::GuideHint,
                1000,
                &[Down(0), Deadline(100), Up(99)],
            ),
            machine(
                "hold_threshold",
                ActionKey::ZoneLayout,
                1000,
                &[Down(0), Up(100), Up(101)],
            ),
            machine(
                "hold_open_cancel",
                ActionKey::GuideHint,
                u32::MAX - 50,
                &[Down(0), Down(70), Deadline(100), Reset, Reset, Up(120)],
            ),
            machine(
                "hold_early_cancel",
                ActionKey::ZoneLayout,
                1000,
                &[Down(0), Deadline(99), Reset, Deadline(101), Up(150)],
            ),
            machine(
                "hold_reopen",
                ActionKey::ZoneLayout,
                1000,
                &[Down(0), Deadline(100), Up(101), Down(230), Up(250)],
            ),
            pictures(
                "pictures_tied",
                &[
                    (Start(2, 0), "drain"),
                    (Start(1, 0), "drain"),
                    (Tick(100), "keep"),
                    (Cancel(1), "keep"),
                    (Cancel(2), "keep"),
                    (Start(2, 200), "drain"),
                    (End(2, 230), "keep"),
                ],
            ),
            pictures(
                "pictures_reverse_close",
                &[
                    (Start(1, 0), "drain"),
                    (Start(2, 20), "drain"),
                    (Tick(100), "keep"),
                    (Tick(120), "drain"),
                    (End(2, 124), "busy"),
                    (End(1, 130), "keep"),
                    (Start(1, 150), "drain"),
                    (Cancel(1), "keep"),
                ],
            ),
            pictures(
                "pictures_timer_full",
                &[
                    (Start(1, 0), "drain"),
                    (Tick(100), "busy"),
                    (Cancel(1), "keep"),
                    (Start(1, 200), "drain"),
                    (Tick(300), "keep"),
                    (End(1, 301), "drain"),
                ],
            ),
            pictures(
                "pictures_long_on_up",
                &[
                    (Start(2, 0), "drain"),
                    (End(2, 100), "busy"),
                    (Start(2, 120), "drain"),
                    (End(2, 220), "keep"),
                    (Start(1, 260), "drain"),
                    (End(1, 301), "keep"),
                ],
            ),
            pictures(
                "pictures_late_tap",
                &[
                    (Start(1, 0), "drain"),
                    (Start(2, 50), "drain"),
                    (Tick(100), "keep"),
                    (End(1, 99), "keep"),
                    (Tick(150), "keep"),
                    (End(2, 149), "keep"),
                    (Start(1, 170), "drain"),
                    (Tick(269), "keep"),
                    (Cancel(1), "keep"),
                ],
            ),
            pictures(
                "pictures_cancel_waiting",
                &[
                    (Start(2, 0), "drain"),
                    (Start(1, 1), "drain"),
                    (Cancel(2), "keep"),
                    (Tick(100), "keep"),
                    (Tick(101), "keep"),
                    (Cancel(1), "drain"),
                    (Start(2, 140), "drain"),
                    (Tick(240), "keep"),
                    (End(2, 252), "drain"),
                ],
            ),
            wheel("fixed", "fixed", "none", "bare"),
            wheel("scroll", "scroll", "none", "links"),
            wheel("border", "scroll", "none", "bare"),
            wheel("note", "off", "note", "front"),
            wheel("search", "fixed", "takes", "front"),
            wheel("popup", "fixed", "popup", "front"),
            wheel("cover", "fixed", "cover", "front"),
            wheel("anoints", "fixed", "anoints", "front"),
            wheel("stack", "fixed", "stack", "front"),
        ],
    );
}
