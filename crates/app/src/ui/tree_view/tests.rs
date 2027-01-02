use std::{collections::BTreeMap, sync::Arc};

use exile_core::{
    datapack::tree_index::Orbits,
    game::Game,
    geometry::{PhysicalPoint, PhysicalRect},
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    pob::TreeSpec,
    state::{TREE_OPACITY_MAX, TREE_OPACITY_MIN, TREE_SCALE_MAX, TREE_SCALE_MIN},
    tree::{data::TreeData, layout::position, sets::TreeDiff},
};
use gpui::{AppContext, TestAppContext, VisualTestContext, px, size};

use super::{
    TreeInput, TreeLayout, TreeOverlay, TreeScreen, TreeTarget,
    diagram::Diagram,
    selected_tree, step_tree_opacity, step_tree_scale,
    view::{TreeHeaderView, TreeView, header_warnings},
    window::{Drag, TreeWindow, overview_rect, rect_centering_start, restored_rect},
};
use crate::overlay::{
    tree_anchor_screen, tree_header_height, tree_header_rect, tree_physical_scale,
    tree_rect_for_size, tree_window_size,
};
use crate::{
    session::Session,
    ui::{SessionModel, theme},
};

fn spec(nodes: &[u32]) -> TreeSpec {
    TreeSpec {
        title: Default::default(),
        tree_version: "3_29".into(),
        nodes: nodes.iter().copied().collect(),
        mastery_effects: Default::default(),
        class_id: 0,
        ascendancy_id: 0,
        start_level: None,
    }
}

pub(super) fn session_for(case: &str) -> Session {
    use exile_core::{
        datapack::{DataPack, TreeChangeEntry, TreeChanges, TreeIndex, TreeIndexEntry},
        guide::{guide_files_in, read_guide_files},
        pob::xml,
    };
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let mut pack = DataPack::load(&fixtures.join("datapack-mini"), Game::Poe1).unwrap();
    pack.dir = fixtures.clone();
    pack.tree_index = Some(TreeIndex {
        versions: [(
            "3_29".into(),
            TreeIndexEntry {
                tag: "3.29.1".into(),
                file: if case == "load" {
                    "absent.json"
                } else {
                    "data-3.29.1.json"
                }
                .into(),
            },
        )]
        .into(),
    });
    pack.orbits = (case != "orbits").then(|| Orbits {
        o16: vec![0.; 16],
        o40: vec![0.; 40],
    });
    if case == "header-warnings" {
        pack.tree_changes = Some(TreeChanges {
            target: "3_29".into(),
            versions: [(
                "3_28".into(),
                TreeChangeEntry {
                    tag: "3.28.0".into(),
                    changed: [1].into(),
                },
            )]
            .into(),
        });
    }
    let guide = read_guide_files(&guide_files_in(&fixtures.join("guide/valid"))).unwrap();
    let mut bank = crate::slots::SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    if case != "pob" {
        let mut pob = xml::parse_xml(
            include_bytes!("../../../../core/tests/fixtures/pob/fixed_build.xml"),
            &pack,
        )
        .unwrap();
        let slot = bank.slot_mut(1).unwrap();
        if case != "level-up" {
            let mut foreign = spec(&[1, 2]);
            foreign.tree_version = "3_29_ruthless".into();
            pob.specs = vec![foreign, spec(&[])];
            slot.state.tree_stage = 1;
        }
        if case == "version" {
            pob.specs[1].tree_version = "3_28".into();
        }
        slot.state.tree_selection = match case {
            "level-up" => vec![true; pob.specs.len()],
            "selection" => vec![true],
            "empty" => vec![false, false],
            "mixed" => vec![true, true],
            "header" | "header-warnings" => {
                let mut stage = spec(&[1]);
                stage.title = "Stage".into();
                if case == "header-warnings" {
                    stage.title = "아주 긴 합성 트리 단계 이름 ".repeat(8).into();
                    stage.tree_version = "3_28".into();
                    stage.nodes.insert(99);
                }
                pob.specs.extend([stage.clone(), stage.clone(), stage]);
                vec![false, false, true, true, true]
            }
            _ => vec![false, true],
        };
        slot.pob = Some(pob);
    }
    Session::new(Arc::new(pack), guide, bank, &Default::default()).unwrap()
}

fn header_tree(session: &Session, stage: Option<u32>, opacity: u8) -> TreeView {
    let (pair, tref) = selected_tree(session, stage).unwrap();
    let data = TreeData::from_json(
        br#"{"nodes":{"1":{"group":1}},"groups":{"1":{"x":0,"y":0}},"constants":{"orbitRadii":[],"skillsPerOrbit":[]}}"#,
    )
    .unwrap();
    TreeView::new(session, pair, &tref, Arc::new(data), opacity, 100, 2160).unwrap()
}

fn open_header(
    app: &mut TestAppContext,
    session: &Session,
    stage: Option<u32>,
) -> VisualTestContext {
    app.update(|cx| {
        cx.set_global(crate::ui::theme::Theme::new(
            crate::ui::theme::FONT_FAMILY.into(),
            &Default::default(),
        ));
    });
    let tree = app.new(|_| header_tree(session, stage, 100));
    app.add_window_view(|_, _| TreeHeaderView { tree }).1
}

#[test]
fn tree_header_uses_tree_opacity_for_the_background_and_keeps_labels_opaque() {
    use gpui::{ParentElement, Styled, div};

    let session = session_for("header-warnings");
    let mut app = TestAppContext::single();
    theme::install_test_theme(&app, theme::FONT_FAMILY, 14);
    app.update(|cx| cx.global_mut::<theme::Theme>().overlay_opacity = 65);
    let mut cx = app.add_empty_window();
    let viewport = size(px(2400.), px(32.));
    cx.simulate_resize(viewport);
    for opacity in [20, 59, 60, 87, 88, 100] {
        let expected = cx.update(|_, cx| cx.global::<theme::Theme>().for_game(opacity));
        cx.draw(Default::default(), viewport, |_, cx| {
            let tree = cx.new(|_| header_tree(&session, Some(3), opacity));
            // 색을 지정하지 않은 밑줄은 실제 글자색을 물려받는다.
            div()
                .size_full()
                .underline()
                .child(cx.new(|_| TreeHeaderView { tree }))
        });
        let (scale, quads, lines) = cx.update(|window, _| {
            (
                window.scale_factor(),
                window.painted_quads(),
                window.painted_underlines(),
            )
        });
        let header = gpui::Bounds::new(Default::default(), viewport).scale(scale);
        let background = quads.iter().find(|quad| quad.bounds == header).unwrap();
        assert_eq!(
            background.background,
            gpui::Background::from(expected.background()),
            "{opacity}%"
        );
        for (id, color) in [
            ("tree-header-title", expected.colors.text),
            ("tree-header-counter", expected.colors.muted_text),
            ("tree-header-missing", expected.colors.warning_text),
        ] {
            let bounds = cx.debug_bounds(id).unwrap().scale(scale);
            let label = lines
                .iter()
                .find(|line| bounds.contains(&line.bounds.center()))
                .expect(id);
            assert_eq!(label.color, gpui::Hsla::from(color), "{id} {opacity}%");
        }
    }
}

#[test]
fn tree_header_shows_only_available_stage_keys() {
    let single = session_for("asc");
    let multiple = session_for("header");
    for (session, stage, previous, next) in [
        (&single, None, false, false),
        (&multiple, Some(2), false, true),
        (&multiple, Some(3), true, true),
        (&multiple, Some(4), true, false),
    ] {
        let mut app = TestAppContext::single();
        let mut cx = open_header(&mut app, session, stage);
        let viewport = cx.update(|window, cx| {
            let scale = window.scale_factor();
            let tree = header_tree(session, stage, 100);
            let width = TreeHeaderView::content_width(&tree, window, cx, scale);
            size(
                px(width as f32 / scale),
                px(tree_header_height(14) as f32 / scale),
            )
        });
        cx.simulate_resize(viewport);
        cx.run_until_parked_with_frame();
        let counter = cx.debug_bounds("tree-header-counter").unwrap();
        let q = cx.debug_bounds("tree-header-prev");
        let e = cx.debug_bounds("tree-header-next");
        assert_eq!(q.is_some(), previous, "{stage:?}");
        assert_eq!(e.is_some(), next, "{stage:?}");
        for (selector, cue) in [("keycap:Q:Q", q), ("keycap:E:E", e)] {
            let cap = cx.debug_bounds(selector);
            assert_eq!(cap.is_some(), cue.is_some(), "{selector} {stage:?}");
            if let (Some(cap), Some(cue)) = (cap, cue) {
                assert!(cap.left() >= cue.left() && cap.right() <= cue.right());
                assert!(cap.top() >= px(0.) && cap.bottom() <= viewport.height);
                assert!(cue.left() >= px(0.) && cue.right() <= viewport.width);
            }
        }
        if let Some(q) = q {
            assert!(q.right() <= counter.left());
        }
        if let Some(e) = e {
            assert!(e.left() >= counter.right());
        }
    }
}

#[test]
fn narrow_tree_header_keeps_the_counter_and_warning_counts() {
    let session = session_for("header-warnings");
    let mut app = TestAppContext::single();
    let mut cx = open_header(&mut app, &session, Some(3));
    let scale = cx.update(|window, _| window.scale_factor());
    cx.simulate_resize(size(px(2400. / scale), px(32. / scale)));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("tree-header-prev").is_some());
    assert!(cx.debug_bounds("tree-header-next").is_some());

    let required = [
        "tree-header-counter",
        "tree-header-missing",
        "tree-header-changed",
    ];
    let full_sizes = required.map(|id| cx.debug_bounds(id).unwrap().size);
    let full_title = cx.debug_bounds("tree-header-title").unwrap().size.width;
    for (width, show_title) in [(340., true), (120., false)] {
        let viewport = size(px(width / scale), px(32. / scale));
        cx.simulate_resize(viewport);
        cx.run_until_parked_with_frame();
        assert!(cx.debug_bounds("tree-header-prev").is_none());
        assert!(cx.debug_bounds("tree-header-next").is_none());
        assert!(cx.debug_bounds("keycap:Q:Q").is_none());
        assert!(cx.debug_bounds("keycap:E:E").is_none());
        let title = cx.debug_bounds("tree-header-title");
        assert_eq!(title.is_some(), show_title);
        if let Some(title) = title {
            assert!(title.size.width > px(0.) && title.size.width < full_title);
        }
        let mut right = px(0.);
        for (selector, full_size) in required.into_iter().zip(full_sizes) {
            let bounds = cx.debug_bounds(selector).unwrap();
            assert_eq!(bounds.size, full_size, "{selector}");
            assert!(bounds.left() >= right && bounds.right() <= viewport.width);
            assert!(bounds.top() >= px(0.) && bounds.bottom() <= viewport.height);
            right = bounds.right();
        }
    }
}

#[test]
fn foreign_ascendancy_candidate_does_not_activate_hold() {
    let session = session_for("asc");
    let (pair, tref) = selected_tree(&session, None).unwrap();
    let data = TreeData::from_json(br#"{"nodes":{"1":{"group":1,"ascendancyName":"A"},"2":{"group":1,"ascendancyName":"A"}},"groups":{"1":{"x":0,"y":0}},"constants":{"orbitRadii":[],"skillsPerOrbit":[]}}"#).unwrap();
    let mut view = TreeView::new(&session, pair, &tref, Arc::new(data), 100, 100, 2160).unwrap();
    assert!(!view.hold(TreeScreen::Ascendancy(1), ActionPhase::Press));
    assert!(view.held.is_empty());
}

#[derive(Default)]
struct Input(std::cell::Cell<u64>);

impl Input {
    fn target(&self) -> TreeTarget<'_> {
        TreeTarget {
            hook: self,
            generation: 1,
            pid: 123,
            saved: None,
            opacity: 100,
            tree_scale: 100,
            font_size: 14,
            scale: 1.,
            client: PhysicalRect {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
        }
    }
}

#[test]
fn tree_restores_a_connected_secondary_monitor_position() {
    let client = Input::default().target().client;
    let secondary = PhysicalRect { x: -800, ..client };
    let saved = PhysicalRect {
        x: -700,
        y: 50,
        width: 400,
        height: 300,
    };
    assert_eq!(
        restored_rect(client, Some(saved), (400, 300), |_| Some(secondary)),
        saved
    );
}

#[test]
fn tree_recenters_when_the_secondary_monitor_disappears() {
    let client = Input::default().target().client;
    for x in [-700, 799] {
        let saved = PhysicalRect {
            x,
            y: 50,
            width: 400,
            height: 300,
        };
        assert_eq!(
            restored_rect(client, Some(saved), (400, 300), |_| Some(client)),
            PhysicalRect {
                x: 200,
                y: 150,
                ..saved
            }
        );
    }
}

#[cfg(windows)]
#[test]
fn tree_checks_the_current_size_against_the_windows_work_area() {
    let input = Input::default();
    let mut target = input.target();
    let (area, _) = exile_platform::window::settings_work_area(None).unwrap();
    target.client = area;
    let saved = PhysicalRect {
        x: area.x,
        y: area.y,
        width: 100,
        height: 100,
    };
    target.saved = Some(saved);
    assert_eq!(target.restored_rect((100, 100)), saved);
    target.saved = Some(PhysicalRect {
        x: -1_000_000,
        width: 1_000_200,
        ..saved
    });
    assert_eq!(
        target.restored_rect((100, 100)),
        tree_rect_for_size(area, None, (100, 100))
    );
}

impl TreeInput for Input {
    fn ticket(&self) -> u64 {
        self.0.get()
    }
    fn enter(&self, _: u64) -> bool {
        panic!("거부된 요청이 모드에 진입했습니다")
    }
}

#[gpui::test]
async fn rejected_open_and_stale_completion_never_publish_window_or_mode(app: &mut TestAppContext) {
    for (case, message) in [
        ("pob", "PoB가 없습니다"),
        ("selection", "트리 선택이 PoB와 맞지 않습니다"),
        ("empty", "선택한 트리가 없습니다"),
        ("version", "트리 버전"),
        ("orbits", "각도 자료"),
        ("load", "트리"),
        ("mixed", "이전 트리 스펙의 버전이 현재와 다릅니다"),
        ("level-up", "트리 버전"),
        ("closed", ""),
    ] {
        let model = app.new(|_| SessionModel {
            session: {
                let mut session = session_for(case);
                if case == "level-up" {
                    // 자동 전환할 다음 단계는 이 팩에서 지원하지 않는다.
                    session.bank.current_mut().pob.as_mut().unwrap().specs[3].tree_version =
                        "3_28".into();
                }
                session
            },
            debug: Default::default(),
            force_redraw: false,
        });
        let input = Input::default();
        let target = input.target();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut overlay = TreeOverlay::new(move |result| tx.send(result).unwrap());
        let mut cx = app.to_async();
        let mut notices: Vec<_> = overlay
            .open(&mut cx, &model, &target, 0)
            .await
            .err()
            .into_iter()
            .collect();
        if case == "load" {
            app.run_until_parked();
            let stale = rx.try_recv().unwrap();
            overlay.close(&mut cx, None);
            let other = app.new(|_| SessionModel {
                session: session_for("closed"),
                debug: Default::default(),
                force_redraw: false,
            });
            assert_eq!(
                overlay.open(&mut cx, &other, &target, 0).await.unwrap(),
                None
            );
            app.run_until_parked();
            let middle = rx.try_recv().unwrap();
            assert_eq!(
                overlay.open(&mut cx, &model, &target, 0).await.unwrap(),
                None
            );
            for old in [stale, middle] {
                assert!(
                    overlay
                        .loaded(&mut cx, &model, old, &target)
                        .await
                        .unwrap()
                        .is_none()
                );
                assert!(overlay.active() && app.windows().is_empty());
            }
        }
        if case == "level-up" {
            theme::install_test_theme(app, theme::FONT_FAMILY, 14);
            assert!(overlay.active());
            model.update(&mut cx, |model, _| {
                let session = &mut model.session;
                session.apply_log(
                    &LogEvent::LevelUp {
                        character: "FixtureCharacter".into(),
                        level: 34,
                    },
                    0,
                );
                assert_eq!(session.active_state().tree_stage, 3);
            });
        }
        if case == "closed" {
            assert!(overlay.active());
            input.0.set(256);
        }
        app.run_until_parked();
        for loaded in rx.try_iter() {
            notices.extend(overlay.loaded(&mut cx, &model, loaded, &target).await.err());
        }
        assert!(!overlay.active() && app.windows().is_empty(), "{case}");
        if case == "closed" {
            assert!(notices.is_empty());
        } else {
            assert_eq!(notices.len(), 1, "{case}");
            assert!(
                notices[0].text.contains(message),
                "{case}: {:?}",
                notices[0]
            );
        }
    }
}

fn level_up(level: u32) -> LogEvent {
    LogEvent::LevelUp {
        character: "FixtureCharacter".into(),
        level,
    }
}

#[gpui::test]
async fn open_tree_follows_level_up_before_the_next_key(app: &mut TestAppContext) {
    theme::install_test_theme(app, theme::FONT_FAMILY, 14);
    let input = Input::default();
    let target = input.target();
    let mut session = session_for("level-up");
    for index in 3..session.active_state().tree_selection.len() {
        session.set_tree_selected(index, false).unwrap();
    }
    session.apply_log(&level_up(11), 0);
    let (pair, tref) = selected_tree(&session, None).unwrap();
    let data = Arc::new(TreeData::load(&tref.path).unwrap());
    let orbits = session.pack().orbits.as_ref().unwrap();
    let start = position(&data.nodes[&54447], &data, orbits).unwrap().point;
    let mastery = position(&data.nodes[&40271], &data, orbits).unwrap().point;
    let height = target.client.height;
    let view = TreeView::new(&session, pair, &tref, data.clone(), 100, 100, height).unwrap();
    let window = TreeWindow::test_open(app, view, &target);
    let handle = window.window.handle();
    let scale = window.layout().scale;
    let before = tree_anchor_screen(window.rect, window.bounds.unwrap(), scale, start);
    let mut overlay = TreeOverlay::new(|_| panic!());
    overlay.trees.insert(tref.path, data);
    overlay.window = Some(window);
    let model = app.new(|_| SessionModel {
        session,
        debug: Default::default(),
        force_redraw: false,
    });
    let mut cx = app.to_async();
    let stage = || {
        handle
            .read_with(app, |view, _| {
                (view.stage.counter.clone(), view.stage.main.clone())
            })
            .unwrap()
    };
    let (counter, first) = stage();
    assert_eq!(counter.as_str(), "1/3");
    assert!(!first.nodes.iter().any(|node| node.x == mastery.0));

    model.update(&mut cx, |m, _| m.session.apply_log(&level_up(12), 0));
    let moved = overlay
        .on_level_up(&mut cx, &model, (1, 0), &target)
        .await
        .unwrap()
        .unwrap();
    let (counter, second) = stage();
    assert_eq!(counter.as_str(), "2/3");
    assert!(second.nodes.iter().any(|node| node.x == mastery.0));
    assert_eq!(
        tree_anchor_screen(moved, second.bounds.unwrap(), scale, start),
        before
    );

    let press = |key| Action {
        key,
        phase: ActionPhase::Press,
    };
    overlay
        .action(&mut cx, &model, press(ActionKey::TreeNext), &target)
        .await
        .unwrap();
    assert_eq!(stage().0.as_str(), "3/3");
    model.update(&mut cx, |m, _| m.session.apply_log(&level_up(12), 0));
    let unchanged = overlay
        .on_level_up(&mut cx, &model, (1, 2), &target)
        .await
        .unwrap();
    assert_eq!(unchanged, None);
    assert_eq!(stage().0.as_str(), "3/3");
    overlay
        .action(&mut cx, &model, press(ActionKey::TreePrev), &target)
        .await
        .unwrap();
    assert_eq!(stage().0.as_str(), "2/3");
}

#[gpui::test]
async fn level_up_retargets_a_pending_open(app: &mut TestAppContext) {
    let model = app.new(|_| SessionModel {
        session: session_for("level-up"),
        debug: Default::default(),
        force_redraw: false,
    });
    let mut cx = app.to_async();
    let input = Input::default();
    let target = input.target();
    let mut overlay = TreeOverlay::new(|_| {});
    overlay.open(&mut cx, &model, &target, 0).await.unwrap();
    let load = overlay.pending.as_ref().unwrap();
    assert_eq!(load.request.pair.cur, 0);
    let identity = Arc::clone(&load.identity);
    model.update(&mut cx, |m, _| m.session.apply_log(&level_up(12), 0));
    overlay
        .on_level_up(&mut cx, &model, (1, 0), &target)
        .await
        .unwrap();
    let load = overlay.pending.as_ref().unwrap();
    assert!(Arc::ptr_eq(&identity, &load.identity));
    assert_eq!(load.request.stage, None);
    assert_eq!(load.request.pair.cur, 1);
}

#[test]
fn queued_drag_uses_button_points_not_later_cursor() {
    let rect = PhysicalRect {
        x: 100,
        y: 100,
        width: 320,
        height: 320,
    };
    let mut drag = None;
    for (down, x, y) in [(true, 10, 50), (false, 40, 110)] {
        let result = Drag::right_button(&mut drag, rect, down, PhysicalPoint { x, y });
        if down {
            assert!(result.is_none());
        } else {
            assert_eq!(
                result,
                Some(PhysicalRect {
                    x: 130,
                    y: 160,
                    width: 320,
                    height: 320,
                })
            );
        }
    }
}

#[test]
fn middle_click_puts_the_class_start_under_the_cursor_at_the_current_scale() {
    use exile_core::tree::layout::Bounds;
    let bounds = Bounds {
        min_x: -4000.,
        min_y: -1000.,
        max_x: 2000.,
        max_y: 3000.,
    };
    let anchor = (-1500., 500.);
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let cursor = PhysicalPoint { x: 1234, y: 567 };
    for phys in [0.0216, 0.03] {
        let rect = rect_centering_start(client, Some(bounds), Some(anchor), phys, cursor).unwrap();
        assert_eq!(
            (rect.width, rect.height),
            tree_window_size(Some(bounds), phys)
        );
        let (x, y) = tree_anchor_screen(rect, bounds, phys, anchor);
        assert!(
            (x - 1234.).abs() <= 1. && (y - 567.).abs() <= 1.,
            "{x}, {y}"
        );
    }

    let beside = PhysicalPoint {
        x: 1920 + 300,
        y: 567,
    };
    assert_eq!(
        rect_centering_start(client, Some(bounds), Some(anchor), 0.02, beside),
        None
    );

    let rect = rect_centering_start(client, None, None, 0.02, cursor);
    assert_eq!(
        rect,
        Some(PhysicalRect {
            x: 1234 - 512,
            y: 567 - 384,
            width: 1024,
            height: 768,
        })
    );
}

#[test]
fn mixed_scheduled_versions_keep_the_compatible_previous_tree() {
    let mut session = session_for("level-up");
    session.bank.current_mut().pob.as_mut().unwrap().specs[1].tree_version = "3_28".into();
    session.apply_log(&level_up(12), 0);
    session.apply_log(&level_up(34), 0);
    let (pair, _) = selected_tree(&session, None).unwrap();
    assert_eq!((pair.cur, pair.prev), (3, Some(2)));
}

#[test]
fn automatic_tree_compares_with_the_last_scheduled_stage() {
    let mut session = session_for("level-up");
    for level in [12, 34] {
        session.apply_log(
            &LogEvent::LevelUp {
                character: "FixtureCharacter".into(),
                level,
            },
            0,
        );
    }
    let (pair, tref) = selected_tree(&session, None).unwrap();
    assert_eq!((pair.cur, pair.prev), (3, Some(1)));
    let specs = &session.active_pob().unwrap().specs;
    let data = TreeData::load(&tref.path).unwrap();
    let changes =
        exile_core::tree::sets::diff(pair.prev.map(|i| &specs[i]), &specs[pair.cur], &data);
    assert!(changes.add.contains(&44184));
    assert!(!changes.remove.contains(&36412));
    assert_eq!(selected_tree(&session, Some(3)).unwrap().0.prev, Some(2));
}

#[test]
fn reopening_after_level_up_keeps_the_class_start_at_the_middle_click() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let scale = tree_physical_scale(client.height, 100);
    let mut session = session_for("level-up");
    let (pair, tref) = selected_tree(&session, None).unwrap();
    assert_eq!(pair.cur, 0);
    let data = Arc::new(TreeData::load(&tref.path).unwrap());
    let orbits = session.pack().orbits.as_ref().unwrap();
    let class_start = position(&data.nodes[&54447], &data, orbits).unwrap().point;
    let first =
        TreeView::new(&session, pair, &tref, data.clone(), 100, 100, client.height).unwrap();
    let old = TreeLayout::new(&first.stage.main, scale);
    let cursor = PhysicalPoint { x: 1234, y: 567 };
    let saved = rect_centering_start(client, old.bounds, old.anchor, scale, cursor).unwrap();
    let start = tree_anchor_screen(saved, old.bounds.unwrap(), scale, class_start);

    session.apply_log(&level_up(12), 0);
    let (pair, tref) = selected_tree(&session, None).unwrap();
    assert_eq!(pair.cur, 1);
    let second = TreeView::new(&session, pair, &tref, data, 100, 100, client.height).unwrap();
    for percent in [100, 150] {
        let scale = tree_physical_scale(client.height, percent);
        let next = TreeLayout::new(&second.stage.main, scale);
        let adjusted = next.reopen_adjustment(Some(old), Some(saved));
        let synced = tree_rect_for_size(client, adjusted.or(Some(saved)), next.size());
        let (x, y) = tree_anchor_screen(synced, next.bounds.unwrap(), scale, class_start);
        assert!(
            (x - start.0).abs() <= 1. && (y - start.1).abs() <= 1.,
            "{x}, {y}"
        );
        assert_eq!(adjusted, next.aligned_rect(old, saved));
        assert_eq!(next.reopen_adjustment(Some(next), Some(synced)), None);
    }

    let next = TreeLayout::new(&second.stage.main, scale);
    assert_eq!(next.reopen_adjustment(None, Some(saved)), None);
    assert_eq!(next.reopen_adjustment(Some(old), None), None);
    let mut other = old;
    other.anchor = Some((0., 0.));
    assert_eq!(next.reopen_adjustment(Some(other), Some(saved)), None);
}

#[test]
fn overview_is_one_fixed_panel_below_the_header() {
    let client = PhysicalRect {
        x: 100,
        y: 50,
        width: 1920,
        height: 1080,
    };
    let header = tree_header_height(14);
    assert_eq!(header, 26);
    assert_eq!(
        overview_rect(client, header),
        PhysicalRect {
            x: 100,
            y: 50 + 26 + 52,
            width: 960,
            height: 949,
        }
    );
}

#[test]
fn overview_never_overlaps_the_tree_header() {
    let client = PhysicalRect {
        x: 0,
        y: 0,
        width: 1366,
        height: 680,
    };
    for font_size in [14, 28] {
        let header = tree_header_rect(client, client.width, font_size);
        let rect = overview_rect(client, tree_header_height(font_size));
        assert!(
            rect.y >= header.y + header.height as i32,
            "font {font_size}: {rect:?} vs {header:?}"
        );
        assert!(rect.y + rect.height as i32 <= client.y + client.height as i32);
        assert_eq!((rect.x, rect.width), (0, 683));
    }
}

#[test]
fn overview_survives_an_empty_client() {
    let client = PhysicalRect {
        x: 10,
        y: 20,
        width: 0,
        height: 0,
    };
    let rect = overview_rect(client, tree_header_height(14));
    assert_eq!((rect.x, rect.y, rect.width, rect.height), (10, 20, 1, 1));
}

#[test]
fn held_overview_shows_and_releasing_it_returns_to_the_stage() {
    let session = session_for("asc");
    let (pair, tref) = selected_tree(&session, None).unwrap();
    let data = TreeData::from_json(br#"{"nodes":{"1":{"group":1}},"groups":{"1":{"x":0,"y":0}},"constants":{"orbitRadii":[],"skillsPerOrbit":[]}}"#).unwrap();
    let mut view = TreeView::new(&session, pair, &tref, Arc::new(data), 100, 100, 2160).unwrap();
    assert!(view.hold(TreeScreen::Overview, ActionPhase::Press));
    assert_eq!(view.screen(), TreeScreen::Overview);
    assert!(view.hold(TreeScreen::Overview, ActionPhase::Release));
    assert_eq!(view.screen(), TreeScreen::Main);
}

#[test]
fn only_drawable_changed_nodes_get_rings_and_count_toward_the_warning() {
    let data = TreeData::from_json(
        br#"{
            "nodes":{
                "1":{"group":1},"2":{"group":2},"3":{},
                "4":{"group":1,"expansionJewel":{"parent":1}},"6":{"group":1}
            },
            "groups":{"1":{"x":0,"y":0},"2":{"x":100,"y":0}},
            "constants":{"orbitRadii":[],"skillsPerOrbit":[]}
        }"#,
    )
    .unwrap();
    let sets = TreeDiff {
        keep: [1, 2, 3, 4, 5].into(),
        ..Default::default()
    };
    let orbits = Orbits {
        o16: vec![],
        o40: vec![],
    };
    let diagram = Diagram::new(&sets, &data, &orbits, Some(&[1, 3, 4, 5, 6].into()));
    let marked: Vec<_> = diagram
        .nodes
        .iter()
        .filter_map(|node| node.changed.then_some(node.x))
        .collect();
    assert_eq!(marked, [0.]);
    assert_eq!(
        header_warnings(sets.missing, diagram.changed_count, true),
        [None, Some("변경 1".into()), Some("새 PoB 필요".into())]
    );

    let diagram = Diagram::new(&sets, &data, &orbits, Some(&[3, 4, 5, 6].into()));
    assert_eq!(
        header_warnings(sets.missing, diagram.changed_count, true),
        [None, None, None]
    );
}

#[test]
fn missing_nodes_need_a_new_pob_only_when_showing_a_replacement_tree() {
    assert_eq!(
        header_warnings(2, 0, true),
        [Some("누락 2".into()), None, Some("새 PoB 필요".into())]
    );
    assert_eq!(
        header_warnings(2, 0, false),
        [Some("누락 2".into()), None, None]
    );
}

#[test]
fn opacity_and_scale_step_and_clamp_within_bounds() {
    assert_eq!(step_tree_opacity(100, true), 100);
    assert_eq!(step_tree_opacity(100, false), 95);
    assert_eq!(step_tree_opacity(95, true), 100);
    assert_eq!(step_tree_opacity(22, false), TREE_OPACITY_MIN);
    assert_eq!(step_tree_opacity(TREE_OPACITY_MIN, false), TREE_OPACITY_MIN);
    assert_eq!(step_tree_opacity(98, true), TREE_OPACITY_MAX);

    assert_eq!(step_tree_scale(100, true), 102);
    assert_eq!(step_tree_scale(100, false), 98);
    assert_eq!(step_tree_scale(TREE_SCALE_MIN, false), TREE_SCALE_MIN);
    assert_eq!(step_tree_scale(TREE_SCALE_MAX, true), TREE_SCALE_MAX);
}

#[test]
fn tree_header_warnings_use_warning_text_color() {
    let session = session_for("header-warnings");
    let view = header_tree(&session, Some(3), 100);
    let colors = crate::ui::theme::Palette::of(Default::default());
    let warnings: Vec<_> = TreeHeaderView::label_colors(&view, &colors)
        .into_iter()
        .filter(|(id, _)| {
            matches!(
                *id,
                "tree-header-missing" | "tree-header-changed" | "tree-header-legacy"
            )
        })
        .collect();
    assert!(!warnings.is_empty());
    for (id, color) in warnings {
        assert_eq!(color, Some(colors.warning_text), "{id}");
    }
}
