use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::atomic::Ordering, time::Duration};

use exile_app::{
    overlay::settings_rect,
    ui::{
        settings_window::{
            ApplyResult, LocalKey, SaveState, SettingsEvent, SettingsSection, SettingsStore,
            SettingsWindow, closes_settings,
        },
        text_input::TextInput,
        theme::Theme,
        widgets,
    },
};
use exile_core::{
    game::Game,
    geometry::PhysicalRect,
    settings::{
        AppSettings, DEFAULT_SETTINGS_TOML, DisplaySettings, GuideSettings, Hotkey, Hotkeys,
        LiveGuideSettings, LiveSettings, SettingKey, Settings,
    },
};
use gpui::{
    AppContext as _, Capslock, Entity, EntityInputHandler as _, Focusable as _, Keystroke,
    Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput,
    TestAppContext, VisualTestContext,
};

use tempfile::TempDir;

fn live(font_family: &str, font_size: u8) -> LiveSettings {
    LiveSettings {
        ui: DisplaySettings {
            font_family: font_family.into(),
            font_size,
            ..Default::default()
        },
        ..Default::default()
    }
}

const FONTS: [&str; 5] = ["Gulim", "Batang", "굴림체", "Gulim", "굴림"];

struct Opened {
    character: Entity<exile_app::ui::character_settings::CharacterSettings>,
    view: Entity<SettingsWindow>,
    session: Entity<exile_app::ui::SessionModel>,
    input: Entity<TextInput>,
    settings: Entity<SettingsStore>,
    events: Rc<RefCell<Vec<SettingsEvent>>>,
    outcomes: Rc<RefCell<Vec<ApplyResult>>>,
    cx: &'static mut VisualTestContext,
}

fn open_with(live: LiveSettings, path: PathBuf, hotkey: Option<Hotkey>) -> Opened {
    let mut opened = open_on_guide(live, path, hotkey);
    opened.click("settings-section-일반");
    opened
}

fn open_on_guide(live: LiveSettings, path: PathBuf, hotkey: Option<Hotkey>) -> Opened {
    let search_strings_file = path.with_file_name("search_strings.toml");
    open_configured(
        SettingsStore::new(
            Settings {
                ui: live.ui,
                app: live.app,
                guide: GuideSettings {
                    guide_fade_seconds: live.guide.guide_fade_seconds,
                    campaign_timer: live.guide.campaign_timer,
                    guide_xp_penalty: live.guide.guide_xp_penalty,
                    zone_layouts: live.guide.zone_layouts,
                    lab_layout: live.guide.lab_layout,
                    ..Default::default()
                },
                hotkeys: exile_core::settings::Hotkeys {
                    toggle_settings: hotkey,
                    ..Default::default()
                },
                ..Default::default()
            },
            path,
            search_strings_file,
            |_| Ok(()),
        ),
        SettingsSection::Guide,
    )
}

fn open_configured(settings: SettingsStore, section: SettingsSection) -> Opened {
    open_configured_for_game(settings, section, Game::Poe1)
}

fn open_configured_for_game(
    settings: SettingsStore,
    section: SettingsSection,
    game: Game,
) -> Opened {
    let fonts = FONTS.iter().map(|name| (*name).to_owned()).collect();
    open_configured_with_fonts(settings, section, fonts, game, None)
}

fn open_configured_with_fonts(
    settings: SettingsStore,
    section: SettingsSection,
    fonts: Vec<String>,
    game: Game,
    vendor_pack_dir: Option<PathBuf>,
) -> Opened {
    open_with_slots(settings, section, fonts, game, vendor_pack_dir, true)
}

fn open_with_slots(
    settings: SettingsStore,
    section: SettingsSection,
    fonts: Vec<String>,
    game: Game,
    vendor_pack_dir: Option<PathBuf>,
    writable: bool,
) -> Opened {
    let mut app = TestAppContext::single();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    app.update(|cx| {
        cx.set_global(exile_app::ui::icon_set::IconSet::load(
            &root.join("datapack-mini"),
        ));
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
            overlay_opacity: 100,
        })
    });
    let settings = app.new(|_| settings);
    let model = settings.clone();
    let mut pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    pack.meta.game = game;
    if let Some(dir) = vendor_pack_dir {
        pack.dir = dir;
    }
    let pack = std::sync::Arc::new(pack);
    let guide = exile_core::guide::read_guide_files(&exile_core::guide::guide_files_in(
        &root.join("guide/valid"),
    ))
    .unwrap();
    let mut value = exile_core::state::SlotState::default();
    if game == Game::Poe1 && !writable {
        let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
        let pob = exile_core::pob::parse(raw, &pack).unwrap();
        value.skill_set_selection = exile_core::state::initial_skill_selection(&pob);
        value.tree_selection = exile_core::state::initial_tree_selection(&pob);
        value.pob = Some(exile_core::state::PobRaw {
            raw: raw.into(),
            imported_at: "synthetic".into(),
        });
    }
    let slots = [(
        1,
        exile_core::state::Loaded {
            value,
            writable,
            notices: vec![],
        },
    )]
    .into();
    let bank = exile_app::slots::SlotBank::new(slots, 1, &pack, &guide).unwrap();
    let session = app.new(|_| exile_app::ui::SessionModel {
        session: exile_app::session::Session::new(pack, guide, bank, &Settings::default()).unwrap(),
        debug: Default::default(),
        force_redraw: false,
    });
    let window_session = session.clone();
    let character = Rc::new(RefCell::new(None));
    let sink = character.clone();
    let _observe = app.update(|cx| {
        cx.observe_new::<exile_app::ui::character_settings::CharacterSettings>(move |_, _, cx| {
            *sink.borrow_mut() = Some(cx.entity());
        })
    });
    let handle = app.add_window(move |window, cx| {
        SettingsWindow::new(model, window_session, fonts, section, window, cx)
    });
    let view = handle.root(&mut app).unwrap();
    let cx = VisualTestContext::from_window(*handle, &app).into_mut();
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let applied = Rc::clone(&outcomes);
    cx.update(|_, cx| {
        cx.subscribe(&settings, move |_, outcome: &ApplyResult, _| {
            applied.borrow_mut().push(outcome.clone())
        })
        .detach();
        cx.subscribe(&view, move |_, event: &SettingsEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach()
    });
    cx.run_until_parked();
    let input = view.read_with(cx, |view, _| view.input().clone());
    Opened {
        character: character.take().unwrap(),
        view,
        session,
        input,
        settings,
        events,
        outcomes,
        cx,
    }
}

fn bonuses_window(writable: bool) -> Opened {
    let settings = SettingsStore::new(
        Settings::default(),
        "settings.toml".into(),
        "search_strings.toml".into(),
        |_| Ok(()),
    );
    let mut o = open_with_slots(
        settings,
        SettingsSection::Guide,
        vec![],
        Game::Poe2,
        None,
        writable,
    );
    o.cx.simulate_resize(gpui::size(gpui::px(850.), gpui::px(720.)));
    o.cx.run_until_parked();
    o.click("settings-guide-tab-character");
    assert!(o.shows("character-bonuses-summary:0/29"));
    assert!(!o.shows("character-build-section"));
    assert!(!o.shows("character-bonus-beira"));
    o.click("character-open-bonuses");
    assert!(o.shows("character-bonuses-modal"));
    o
}

#[test]
fn bonuses_modal_tracks_rewards_and_generation_until_slot_changes() {
    use exile_app::ui::character_settings::CharacterEvent;
    use exile_core::{ids::AreaId, log::LogEvent, permanent_bonuses::RewardKind};
    let mut o = bonuses_window(true);
    assert!(o.shows("character-bonuses-count:0/29"));
    assert!(o.shows("character-bonus-group-ancient-vows"));
    assert!(o.shows("character-bonus-group-venom-draught"));
    let session = o.session.downgrade();
    let _sub = o.cx.update(|_, cx| {
        cx.subscribe(&o.character, move |_, event: &CharacterEvent, cx| {
            assert!(matches!(
                event,
                CharacterEvent::PermanentBonus("beira", true)
            ));
            session
                .update(cx, |model, cx| {
                    model.session.apply_log(
                        &LogEvent::AreaGenerated {
                            level: 2,
                            area: AreaId("G1_2".into()),
                            seed: None,
                        },
                        1,
                    );
                    model.session.apply_log(
                        &LogEvent::PermanentReward {
                            character: None,
                            kind: RewardKind::ColdResistance,
                            delta: 10,
                            gained: true,
                        },
                        2,
                    );
                    cx.notify();
                })
                .unwrap();
        })
    });
    o.click("character-bonus-beira");
    assert!(o.session.read_with(o.cx, |m, _| {
        m.session.active_state().permanent_bonuses.contains("beira")
    }));
    assert!(o.shows("character-bonuses-count:1/29"));
    o.session.update(o.cx, |m, cx| {
        let generation = m.session.view_generation();
        m.session.reset_progress(m.session.active_slot()).unwrap();
        assert_ne!(generation, m.session.view_generation());
        cx.notify();
    });
    o.cx.run_until_parked();
    assert!(o.shows("character-bonuses-count:0/29"));
    o.session.update(o.cx, |m, cx| {
        m.session.add_slot().unwrap();
        cx.notify();
    });
    o.cx.run_until_parked();
    assert!(!o.shows("character-bonuses-modal"));
}

#[test]
fn bonuses_modal_survives_blur_and_closes_independently() {
    let mut o = bonuses_window(true);
    #[allow(clippy::disallowed_methods)]
    o.cx.update(|window, _| window.activate_window());
    o.cx.run_until_parked();
    o.cx.deactivate_window();
    assert!(o.shows("character-bonuses-modal"));
    #[allow(clippy::disallowed_methods)]
    o.cx.update(|window, _| window.activate_window());
    o.cx.run_until_parked();
    o.cx.simulate_keystrokes("escape");
    assert!(!o.shows("character-bonuses-modal"));
    assert!(o.events.borrow().is_empty());
    o.click("character-open-bonuses");
    let first = o.cx.debug_bounds("character-bonus-beira").unwrap();
    let footer = o.cx.debug_bounds("character-modal-close").unwrap();
    let track =
        o.cx.debug_bounds("character-bonuses-scroll-scrollbar")
            .unwrap();
    let mut bottom = track.center();
    bottom.y = track.bottom() - gpui::px(4.);
    o.cx.simulate_click(bottom, Modifiers::default());
    assert!(
        o.cx.debug_bounds("character-bonus-doryani")
            .unwrap()
            .bottom()
            <= footer.top()
    );
    assert!(o.cx.debug_bounds("character-bonus-beira").unwrap().top() < first.top());
    assert_eq!(o.cx.debug_bounds("character-modal-close").unwrap(), footer);
    o.click("character-modal-close");
    assert!(!o.shows("character-bonuses-modal"));
    o.click("character-open-bonuses");
    assert_eq!(o.cx.debug_bounds("character-bonus-beira").unwrap(), first);
    let origin =
        o.cx.debug_bounds("character-modal-backdrop")
            .unwrap()
            .origin;
    o.cx.simulate_click(
        origin + gpui::point(gpui::px(5.), gpui::px(5.)),
        Modifiers::default(),
    );
    assert!(!o.shows("character-bonuses-modal"));
}

#[test]
fn bonuses_modal_read_only_rows_emit_nothing() {
    let mut o = bonuses_window(false);
    assert!(o.shows("character-bonuses-readonly"));
    let _sub = o.cx.update(|_, cx| {
        cx.subscribe(
            &o.character,
            |_, event: &exile_app::ui::character_settings::CharacterEvent, _| {
                panic!("unexpected edit {event:?}");
            },
        )
    });
    o.click("character-bonus-beira");
    assert!(o.shows("character-bonuses-count:0/29"));
}

#[test]
fn opacity_slider_ignores_drag_started_during_font_composition() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "체", None, window, cx)
    });
    opened.cx.run_until_parked();
    let thumb = opened
        .cx
        .debug_bounds("settings-overlay-opacity-thumb")
        .unwrap()
        .center();
    let target = opened
        .cx
        .debug_bounds("settings-overlay-opacity-slider")
        .unwrap()
        .center();
    let m = Modifiers::default();
    opened.cx.simulate_mouse_down(thumb, MouseButton::Left, m);
    opened.cx.run_until_parked();
    opened.cx.update(|window, cx| {
        let input = opened.input.read(cx);
        assert!(input.focus_handle(cx).is_focused(window));
        assert!(input.is_composing());
    });
    opened
        .input
        .update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.cx.run_until_parked();
    opened.cx.simulate_mouse_move(target, MouseButton::Left, m);
    opened.cx.simulate_mouse_up(target, MouseButton::Left, m);
    opened.cx.run_until_parked();
    assert!(opened.changes().is_empty(), "{:?}", opened.changes());
}

#[test]
fn sliders_fit_narrow_content_at_max_font_size() {
    for (section, group, sliders) in [
        (
            SettingsSection::General,
            "settings-display-card",
            &[
                "settings-overlay-opacity-slider",
                "settings-overlay-opacity-thumb",
                "settings-overlay-opacity-value:100%",
            ][..],
        ),
        (
            SettingsSection::Guide,
            "settings-picture-card",
            &[
                "settings-layout_scale-slider",
                "settings-layout_scale-thumb",
                "settings-layout_scale-value:70%",
                "settings-hint_scale-slider",
                "settings-hint_scale-thumb",
                "settings-hint_scale-value:70%",
            ][..],
        ),
    ] {
        let (opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        let cx = opened.cx;
        let scale = cx.update(|window, cx| {
            cx.global_mut::<Theme>().font_size = 48;
            cx.refresh_windows();
            window.scale_factor()
        });
        let width = gpui::px(1280. / scale);
        cx.simulate_resize(gpui::size(width, gpui::px(984. / scale)));
        cx.run_until_parked();
        let content = cx.debug_bounds(group).unwrap();
        for &selector in sliders {
            let b = cx.debug_bounds(selector).unwrap();
            assert!(
                b.size.width > gpui::px(0.)
                    && b.left() >= content.left()
                    && b.right() <= content.right().min(width),
                "{selector} {b:?} {content:?}"
            );
        }
    }
}

#[test]
fn opacity_slider_clicks_and_drags_to_bounds() {
    let (mut opened, _dir) = open(LiveSettings::default());
    let id = "settings-overlay-opacity-slider";
    opened.click(id);
    assert_eq!(opened.changes().last().unwrap().ui.overlay_opacity, 60);
    let b = opened.cx.debug_bounds(id).unwrap();
    let m = Modifiers::default();
    let mut p = b.center();
    opened.cx.simulate_mouse_down(p, MouseButton::Left, m);
    p.x = b.origin.x;
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    p.x -= gpui::px(12.);
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    opened.cx.simulate_mouse_up(p, MouseButton::Left, m);
    opened.cx.run_until_parked();
    assert_eq!(opened.changes().last().unwrap().ui.overlay_opacity, 20);
}

#[test]
fn slider_accepts_single_move_from_both_thumb_edges() {
    let mut results = Vec::new();
    for (opacity, offset) in [(100, 0.), (100, 0.25), (20, -0.25)] {
        let (opened, _dir) = open(LiveSettings {
            ui: DisplaySettings {
                overlay_opacity: opacity,
                ..Default::default()
            },
            ..LiveSettings::default()
        });
        let track = opened
            .cx
            .debug_bounds("settings-overlay-opacity-slider")
            .unwrap();
        let thumb = opened
            .cx
            .debug_bounds("settings-overlay-opacity-thumb")
            .unwrap();
        let mut start = thumb.center();
        start.x += thumb.size.width * offset;
        let m = Modifiers::default();
        opened.cx.simulate_mouse_down(start, MouseButton::Left, m);
        opened
            .cx
            .simulate_mouse_move(track.center(), MouseButton::Left, m);
        opened
            .cx
            .simulate_mouse_up(track.center(), MouseButton::Left, m);
        opened.cx.run_until_parked();
        results.push(
            opened
                .view
                .read_with(opened.cx, |v, _| v.live().ui.overlay_opacity),
        );
    }
    assert_eq!(results, [60, 60, 60]);
}

#[test]
fn slider_single_move_and_release_use_latest_position() {
    let (opened, _dir) = open(LiveSettings {
        ui: DisplaySettings {
            overlay_opacity: 60,
            ..Default::default()
        },
        ..LiveSettings::default()
    });
    let b = opened
        .cx
        .debug_bounds("settings-overlay-opacity-slider")
        .unwrap();
    let m = Modifiers::default();
    let mut p = b.center();
    opened.cx.simulate_mouse_down(p, MouseButton::Left, m);
    p.x = b.origin.x;
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    opened.cx.run_until_parked();
    assert_eq!(
        opened
            .view
            .read_with(opened.cx, |v, _| v.live().ui.overlay_opacity),
        20
    );
    opened.cx.simulate_mouse_up(p, MouseButton::Left, m);
    assert_eq!(
        opened
            .view
            .read_with(opened.cx, |v, _| v.live().ui.overlay_opacity),
        20
    );
    opened
        .cx
        .simulate_mouse_down(b.center(), MouseButton::Left, m);
    opened.cx.simulate_mouse_move(p, MouseButton::Left, m);
    p.x = b.origin.x + b.size.width + gpui::px(5.);
    opened.cx.simulate_mouse_up(p, MouseButton::Left, m);
    opened.cx.run_until_parked();
    assert_eq!(
        opened
            .view
            .read_with(opened.cx, |v, _| v.live().ui.overlay_opacity),
        100
    );
}
#[test]
fn auto_close_stepper_steps_by_five_and_clamps_at_bounds() {
    let (mut opened, _dir) = open(LiveSettings {
        app: AppSettings {
            auto_close_minutes: 118,
            ..Default::default()
        },
        ..LiveSettings::default()
    });
    opened.click("settings-auto-close-plus");
    opened.click("settings-auto-close-plus");
    opened.click("settings-auto-close-minus");
    let minutes = |opened: &Opened| -> Vec<_> {
        opened
            .changes()
            .iter()
            .map(|live| live.app.auto_close_minutes)
            .collect()
    };
    assert_eq!(minutes(&opened), [120, 115]);

    let (mut opened, _dir) = open(LiveSettings::default());
    opened.click("settings-auto-close-minus");
    opened.click("settings-auto-close-plus");
    opened.click("settings-auto-close-minus");
    assert_eq!(minutes(&opened), [5, 0]);
}

#[test]
fn opacity_slider_shows_its_value_without_stepper_buttons_or_moving_the_track() {
    let (mut opened, _dir) = open(LiveSettings {
        ui: DisplaySettings {
            overlay_opacity: 22,
            ..Default::default()
        },
        ..LiveSettings::default()
    });
    let slider = "settings-overlay-opacity-slider";
    let track = opened.cx.debug_bounds(slider).unwrap();
    assert!(opened.shows("settings-overlay-opacity-value:22%"));
    for (fraction, value) in [
        (0., "settings-overlay-opacity-value:20%"),
        (0.5, "settings-overlay-opacity-value:60%"),
        (1., "settings-overlay-opacity-value:100%"),
    ] {
        opened.click_slider(slider, fraction);
        let label = opened.cx.debug_bounds(value).unwrap();
        assert!(track.right() < label.left());
        assert_eq!(opened.cx.debug_bounds(slider), Some(track));
    }
    assert!(!opened.shows("settings-overlay-opacity-minus"));
    assert!(!opened.shows("settings-overlay-opacity-plus"));
}

#[test]
fn overlay_panel_background_uses_only_the_configured_alpha() {
    use exile_app::ui::theme::BACKGROUND;
    use gpui::Styled as _;

    let theme = Theme {
        font_family: "Malgun Gothic".into(),
        font_size: 14,
        overlay_opacity: 55,
    };
    let mut panel = widgets::panel(&theme, 1.);
    assert_eq!(
        panel
            .style()
            .background
            .as_ref()
            .unwrap()
            .color()
            .unwrap()
            .as_solid(),
        Some(theme.background().into())
    );
    assert_eq!(
        theme.background(),
        gpui::Rgba {
            a: 0.55,
            ..BACKGROUND
        }
    );
}

fn open_font_dropdown(opened: &mut Opened) {
    assert!(!opened.shows("settings-font-input"));
    opened.click("settings-font-select");
    assert!(opened.shows("settings-font-input"));
}

fn open(initial: LiveSettings) -> (Opened, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let opened = open_with(initial, dir.path().join("settings.toml"), None);
    (opened, dir)
}

impl Opened {
    fn click(&mut self, selector: &'static str) {
        let bounds = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not rendered"));
        self.cx
            .simulate_click(bounds.center(), Modifiers::default());
    }

    fn click_slider(&mut self, selector: &'static str, fraction: f32) {
        let bounds = self.cx.debug_bounds(selector).unwrap();
        let mut position = bounds.center();
        position.x = bounds.left() + bounds.size.width * fraction;
        self.cx.simulate_click(position, Modifiers::default());
    }

    fn shows(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    fn drag(&mut self, from: &'static str, to: &'static str) {
        let center = |opened: &mut Self, selector: &'static str| {
            opened
                .cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is not rendered"))
                .center()
        };
        let (start, end) = (center(self, from), center(self, to));
        let modifiers = Modifiers::default();
        self.cx
            .simulate_mouse_down(start, MouseButton::Left, modifiers);
        self.cx
            .simulate_mouse_move(end, MouseButton::Left, modifiers);
        self.cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
        self.cx.run_until_parked();
    }

    fn type_name(&mut self, name: &str) {
        self.click("settings-font-input");
        self.cx.simulate_keystrokes("ctrl-a backspace");
        self.cx.simulate_input(name);
    }

    fn changes(&self) -> Vec<LiveSettings> {
        self.events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                SettingsEvent::Changed(live) => Some(live.clone()),
                SettingsEvent::Close
                | SettingsEvent::Calibrate { .. }
                | SettingsEvent::MapNote(_) => None,
            })
            .collect()
    }

    fn input_text(&mut self) -> String {
        self.input
            .read_with(self.cx, |input, _| input.text().to_owned())
    }
}

#[test]
fn configured_font_input_is_single_line_without_changing_the_setting() {
    let (mut opened, _dir) = open(live("A\nB", 14));
    assert_eq!(opened.input_text(), "AB");
    assert!(opened.changes().is_empty());
    opened
        .input
        .update(opened.cx, |input, cx| input.set_text("C\tD", cx));
    assert_eq!(opened.input_text(), "CD");
}

#[test]
fn size_change_keeps_resolved_font_and_saves_configured_name() {
    let (opened, _dir) = open(live("Absent Family", 14));
    opened.settings.update(opened.cx, |settings, cx| {
        settings.apply_live(live("Absent Family", 15), cx);
        assert_eq!(settings.live().ui.font_family, "Absent Family");
        assert_eq!(cx.global::<Theme>().font_family.as_ref(), "Malgun Gothic");
        assert_eq!(cx.global::<Theme>().font_size, 15);
    });
}

#[test]
fn opening_font_dropdown_focuses_font_without_clicking_input() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_on_guide(live("Gulim", 14), dir.path().join("settings.toml"), None);
    assert!(!opened.shows("settings-font-apply"));
    opened.click("settings-section-일반");
    open_font_dropdown(&mut opened);
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("Batang");
    assert_eq!(opened.input_text(), "Batang");
}

#[test]
fn installed_name_applies_with_enter_and_with_apply() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.type_name("batang");
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("Batang", 14)]);
    opened.type_name("굴림체");
    opened.click("settings-font-apply");
    assert_eq!(opened.changes(), [live("Batang", 14), live("굴림체", 14)]);
    assert!(!opened.shows("settings-font-error"));
}

#[test]
fn enter_during_composition_does_not_apply_a_partial_font() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.type_name("굴림");
    assert!(opened.shows("settings-font-row:굴림"));
    assert!(opened.shows("settings-font-row:굴림체"));
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㅊ", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-font-row:굴림"));
    assert!(opened.shows("settings-font-row:굴림체"));
    assert!(!opened.shows("settings-font-empty"));
    opened.cx.simulate_keystrokes("enter");
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "체", None, window, cx);
    });
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.changes().is_empty());
    assert!(!opened.shows("settings-font-error"));
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_text_in_range(None, "체", window, cx);
    });
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-font-row:굴림"));
    assert!(opened.shows("settings-font-row:굴림체"));
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("굴림체", 14)]);
}

#[test]
fn click_started_during_composition_does_not_apply_the_committed_font() {
    assert_composing_font_click_is_ignored(false);
}

#[test]
fn click_started_before_composition_redraw_does_not_apply_the_committed_font() {
    assert_composing_font_click_is_ignored(true);
}

fn assert_composing_font_click_is_ignored(before_redraw: bool) {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.type_name("굴림");
    let position = opened
        .cx
        .debug_bounds("settings-font-apply")
        .unwrap()
        .center();
    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    };
    let input = opened.input.clone();
    opened.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "체", None, window, cx);
        });
        if before_redraw {
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(!result.propagate);
        }
    });
    if !before_redraw {
        opened.cx.simulate_event(down);
    }

    opened.input.update_in(opened.cx, |input, window, cx| {
        input.unmark_text(window, cx);
    });
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    assert!(opened.changes().is_empty());
    assert!(!opened.shows("settings-font-error"));

    opened.click("settings-font-apply");
    assert_eq!(opened.changes(), [live("굴림체", 14)]);
}

#[test]
fn missing_font_shows_an_error_without_changing_anything() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.type_name("No Such Font");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.changes().is_empty());
    assert!(opened.shows("settings-font-error"));
    assert_eq!(
        opened
            .view
            .read_with(opened.cx, |view, _| view.live().clone()),
        live("Gulim", 14)
    );
    opened.type_name("Batang");
    opened.click("settings-font-apply");
    assert_eq!(opened.changes(), [live("Batang", 14)]);
    assert!(!opened.shows("settings-font-error"));
}

#[test]
fn font_rows_are_sorted_and_unique() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    let list = opened.cx.debug_bounds("settings-font-list").unwrap();
    let rows = [
        "settings-font-row:Batang",
        "settings-font-row:Gulim",
        "settings-font-row:굴림",
        "settings-font-row:굴림체",
    ]
    .map(|selector| opened.cx.debug_bounds(selector).unwrap());
    assert_eq!(rows[0].top(), list.top());
    for pair in rows.windows(2) {
        assert_eq!(pair[0].bottom(), pair[1].top());
    }
    assert!(rows[3].bottom() <= list.bottom());
}

#[test]
fn picking_a_font_applies_it_and_closes_the_dropdown() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    assert!(opened.shows("settings-font-row:Batang"));
    assert!(opened.shows("settings-font-row:Gulim"));
    opened.click("settings-font-row:굴림");
    assert_eq!(opened.input_text(), "굴림");
    assert_eq!(opened.changes(), [live("굴림", 14)]);
    assert!(!opened.shows("settings-font-list"));
    assert!(!opened.shows("settings-font-input"));
}

#[test]
fn font_filter_matches_a_substring_ignoring_case_and_recovers_from_no_matches() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.type_name("aTa");
    assert!(opened.shows("settings-font-row:Batang"));
    assert!(!opened.shows("settings-font-row:Gulim"));

    opened.type_name("No Such Font");
    assert!(opened.shows("settings-font-empty"));
    assert!(!opened.shows("settings-font-row:Batang"));
    assert!(!opened.shows("settings-font-error"));

    opened.type_name("");
    assert!(!opened.shows("settings-font-empty"));
    assert!(opened.shows("settings-font-row:Batang"));
    assert!(opened.shows("settings-font-row:Gulim"));
    assert!(opened.changes().is_empty());
}

#[gpui::test]
fn opening_font_dropdown_scrolls_the_current_font_into_view() {
    let dir = tempfile::tempdir().unwrap();
    let fonts = (0..64).map(|i| format!("Fixture Font {i:02}")).collect();
    let settings = SettingsStore::new(
        Settings {
            ui: live("Fixture Font 63", 14).ui,
            ..Default::default()
        },
        dir.path().join("settings.toml"),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened =
        open_configured_with_fonts(settings, SettingsSection::Guide, fonts, Game::Poe1, None);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(600.), gpui::px(200.)));
    opened.cx.run_until_parked();
    opened.click("settings-section-일반");
    open_font_dropdown(&mut opened);
    let list = opened.cx.debug_bounds("settings-font-list").unwrap();
    let first = opened.cx.debug_bounds("settings-font-row:Fixture Font 00");
    let last = opened
        .cx
        .debug_bounds("settings-font-row:Fixture Font 63")
        .unwrap();
    assert!(
        first.is_none() && last.top() >= list.top() && last.bottom() <= list.bottom(),
        "list: {list:?}; first row: {first:?}; last row: {last:?}",
    );

    let wheel = |opened: &mut Opened, position, dy| {
        opened
            .cx
            .simulate_mouse_move(position, None, Modifiers::default());
        opened.cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
            ..Default::default()
        });
        opened.cx.run_until_parked();
    };
    let select = opened.cx.debug_bounds("settings-font-select").unwrap();
    let inside = gpui::point(list.center().x, list.top() + gpui::px(10.));
    wheel(&mut opened, inside, -100.);
    assert_eq!(
        opened.cx.debug_bounds("settings-font-select").unwrap(),
        select
    );
    wheel(&mut opened, inside, 160.);
    assert!(!opened.shows("settings-font-row:Fixture Font 63"));
    assert_eq!(
        opened.cx.debug_bounds("settings-font-select").unwrap(),
        select
    );
    wheel(&mut opened, select.center(), -60.);
    let after = opened.cx.debug_bounds("settings-font-select").unwrap();
    assert!(
        after.top() < select.top(),
        "before {select:?}, after {after:?}, list {list:?}"
    );
    wheel(&mut opened, select.center(), 60.);
    opened.type_name("");
    assert!(opened.shows("settings-font-row:Fixture Font 00"));
    assert!(!opened.shows("settings-font-row:Fixture Font 63"));
    opened.click("settings-section-액트 가이드");
    opened.click("settings-section-일반");
    open_font_dropdown(&mut opened);
    assert!(opened.shows("settings-font-row:Fixture Font 63"));
}

#[test]
fn zone_layouts_checkbox_starts_on_and_toggles_only_itself() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.click("settings-section-액트 가이드");
    opened.click("settings-zone-layouts");
    assert_eq!(
        opened.changes(),
        [LiveSettings {
            guide: LiveGuideSettings {
                zone_layouts: false,
                ..Default::default()
            },
            ..live("Gulim", 14)
        }]
    );
}

#[test]
fn lab_layout_checkbox_starts_off_and_toggles_only_itself() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.click("settings-section-액트 가이드");
    opened.click("settings-lab-layout");
    opened.click("settings-lab-layout");
    assert_eq!(
        opened.changes(),
        [
            LiveSettings {
                guide: LiveGuideSettings {
                    lab_layout: true,
                    ..Default::default()
                },
                ..live("Gulim", 14)
            },
            live("Gulim", 14),
        ]
    );
}

#[test]
fn font_size_steps_by_one_and_stops_at_8_and_48() {
    let (mut opened, _dir) = open(live("Gulim", 47));
    opened.click("settings-size-plus");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes(), [live("Gulim", 48)]);

    let (mut opened, _dir) = open(live("Gulim", 9));
    opened.click("settings-size-minus");
    opened.click("settings-size-minus");
    opened.click("settings-size-plus");
    assert_eq!(opened.changes(), [live("Gulim", 8), live("Gulim", 9)]);
}

fn type_font_size(opened: &mut Opened, text: &str) {
    opened.click("settings-size-input");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input(text);
}

#[test]
fn typed_font_size_applies_on_enter_and_rejects_other_values() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    type_font_size(&mut opened, "21");
    assert!(opened.changes().is_empty());
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(opened.changes(), [live("Gulim", 21)]);

    for bad in ["7", "49", "300", "1.5", "큰"] {
        type_font_size(&mut opened, bad);
        opened.cx.simulate_keystrokes("enter");
        assert!(opened.shows("settings-size-error"), "{bad}");
        assert_eq!(opened.changes().len(), 1, "{bad}");
        type_font_size(&mut opened, "2");
        assert!(!opened.shows("settings-size-error"), "{bad}");
    }
    for (edge, count) in [("8", 2), ("48", 3)] {
        type_font_size(&mut opened, edge);
        opened.cx.simulate_keystrokes("enter");
        assert_eq!(opened.changes().len(), count);
        assert_eq!(
            opened.changes().last(),
            Some(&live("Gulim", edge.parse().unwrap()))
        );
    }
}

#[gpui::test]
fn font_size_blur_waits_for_the_first_font_button_click() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.cx.run_until_parked();
    type_font_size(&mut opened, "20");
    let button = opened.cx.debug_bounds("settings-font-select").unwrap();
    opened
        .cx
        .simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::default());
    opened.cx.update(|_, cx| cx.refresh_windows());
    opened.cx.run_until_parked();
    assert!(opened.changes().is_empty(), "resized during the press");
    assert_eq!(
        opened.cx.debug_bounds("settings-font-select").unwrap(),
        button
    );
    opened
        .cx
        .simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::default());
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-font-input"));
    assert_eq!(opened.changes(), [live("Gulim", 20)]);
}

#[test]
fn leaving_the_font_size_applies_it_or_restores_the_last_one() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.cx.run_until_parked();

    type_font_size(&mut opened, "20");
    opened.click("settings-font-select");
    opened.cx.run_until_parked();
    assert_eq!(opened.changes(), [live("Gulim", 20)]);

    type_font_size(&mut opened, "99");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("settings-size-error"));
    opened.click("settings-font-select");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-size-error"));
    assert_eq!(opened.changes(), [live("Gulim", 20)]);
    opened.click("settings-size-plus");
    assert_eq!(opened.changes().last(), Some(&live("Gulim", 21)));
}

#[test]
fn font_size_steps_continue_from_a_typed_size() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.cx.run_until_parked();
    type_font_size(&mut opened, "13");
    opened.click("settings-size-plus");
    opened.cx.run_until_parked();
    assert!(opened.changes().is_empty());
    let anchor = opened
        .view
        .update(opened.cx, |view, _| view.take_size_anchor());
    assert!(anchor.is_none());

    type_font_size(&mut opened, "30");
    opened.click("settings-size-plus");
    opened.cx.run_until_parked();
    assert_eq!(opened.changes(), [live("Gulim", 31)]);
    type_font_size(&mut opened, "abc");
    opened.click("settings-size-minus");
    opened.cx.run_until_parked();
    assert_eq!(opened.changes().last(), Some(&live("Gulim", 30)));
    for (limit, button, expected) in [
        (48, "settings-size-plus", 21),
        (8, "settings-size-minus", 19),
    ] {
        let (mut opened, _dir) = open(live("Gulim", limit));
        type_font_size(&mut opened, "20");
        opened.click(button);
        assert_eq!(opened.changes(), [live("Gulim", expected)]);
    }
}

#[test]
fn escape_closes_the_font_dropdown_before_the_settings_hotkey() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_with(
        live("Gulim", 14),
        dir.path().join("settings.toml"),
        Some(Hotkey::parse("Esc").unwrap()),
    );
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.cx.run_until_parked();
    assert!(opened.cx.update(|window, _| window.is_window_active()));
    open_font_dropdown(&mut opened);
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-font-input"));
    assert!(!opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn escape_during_font_ime_composition_keeps_dropdown_open_until_composition_ends() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_with(
        live("Gulim", 14),
        dir.path().join("settings.toml"),
        Some(Hotkey::parse("Esc").unwrap()),
    );
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.cx.run_until_parked();
    open_font_dropdown(&mut opened);
    opened.input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "굴", None, window, cx);
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("escape");
    assert!(opened.shows("settings-font-input"));
    assert!(
        opened
            .cx
            .update(|window, cx| { opened.input.read(cx).focus_handle(cx).is_focused(window) })
    );
    assert!(opened.events.borrow().is_empty());

    opened.input.update_in(opened.cx, |input, window, cx| {
        input.unmark_text(window, cx);
    });
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-font-input"));
    assert!(opened.events.borrow().is_empty());
}

#[test]
fn guide_fade_zero_disables_and_plus_reenables() {
    let initial = LiveSettings {
        guide: LiveGuideSettings {
            guide_fade_seconds: 1,
            ..Default::default()
        },
        ..live("Gulim", 14)
    };
    let (mut opened, _dir) = open(initial.clone());
    opened.click("settings-section-액트 가이드");
    assert!(!opened.shows("settings-guide-fade"));
    opened.click("settings-guide-fade-minus");
    assert!(opened.shows("settings-guide-fade-value:끔"));
    opened.click("settings-guide-fade-plus");
    assert!(opened.shows("settings-guide-fade-value:1초"));
    assert_eq!(
        opened.changes(),
        [
            LiveSettings {
                guide: LiveGuideSettings {
                    guide_fade_seconds: 0,
                    ..Default::default()
                },
                ..initial.clone()
            },
            initial
        ]
    );
}

#[test]
fn guide_toggles_require_a_matched_left_click_outside_composition() {
    type ToggleCase = (&'static str, fn(&mut LiveSettings));
    let toggles: [ToggleCase; 4] = [
        ("settings-campaign-timer", |live| {
            live.guide.campaign_timer = !live.guide.campaign_timer
        }),
        ("settings-guide-xp-penalty", |live| {
            live.guide.guide_xp_penalty = !live.guide.guide_xp_penalty
        }),
        ("settings-zone-layouts", |live| {
            live.guide.zone_layouts = !live.guide.zone_layouts
        }),
        ("settings-lab-layout", |live| {
            live.guide.lab_layout = !live.guide.lab_layout
        }),
    ];
    for (selector, toggle) in toggles {
        let initial = live("Gulim", 14);
        let (mut opened, _dir) = open(initial.clone());
        opened.click("settings-section-액트 가이드");
        let input = settings_edit_input(&mut opened, SettingKey::LookaheadSteps);
        assert_settings_button_guards(&mut opened, selector, &input, |opened| {
            assert!(opened.changes().is_empty(), "{selector}");
        });
        let mut expected = initial;
        toggle(&mut expected);
        opened.click(selector);
        assert_eq!(opened.changes(), [expected], "{selector}");
    }
}

#[test]
fn datapack_auto_restart_is_live_in_advanced_without_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    let initial = LiveSettings::default();
    let mut opened = open_with(initial.clone(), path.clone(), None);
    opened.click("settings-section-고급");
    let settings = opened.settings.downgrade();
    opened.cx.update(|_, cx| {
        cx.subscribe(&opened.view, move |_, event: &SettingsEvent, cx| {
            if let SettingsEvent::Changed(live) = event {
                settings
                    .update(cx, |s, cx| s.apply_live(live.clone(), cx))
                    .unwrap();
            }
        })
        .detach();
    });
    assert!(!opened.shows("settings-datapack-update-status"));
    assert!(
        opened
            .settings
            .read_with(opened.cx, |s, _| s.live().app.datapack_auto_restart)
    );
    for enabled in [false, true] {
        opened.click("settings-datapack-auto-restart");
        opened.cx.run_until_parked();
        let expected = LiveSettings {
            app: AppSettings {
                datapack_auto_restart: enabled,
                ..Default::default()
            },
            ..initial.clone()
        };
        assert_eq!(opened.changes().last(), Some(&expected));
        assert_eq!(
            Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
                .unwrap()
                .live_settings(),
            expected
        );
        assert!(!opened.shows("settings-apply-band"));
    }
}

#[test]
fn campaign_records_and_guide_folder_are_in_advanced() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    opened.click("settings-section-액트 가이드");
    assert!(!opened.shows("settings-open-campaign-runs"));
    assert!(!opened.shows("settings-open-guide-folder"));
    opened.click("settings-section-고급");
    assert!(opened.shows("settings-open-campaign-runs"));
}

#[test]
fn last_queued_value_is_saved_and_a_failed_save_keeps_the_applied_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    let opened = open_with(LiveSettings::default(), path.clone(), None);
    let Opened { settings, cx, .. } = opened;
    settings.update(cx, |settings, cx| {
        for size in [15, 16, 17] {
            settings.apply_live(live("Batang", size), cx);
        }
    });
    cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.live_settings(), live("Batang", 17));
    assert_eq!(cx.read(|cx| cx.global::<Theme>().font_size), 17);
    assert!(settings.read_with(cx, |s, _| s.save_error().is_none()));

    let broken = "[ui\nfont_size = 14\n";
    std::fs::write(&path, broken).unwrap();
    settings.update(cx, |settings, cx| {
        settings.apply_live(live("Gulim", 20), cx)
    });
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    assert!(settings.read_with(cx, |s, _| s.save_error().is_some()));
    assert_eq!(
        settings.read_with(cx, |s, _| s.live().clone()),
        live("Gulim", 20)
    );
    let theme = cx.read(|cx| {
        let theme = cx.global::<Theme>();
        (theme.font_family.to_string(), theme.font_size)
    });
    assert_eq!(theme, ("Gulim".to_owned(), 20));
    assert!(cx.debug_bounds("settings-save-error").is_some());

    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    settings.update(cx, |settings, cx| {
        settings.apply_live(live("Gulim", 21), cx)
    });
    cx.run_until_parked();
    assert!(settings.read_with(cx, |s, _| s.save_error().is_none()));
    assert!(cx.debug_bounds("settings-save-error").is_none());
}

fn us_layout(mut keystroke: Keystroke) -> Keystroke {
    if keystroke.modifiers.shift {
        keystroke.modifiers.shift = false;
        keystroke.key = match keystroke.key.as_str() {
            "1" => "!".into(),
            "`" => "~".into(),
            other => other.into(),
        };
    }
    keystroke
}

#[expect(
    clippy::disallowed_methods,
    reason = "정적 리터럴 테스트 키 입력 생성 전용"
)]
fn key(source: &'static str) -> Keystroke {
    Keystroke::parse(source).unwrap()
}

fn down(keystroke: &Keystroke) -> LocalKey<'_> {
    LocalKey::Down {
        keystroke,
        is_held: false,
    }
}

fn closes(hotkey: &Option<Hotkey>, active: bool, local: LocalKey<'_>) -> bool {
    closes_settings(hotkey.as_ref(), active, local, &us_layout)
}

#[test]
fn active_settings_closes_on_its_own_hotkey() {
    let hotkey = |text| Some(Hotkey::parse(text).unwrap());
    let f2 = hotkey("Ctrl+F2");
    assert!(closes(&f2, true, down(&key("ctrl-f2"))));
    assert!(!closes(&None, true, down(&key("ctrl-f2"))));
    assert!(!closes(&f2, true, down(&key("ctrl-f3"))));
    assert!(!closes(&f2, true, down(&key("f2"))));
    assert!(!closes(&f2, true, down(&key("ctrl-shift-f2"))));
    assert!(!closes(&f2, false, down(&key("ctrl-f2"))));
    assert!(!closes(
        &f2,
        true,
        LocalKey::Down {
            keystroke: &key("ctrl-f2"),
            is_held: true,
        }
    ));
    assert!(closes(&hotkey("S"), true, down(&key("s"))));
    assert!(closes(&hotkey("`"), true, down(&key("`"))));
    assert!(closes(&hotkey("Shift+`"), true, down(&key("~"))));
    assert!(closes(&hotkey("Shift+1"), true, down(&key("!"))));
    assert!(!closes(&hotkey("Shift+1"), true, down(&key("1"))));
    assert!(closes(&hotkey("Esc"), true, down(&key("escape"))));

    let caps = hotkey("CapsLock");
    let none = Modifiers::none();
    assert!(closes(&caps, true, capslock(false, &flip(true, none))));
    assert!(closes(&caps, true, capslock(true, &flip(false, none))));
    assert!(!closes(&caps, false, capslock(false, &flip(true, none))));
    assert!(!closes(&caps, true, capslock(true, &flip(true, none))));
    let ctrl = Modifiers::control();
    assert!(!closes(&caps, true, capslock(false, &flip(true, ctrl))));
    assert!(!closes(&f2, true, capslock(false, &flip(true, ctrl))));
}

fn flip(on: bool, modifiers: Modifiers) -> ModifiersChangedEvent {
    ModifiersChangedEvent {
        modifiers,
        capslock: Capslock { on },
    }
}

fn capslock(was_on: bool, event: &ModifiersChangedEvent) -> LocalKey<'_> {
    LocalKey::Capslock { was_on, event }
}

#[test]
fn inactive_window_ignores_the_hotkey_and_the_close_box_closes() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = open_with(
        live("Gulim", 14),
        dir.path().join("settings.toml"),
        Some(Hotkey::parse("F2").unwrap()),
    );
    opened.cx.simulate_keystrokes("f2");
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close");
    assert!(matches!(
        opened.events.borrow().as_slice(),
        [SettingsEvent::Close]
    ));
}

#[test]
fn clean_platform_close_emits_close_and_leaves_removal_to_the_coordinator() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    assert!(!opened.cx.simulate_close());
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
    assert!(!opened.shows("settings-close-warning"));
}

#[test]
fn settings_window_preserves_its_anchor_unless_it_would_cross_the_work_area() {
    let rect = |x, y, width, height| PhysicalRect {
        x,
        y,
        width,
        height,
    };
    let work = rect(-1600, 24, 1600, 960);
    assert_eq!(
        settings_rect(work, (500, 300), None),
        rect(-1050, 144, 500, 300)
    );
    assert_eq!(settings_rect(work, (1700, 1000), None), work);

    let moved = rect(-700, 500, 380, 250);
    assert_eq!(
        settings_rect(work, (600, 400), Some(moved)),
        rect(-700, 500, 600, 400)
    );
    assert_eq!(
        settings_rect(work, (800, 600), Some(moved)),
        rect(-800, 384, 800, 600)
    );
    let offscreen = rect(-1650, 0, 380, 250);
    assert_eq!(
        settings_rect(work, (500, 300), Some(offscreen)),
        rect(-1600, 24, 500, 300)
    );
}

#[test]
fn save_runs_one_at_a_time_keeps_the_last_value_and_ignores_stale_results() {
    let mut queue = SaveState::default();
    assert!(queue.request(live("Gulim", 15)));
    assert_eq!(queue.take_next(), Some(live("Gulim", 15)));
    assert!(!queue.request(live("Gulim", 16)));
    assert!(!queue.request(live("Gulim", 17)));
    queue.finished(Err("disk".into()));
    assert_eq!(queue.error(), None);
    assert_eq!(queue.take_next(), Some(live("Gulim", 17)));
    assert_eq!(queue.take_next(), None);
    assert!(queue.request(live("Gulim", 18)));

    let mut queue = SaveState::default();
    assert!(queue.request(live("Gulim", 15)));
    queue.take_next();
    queue.finished(Err("disk".into()));
    assert_eq!(queue.error(), Some("저장 실패: disk"));
    assert!(!queue.request(live("Gulim", 16)));
    assert_eq!(queue.take_next(), Some(live("Gulim", 16)));
    queue.finished(Ok(()));
    assert_eq!(queue.error(), None);

    let mut queue = SaveState::default();
    assert!(queue.request(live("Gulim", 15)));
    queue.take_next();
    assert!(!queue.request(live("Gulim", 16)));
    queue.finished(Err("disk".into()));
    queue.take_next();
    queue.finished(Ok(()));
    assert_eq!(queue.error(), None);
}

#[test]
fn applying_the_current_value_again_emits_nothing() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.type_name("gulim");
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-font-apply");
    opened.click("settings-font-row:Gulim");
    assert!(opened.changes().is_empty());
}

#[test]
fn a_family_the_system_knows_under_another_language_name_is_installed() {
    let (mut opened, _dir) = open(live("Gulim", 14));
    open_font_dropdown(&mut opened);
    opened.type_name("Malgun Gothic");
    opened.cx.simulate_keystrokes("enter");
    opened.type_name("맑은 고딕");
    opened.cx.simulate_keystrokes("enter");
    assert_eq!(
        opened.changes(),
        [live("Malgun Gothic", 14), live("맑은 고딕", 14)]
    );
    assert!(!opened.shows("settings-font-error"));
}

fn open_pending(source: &str) -> (Opened, TempDir, PathBuf) {
    open_pending_on(source, SettingsSection::General)
}

fn open_pending_on(source: &str, section: SettingsSection) -> (Opened, TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();
    (reopen_pending(&path, section), dir, path)
}

fn reopen_pending(path: &std::path::Path, section: SettingsSection) -> Opened {
    let base = Settings::parse(path, &std::fs::read_to_string(path).unwrap()).unwrap();
    open_configured(
        SettingsStore::new(
            base,
            path.to_owned(),
            path.with_file_name("search_strings.toml"),
            |_| Ok(()),
        ),
        section,
    )
}

#[test]
fn hotkey_controls_share_a_minimum_width_and_right_edge() {
    let (opened, _dir, _) = open_pending_on(
        "[hotkeys]\nguide_next = '`'\ntoggle_guide = 'Ctrl+Shift+Q'\nguide_hint = ''\n",
        SettingsSection::Guide,
    );
    let cx = opened.cx;
    let min_width = cx.update(|window, cx| cx.global::<Theme>().px(120., window.scale_factor()));
    let unset = cx.debug_bounds("settings-guide_hint-value:(없음)").unwrap();
    assert_eq!(unset.size.width, min_width);
    for (button, caps) in [
        ("settings-guide_next-value:`", "settings-keycaps:`"),
        (
            "settings-toggle_guide-value:Ctrl+Shift+Q",
            "settings-keycaps:Ctrl+Shift+Q",
        ),
    ] {
        let control = cx.debug_bounds(button).unwrap();
        let keys = cx.debug_bounds(caps).unwrap();
        assert!(control.size.width >= min_width);
        assert_eq!(control.right(), unset.right());
        assert_eq!(control.size.height, unset.size.height);
        assert_eq!(control.center(), keys.center());
        assert!(control.left() < keys.left() && keys.right() < control.right());
        cx.simulate_mouse_move(keys.center(), None, Modifiers::default());
        assert_eq!(cx.debug_bounds(caps), Some(keys));
    }
}

fn record(opened: &mut Opened, field: &'static str, stroke: &str) {
    opened.click(field);
    assert!(opened.shows("settings-recording"));
    opened.cx.simulate_keystrokes(stroke);
}

#[test]
fn cheatsheet_settings_scan_on_entry_and_refresh_on_click() {
    let (mut opened, dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    let sheets = dir.path().join("cheatsheets");
    std::fs::create_dir(&sheets).unwrap();
    std::fs::write(sheets.join("first.PNG"), []).unwrap();
    opened.click("settings-section-치트시트");
    assert!(opened.shows("settings-user-sheets"));
    assert!(opened.shows("settings-open-user-sheets"));
    assert!(opened.shows("settings-user-sheet-first.PNG"));

    std::fs::write(sheets.join("second.jpeg"), []).unwrap();
    assert!(!opened.shows("settings-user-sheet-second.jpeg"));
    opened.click("settings-refresh-user-sheets");
    assert!(opened.shows("settings-user-sheet-first.PNG"));
    assert!(opened.shows("settings-user-sheet-second.jpeg"));

    let mut opened = reopen_pending(&path, SettingsSection::CheatSheets);
    assert!(opened.shows("settings-user-sheet-second.jpeg"));
}

#[test]
fn disabled_cheatsheets_block_user_sheet_folder_and_refresh() {
    let (mut opened, dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::CheatSheets);
    let sheets = dir.path().join("cheatsheets");
    opened.click("settings-cheatsheets-enabled");
    opened.click("settings-open-user-sheets");
    assert!(!sheets.exists());

    std::fs::create_dir(&sheets).unwrap();
    std::fs::write(sheets.join("new.png"), []).unwrap();
    opened.click("settings-refresh-user-sheets");
    assert!(!opened.shows("settings-user-sheet-new.png"));

    opened.click("settings-cheatsheets-enabled");
    assert!(!opened.shows("settings-user-sheet-new.png"));
    opened.click("settings-refresh-user-sheets");
    assert!(opened.shows("settings-user-sheet-new.png"));
}

fn assert_recording_consumes(opened: &mut Opened, stroke: &'static str, is_held: bool) {
    let propagate = opened.cx.update(|window, cx| {
        window
            .dispatch_event(
                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: key(stroke),
                    is_held,
                    prefer_character_input: false,
                }),
                cx,
            )
            .propagate
    });
    opened.cx.run_until_parked();
    assert!(
        !propagate,
        "{stroke} must not reach the Windows default key handler"
    );
}

#[test]
fn vendor_alert_controls_are_poe2_only_and_save_root_values() {
    use exile_core::settings::VendorAlert;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "vendor_alert = 'off' # mode\nvendor_alert_max_level = 99\n";
    std::fs::write(&path, source).unwrap();
    let open = |game| {
        let settings = SettingsStore::new(
            Settings::parse(&path, source).unwrap(),
            path.clone(),
            path.with_file_name("search_strings.toml"),
            |_| Ok(()),
        );
        open_configured_for_game(settings, SettingsSection::Guide, game)
    };
    assert!(!open(Game::Poe1).shows("settings-vendor-alert-town"));
    let mut opened = open(Game::Poe2);
    assert!(!opened.shows("settings-guide-tab-gems"));
    opened.click("settings-vendor-alert-level-plus");
    assert!(opened.shows("settings-vendor-alert-level:99"));
    opened.click("settings-vendor-alert-level-up");
    opened.click("settings-vendor-alert-level-plus");
    opened.click("settings-vendor-alert-level-plus");
    assert!(opened.shows("settings-vendor-alert-level:100"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    opened.click("settings-apply");
    opened.cx.run_until_parked();
    let text = std::fs::read_to_string(&path).unwrap();
    let saved = Settings::parse(&path, &text).unwrap();
    assert_eq!(saved.vendor_alert, VendorAlert::LevelUp);
    assert_eq!(saved.vendor_alert_max_level, 100);
    assert!(text.starts_with("vendor_alert = \"level_up\" # mode\n"));
}

#[test]
fn guide_help_underlines_are_clear_of_their_controls() {
    for (game, font_size) in [(Game::Poe1, 14), (Game::Poe2, 14), (Game::Poe2, 20)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let settings = SettingsStore::new(
            Settings::parse(&path, "").unwrap(),
            path.clone(),
            path.with_file_name("search_strings.toml"),
            |_| Ok(()),
        );
        let opened = open_configured_for_game(settings, SettingsSection::Guide, game);
        opened.cx.update(|_, cx| {
            cx.global_mut::<Theme>().font_size = font_size;
            cx.refresh_windows();
        });
        opened.cx.run_until_parked();
        let mut rows = vec![(
            "settings-help-자동 진행 확인 범위",
            "settings-lookahead_steps-minus",
        )];
        if game == Game::Poe2 {
            rows.extend([
                ("settings-help-상인 알림 시점", "settings-vendor-alert-off"),
                (
                    "settings-help-상인 알림 레벨 상한",
                    "settings-vendor-alert-level-minus",
                ),
            ]);
        }
        let hotkeys = opened.cx.debug_bounds("settings-guide_hint").unwrap();
        for (label, control) in rows {
            let underline = opened.cx.debug_bounds(label).unwrap();
            let control = opened.cx.debug_bounds(control).unwrap();
            assert!(underline.right() < control.left(), "{label}");
            assert!(underline.left() < hotkeys.right(), "{label}");
        }
    }
}

#[test]
fn stacked_help_label_underline_is_only_as_wide_as_its_text() {
    let (opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::ChatMacros);
    let mut underline = |label| opened.cx.debug_bounds(label).unwrap().size.width;
    let destinations = underline("settings-help-이동 목적지");
    let commands = underline("settings-help-사용자 명령");
    let row = opened.cx.debug_bounds("settings-fast_travel").unwrap();
    assert_eq!(destinations, commands);
    assert!(destinations < row.left() / 2.);
}

#[test]
fn open_help_tooltip_box_holds_every_wrapped_line() {
    use exile_app::ui::{keep_all::keep_all, theme};

    for (section, label, help, wraps) in [
        (
            SettingsSection::Guide,
            "settings-help-자동 진행 확인 범위",
            "지역에 들어오면 현재 단계부터 다음 몇 페이지까지 확인해 완료 조건에 맞는 단계로 자동 이동합니다.",
            true,
        ),
        (
            SettingsSection::General,
            "settings-help-글자 크기",
            "오버레이 전체에 적용",
            false,
        ),
    ] {
        let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, section);
        let target = opened.cx.debug_bounds(label).unwrap().center();
        opened
            .cx
            .simulate_mouse_move(target, None, Modifiers::default());
        assert!(!opened.shows("settings-hint"));
        advance(&mut opened, 600);
        let hint = opened.cx.debug_bounds("settings-hint").unwrap();

        let needed = opened.cx.update(|window, cx| {
            let (theme, scale) = (cx.global::<Theme>(), window.scale_factor());
            let inset = theme.px(theme::PADDING, scale) + theme::px(theme::BORDER_WIDTH, scale);
            let text = keep_all(help);
            let mut style = window.text_style();
            style.font_family = theme.font_family.clone();
            let lines: usize = window
                .text_system()
                .shape_text(
                    text.clone(),
                    theme.px(theme::FONT_SIZE, scale),
                    &[style.to_run(text.len())],
                    Some(hint.size.width - inset * 2.),
                    None,
                )
                .unwrap()
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum();
            assert_eq!(lines > 1, wraps, "{help}");
            theme.px(theme::FONT_SIZE * 1.35, scale) * lines as f32 + inset * 2.
        });
        assert!(hint.size.height >= needed, "{hint:?} < {needed:?}");
    }
}

#[test]
fn unavailable_guide_folder_shows_an_error_until_section_change() {
    let (mut opened, dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    assert!(!dir.path().join("guide").exists());
    opened.click("settings-open-guide-folder");
    assert!(opened.shows("settings-shortcut-error"));
    opened.click("settings-section-일반");
    assert!(!opened.shows("settings-shortcut-error"));
}

#[test]
fn module_switches_save_the_disabled_state_and_keep_rows_visible() {
    let source = "[hotkeys]\nfast_travel = 'F8'\n";
    let (mut opened, _dir, path) = open_pending(source);
    for (section, badge, switch, row) in [
        (
            "settings-section-액트 가이드",
            "settings-section-guide-off",
            "settings-guide-enabled",
            "settings-guide_next",
        ),
        (
            "settings-section-맵핑 트래커",
            "settings-section-map-tracker-off",
            "settings-map_tracker-enabled",
            "settings-toggle_map_tracker",
        ),
        (
            "settings-section-치트시트",
            "settings-section-cheatsheets-off",
            "settings-cheatsheets-enabled",
            "settings-toggle_cheatsheet",
        ),
        (
            "settings-section-채팅 매크로",
            "settings-section-chat-macros-off",
            "settings-chat_macros-enabled",
            "settings-fast_travel",
        ),
    ] {
        opened.click(section);
        assert!(!opened.shows(badge));
        opened.click(switch);
        assert!(opened.shows(badge));
        assert!(opened.shows(row));
    }
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.guide.enabled);
    assert!(!saved.map_tracker.enabled);
    assert!(!saved.cheatsheets.enabled);
    assert!(!saved.chat_macros.enabled);
    assert_eq!(saved.hotkeys.fast_travel, Hotkey::parse("F8").ok());
}

#[test]
fn enabling_modules_exposes_conflicts_on_their_hotkey_rows() {
    for (section, table, binding, switch, error) in [
        (
            SettingsSection::Guide,
            "guide",
            "toggle_guide",
            "settings-guide-enabled",
            "settings-toggle_guide-error:Omni 키와 같은 키입니다",
        ),
        (
            SettingsSection::MapTracker,
            "map_tracker",
            "toggle_map_tracker",
            "settings-map_tracker-enabled",
            "settings-toggle_map_tracker-error:Omni 키와 같은 키입니다",
        ),
        (
            SettingsSection::CheatSheets,
            "cheatsheets",
            "toggle_cheatsheet",
            "settings-cheatsheets-enabled",
            "settings-toggle_cheatsheet-error:Omni 키와 같은 키입니다",
        ),
        (
            SettingsSection::ChatMacros,
            "chat_macros",
            "fast_travel",
            "settings-chat_macros-enabled",
            "settings-fast_travel-error:Omni 키와 같은 키입니다",
        ),
    ] {
        let source =
            format!("[{table}]\nenabled = false\n[hotkeys]\nomni = 'F8'\n{binding} = 'F8'\n");
        let (mut opened, _dir, _) = open_pending_on(&source, section);
        assert!(!opened.shows(error));
        opened.click(switch);
        assert!(opened.shows(error), "{table}");

        assert!(opened.shows("settings-apply-disabled"));
    }
}

#[test]
fn settings_sections_have_ordered_labels_and_round_trip_tokens() {
    let (opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    let positions = [
        "settings-group-기본",
        "settings-section-일반",
        "settings-section-고급",
        "settings-group-기능",
        "settings-section-액트 가이드",
        "settings-section-지도 정보",
        "settings-section-맵핑 트래커",
        "settings-section-치트시트",
        "settings-section-성유 / 감정",
        "settings-section-룬 닌자",
        "settings-section-채팅 매크로",
        "settings-section-검색 목록",
    ]
    .map(|section| opened.cx.debug_bounds(section).unwrap().top());
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    for (section, token) in [
        (SettingsSection::General, "general"),
        (SettingsSection::Advanced, "advanced"),
        (SettingsSection::Guide, "guide"),
        (SettingsSection::MapInfo, "map-info"),
        (SettingsSection::MapTracker, "map-tracker"),
        (SettingsSection::CheatSheets, "cheatsheets"),
        (SettingsSection::Anoints, "anoints"),
        (SettingsSection::RuneNinja, "rune-ninja"),
        (SettingsSection::ChatMacros, "chat-macros"),
        (SettingsSection::SearchStrings, "search-strings"),
    ] {
        assert_eq!(section.token(), token);
        assert_eq!(SettingsSection::from_token(token), Some(section));
    }
    assert_eq!(SettingsSection::from_token("unknown"), None);
    assert_eq!(SettingsSection::from_token("hotkeys"), None);
}

#[test]
fn mixed_button_navigation_preserves_the_character_condition_draft() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(820.)));
    opened.cx.run_until_parked();
    opened.click("settings-guide-tab-character");
    let bandit = "character-condition-알리라";
    let nav = opened
        .cx
        .debug_bounds("settings-section-고급")
        .unwrap()
        .center();
    let modifiers = Modifiers::default();
    let has_bandit_draft = |opened: &mut Opened| {
        let center = opened.cx.debug_bounds(bandit).unwrap().center();
        opened.cx.update(|window, _| {
            let center = center.scale(window.scale_factor());
            let selected = gpui::Background::from(exile_app::ui::theme::ACCENT_BG);
            window
                .painted_quads()
                .iter()
                .any(|quad| quad.background == selected && quad.bounds.contains(&center))
        })
    };
    assert!(!has_bandit_draft(&mut opened));
    opened.click(bandit);
    opened.cx.simulate_mouse_move(nav, None, modifiers);
    assert!(has_bandit_draft(&mut opened));

    for (down, up) in [
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
    ] {
        opened.cx.simulate_mouse_down(nav, down, modifiers);
        opened.cx.simulate_mouse_up(nav, up, modifiers);
        assert!(has_bandit_draft(&mut opened));
        assert!(!opened.shows("settings-game_exe_names"));
    }
    opened.cx.simulate_click(nav, modifiers);
    assert!(opened.shows("settings-game_exe_names"));
    opened.click("settings-section-액트 가이드");
    assert!(!opened.shows(bandit));
    opened.click("settings-guide-tab-character");
    assert!(!has_bandit_draft(&mut opened));
}

#[test]
fn gems_modal_read_only_rows_emit_nothing() {
    let settings = SettingsStore::new(
        Settings::default(),
        "settings.toml".into(),
        "search_strings.toml".into(),
        |_| Ok(()),
    );
    let mut o = open_with_slots(
        settings,
        SettingsSection::Guide,
        vec![],
        Game::Poe1,
        None,
        false,
    );
    o.cx.simulate_resize(gpui::size(gpui::px(850.), gpui::px(820.)));
    o.cx.run_until_parked();
    o.click("settings-guide-tab-character");
    o.click("character-open-gems");
    assert!(o.shows("character-gems-readonly"));
    let _sub = o.cx.update(|_, cx| {
        cx.subscribe(
            &o.character,
            |_, event: &exile_app::ui::character_settings::CharacterEvent, _| panic!("{event:?}"),
        )
    });
    o.click("character-gem-acquired-Metadata/Items/Gems/SkillGemFlameWall");
    o.click("character-gem-choice-Metadata/Items/Gems/SkillGemFlameWall-제외");
    assert!(o.shows("character-gems-modal"));
}

#[test]
fn guide_rename_close_warns_for_a_changed_name_only() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.session.update(opened.cx, |model, cx| {
        model.session.rename_slot(1, "Original guide").unwrap();
        cx.notify();
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.click("settings-close");
    assert!(
        opened.shows("settings-close-warning"),
        "clearing the name is an edit"
    );
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-keep");
    opened.click("character-rename-cancel");

    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("x");
    opened.cx.simulate_keystrokes("backspace");
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn guide_rename_survives_a_settings_section_change() {
    use exile_app::ui::character_settings::CharacterEvent;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let renamed = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&renamed);
    let _subscription = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, _| {
            if let CharacterEvent::Rename { slot, name } = event {
                sink.borrow_mut().push((*slot, name.clone()));
            }
        })
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("Edited guide");
    opened.click("settings-section-고급");
    opened.click("settings-close");
    assert!(
        opened.shows("settings-close-warning"),
        "switching sections must keep the unsubmitted name"
    );
    opened.click("settings-close-keep");
    opened.click("settings-copy_wait_ms-plus");
    assert!(opened.shows("settings-apply-disabled"));
    assert!(opened.shows("settings-apply-guide-name-dirty"));
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide-tab-character");
    assert!(renamed.borrow().is_empty());
    opened.click("character-rename-save");
    assert!(opened.shows("settings-apply"));

    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("Discarded guide");
    opened.click("settings-close");
    opened.click("settings-close-discard");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
    assert_eq!(
        renamed.borrow().as_slice(),
        [(1, "Edited guide".to_owned())]
    );
}

#[test]
fn guide_rename_survives_switching_between_slots() {
    use exile_app::ui::character_settings::CharacterEvent;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.session.update(opened.cx, |model, cx| {
        model.session.rename_slot(1, "First guide").unwrap();
        assert_eq!(model.session.add_slot().unwrap(), 2);
        model.session.rename_slot(2, "Second guide").unwrap();
        model.session.select_slot(1).unwrap();
        cx.notify();
    });
    let session = opened.session.downgrade();
    let _subscription = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, cx| {
            session
                .update(cx, |model, cx| {
                    match event {
                        CharacterEvent::Select(slot) => model.session.select_slot(*slot).unwrap(),
                        CharacterEvent::Rename { slot, name } => {
                            model.session.rename_slot(*slot, name).unwrap();
                        }
                        _ => return,
                    }
                    cx.notify();
                })
                .unwrap();
        })
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    assert!(opened.shows("character-rename-save"));
    assert!(opened.shows("character-rename-cancel"));
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("Edited first guide");
    opened.click("character-slot-2");
    assert!(opened.shows("character-slot-rail-2"));
    assert!(
        opened.shows("character-rename-save"),
        "selecting another guide must keep the edited name"
    );
    assert!(opened.shows("character-rename-cancel"));
    right_click(&mut opened, "character-slot-2");
    assert!(!opened.shows("settings-menu-rename"));

    opened.click("character-slot-1");
    opened.click("character-rename-input");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("character-slot-rail-1"));
    assert!(opened.shows("character-slot-name-1:1. Edited first guide"));

    right_click(&mut opened, "character-slot-2");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input(" cancelled");
    opened.click("character-rename-cancel");
    assert!(opened.shows("character-slot-rail-1"));
    assert!(opened.shows("character-slot-name-2:2. Second guide"));

    right_click(&mut opened, "character-slot-2");
    opened.click("settings-menu-rename");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("Edited second guide");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows("character-slot-rail-1"));
    assert!(opened.shows("character-slot-name-2:2. Edited second guide"));
}

#[test]
fn guide_rename_is_discarded_when_its_slot_number_is_reused() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.session.update(opened.cx, |model, cx| {
        assert_eq!(model.session.add_slot().unwrap(), 2);
        cx.notify();
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("Old draft");
    opened.click("settings-section-고급");

    opened.session.update(opened.cx, |model, cx| {
        let epoch = model.session.slot_epoch(1);
        model.session.delete_slot(1).unwrap();
        assert_eq!(model.session.add_slot().unwrap(), 1);
        model.session.rename_slot(1, "Replacement guide").unwrap();
        model.session.select_slot(2).unwrap();
        assert_ne!(model.session.slot_epoch(1), epoch);
        cx.notify();
    });
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide-tab-character");
    assert!(
        !opened.shows("character-rename"),
        "a replacement guide must not get the deleted guide's draft"
    );
    assert!(opened.shows("character-slot-name-1:1. Replacement guide"));
    opened.click("settings-close");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn guide_rename_survives_a_pob_import_into_the_same_slot() {
    use exile_app::slots::{ImportTarget, ImportedPob};
    use exile_core::guide::Bandit;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    let mut pob = exile_core::pob::parse(raw, &pack).unwrap();
    pob.bandit = Bandit::Alira;
    let token = opened.session.update(opened.cx, |model, _| {
        assert_ne!(model.session.active_state().conditions.bandit, pob.bandit);
        model.session.begin_import(ImportTarget::Current).unwrap()
    });
    opened.click("settings-guide-tab-character");
    right_click(&mut opened, "character-slot-1");
    opened.click("settings-menu-rename");
    opened.cx.simulate_input("Edited guide");

    opened.session.update(opened.cx, |model, cx| {
        assert!(model.session.finish_import(
            token,
            Ok(ImportedPob {
                raw: raw.into(),
                pob
            }),
            "synthetic"
        ));
        assert_eq!(model.session.slot_epoch(1), Some(token.epoch));
        cx.notify();
    });
    opened.click("settings-close");
    assert!(
        opened.shows("settings-close-warning"),
        "a PoB import into the same guide must keep the edited name"
    );
}

#[test]
fn guide_slot_menu_clears_last_occupied_slot_and_disables_clear_when_blank() {
    use exile_app::ui::character_settings::CharacterEvent;

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide-tab-character");
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    let session = opened.session.clone();
    let _sub = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, cx| {
            if let CharacterEvent::Delete(slot) = event {
                session.update(cx, |model, cx| {
                    model.session.delete_slot(*slot).unwrap();
                    cx.notify();
                });
            }
        })
    });
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-disabled:비우기 (길게 누르기)"));
    hold_open_menu(&mut opened, "settings-menu-delete-disabled", 500);
    assert!(opened.shows("settings-menu"));
    close_menu(&mut opened);

    opened.session.update(opened.cx, |model, cx| {
        model.session.rename_slot(1, "Synthetic guide").unwrap();
        cx.notify();
    });
    opened.cx.run_until_parked();
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-hold:비우기 (길게 누르기)"));
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("settings-menu"));
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-disabled:비우기 (길게 누르기)"));
}

#[test]
fn guide_slot_menu_cancels_clear_hold_when_background_import_changes_it_to_delete() {
    use exile_app::{
        slots::{ImportTarget, ImportedPob},
        ui::character_settings::CharacterEvent,
    };

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide-tab-character");
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    let _sub = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, |_, event: &CharacterEvent, _| {
            assert!(!matches!(event, CharacterEvent::Delete(_)));
        })
    });
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
    let imported = ImportedPob {
        raw: raw.into(),
        pob: exile_core::pob::parse(raw, &pack).unwrap(),
    };
    let (token, generation) = opened.session.update(opened.cx, |model, cx| {
        model.session.rename_slot(1, "Synthetic guide").unwrap();
        let token = model.session.begin_import(ImportTarget::New).unwrap();
        cx.notify();
        (token, model.session.view_generation())
    });
    opened.cx.run_until_parked();
    right_click(&mut opened, "character-slot-1");
    assert!(opened.shows("settings-menu-delete-hold:비우기 (길게 누르기)"));
    let selector = "settings-menu-delete-hold";
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    let modifiers = Modifiers::default();
    opened
        .cx
        .simulate_mouse_down(position, MouseButton::Left, modifiers);
    assert!(opened.shows("settings-menu-delete-fill"));
    opened.session.update(opened.cx, |model, cx| {
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        assert_eq!(model.session.view_generation(), generation);
        cx.notify();
    });
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-menu-delete-fill"));
    assert!(opened.shows("settings-menu-delete-hold:삭제 (길게 누르기)"));
    advance(&mut opened, 500);
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, modifiers);
    assert!(opened.shows("settings-menu"));
}

#[test]
fn guide_tabs_preserve_the_condition_draft_and_gem_filter() {
    use exile_app::slots::{ImportTarget, ImportedPob};

    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.cx.simulate_scale_factor_change(1.);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(620.)));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack =
        exile_core::datapack::DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
    opened.session.update(opened.cx, |model, cx| {
        let raw = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
        let imported = ImportedPob {
            raw: raw.into(),
            pob: exile_core::pob::parse(raw, &pack).unwrap(),
        };
        let token = model.session.begin_import(ImportTarget::Current).unwrap();
        assert!(
            model
                .session
                .finish_import(token, Ok(imported), "synthetic")
        );
        model
            .session
            .set_acquired(
                &"Metadata/Items/Gems/SupportGemAddedLightningDamage".into(),
                true,
            )
            .unwrap();
        cx.notify();
    });
    opened.cx.run_until_parked();

    assert!(opened.shows("settings-guide-fade-plus"));
    opened.click("settings-guide-tab-character");
    assert!(!opened.shows("settings-guide-tab-gems"));
    let card = opened.cx.debug_bounds("character-active-guide").unwrap();
    let add = opened.cx.debug_bounds("character-add-guide").unwrap();
    assert!(
        opened.cx.debug_bounds("character-slot-1").unwrap().bottom() <= card.top()
            && card.contains(
                &opened
                    .cx
                    .debug_bounds("character-conditions-section")
                    .unwrap()
                    .center()
            )
            && add.bottom() <= opened.cx.debug_bounds("character-slot-1").unwrap().top()
    );
    assert!(add.right() <= gpui::px(780.));
    assert!(opened.shows("character-menu-hint"));
    for selector in [
        "character-duplicate-guide",
        "character-copy-pob",
        "character-reset-progress",
        "character-rename-start",
        "character-delete-1",
    ] {
        assert!(!opened.shows(selector), "{selector}");
    }
    let import = opened.cx.debug_bounds("character-import-pob").unwrap();
    assert!(
        import.left() >= card.left()
            && import.right() <= card.right()
            && import.top() >= card.top()
            && import.bottom() <= card.bottom()
            && import.right() <= gpui::px(780.)
    );
    assert!(!opened.shows("character-controls-scrollbar"));

    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(820.)));
    opened.cx.run_until_parked();
    opened.click("character-condition-알리라");
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    assert!(opened.shows("character-gems-modal"));
    assert!(opened.shows("character-gems-count:1/40"));
    let acquired = "character-gem-Metadata/Items/Gems/SupportGemAddedLightningDamage";
    let missing = "character-gem-Metadata/Items/Gems/SkillGemFlameWall";
    assert!(opened.shows(acquired));

    opened.click("character-gem-filter-true");
    assert!(!opened.shows(acquired));
    assert!(opened.shows(missing));
    opened.cx.deactivate_window();
    assert!(opened.shows("character-gems-modal"));
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-guide-tab-general");
    assert!(opened.shows("settings-guide-fade-plus"));
    opened.click("settings-guide-tab-character");
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    opened.click("character-modal-close");
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    assert!(!opened.shows(acquired));
    assert!(opened.shows(missing));
    opened.click("character-gem-filter-false");
    assert!(opened.shows(acquired));
    use exile_app::ui::character_settings::CharacterEvent;
    let session = opened.session.downgrade();
    let _sub = opened.cx.update(|_, cx| {
        cx.subscribe(&opened.character, move |_, event: &CharacterEvent, cx| {
            session
                .update(cx, |m, cx| {
                    if let CharacterEvent::Acquired(id, value) = event {
                        m.session.set_acquired(id, *value).unwrap();
                    } else if let CharacterEvent::Choice(id, choice) = event {
                        m.session.set_gem_choice(id, *choice).unwrap();
                    } else {
                        panic!("{event:?}");
                    }
                    cx.notify();
                })
                .unwrap();
        })
    });
    opened.click("character-gem-acquired-Metadata/Items/Gems/SkillGemFlameWall");
    assert!(opened.shows("character-gems-count:2/40"));
    opened.click("character-modal-close");
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.shows("character-conditions-cancel"));
    opened.click("character-open-gems");
    opened.click("character-gem-choice-Metadata/Items/Gems/SkillGemFlameWall-제외");
    assert!(opened.shows("character-gems-count:1/39"));
    assert!(opened.shows("character-gems-modal"));
    opened.cx.simulate_click(
        gpui::point(gpui::px(5.), gpui::px(5.)),
        Modifiers::default(),
    );
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.shows("character-gems-summary:1/39"));
    opened.click("character-open-gems");
    opened.session.update(opened.cx, |m, cx| {
        m.session.add_slot().unwrap();
        cx.notify();
    });
    opened.cx.run_until_parked();
    assert!(!opened.shows("character-gems-modal"));
    assert!(opened.shows("character-gems-empty-pob"));
    assert!(!opened.shows("character-open-gems"));
}

#[test]
fn zone_layout_can_share_split_and_clear_without_changing_hint() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    record(&mut opened, "settings-zone_layout", "f3");
    assert!(opened.shows("settings-recording"));
    assert!(opened.shows("settings-recording-conflict:이전 단계"));
    assert!(opened.shows("settings-zone_layout-value:Tab"));
    opened.cx.simulate_keystrokes("f6");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-apply"));
    record(&mut opened, "settings-guide_hint", "f6");
    assert!(opened.shows("settings-apply"));
    assert!(!opened.shows("settings-zone_layout-clear"));
    opened.click("settings-zone_layout");
    assert!(opened.shows("settings-recording"));
    opened.click("settings-zone_layout-clear");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-zone_layout-value:(없음)"));
    assert!(opened.shows("settings-guide_hint-value:F6"));
}

#[test]
fn clicking_a_key_field_records_next_key_and_shows_apply_band() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    record(&mut opened, "settings-guide_next", "f6");
    assert!(opened.shows("settings-guide_next-value:F6"));
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-section-고급");
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_next-value:F6"));
}

#[test]
fn escape_cancels_recording_keeps_value() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording"));
    assert_recording_consumes(&mut opened, "escape", false);
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-guide_next-value:F4"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn game_passive_tree_records_escape() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    record(&mut opened, "settings-game_passive_tree", "escape");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-game_passive_tree-value:Esc"));
}

#[test]
fn clicking_outside_cancels_recording() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording"));
    opened.click("settings-section-액트 가이드");
    assert!(!opened.shows("settings-recording"));
    opened.cx.simulate_keystrokes("f6");
    assert!(opened.shows("settings-guide_next-value:F4"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn recording_suppresses_settings_close_hotkey() {
    let (mut opened, _dir, _) = open_pending("[hotkeys]\ntoggle_settings = \"F10\"\n");
    opened.click("settings-section-액트 가이드");
    opened.click("settings-guide_next");
    assert!(opened.shows("settings-recording"));
    assert_recording_consumes(&mut opened, "f10", true);
    assert!(opened.shows("settings-recording"));
    assert_recording_consumes(&mut opened, "up", false);
    assert!(opened.shows("settings-unsupported-key"));
    assert!(opened.shows("settings-recording"));
    assert_recording_consumes(&mut opened, "f10", false);
    assert!(opened.events.borrow().is_empty());
    assert!(opened.shows("settings-recording-conflict:설정 창"));
    assert!(!opened.shows("settings-unsupported-key"));
    assert!(opened.shows("settings-guide_next-value:F4"));
}

#[test]
fn conflicting_key_stays_in_the_recording_modal() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-일반");
    record(&mut opened, "settings-omni", "q");
    assert!(opened.shows("settings-recording"));
    assert!(opened.shows("settings-recording-conflict:트리 도식의 Q"));
    assert!(!opened.shows("settings-omni-error:트리 도식의 Q과(와) 같은 키입니다"));
    assert!(!opened.shows("settings-apply-band"));
    opened.click("settings-record-cancel");
    assert!(!opened.shows("settings-recording"));
    assert!(opened.events.borrow().is_empty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        DEFAULT_SETTINGS_TOML
    );
}

#[test]
fn recording_modal_titles_the_action_and_offers_clear_only_with_a_key() {
    let (mut opened, _dir, _) = open_pending("[hotkeys]\nuniversal = \"F8\"\n");
    opened.click("settings-section-액트 가이드");
    opened.click("settings-toggle_guide_select");
    assert!(opened.shows("settings-recording-title:슬롯 선택"));
    assert!(!opened.shows("settings-toggle_guide_select-clear"));
    opened.click("settings-record-cancel");
    opened.click("settings-section-검색 목록");
    opened.click("settings-universal");
    assert!(opened.shows("settings-recording-title:범용 목록"));
    assert!(opened.shows("settings-universal-clear"));
}

#[test]
fn clear_sets_optional_hotkey_to_none() {
    let (mut opened, _dir, _) = open_pending("[hotkeys]\nuniversal = \"F8\"\n");
    opened.click("settings-section-검색 목록");
    assert!(opened.shows("settings-universal-value:F8"));
    assert!(!opened.shows("settings-universal-clear"));
    opened.click("settings-universal");
    opened.click("settings-record-cancel");
    assert!(opened.shows("settings-universal-value:F8"));
    opened.click("settings-universal");
    opened.click("settings-universal-clear");
    assert!(opened.shows("settings-universal-value:(없음)"));
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_next"));
    assert!(!opened.shows("settings-guide_next-clear"));
}

#[test]
fn enter_in_the_alarm_preset_input_adds_the_preset() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Qol);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));

    opened.click("qol-preset-input");
    opened.cx.simulate_input("7");
    assert!(!opened.shows("qol-delete-preset-7"));
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("qol-delete-preset-7"));

    opened.cx.simulate_input("8");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("qol-delete-preset-8"));
    assert!(!opened.shows("qol-delete-preset-78"));
}

#[test]
fn qol_edits_notes_and_alarm_presets_and_blocks_disabled_controls() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Qol);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));
    assert!(!opened.shows("settings-section-qol-off"));

    opened.click("qol-add-tab");
    opened.click("qol-title");
    opened.cx.simulate_keystrokes("ctrl-a");
    opened.cx.simulate_input("준비");
    opened.click("qol-add-line");
    opened.click("qol-line-1");
    opened.cx.simulate_input("장비 확인");
    right_click(&mut opened, "qol-tab-1");
    opened.cx.run_until_parked();
    opened.click("settings-menu-pin");
    assert!(opened.shows("qol-tab-1-pinned"));
    opened.click("qol-tab-0");
    assert!(!opened.shows("qol-line-1"));
    opened.click("qol-tab-1");
    assert!(opened.shows("qol-line-1"));
    assert!(opened.shows("qol-tab-title:준비"));
    assert!(opened.shows("qol-line-value:장비 확인"));
    assert!(opened.shows("qol-tab-1-pinned"));

    opened.click("qol-preset-input");
    opened.cx.simulate_input("7");
    opened.click("qol-add-preset");
    assert!(opened.shows("qol-delete-preset-7"));
    opened.click("qol-delete-preset-7");
    assert!(!opened.shows("qol-delete-preset-7"));
    opened.click("qol-delete-preset-1");
    assert!(!opened.shows("qol-delete-preset-1"));
    opened.click("qol-reset-presets");
    assert!(opened.shows("qol-delete-preset-1"));

    opened.click("settings-notepad_enabled");
    assert!(!opened.shows("settings-section-qol-off"));
    opened.click("settings-toggle_notepad-value:(없음)");
    assert!(!opened.shows("settings-recording"));
    opened.click("qol-add-tab");
    assert!(!opened.shows("qol-tab-2"));
    right_click(&mut opened, "qol-tab-1");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-menu-pin-disabled"));
    assert!(opened.shows("settings-menu-delete-disabled"));
    close_menu(&mut opened);
    assert!(opened.shows("qol-tab-1-pinned"));
    opened.click("qol-line-1");
    opened.cx.simulate_input("차단");
    assert!(opened.shows("qol-line-value:장비 확인"));

    opened.click("settings-alarm_enabled");
    assert!(opened.shows("settings-section-qol-off"));
    opened.click("settings-toggle_alarm-value:(없음)");
    assert!(!opened.shows("settings-recording"));
    opened.click("qol-delete-preset-1");
    assert!(opened.shows("qol-delete-preset-1"));
    opened.click("settings-notepad_enabled");
    assert!(!opened.shows("settings-section-qol-off"));
    opened.click("qol-delete-line-1");
    assert!(!opened.shows("qol-line-1"));
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    right_click(&mut opened, "qol-tab-1");
    opened.cx.run_until_parked();
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("qol-tab-1"));
}

#[test]
fn anoints_settings_displays_loaded_recipe_count() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(exile_core::anoints::VENDOR_PATH);
    std::fs::create_dir(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        r#"{"amulets":{"Ward":{"recipe":"1,2,3","stats":["Life"]}},"rings":[]}"#,
    )
    .unwrap();
    let mut opened = open_configured_with_fonts(
        SettingsStore::new(
            Settings::default(),
            dir.path().join("settings.toml"),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        ),
        SettingsSection::Anoints,
        Vec::new(),
        Game::Poe1,
        Some(dir.path().to_path_buf()),
    );
    assert!(opened.shows("settings-anoints-data:레시피 1개"));
}

#[test]
fn anoints_settings_switch_off_badge_hotkey_and_missing_vendor_status() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Anoints);
    assert!(opened.shows(
        "settings-anoints-data:데이터 팩에 성유 / 감정 자료가 없습니다 (vendor/anoints.json)"
    ));
    assert!(!opened.shows("settings-section-anoints-off"));
    opened.click("settings-anoints-enabled");
    assert!(opened.shows("settings-section-anoints-off"));
    opened.click("settings-toggle_anoints-value:(없음)");
    assert!(!opened.shows("settings-recording"));
    opened.click("settings-anoints-enabled");
    opened.click("settings-toggle_anoints-value:(없음)");
    assert!(opened.shows("settings-recording"));
}

#[test]
fn essence_tooltip_toggle_is_blocked_while_cheatsheets_are_disabled() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::CheatSheets);
    opened.click("settings-cheatsheets-enabled");
    opened.click("settings-essence_tooltip");
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-cheatsheets-enabled");
    assert!(!opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-essence_tooltip");
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.cheatsheets.enabled);
    assert!(!saved.cheatsheets.essence_tooltip);
}

#[test]
fn map_tracker_display_and_tracking_toggles_save() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    opened.click("settings-hide_when_paused");
    opened.click("settings-track_side_areas");
    opened.click("settings-mechanic-harvest:true");
    opened.click("settings-mechanic-blight:true");
    opened.click("settings-mechanic-blight:false");
    assert!(opened.shows("settings-mechanic-blight:true"));
    assert!(opened.shows("settings-mechanic-harvest:false"));
    assert!(opened.shows("settings-change-count:변경 3개"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.map_tracker.hide_when_paused);
    assert!(!saved.map_tracker.track_side_areas);
    assert_eq!(saved.map_tracker.untracked_mechanics, ["harvest"]);
}

#[test]
fn map_notes_card_adds_removes_and_edits_past_run_notes() {
    use exile_app::ui::map_tracker::MapNoteAction;
    use exile_core::map_tracker::{MapNote, MapRunRecord};

    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    assert!(opened.shows("settings-map-notes"));
    let run = |started_at: &str, note: &str| MapRunRecord {
        started_at: started_at.into(),
        area_id: "MapSynthetic".into(),
        name: "견본 지도".into(),
        level: 80,
        elapsed_secs: 75,
        deaths: 0,
        portals: 1,
        mechanics: Vec::new(),
        note: note.into(),
    };
    let view = opened.view.clone();
    opened.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.set_map_notes(
                true,
                vec![MapNote {
                    text: "키락".into(),
                    runs_left: None,
                }],
                vec![
                    run("2026-01-01T00:00:02Z", ""),
                    run("2026-01-01T00:00:01Z", "보스"),
                ],
                cx,
            )
        })
    });
    opened.cx.run_until_parked();
    let notes = |opened: &Opened| -> Vec<MapNoteAction> {
        opened
            .events
            .borrow()
            .iter()
            .filter_map(|event| match event {
                SettingsEvent::MapNote(action) => Some(action.clone()),
                SettingsEvent::Changed(_)
                | SettingsEvent::Close
                | SettingsEvent::Calibrate { .. } => None,
            })
            .collect()
    };

    opened.click("settings-map-note-input");
    opened.cx.simulate_input("2#보스");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    opened.click("settings-map-note-remove:키락");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-map-run-input"));
    opened.click("settings-map-run-edit-1");
    opened.cx.run_until_parked();
    opened.click("settings-map-run-input");
    opened.cx.simulate_keystrokes("end");
    opened.cx.simulate_input(" 처치");
    opened.click("settings-map-run-save");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-map-run-input"));
    assert_eq!(
        notes(&opened),
        [
            MapNoteAction::Add("2#보스".into()),
            MapNoteAction::Remove("키락".into()),
            MapNoteAction::EditRun {
                started_at: "2026-01-01T00:00:01Z".into(),
                area_id: "MapSynthetic".into(),
                note: "보스 처치".into(),
            },
        ]
    );
    assert!(opened.changes().is_empty(), "메모는 설정 변경이 아니다");
}

#[test]
fn map_notes_follow_the_running_tracker_not_the_saved_or_draft_settings() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    let view = opened.view.clone();
    opened.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.set_map_notes(false, Vec::new(), Vec::new(), cx)
        })
    });
    opened.cx.run_until_parked();
    opened.click("settings-map-note-input");
    opened.cx.simulate_input("보스");
    opened.cx.simulate_keystrokes("enter");
    opened.click("settings-map-note-add");
    opened.cx.run_until_parked();
    assert!(
        !opened
            .events
            .borrow()
            .iter()
            .any(|event| matches!(event, SettingsEvent::MapNote(_))),
        "설정은 켜져 있어도 실행 중인 트래커가 꺼져 있으면 받지 않는다"
    );
}

#[test]
fn portal_reminder_key_records_and_saves() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    assert!(opened.shows("settings-portal_reminder-value:(없음)"));
    record(&mut opened, "settings-portal_reminder", "t");
    assert!(opened.shows("settings-portal_reminder-value:T"));
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        saved.hotkeys.portal_reminder,
        Some(Hotkey::parse("T").unwrap())
    );
}

#[test]
fn map_info_recall_hold_toggle_saves_and_follows_the_module_switch() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    assert!(opened.shows("settings-map_info_recall-value:(없음)"));
    opened.click("settings-map_info-enabled");
    opened.click("settings-recall_hold");
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-map_info-enabled");
    opened.click("settings-recall_hold");
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.map_info.enabled);
    assert!(!saved.map_info.recall_hold);
}

#[test]
fn disabled_map_tracker_blocks_display_and_tracking_toggles() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapTracker);
    opened.click("settings-map_tracker-enabled");
    assert!(opened.shows("settings-change-count:변경 1개"));
    for toggle in [
        "settings-hide_when_paused",
        "settings-track_side_areas",
        "settings-mechanic-harvest:true",
        "settings-portal_reminder",
    ] {
        opened.click(toggle);
        assert!(opened.shows("settings-change-count:변경 1개"));
    }

    opened.click("settings-map_tracker-enabled");
    assert!(!opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-hide_when_paused");
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-track_side_areas");
    assert!(opened.shows("settings-change-count:변경 2개"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.map_tracker.enabled);
    assert!(saved.map_tracker.hide_when_paused);
    assert!(!saved.map_tracker.track_side_areas);
}

#[test]
fn disabling_map_info_restores_last_valid_threshold_and_allows_apply() {
    let (mut opened, _dir, path) =
        open_pending_on("[map_info]\nmin_quantity = 60\n", SettingsSection::MapInfo);
    let input = settings_edit_input(&mut opened, SettingKey::MapInfoMinQuantity);
    for value in ["72", "1000", ""] {
        input.update(opened.cx, |input, cx| input.set_text(value, cx));
        opened.cx.run_until_parked();
    }
    assert!(!opened.shows("settings-apply"));
    opened.click("settings-map_info-enabled");
    assert_eq!(
        input.read_with(opened.cx, |input, _| input.text().to_owned()),
        "72"
    );
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(!saved.map_info.enabled);
    assert_eq!(saved.map_info.min_quantity, 72);
}

#[test]
fn map_info_threshold_error_sits_under_its_own_input() {
    for (key, column, error) in [
        (
            SettingKey::MapInfoMinQuantity,
            "settings-min_quantity",
            "settings-min_quantity-error:0~999 사이여야 합니다",
        ),
        (
            SettingKey::MapInfoMinRarity,
            "settings-min_rarity",
            "settings-min_rarity-error:0~999 사이여야 합니다",
        ),
        (
            SettingKey::MapInfoMinPackSize,
            "settings-min_pack_size",
            "settings-min_pack_size-error:0~999 사이여야 합니다",
        ),
    ] {
        let (mut opened, _dir, _) =
            open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
        settings_edit_input(&mut opened, key)
            .update(opened.cx, |input, cx| input.set_text("1000", cx));
        opened.cx.run_until_parked();

        let input = opened.cx.debug_bounds(column).unwrap();
        let error = opened.cx.debug_bounds(error).unwrap();
        let mods = opened.cx.debug_bounds("settings-map-mod-card").unwrap();
        assert!(error.top() >= input.bottom(), "{column}");
        assert!(error.bottom() <= mods.top(), "{column}");
        assert!(error.left() <= input.center().x && input.center().x <= error.right());
    }
}

#[test]
fn map_info_threshold_steppers_share_a_row_and_save() {
    let (mut opened, _dir, path) =
        open_pending_on("[map_info]\nmin_quantity = 998\n", SettingsSection::MapInfo);
    let plus = [
        "settings-min_quantity-plus",
        "settings-min_rarity-plus",
        "settings-min_pack_size-plus",
    ];
    assert!(opened.shows("settings-min_rarity"));
    let [quantity, rarity, pack] =
        plus.map(|selector| opened.cx.debug_bounds(selector).unwrap().center());
    assert_eq!(quantity.y, rarity.y);
    assert_eq!(rarity.y, pack.y);
    assert!(quantity.x < rarity.x && rarity.x < pack.x);

    opened.click("settings-map_info-enabled");
    for selector in [
        "settings-min_quantity-plus-disabled",
        "settings-min_rarity-plus-disabled",
        "settings-min_pack_size-plus-disabled",
    ] {
        assert!(opened.shows(selector), "{selector}");
        opened.click(selector);
    }
    assert!(opened.shows("settings-change-count:변경 1개"));
    opened.click("settings-map_info-enabled");
    for selector in plus {
        opened.click(selector);
    }
    assert_eq!(
        settings_edit_input(&mut opened, SettingKey::MapInfoMinQuantity)
            .read_with(opened.cx, |input, _| input.text().to_owned()),
        "999"
    );
    assert!(opened.shows("settings-min_quantity-plus-disabled"));
    settings_edit_input(&mut opened, SettingKey::MapInfoMinPackSize)
        .update(opened.cx, |input, cx| input.set_text("37", cx));
    opened.cx.run_until_parked();
    opened.click("settings-min_pack_size-plus");
    opened.click("settings-min_rarity-minus");
    assert_eq!(
        settings_edit_input(&mut opened, SettingKey::MapInfoMinRarity)
            .read_with(opened.cx, |input, _| input.text().to_owned()),
        "0"
    );
    opened.click("settings-min_rarity-plus");
    assert!(opened.shows("settings-change-count:변경 3개"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.map_info.min_quantity, 999);
    assert_eq!(saved.map_info.min_rarity, 5);
    assert_eq!(saved.map_info.min_pack_size, 42);
}

#[test]
fn map_tracker_section_records_and_clears_its_hotkey() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-맵핑 트래커");
    assert!(opened.shows("settings-toggle_map_tracker-value:(없음)"));
    record(&mut opened, "settings-toggle_map_tracker", "f8");
    assert!(opened.shows("settings-toggle_map_tracker-value:F8"));
    assert!(opened.shows("settings-change-count:변경 1개"));

    opened.click("settings-toggle_map_tracker");
    opened.click("settings-toggle_map_tracker-clear");
    assert!(opened.shows("settings-toggle_map_tracker-value:(없음)"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn timing_steps_by_ten_and_stops_at_range_end() {
    let (mut opened, _dir, _) = open_pending("[timing]\ncopy_wait_ms = 0\n");
    opened.click("settings-section-고급");
    opened.click("settings-omni_long_press_ms-plus");
    opened.click("settings-guide_hint_hold_ms-plus");
    assert!(opened.shows("settings-guide_hint_hold_ms-value:210"));
    assert!(opened.shows("settings-omni_long_press_ms-value:210"));
    assert!(opened.shows("settings-copy_wait_ms-minus-disabled"));
    opened.click("settings-copy_wait_ms-minus-disabled");
    assert!(opened.shows("settings-copy_wait_ms-value:0"));
    assert!(opened.shows("settings-change-count:변경 2개"));
}

#[test]
fn revert_restores_base() {
    let (mut opened, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-일반");
    record(&mut opened, "settings-omni", "f9");
    assert!(opened.shows("settings-omni-value:F9"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    opened.click("settings-revert");
    assert!(!opened.shows("settings-close-warning"));
    assert!(opened.shows("settings-omni-value:CapsLock"));
    assert!(!opened.shows("settings-apply-band"));
}

const CHAT_MACRO_SETTINGS: &str = "[chat_macros]\nfast_travel = ['guild', 'heist']\n";
const HOTKEY_RESET: &str = "settings-hotkeys-reset";
const EXE_ADD: &str = "settings-game_exe_names-add";
const EXE_ADD_DISABLED: &str = "settings-game_exe_names-add-disabled";
const CUSTOM_TIMING_AND_MACROS: &str = concat!(
    "[timing]\ncopy_wait_ms = 170 # custom timing\n",
    "[chat_macros]\nfast_travel = ['guild', 'heist']\n",
    "custom = ['/afk test', '/dnd test']\n",
);

#[test]
fn restoring_hotkeys_cancels_recording_and_saves_only_on_apply() {
    let source = format!(
        "[hotkeys]\nguide_prev = 'F4'\nguide_hint = ''\ntoggle_settings = 'F10'\nfast_travel = 'F7'\n{CUSTOM_TIMING_AND_MACROS}"
    );
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::Guide);
    assert!(opened.shows("settings-apply-disabled"));
    assert!(opened.shows("settings-guide_prev-value:F4"));
    assert!(opened.shows("settings-guide_hint-value:(없음)"));
    opened.click("settings-section-채팅 매크로");
    assert!(opened.shows("settings-fast_travel-value:F7"));
    opened.click("settings-section-일반");
    opened.click("settings-omni");
    assert!(opened.shows("settings-recording"));

    opened.click("settings-record-cancel");
    assert!(!opened.shows(HOTKEY_RESET));
    opened.click("settings-section-고급");
    opened.click(HOTKEY_RESET);
    assert!(!opened.shows("settings-recording"));
    assert!(opened.shows("settings-hotkeys-reset-disabled"));
    opened.click("settings-section-일반");
    assert!(opened.shows("settings-toggle_settings-value:(없음)"));
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_prev-value:F3"));
    assert!(opened.shows("settings-guide_hint-value:Tab"));
    assert!(opened.shows("settings-zone_layout-value:Tab"));
    opened.click("settings-section-고급");
    assert!(opened.shows("settings-copy_wait_ms-value:170"));
    opened.click("settings-section-채팅 매크로");
    assert!(opened.shows("settings-fast_travel-value:(없음)"));
    assert!(opened.shows("settings-fast_travel-1:heist"));
    assert!(opened.shows("settings-custom-0:/afk test"));
    assert!(opened.shows("settings-apply"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    opened.click("settings-revert");
    assert!(opened.shows("settings-fast_travel-value:F7"));
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_prev-value:F4"));
    assert!(opened.shows("settings-guide_hint-value:(없음)"));
    opened.click("settings-section-일반");
    assert!(opened.shows("settings-toggle_settings-value:F10"));
    assert!(opened.shows("settings-apply-disabled"));
    opened.click("settings-section-고급");
    opened.click(HOTKEY_RESET);
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        Settings::parse(&path, &saved).unwrap().hotkeys,
        Hotkeys::default()
    );
    assert!(saved.ends_with(CUSTOM_TIMING_AND_MACROS));
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)]
    );
}

#[test]
fn adding_and_reordering_an_executable_keeps_its_comma_on_apply() {
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    assert!(opened.shows(EXE_ADD_DISABLED));
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("  ");
    assert!(opened.shows(EXE_ADD_DISABLED));
    assert!(!opened.shows("settings-apply-band"));
    opened.cx.simulate_input("게임,테스트.exe  ");
    opened.click(EXE_ADD);
    assert!(opened.shows(EXE_ADD_DISABLED));
    assert!(opened.shows("settings-game_exe_names-1"));
    opened.drag(
        "settings-game_exe_names-1-handle",
        "settings-game_exe_names-0",
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_exe_names, ["게임,테스트.exe", "first.exe"]);
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)]
    );
}

#[test]
fn enter_in_the_executable_input_adds_it_like_the_add_button() {
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    let (mut opened, _dir, _path) = open_pending_on(source, SettingsSection::Advanced);
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("  ");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-game_exe_names-1"));
    opened.cx.simulate_input("second.exe");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-game_exe_names-1"));
    assert!(opened.shows(EXE_ADD_DISABLED));
}

#[test]
fn deleting_the_last_executable_disables_apply_and_revert_clears_the_add_input() {
    let source = "[paths]\ngame_exe_names = ['first.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    list_row_menu_click(&mut opened, "settings-game_exe_names-0", "delete");
    assert!(!opened.shows("settings-game_exe_names-0"));
    assert!(opened.shows("settings-game_exe_names-error:실행 파일 이름이 하나 이상 있어야 합니다"));
    opened.click("settings-apply-disabled");
    assert!(opened.outcomes.borrow().is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("unsubmitted.exe");
    assert!(opened.shows(EXE_ADD));
    opened.click("settings-revert");
    assert!(opened.shows("settings-game_exe_names-0"));
    assert!(opened.shows(EXE_ADD_DISABLED));
    assert!(!opened.shows("settings-apply-band"));
    let input = settings_edit_input(&mut opened, SettingKey::GameExeNames);
    assert!(input.read_with(opened.cx, |input, _| input.text().is_empty()));
}

#[test]
fn executable_list_ignores_non_left_clicks_and_active_composition() {
    let source = "[paths]\ngame_exe_names = ['first.exe', 'second.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("draft.exe");
    let input = settings_edit_input(&mut opened, SettingKey::GameExeNames);

    assert_settings_button_guards(&mut opened, EXE_ADD, &input, |opened| {
        assert!(!opened.shows("settings-apply-band"));
    });
    opened.cx.update(|window, cx| {
        window.focus(&input.read(cx).focus_handle(cx), cx);
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "명", None, window, cx);
        });
    });
    opened.cx.run_until_parked();
    assert!(input.read_with(opened.cx, |input, _| input.is_composing()));
    right_click(&mut opened, "settings-game_exe_names-0");
    assert!(!opened.shows("settings-menu"));
    opened.drag(
        "settings-game_exe_names-1-handle",
        "settings-game_exe_names-0",
    );
    assert!(input.read_with(opened.cx, |input, _| input.is_composing()));
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[test]
fn hotkey_restore_ignores_non_left_clicks_and_active_composition() {
    let source = format!("[hotkeys]\nguide_prev = 'F4'\n{CUSTOM_TIMING_AND_MACROS}");
    let (mut opened, _dir, path) = open_pending_on(&source, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    let input = settings_edit_input(&mut opened, SettingKey::CustomMacroCommands);
    assert_settings_button_guards(&mut opened, HOTKEY_RESET, &input, |opened| {
        assert!(opened.shows(HOTKEY_RESET));
        assert!(opened.shows("settings-change-count:변경 1개"));
        assert!(opened.shows("settings-apply-disabled"));
    });
    opened.click("settings-section-액트 가이드");
    assert!(opened.shows("settings-guide_prev-value:F4"));
    opened.click("settings-section-고급");
    assert!(opened.shows("settings-copy_wait_ms-value:180"));
    opened.click("settings-section-채팅 매크로");
    assert!(opened.shows("settings-custom-0:/afk test"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

fn settings_edit_input(opened: &mut Opened, key: SettingKey) -> Entity<TextInput> {
    opened
        .view
        .read_with(opened.cx, |view, _| view.edit_input(key).unwrap().clone())
}

fn assert_settings_button_guards(
    opened: &mut Opened,
    selector: &'static str,
    input: &Entity<TextInput>,
    assert_unchanged: impl Fn(&mut Opened),
) {
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    let modifiers = Modifiers::default();
    for (down, up) in [
        (MouseButton::Right, MouseButton::Right),
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
    ] {
        opened.cx.simulate_mouse_down(position, down, modifiers);
        opened.cx.simulate_mouse_up(position, up, modifiers);
        assert_unchanged(opened);
    }

    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    let mark = |window: &mut gpui::Window, cx: &mut gpui::App| {
        window.focus(&input.read(cx).focus_handle(cx), cx);
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "명", None, window, cx);
        });
    };
    for redraw in [false, true] {
        if redraw {
            opened.cx.update(mark);
            opened.cx.run_until_parked();
        }
        opened.cx.update(|window, cx| {
            if !redraw {
                mark(window, cx);
            }
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.default_prevented);
            assert!(!result.propagate);
            assert!(input.read(cx).is_composing());
        });
        input.update_in(opened.cx, |input, window, cx| {
            input.replace_text_in_range(None, "", window, cx);
        });
        opened.cx.run_until_parked();
        opened
            .cx
            .simulate_mouse_up(position, MouseButton::Left, modifiers);
        assert_unchanged(opened);
    }

    opened.cx.update(|window, cx| {
        let _ = window.dispatch_event(PlatformInput::MouseDown(down), cx);
        mark(window, cx);
        let _ = window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
        assert!(input.read(cx).is_composing());
    });
    opened.cx.run_until_parked();
    assert_unchanged(opened);
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_text_in_range(None, "", window, cx);
    });
    opened.cx.run_until_parked();
}

#[test]
fn chat_macro_rows_label_the_short_press_and_the_menu_entries() {
    let (mut opened, _dir, _) =
        open_pending_on(CUSTOM_TIMING_AND_MACROS, SettingsSection::ChatMacros);
    assert!(opened.shows("settings-fast_travel-hideout-role:짧게 누름"));
    assert!(opened.shows("settings-fast_travel-0-role:메뉴"));
    assert!(opened.shows("settings-fast_travel-1-role:메뉴"));
    assert!(opened.shows("settings-custom-0-role:짧게 누름"));
    assert!(opened.shows("settings-custom-1-role:메뉴"));
}

#[test]
fn moving_a_fast_travel_destination_updates_the_pending_order_and_reverts() {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    assert!(opened.shows("settings-fast_travel-0:guild"));
    assert!(opened.shows("settings-fast_travel-1:heist"));
    opened.drag(
        "settings-fast_travel-0-handle",
        "settings-fast_travel-1:heist",
    );
    assert!(opened.shows("settings-fast_travel-0:heist"));
    assert!(opened.shows("settings-fast_travel-1:guild"));
    assert!(opened.shows("settings-apply"));

    opened.click("settings-revert");
    assert!(opened.shows("settings-fast_travel-0:guild"));
    assert!(opened.shows("settings-fast_travel-1:heist"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn removing_a_fast_travel_destination_exposes_a_chip_that_appends_it() {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    assert!(!opened.shows("settings-fast_travel-add-guild"));
    list_row_menu_click(&mut opened, "settings-fast_travel-0:guild", "delete");
    assert!(!opened.shows("settings-fast_travel-0:guild"));
    assert!(opened.shows("settings-fast_travel-0:heist"));

    opened.click("settings-fast_travel-add-guild");
    assert!(opened.shows("settings-fast_travel-0:heist"));
    assert!(opened.shows("settings-fast_travel-1:guild"));
    assert!(!opened.shows("settings-fast_travel-add-guild"));
}

#[test]
fn adding_a_custom_macro_trims_the_draft_clears_it_and_persists_after_apply() {
    let (mut opened, _dir, path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click("settings-custom");
    opened.cx.simulate_input("  /oos  ");
    assert!(!opened.shows("settings-apply-band"));
    opened.click("settings-custom-add");
    assert!(opened.shows("settings-custom-2:/oos"));
    assert!(opened.shows("settings-custom-value:"));

    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::RestartStarted(SettingsSection::ChatMacros)]
    );
    opened.cx.update(|window, _| window.remove_window());
    let mut reopened = reopen_pending(&path, SettingsSection::ChatMacros);
    assert!(reopened.shows("settings-custom-2:/oos"));
    assert!(!reopened.shows("settings-apply-band"));
}

#[test]
fn enter_in_the_custom_macro_input_adds_the_command() {
    let (mut opened, _dir, _path) =
        open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click("settings-custom");
    opened.cx.simulate_input("  /oos  ");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-custom-2:/oos"));
    assert!(opened.shows("settings-custom-value:"));
}

#[test]
fn custom_macro_add_is_disabled_for_blank_drafts_and_at_nine_commands() {
    let source = concat!(
        "[chat_macros]\nfast_travel = []\n",
        "custom = ['/one', '/two', '/three', '/four', '/five', '/six', '/seven', '/eight']\n",
    );
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::ChatMacros);
    assert!(opened.shows("settings-custom-add-disabled"));
    assert!(!opened.shows("settings-custom-add-error"));
    opened.click("settings-custom");
    opened.cx.simulate_input("   ");
    assert!(opened.shows("settings-custom-add-disabled"));
    assert!(!opened.shows("settings-custom-add-error"));

    opened.cx.simulate_input("/nine");
    opened.click("settings-custom-add");
    assert!(opened.shows("settings-custom-8:/nine"));
    opened.click("settings-custom");
    opened.cx.simulate_input("/ten");
    assert!(opened.shows("settings-custom-add-disabled"));
    assert!(opened.shows("settings-custom-add-error"));
    opened.click("settings-custom-add-disabled");
    assert!(!opened.shows("settings-custom-9:/ten"));
    assert!(opened.shows("settings-custom-value:/ten"));
}

#[test]
fn custom_macro_add_ignores_mouse_down_during_composition() {
    assert_composing_macro_click_is_ignored(false);
}

#[test]
fn custom_macro_add_ignores_mouse_down_before_composition_redraw() {
    assert_composing_macro_click_is_ignored(true);
}

fn assert_composing_macro_click_is_ignored(before_redraw: bool) {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    opened.click("settings-custom");
    opened.cx.simulate_input("/oos");
    let position = opened
        .cx
        .debug_bounds("settings-custom-add")
        .unwrap()
        .center();
    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    };
    let draft = opened.view.read_with(opened.cx, |view, _| {
        view.edit_input(SettingKey::CustomMacroCommands)
            .unwrap()
            .clone()
    });
    opened.cx.update(|window, cx| {
        draft.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "명", None, window, cx);
        });
        if before_redraw {
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(!result.propagate);
        }
    });
    if !before_redraw {
        opened.cx.run_until_parked();
        assert!(opened.shows("settings-custom-add-disabled"));
        opened.cx.update(|window, cx| {
            let result = window.dispatch_event(PlatformInput::MouseDown(down), cx);
            assert!(!result.propagate);
        });
    }

    draft.update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-custom-add"));
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    assert!(opened.shows("settings-custom-0:/exit"));
    assert!(opened.shows("settings-custom-1:/dnd"));
    assert!(!opened.shows("settings-custom-2:/oos명"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn poe2_fast_travel_shows_only_hideout_and_guild_and_preserves_poe1_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let open = |settings| {
        open_configured_for_game(
            SettingsStore::new(
                settings,
                dir.path().join("settings.toml"),
                dir.path().join("search_strings.toml"),
                |_| Ok(()),
            ),
            SettingsSection::ChatMacros,
            Game::Poe2,
        )
    };
    let mut opened = open(Settings::default());
    assert!(opened.shows("settings-fast_travel-poe2-note"));
    assert!(opened.shows("settings-fast_travel-6:guild"));
    assert!(opened.shows("settings-fast_travel-6-role:메뉴"));
    assert!(opened.shows("settings-fast_travel-hideout-role:짧게 누름"));
    assert!(!opened.shows("settings-fast_travel-0:kingsmarch"));
    assert!(!opened.shows("settings-fast_travel-1:monastery"));
    assert!(!opened.shows("settings-fast_travel-2:menagerie"));
    assert!(!opened.shows("settings-fast_travel-3:heist"));
    assert!(!opened.shows("settings-fast_travel-4:sanctum"));
    assert!(!opened.shows("settings-fast_travel-5:delve"));
    assert!(!opened.shows("settings-fast_travel-6-handle"));
    right_click(&mut opened, "settings-fast_travel-6:guild");
    assert!(opened.shows("settings-menu-delete"));
    for selector in [
        "settings-menu-move-up",
        "settings-menu-move-down",
        "settings-menu-move-up-disabled",
        "settings-menu-move-down-disabled",
    ] {
        assert!(!opened.shows(selector));
    }
    opened.click("settings-menu-delete");
    assert!(opened.shows("settings-fast_travel-deleted"));
    assert!(opened.shows("settings-fast_travel-add-guild"));
    assert!(!opened.shows("settings-fast_travel-add-kingsmarch"));
    assert!(!opened.shows("settings-fast_travel-add-monastery"));
    assert!(!opened.shows("settings-fast_travel-add-menagerie"));
    assert!(!opened.shows("settings-fast_travel-add-heist"));
    assert!(!opened.shows("settings-fast_travel-add-sanctum"));
    assert!(!opened.shows("settings-fast_travel-add-delve"));
    opened.click("settings-fast_travel-undo");
    assert!(opened.shows("settings-fast_travel-6:guild"));
    right_click(&mut opened, "settings-fast_travel-6:guild");
    opened.click("settings-menu-delete");

    let path = dir.path().join("settings.toml");
    let saved = || Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    let defaults = Settings::default().chat_macros.fast_travel;
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    let deleted = saved();
    assert_eq!(deleted.chat_macros.fast_travel, &defaults[..6]);
    let mut opened = open(deleted);
    opened.click("settings-fast_travel-add-guild");
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(saved().chat_macros.fast_travel, defaults);
}

#[test]
fn map_mod_controls_list_the_current_games_rules_and_poe2_saves_preserve_map_info() {
    let source = concat!(
        "[debug]\npanel = false\n\n",
        "[map_info]\nenabled = true # 맵 설정\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();

    for game in [Game::Poe1, Game::Poe2] {
        let poe1 = game == Game::Poe1;
        let mut base = Settings::parse(&path, source).unwrap();
        base.game = game;
        let settings = SettingsStore::new(
            base,
            path.clone(),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(settings, SettingsSection::MapInfo, game);
        assert!(opened.shows("settings-section-지도 정보"));
        assert!(opened.shows("settings-map_info-enabled"));
        assert!(opened.shows(MAP_MOD_SEARCH));
        assert_eq!(opened.shows("map-mod-chip-crit-badge:주의"), poe1);
        assert_eq!(opened.shows("map-mod-chip-poe2_max_res-badge:치명"), !poe1);
        assert!(!opened.shows("settings-apply-band"));

        if game == Game::Poe2 {
            opened.click("settings-section-일반");
            assert!(opened.shows("settings-font-select"));
            assert!(!opened.shows("settings-font-input"));
            opened.click("settings-section-고급");
            opened.click("settings-panel");
            opened.click("settings-apply");
            opened.cx.run_until_parked();
            assert_eq!(
                opened.outcomes.borrow().as_slice(),
                [ApplyResult::RestartStarted(SettingsSection::Advanced)]
            );
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                source.replace("panel = false", "panel = true")
            );
        }
    }
}

#[test]
fn poe2_applies_unrelated_edits_and_preserves_map_thresholds() {
    let source = concat!(
        "[timing]\r\ncopy_wait_ms = 100 # 대기\r\n\r\n",
        "[map_info]\r\nenabled = true # 맵 설정\r\n",
        "min_rarity = 25 # 희귀도\r\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();
    let mut base = Settings::parse(&path, source).unwrap();
    base.game = Game::Poe2;
    let settings = SettingsStore::new(
        base,
        path.clone(),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured_for_game(settings, SettingsSection::Advanced, Game::Poe2);
    assert!(!opened.shows("settings-apply-band"));

    opened.click("settings-copy_wait_ms-plus");
    assert!(opened.shows("settings-apply"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)]
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        source.replace("copy_wait_ms = 100", "copy_wait_ms = 110")
    );
}

#[test]
fn map_mod_chips_cycle_independently_of_settings() {
    const REFLECT: &str = "map-mod-chip-reflect_phys";
    const REFLECT_CRITICAL: &str = "map-mod-chip-reflect_phys-badge:치명";
    const REFLECT_WARN: &str = "map-mod-chip-reflect_phys-badge:주의";
    const REFLECT_INFO: &str = "map-mod-chip-reflect_phys-badge:참고";
    const REFLECT_IGNORED: &str = "map-mod-chip-reflect_phys-badge:무해";
    let source = "# 설정 보존\n[map_info]\nenabled = true\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::MapInfo);
    assert!(opened.shows(REFLECT_CRITICAL));
    assert!(!opened.shows("settings-apply-band"));

    for badge in [
        REFLECT_IGNORED,
        REFLECT_INFO,
        REFLECT_WARN,
        REFLECT_CRITICAL,
    ] {
        opened.click(REFLECT);
        assert!(opened.shows(badge));
        assert!(!opened.shows("settings-apply-band"));
    }

    assert!(opened.shows("map-mod-chip-poison_bleed-badge:참고"));
    for badge in [
        "map-mod-chip-poison_bleed-badge:주의",
        "map-mod-chip-poison_bleed-badge:치명",
        "map-mod-chip-poison_bleed-badge:무해",
        "map-mod-chip-poison_bleed-badge:참고",
    ] {
        opened.click("map-mod-chip-poison_bleed");
        assert!(opened.shows(badge));
    }
    assert!(!opened.shows("settings-apply-band"));

    opened.click(REFLECT);
    assert!(opened.shows(REFLECT_IGNORED));
    right_click(&mut opened, REFLECT);
    assert!(opened.shows(REFLECT_CRITICAL));
    opened.click(REFLECT);
    opened.click("settings-map_info-enabled");
    assert!(opened.shows(REFLECT));
    assert!(opened.shows(MAP_MOD_SEARCH));
    opened.click("settings-revert");
    assert!(opened.shows(REFLECT_IGNORED));
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
}

fn right_click(opened: &mut Opened, selector: &'static str) {
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    opened
        .cx
        .simulate_mouse_down(position, MouseButton::Right, Modifiers::default());
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Right, Modifiers::default());
}

fn preset_chip(kind: &str, id: &str) -> &'static str {
    match (kind, id) {
        ("map", "default") => "settings-preset-map-chip-default",
        ("map", "p1") => "settings-preset-map-chip-p1",
        ("map", "p2") => "settings-preset-map-chip-p2",
        ("betrayal", "default") => "settings-preset-betrayal-chip-default",
        ("betrayal", "p1") => "settings-preset-betrayal-chip-p1",
        ("betrayal", "p2") => "settings-preset-betrayal-chip-p2",
        _ => panic!("unknown preset chip {kind}/{id}"),
    }
}

fn open_preset_menu(opened: &mut Opened, kind: &str, id: &str) {
    right_click(opened, preset_chip(kind, id));
    opened.cx.run_until_parked();
}

fn menu_click(opened: &mut Opened, kind: &str, id: &str, slug: &str) {
    open_preset_menu(opened, kind, id);
    opened.click(match slug {
        "duplicate" => "settings-menu-duplicate",
        "rename" => "settings-menu-rename",
        "delete" => "settings-menu-delete",
        _ => panic!("unknown menu action {slug}"),
    });
}

fn menu_hold(opened: &mut Opened, kind: &str, id: &str, slug: &str, ms: u64) {
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    open_preset_menu(opened, kind, id);
    let selector = match slug {
        "reset" => "settings-menu-reset-hold",
        "delete" => "settings-menu-delete-hold",
        _ => panic!("unknown hold action {slug}"),
    };
    hold_open_menu(opened, selector, ms);
}

fn hold_open_menu(opened: &mut Opened, selector: &'static str, ms: u64) {
    let position = opened.cx.debug_bounds(selector).unwrap().center();
    let modifiers = Modifiers::default();
    opened
        .cx
        .simulate_mouse_down(position, MouseButton::Left, modifiers);
    advance(opened, ms);
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, modifiers);
    opened.cx.run_until_parked();
}

fn close_menu(opened: &mut Opened) {
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-menu"));
}

fn open_map_overrides() -> (Opened, TempDir, PathBuf) {
    let (mut opened, dir, path) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    for chip in [
        MAP_MOD_PHYS,
        MAP_MOD_ELE,
        MAP_MOD_ELE,
        MAP_MOD_ELE,
        "map-mod-chip-less_leech_cap",
    ] {
        opened.click(chip);
    }
    (opened, dir, path)
}

const MAP_SETTINGS: &str = concat!(
    "[timing]\ncopy_wait_ms = 123 # 보존\n\n",
    "[map_info]\nenabled = true\n",
);
const MAP_MOD_COUNT_3: &str = "settings-map_info-override-count:변경한 위험도 3개";
const MAP_MOD_COUNT_0: &str = "settings-map_info-override-count:변경한 위험도 0개";
const MAP_MOD_SEARCH: &str = "settings-map_info-search";
const MAP_MOD_SEARCH_EMPTY: &str = "settings-map_info-search-empty";
const MAP_MOD_PHYS: &str = "map-mod-chip-reflect_phys";
const MAP_MOD_ELE: &str = "map-mod-chip-reflect_ele";

fn filter_map_mods(opened: &mut Opened, query: &str) {
    opened.click(MAP_MOD_SEARCH);
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    if !query.is_empty() {
        opened.cx.simulate_input(query);
    }
}

#[test]
fn returning_to_fonts_preserves_map_mod_search_composition_and_requires_a_left_click() {
    let (mut opened, _dir, _) = open_pending(MAP_SETTINGS);
    open_font_dropdown(&mut opened);
    let font_row = "settings-font-row:굴림";
    let position = opened.cx.debug_bounds(font_row).unwrap().center();
    let modifiers = Modifiers::default();
    for (down, up) in [
        (MouseButton::Left, MouseButton::Right),
        (MouseButton::Right, MouseButton::Left),
        (MouseButton::Right, MouseButton::Right),
    ] {
        opened.cx.simulate_mouse_down(position, down, modifiers);
        opened.cx.simulate_mouse_up(position, up, modifiers);
        assert!(opened.changes().is_empty());
    }

    opened.click("settings-section-지도 정보");
    opened.click(MAP_MOD_SEARCH);
    let position = opened
        .cx
        .debug_bounds("settings-section-일반")
        .unwrap()
        .center();
    let search = opened.view.read_with(opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    let down = MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    let mark = "없는 규칙";
    let start_composition = |window: &mut gpui::Window, cx: &mut gpui::App| {
        search.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, mark, None, window, cx);
        });
    };
    let check_mark = |opened: &mut Opened| {
        search.update_in(opened.cx, |input, window, cx| {
            assert_eq!(
                input.marked_text_range(window, cx),
                Some(0..mark.encode_utf16().count())
            );
            assert!(input.focus_handle(cx).is_focused(window));
        });
        assert!(opened.shows(MAP_MOD_SEARCH));
        assert!(opened.changes().is_empty());
    };
    for redraw in [false, true] {
        if redraw {
            opened.cx.update(start_composition);
            opened.cx.run_until_parked();
        }
        opened.cx.update(|window, cx| {
            if !redraw {
                start_composition(window, cx);
            }
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.default_prevented);
            assert!(!result.propagate);
        });
        opened
            .cx
            .simulate_mouse_up(position, MouseButton::Left, modifiers);
        check_mark(&mut opened);
        if redraw {
            opened
                .cx
                .simulate_mouse_down(position, MouseButton::Right, modifiers);
            opened
                .cx
                .simulate_mouse_up(position, MouseButton::Right, modifiers);
            check_mark(&mut opened);
        }
        search.update_in(opened.cx, |input, window, cx| {
            input.replace_text_in_range(None, "", window, cx);
        });
    }

    opened.cx.update(|window, cx| {
        let _ = window.dispatch_event(PlatformInput::MouseDown(down), cx);
        window.focus(&search.read(cx).focus_handle(cx), cx);
        start_composition(window, cx);
        let _ = window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
    });
    check_mark(&mut opened);
    search.update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.click("settings-section-일반");
    open_font_dropdown(&mut opened);
    opened.click(font_row);
    assert!(matches!(opened.changes().as_slice(), [live] if live.ui.font_family == "굴림"));
}

#[test]
fn map_mod_search_filters_committed_labels_ids_and_patterns_without_editing() {
    let (mut opened, _dir, path) = open_map_overrides();
    for query in [
        "  물리 피해 반사  ",
        "  ReFlEcT_PhYs  ",
        "  pHySiCaL tHoRnS  ",
        "몬스터가 받는 물리 피해의",
    ] {
        filter_map_mods(&mut opened, query);
        assert!(opened.shows(MAP_MOD_PHYS), "{query}");
        assert!(!opened.shows(MAP_MOD_ELE), "{query}");
        assert!(!opened.shows(MAP_MOD_SEARCH_EMPTY));
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));
    }

    filter_map_mods(&mut opened, "없는 규칙");
    opened.cx.simulate_keystrokes("enter");
    assert!(opened.shows(MAP_MOD_SEARCH_EMPTY));
    assert!(!opened.shows(MAP_MOD_PHYS));
    assert!(opened.shows(MAP_MOD_COUNT_3));
    assert!(!opened.shows("settings-apply-band"));
    assert!(opened.outcomes.borrow().is_empty());
    assert!(opened.changes().is_empty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), MAP_SETTINGS);

    filter_map_mods(&mut opened, "");
    assert!(opened.shows(MAP_MOD_PHYS));
    assert!(opened.shows(MAP_MOD_ELE));
    assert!(!opened.shows(MAP_MOD_SEARCH_EMPTY));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn build_dependent_map_mods_are_grouped_first_until_searching() {
    const BUILD: &str = "settings-map-mod-heading:빌드마다 다른 모드";
    const ALL: &str = "settings-map-mod-heading:모든 모드";
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    let build = opened.cx.debug_bounds(BUILD).unwrap();
    let all = opened.cx.debug_bounds(ALL).unwrap();
    let hexproof = opened.cx.debug_bounds("map-mod-chip-hexproof").unwrap();
    let leech_cap = opened
        .cx
        .debug_bounds("map-mod-chip-less_leech_cap")
        .unwrap();
    assert!(build.bottom() <= hexproof.top() && hexproof.bottom() <= all.top());
    assert!(all.bottom() <= leech_cap.top());

    filter_map_mods(&mut opened, "reflect_");
    assert!(!opened.shows(BUILD));
    assert!(!opened.shows(ALL));
    assert!(opened.shows(MAP_MOD_PHYS));
}

#[test]
fn map_mod_search_composition_keeps_committed_matches_and_blocks_mutations() {
    let (mut opened, _dir, _) = open_map_overrides();
    filter_map_mods(&mut opened, "reflect_");
    let search = opened.view.read_with(opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    assert_eq!(
        search.read_with(opened.cx, |input, _| input.text().to_owned()),
        "reflect_"
    );
    let modifiers = Modifiers::default();
    for selector in [
        MAP_MOD_PHYS,
        "settings-preset-map-chip-default",
        "settings-map_info-enabled",
    ] {
        let position = opened.cx.debug_bounds(selector).unwrap().center();
        let down = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };

        search.update_in(opened.cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(Some(0..8), "없는 규칙", None, window, cx);
        });
        opened.cx.run_until_parked();
        assert!(opened.shows(MAP_MOD_PHYS));
        assert!(opened.shows(MAP_MOD_ELE));
        assert!(!opened.shows(MAP_MOD_SEARCH_EMPTY));
        opened.cx.update(|window, cx| {
            let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
            assert!(result.default_prevented);
            assert!(!result.propagate);
            assert!(search.read(cx).focus_handle(cx).is_focused(window));
        });
        search.update_in(opened.cx, |input, window, cx| {
            input.replace_text_in_range(None, "reflect_", window, cx);
        });
        opened
            .cx
            .simulate_mouse_up(position, MouseButton::Left, modifiers);
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));

        opened.cx.update(|window, cx| {
            let _ = window.dispatch_event(PlatformInput::MouseDown(down), cx);
            window.focus(&search.read(cx).focus_handle(cx), cx);
            search.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(Some(0..8), "없는 규칙", None, window, cx);
            });
            let _ = window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    modifiers,
                    click_count: 1,
                }),
                cx,
            );
        });
        opened.cx.run_until_parked();
        assert!(opened.shows(MAP_MOD_PHYS));
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));
        search.update_in(opened.cx, |input, window, cx| {
            input.unmark_text(window, cx);
        });
        opened.cx.run_until_parked();
        assert!(opened.shows(MAP_MOD_SEARCH_EMPTY));
        assert!(opened.shows(MAP_MOD_COUNT_3));
        assert!(!opened.shows("settings-apply-band"));
        filter_map_mods(&mut opened, "reflect_");
    }
}

#[test]
fn map_mod_reset_updates_the_preset_without_applying_settings() {
    let (mut opened, _dir, path) = open_map_overrides();
    let overridden_badges = [
        "map-mod-chip-less_leech_cap-badge:치명",
        "map-mod-chip-reflect_ele-badge:주의",
        "map-mod-chip-reflect_phys-badge:무해",
    ];
    assert!(opened.shows("settings-map_info-override-count"));
    assert!(opened.shows(MAP_MOD_COUNT_3));
    for badge in overridden_badges {
        assert!(opened.shows(badge));
    }

    menu_hold(&mut opened, "map", "default", "reset", 500);
    assert!(!opened.shows("settings-menu"));
    assert!(opened.shows(MAP_MOD_COUNT_0));
    open_preset_menu(&mut opened, "map", "default");
    assert!(opened.shows("settings-menu-reset-disabled"));
    close_menu(&mut opened);
    for badge in [
        "map-mod-chip-less_leech_cap-badge:주의",
        "map-mod-chip-reflect_ele-badge:치명",
        "map-mod-chip-reflect_phys-badge:치명",
    ] {
        assert!(opened.shows(badge));
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), MAP_SETTINGS);

    assert!(!opened.shows("settings-apply-band"));
    assert!(opened.outcomes.borrow().is_empty());
}

#[test]
fn map_mod_reset_and_chips_ignore_non_left_clicks_and_composition() {
    let (mut opened, _dir, _) = open_map_overrides();
    let modifiers = Modifiers::default();
    for (selector, buttons) in [
        (
            "settings-preset-map-chip-default",
            [MouseButton::Middle, MouseButton::Middle],
        ),
        (
            "map-mod-chip-reflect_phys",
            [MouseButton::Middle, MouseButton::Middle],
        ),
    ] {
        let position = opened.cx.debug_bounds(selector).unwrap().center();
        for button in buttons {
            opened.cx.simulate_mouse_down(position, button, modifiers);
            opened.cx.simulate_mouse_up(position, button, modifiers);
            assert!(opened.shows(MAP_MOD_COUNT_3));
            assert!(!opened.shows("settings-apply-band"));
        }

        let down = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };
        for before_redraw in [true, false] {
            opened.cx.update(|window, cx| {
                opened.input.update(cx, |input, cx| {
                    input.replace_and_mark_text_in_range(None, "명", None, window, cx);
                });
                if before_redraw {
                    let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
                    assert!(result.default_prevented);
                    assert!(!result.propagate);
                }
            });
            if !before_redraw {
                opened.cx.run_until_parked();
                opened.cx.update(|window, cx| {
                    let result = window.dispatch_event(PlatformInput::MouseDown(down.clone()), cx);
                    assert!(result.default_prevented);
                    assert!(!result.propagate);
                });
            }
            opened
                .cx
                .simulate_mouse_up(position, MouseButton::Left, modifiers);
            assert!(opened.shows(MAP_MOD_COUNT_3));
            assert!(!opened.shows("settings-apply-band"));
            opened
                .input
                .update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
            opened.cx.run_until_parked();
        }
    }
}

#[test]
fn apply_writes_only_changed_keys_and_emits_restart() {
    let source = "# 설정 보존\n[timing]\ncopy_wait_ms = 100 # 대기\npaste_delay_ms = 100\n";
    let (mut opened, _dir, path) = open_pending(source);
    opened.click("settings-section-고급");
    opened.click("settings-copy_wait_ms-plus");
    assert!(opened.events.borrow().is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "# 설정 보존\n[timing]\ncopy_wait_ms = 110 # 대기\npaste_delay_ms = 100\n"
    );
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)]
    );
}

#[test]
fn apply_failure_shows_error_in_band_and_no_event() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-고급");
    opened.click("settings-copy_wait_ms-plus");
    std::fs::write(&path, "[broken").unwrap();
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-apply-band"));
    assert!(opened.shows("settings-apply-error"));
    assert!(!opened.shows("settings-close-warning"));
    assert!(opened.view.read_with(opened.cx, |view, _| {
        view.apply_save_error()
            .unwrap()
            .starts_with("설정 파일을 해석하지 못했습니다 (")
    }));
    assert!(opened.events.borrow().is_empty());
    assert!(matches!(
        opened.outcomes.borrow().as_slice(),
        [ApplyResult::SaveFailed(_)]
    ));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "[broken");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
}

#[test]
fn spawn_failure_rebases_editor_before_correction_and_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let source = "[timing]\ncopy_wait_ms = 100 # kept\npaste_delay_ms = 100\n";
    std::fs::write(&path, source).unwrap();
    static ATTEMPTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut opened = open_configured(
        SettingsStore::new(
            Settings::default(),
            path.clone(),
            dir.path().join("search_strings.toml"),
            |_| {
                if ATTEMPTS.fetch_add(1, Ordering::Relaxed) == 0 {
                    Err(std::io::Error::other("spawn failed"))
                } else {
                    Ok(())
                }
            },
        ),
        SettingsSection::Advanced,
    );
    opened.click("settings-copy_wait_ms-plus");
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[timing]\ncopy_wait_ms = 110 # kept\npaste_delay_ms = 100\n"
    );
    assert!(opened.shows("settings-change-count:변경 0개"));
    assert!(opened.shows("settings-apply-error"));
    assert!(opened.shows("settings-apply-disabled"));
    opened.view.read_with(opened.cx, |view, _| {
        assert_eq!(view.apply_save_error(), Some("저장됨 | 직접 재시작 필요"));
    });
    opened.click("settings-close");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
    assert!(!opened.shows("settings-close-warning"));
    opened.click("settings-copy_wait_ms-minus");
    opened.click("settings-paste_delay_ms-plus");
    assert!(opened.shows("settings-change-count:변경 2개"));
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "[timing]\ncopy_wait_ms = 100 # kept\npaste_delay_ms = 110\n"
    );
    assert_eq!(
        opened.outcomes.borrow().as_slice(),
        [
            ApplyResult::RestartFailed,
            ApplyResult::RestartStarted(SettingsSection::Advanced)
        ]
    );
}

#[test]
fn closing_discards_pending() {
    let (mut opened, _dir, path) = open_pending(DEFAULT_SETTINGS_TOML);
    opened.click("settings-section-액트 가이드");
    record(&mut opened, "settings-guide_next", "f6");
    assert!(!opened.cx.simulate_close());
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    edit_path(&mut opened, SettingKey::LogFile, "new-client.txt");
    assert!(!opened.shows("settings-close-warning"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    assert!(!opened.cx.simulate_close());
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-discard");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
    opened.cx.update(|window, _| window.remove_window());
    let mut reopened = reopen_pending(&path, SettingsSection::Guide);
    assert!(reopened.shows("settings-guide_next-value:F4"));
    assert!(!reopened.shows("settings-apply-band"));
}

#[test]
fn close_ignores_mixed_buttons_and_active_composition() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    let close = "settings-close";
    opened.click(close);
    assert!(opened.shows("settings-close-warning"));
    let input = settings_edit_input(&mut opened, SettingKey::PasteDelayMs);
    assert_settings_button_guards(&mut opened, close, &input, |opened| {
        assert!(opened.events.borrow().is_empty());
    });

    opened.click(close);
    assert!(opened.shows("settings-close-warning"));
    let position = opened.cx.debug_bounds(close).unwrap().center();
    let modifiers = Modifiers::default();
    opened.cx.update(|window, cx| {
        let _ = window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "명", None, window, cx);
        });
        let _ = window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                modifiers,
                click_count: 1,
            }),
            cx,
        );
        assert!(input.read(cx).is_composing());
    });
    opened.cx.run_until_parked();
    assert!(opened.events.borrow().is_empty());
}

fn open_search() -> (Opened, TempDir, PathBuf) {
    open_search_with("")
}

fn open_search_with(extra: &str) -> (Opened, TempDir, PathBuf) {
    let (mut opened, dir, settings_path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::General);
    let path = settings_path.with_file_name("search_strings.toml");
    std::fs::write(
        &path,
        format!(
            r#"
[[list]]
id = "vendor"
name = "Original"

[[list.entry]]
name = "Tier"
template = "tier:{{n}}"
n = {{ start = 2, min = 1, max = 10 }}
{extra}
"#
        ),
    )
    .unwrap();
    opened.click("settings-section-검색 목록");
    opened.cx.run_until_parked();
    (opened, dir, path)
}

#[test]
fn context_regression_delete_child_preserves_the_list_editor() {
    let (mut opened, _dir, _) = open_search_with(
        r#"
[[list.entry]]
name = "Survivor"
strings = ["keep"]
"#,
    );
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.click("search-list-0");
    edit_search(&mut opened, "search-list-name", "List draft");
    right_click(&mut opened, "search-entry-0");
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("search-entry-1"));
    assert!(opened.shows("search-list-name"));
    assert!(!opened.shows("search-entry-name"));
    search_input(&mut opened, "search-list-name")
        .read_with(opened.cx, |input, _| assert_eq!(input.text(), "List draft"));
}

#[test]
fn context_regression_duplicate_inactive_list_preserves_the_active_entry() {
    let (mut opened, _dir, _) = open_search_with(
        r#"
[[list]]
id = "second"
name = "Second"

[[list.entry]]
name = "Active entry"
strings = ["first string", "active string"]
"#,
    );
    opened.click("search-list-1");
    opened.click("search-entry-0");
    opened.click("search-string-1");
    let active_string = search_input(&mut opened, "search-string-input-1");
    let active_bounds = opened.cx.debug_bounds("search-value").unwrap();
    edit_search(&mut opened, "search-entry-name", "Active draft");
    right_click(&mut opened, "search-list-0");
    opened.click("settings-menu-duplicate");
    opened.click("search-add-list-submit");
    assert!(opened.shows("search-list-2"));
    assert!(opened.shows("search-entry-editor"));
    search_input(&mut opened, "search-entry-name").read_with(opened.cx, |input, _| {
        assert_eq!(input.text(), "Active draft")
    });
    assert_eq!(
        search_input(&mut opened, "search-string-input-1"),
        active_string
    );
    assert_eq!(opened.cx.debug_bounds("search-value"), Some(active_bounds));
    right_click(&mut opened, "search-list-1");
    assert!(opened.shows("settings-menu-title:Original 사본"));
}

#[test]
fn context_regression_add_list_draft_disables_duplicate() {
    let (mut opened, _dir, _) = open_search();
    opened.click("search-add-list");
    edit_search(&mut opened, "search-new-id", "custom");
    edit_search(&mut opened, "search-new-name", "Custom draft");
    right_click(&mut opened, "search-list-0");
    assert!(opened.shows("settings-menu-duplicate-disabled"));
    opened.click("settings-menu-duplicate-disabled");
    for (field, expected) in [
        ("search-new-id", "custom"),
        ("search-new-name", "Custom draft"),
    ] {
        search_input(&mut opened, field)
            .read_with(opened.cx, |input, _| assert_eq!(input.text(), expected));
    }
}

#[test]
fn context_regression_preset_draft_allows_chat_macro_menu() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    menu_click(&mut opened, "map", "default", "rename");
    assert!(opened.shows("settings-preset-map-name"));
    opened.click("settings-section-채팅 매크로");
    right_click(&mut opened, "settings-fast_travel-0:kingsmarch");
    assert!(opened.shows("settings-menu-delete"));
}

#[test]
fn context_regression_deactivation_cancels_a_deferred_search_menu() {
    let (mut opened, _dir, _) = open_search();
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.click("search-list-0");
    opened.click("search-list-name");
    let input = search_input(&mut opened, "search-list-name");
    let position = opened.cx.debug_bounds("search-list-0").unwrap().center();
    opened.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "draft", None, window, cx);
            assert!(input.is_composing());
        });
        window.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: MouseButton::Right,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        input.update(cx, |input, cx| input.unmark_text(window, cx));
    });
    opened.cx.deactivate_window();
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    advance(&mut opened, 100);
    advance(&mut opened, 100);
    assert!(!opened.shows("settings-menu"));
    right_click(&mut opened, "search-list-0");
    assert!(opened.shows("settings-menu"));
}

#[gpui::test]
fn search_editor_remains_visible_at_max_font_size() {
    let (opened, _dir, _path) = open_search();
    let scale = opened.cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        cx.refresh_windows();
        window.scale_factor()
    });
    let (width, height) = SettingsWindow::content_size(48);
    opened.cx.simulate_resize(gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    ));
    opened.cx.run_until_parked();
    let content = opened.cx.debug_bounds("search-editor").unwrap();
    let editor = opened.cx.debug_bounds("search-entry-editor").unwrap();
    assert!(
        editor.size.width >= content.size.width * 0.5,
        "{content:?} {editor:?}"
    );
    assert!(editor.left() >= content.left() && editor.right() <= content.right());
    assert!(editor.size.height > gpui::px(0.));
}

fn cramp(opened: &mut Opened) -> gpui::Size<gpui::Pixels> {
    let scale = opened.cx.update(|window, cx| {
        cx.global_mut::<Theme>().font_size = 48;
        cx.refresh_windows();
        window.scale_factor()
    });
    let size = gpui::size(gpui::px(1920. / scale), gpui::px(1040. / scale));
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked();
    size
}

fn scroll_page(opened: &mut Opened, size: gpui::Size<gpui::Pixels>) {
    opened.cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(size.width * 0.5, size.height * 0.2),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-5000.))),
        ..Default::default()
    });
    opened.cx.run_until_parked();
}

#[gpui::test]
fn search_lists_stay_reachable_at_max_font_size_on_a_small_screen() {
    let (mut opened, _dir, _path) = open_search();
    let size = cramp(&mut opened);
    let copy = opened.cx.debug_bounds("search-copy-expression").unwrap();
    let editor = opened.cx.debug_bounds("search-entry-editor").unwrap();
    assert!(copy.right() <= editor.right(), "{copy:?} {editor:?}");
    let entries = opened.cx.debug_bounds("search-entries").unwrap();
    assert!(entries.size.height >= copy.size.height, "{entries:?}");

    scroll_page(&mut opened, size);
    let footer = opened.cx.debug_bounds("search-save").unwrap();
    for selector in ["search-add-strings", "search-add-template"] {
        let button = opened.cx.debug_bounds(selector).unwrap();
        assert!(button.bottom() <= footer.top(), "{selector} {button:?}");
        assert!(button.right() <= editor.left(), "{selector} {button:?}");
    }
}

#[gpui::test]
fn map_info_stays_reachable_at_max_font_size_on_a_small_screen() {
    let (mut opened, _dir, _path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::MapInfo);
    let (width, height) = SettingsWindow::content_size(14);
    let scale = opened.cx.update(|window, _| window.scale_factor());
    opened.cx.simulate_resize(gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    ));
    opened.cx.run_until_parked();
    let window_size = gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    );
    scroll_page(&mut opened, window_size);
    let list = opened.cx.debug_bounds("settings-map-mod-list").unwrap();
    assert!(
        list.top() >= gpui::px(0.) && list.bottom() <= window_size.height,
        "{list:?}"
    );

    let size = cramp(&mut opened);
    let stepper = opened
        .cx
        .debug_bounds("settings-min_pack_size-plus")
        .unwrap();
    assert!(stepper.right() <= size.width, "{stepper:?}");
    scroll_page(&mut opened, size);
    let list = opened.cx.debug_bounds("settings-map-mod-list").unwrap();
    assert!(list.size.height >= stepper.size.height * 2., "{list:?}");
    assert!(
        list.top() >= gpui::px(0.) && list.bottom() <= size.height,
        "{list:?}"
    );
}

fn search_input(opened: &mut Opened, id: &str) -> Entity<TextInput> {
    opened
        .view
        .read_with(opened.cx, |view, _| view.search_input(id).unwrap().clone())
}

fn edit_search(opened: &mut Opened, id: &str, value: &str) {
    let input = search_input(opened, id);
    input.update(opened.cx, |input, cx| input.set_text(value, cx));
    opened.cx.run_until_parked();
}

#[test]
fn clean_search_reload_reads_external_changes_on_the_first_click() {
    let (mut opened, _dir, path) = open_search();
    let name = search_input(&mut opened, "search-list-name");
    let source = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, source.replace("Original", "External")).unwrap();
    opened.click("search-reload");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "External"));
}

#[test]
fn dirty_search_reload_keeps_edits_until_confirmed_and_other_actions_disarm_it() {
    let (mut opened, _dir, _path) = open_search();
    opened.click("search-list-0");
    let name = search_input(&mut opened, "search-list-name");
    edit_search(&mut opened, "search-list-name", "Draft");
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "Draft"));

    right_click(&mut opened, "search-list-0");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    assert!(opened.shows("settings-menu-delete-hold"));
    close_menu(&mut opened);
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));

    edit_search(&mut opened, "search-list-name", "New draft");
    assert!(!opened.shows("search-reload-warning"));
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "New draft"));
    opened.click("search-reload");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    name.read_with(opened.cx, |input, _| assert_eq!(input.text(), "Original"));
}

#[test]
fn invalid_search_number_requires_reload_confirmation_even_with_a_clean_draft() {
    let (mut opened, _dir, _path) = open_search();
    let start = search_input(&mut opened, "search-n-start");
    edit_search(&mut opened, "search-n-start", "-");
    assert!(!opened.shows("search-dirty"));
    opened.click("search-reload");
    assert!(opened.shows("search-reload-warning"));
    start.read_with(opened.cx, |input, _| assert_eq!(input.text(), "-"));
    opened.click("search-reload");
    opened.cx.run_until_parked();
    assert!(!opened.shows("search-reload-warning"));
    start.read_with(opened.cx, |input, _| assert_eq!(input.text(), "2"));
}

#[test]
fn closing_with_search_edits_warns_on_each_tab_and_search_actions_disarm_close() {
    let (mut opened, _dir, _path) = open_search();
    opened.click("search-list-0");
    edit_search(&mut opened, "search-list-name", "Draft");
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    right_click(&mut opened, "search-list-0");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-close-warning"));
    close_menu(&mut opened);
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());

    opened.click("settings-section-일반");
    assert!(!opened.shows("settings-close-warning"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-discard");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn restart_apply_ignores_a_press_before_composition_redraw() {
    use exile_core::settings::SettingKey;

    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    opened.click("settings-copy_wait_ms");
    let input = opened.view.read_with(opened.cx, |view, _| {
        view.edit_input(SettingKey::CopyWaitMs).unwrap().clone()
    });
    let position = opened.cx.debug_bounds("settings-apply").unwrap().center();
    opened.cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(Some(0..3), "110", None, window, cx);
        });
        let down = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        let result = window.dispatch_event(PlatformInput::MouseDown(down), cx);
        assert!(!result.propagate);
    });
    input.update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-apply"));
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());

    assert!(opened.outcomes.borrow().is_empty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        DEFAULT_SETTINGS_TOML
    );
}

#[test]
fn guide_picture_sliders_change_independently_in_ten_percent_steps() {
    let (mut opened, _dir, _path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    assert!(opened.shows("settings-layout_scale-value:70%"));
    assert!(opened.shows("settings-hint_scale-value:70%"));
    for (fraction, value) in [
        (0.23, "settings-layout_scale-value:60%"),
        (0., "settings-layout_scale-value:50%"),
    ] {
        opened.click_slider("settings-layout_scale-slider", fraction);
        assert!(opened.shows(value));
        assert!(opened.shows("settings-hint_scale-value:70%"));
    }
    for (fraction, value) in [
        (0.57, "settings-hint_scale-value:80%"),
        (0.83, "settings-hint_scale-value:90%"),
        (1., "settings-hint_scale-value:100%"),
    ] {
        opened.click_slider("settings-hint_scale-slider", fraction);
        assert!(opened.shows(value));
        assert!(opened.shows("settings-layout_scale-value:50%"));
    }
    for stepper in [
        "settings-layout_scale-minus",
        "settings-layout_scale-minus-disabled",
        "settings-layout_scale-plus",
        "settings-hint_scale-minus",
        "settings-hint_scale-plus",
        "settings-hint_scale-plus-disabled",
    ] {
        assert!(!opened.shows(stepper), "{stepper}");
    }
    assert!(opened.shows("settings-apply"));
}

#[test]
fn guide_picture_size_rows_fit_the_content_at_the_default_window_size() {
    let (opened, _dir, _path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    let cx = opened.cx;
    let scale = cx.update(|window, _| window.scale_factor());
    let (width, height) = SettingsWindow::content_size(14);
    assert_eq!((width, height), (780, 620));
    cx.simulate_resize(gpui::size(
        gpui::px(width as f32 / scale),
        gpui::px(height as f32 / scale),
    ));
    cx.run_until_parked();

    let content = cx.debug_bounds("settings-picture-card").unwrap();
    let rows = [
        [
            "settings-layout_scale-slider",
            "settings-layout_scale-value:70%",
        ],
        [
            "settings-hint_scale-slider",
            "settings-hint_scale-value:70%",
        ],
    ]
    .map(|selectors| selectors.map(|selector| cx.debug_bounds(selector).unwrap()));
    for [slider, value] in &rows {
        assert!(slider.left() - content.left() > gpui::px(100. / scale));
        assert!(slider.right() < value.left());
        assert!(value.right() <= content.right());
        let offset = f32::from(slider.center().y - value.center().y) * scale;
        assert!(offset.abs() <= 1., "label offset {offset}");
    }
    let pitch = f32::from(rows[1][1].center().y - rows[0][1].center().y) * scale;
    assert!((37. ..=40.).contains(&pitch), "row pitch {pitch}");
}

#[test]
fn client_path_input_accepts_composition() {
    let (mut opened, _dir, path) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-lookahead_steps-plus");
    opened.click("settings-section-고급");
    assert!(!opened.shows("settings-apply-disabled"));
    opened.click("settings-log_file");
    let input = opened.view.read_with(opened.cx, |view, _| {
        view.edit_input(exile_core::settings::SettingKey::LogFile)
            .unwrap()
            .clone()
    });
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert!(input.read_with(opened.cx, |input, _| input.is_composing()));
    assert!(opened.shows("settings-apply-disabled"));
    opened.click("settings-apply-disabled");
    assert!(opened.events.borrow().is_empty());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        DEFAULT_SETTINGS_TOML
    );

    input.update_in(opened.cx, |input, window, cx| {
        input.replace_text_in_range(None, "게임.log", window, cx);
    });
    advance(&mut opened, 300);
    assert_eq!(
        input.read_with(opened.cx, |input, _| input.text().to_owned()),
        "게임.log"
    );
    assert!(opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-apply-disabled"));
    assert!(opened.shows("settings-change-count:변경 2개"));
    opened.click("settings-log_file");
    opened.cx.simulate_keystrokes("end");
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "끝", None, window, cx);
    });
    opened.click("settings-section-일반");
    assert!(opened.shows("settings-log_file"));
    assert!(opened.shows("settings-apply-disabled"));
    assert!(input.read_with(opened.cx, |input, _| input.is_composing()));
    input.update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.click("settings-section-일반");
    assert!(!opened.shows("settings-apply-disabled"));
    opened.click("settings-section-고급");
    input.read_with(opened.cx, |input, _| {
        assert!(!input.is_composing());
        assert_eq!(input.text(), "게임.log끝");
    });
}

#[test]
fn external_empty_executables_prevent_write_and_restart() {
    let (mut opened, _dir, path) =
        open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    opened.click("settings-copy_wait_ms-plus");
    let external = "[paths]\ngame_exe_names = []\n";
    std::fs::write(&path, external).unwrap();
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(path).unwrap(), external);
    assert!(opened.shows("settings-apply-error"));
    assert!(opened.events.borrow().is_empty());
    assert!(
        matches!(opened.outcomes.borrow().as_slice(), [ApplyResult::SaveFailed(error)] if error == "실행 파일 이름이 하나 이상 있어야 합니다")
    );
}

#[test]
fn recorded_alt_f4_consumes_repeats_until_fresh_press() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Guide);
    opened.click("settings-guide_next");
    assert_recording_consumes(&mut opened, "alt-f4", false);
    assert!(opened.shows("settings-guide_next-value:Alt+F4"));
    assert_recording_consumes(&mut opened, "alt-f4", true);
    assert!(opened.events.borrow().is_empty());
    assert!(opened.cx.update(|window, cx| {
        window
            .dispatch_event(
                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: key("alt-f4"),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            )
            .propagate
    }));
}

#[test]
fn initial_missing_path_warns_without_an_edit() {
    let (mut opened, _dir, _) = open_pending_on(
        "[paths]\nlog_file = '?:/missing.log'\n",
        SettingsSection::Advanced,
    );
    assert!(opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-apply-band"));
}

fn edit_path(opened: &mut Opened, key: SettingKey, path: &str) {
    let input = opened
        .view
        .read_with(opened.cx, |view, _| view.edit_input(key).unwrap().clone());
    input.update(opened.cx, |input, cx| input.set_text(path.to_owned(), cx));
    opened.cx.run_until_parked();
}

fn advance(opened: &mut Opened, ms: u64) {
    opened
        .cx
        .executor()
        .advance_clock(Duration::from_millis(ms));
    opened.cx.run_until_parked();
}

#[test]
fn custom_poe1_guide_is_checked_before_restart_and_can_be_retried() {
    let source = "# keep the working settings\n";
    let (mut opened, dir, path) = open_pending_on(source, SettingsSection::Advanced);
    write_guide_pack_fixture(&dir.path().join("datapack"));
    let folder = dir.path().join("custom-guide");
    std::fs::create_dir(&folder).unwrap();
    let folder_text = folder.to_str().unwrap();
    let act = folder.join("act-1.toml");
    edit_path(&mut opened, SettingKey::GuideDir, folder_text);

    for (contents, expected) in [
        (None, "가이드 파일이 없습니다"),
        (Some("[meta]\nact = [\n"), "act-1.toml:2: 가이드 TOML"),
        (
            Some(include_str!(
                "../../../core/tests/fixtures/guide/unknown_id.toml"
            )),
            "알 수 없는 지역 Id",
        ),
    ] {
        if let Some(contents) = contents {
            std::fs::write(&act, contents).unwrap();
        }
        opened.click("settings-apply");
        opened.cx.run_until_parked();
        let outcomes = opened.outcomes.take();
        assert!(
            matches!(&outcomes[..], [ApplyResult::SaveFailed(message)] if message.contains(expected)),
            "expected guide rejection before restart, got {outcomes:?}, saved guide_dir: {:?}",
            Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
                .unwrap()
                .paths
                .guide_dir,
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        assert!(opened.shows("settings-apply-error"));
        assert_eq!(
            settings_edit_input(&mut opened, SettingKey::GuideDir)
                .read_with(opened.cx, |input, _| input.text().to_owned()),
            folder_text,
        );
    }

    std::fs::write(
        &act,
        include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml"),
    )
    .unwrap();
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        opened.outcomes.take(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)],
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.guide_dir, folder_text);
}

#[test]
fn custom_guide_folder_is_optional_until_the_poe1_guide_is_enabled() {
    for game in [Game::Poe1, Game::Poe2] {
        let source = if game == Game::Poe1 {
            "[guide]\nenabled = false\n"
        } else {
            ""
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("last-game.txt"), game.token()).unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, source).unwrap();
        let store = SettingsStore::new(
            Settings::parse(&path, source).unwrap(),
            path.clone(),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(store, SettingsSection::Advanced, game);
        edit_path(
            &mut opened,
            SettingKey::GuideDir,
            dir.path().to_str().unwrap(),
        );
        opened.click("settings-apply");
        opened.cx.run_until_parked();
        assert_eq!(
            opened.outcomes.take(),
            [ApplyResult::RestartStarted(SettingsSection::Advanced)]
        );

        if game == Game::Poe1 {
            let saved = std::fs::read_to_string(&path).unwrap();
            let mut opened = reopen_pending(&path, SettingsSection::Guide);
            opened.click("settings-guide-enabled");
            opened.click("settings-apply");
            opened.cx.run_until_parked();
            assert!(
                matches!(&opened.outcomes.take()[..], [ApplyResult::SaveFailed(message)] if message.contains("가이드 파일이 없습니다"))
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);

            opened.click("settings-section-고급");
            edit_path(&mut opened, SettingKey::GuideDir, "");
            opened.click("settings-apply");
            opened.cx.run_until_parked();
            assert_eq!(
                opened.outcomes.take(),
                [ApplyResult::RestartStarted(SettingsSection::Advanced)]
            );
        }
    }
}

#[test]
fn switching_to_poe2_allows_an_empty_guide_folder() {
    let (mut opened, dir, path) = open_pending_on("", SettingsSection::Advanced);
    let game_dir = dir.path().join("Path of Exile 2");
    let guide_dir = dir.path().join("empty-guide");
    for folder in [&game_dir, &guide_dir] {
        std::fs::create_dir(folder).unwrap();
    }
    edit_path(&mut opened, SettingKey::GameDir, game_dir.to_str().unwrap());
    edit_path(
        &mut opened,
        SettingKey::GuideDir,
        guide_dir.to_str().unwrap(),
    );
    opened.click("settings-apply");
    opened.cx.run_until_parked();
    assert_eq!(
        opened.outcomes.take(),
        [ApplyResult::RestartStarted(SettingsSection::Advanced)],
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_dir, game_dir.to_str().unwrap());
    assert_eq!(saved.paths.guide_dir, guide_dir.to_str().unwrap());
}

#[test]
fn custom_guide_uses_the_staged_poe1_pack() {
    use exile_core::datapack::DataPack;

    let (mut opened, dir, path) = open_pending_on("", SettingsSection::Advanced);
    let home = dir.path();
    let live = home.join("datapack");
    let staged = home.join("datapack.staged/datapack");
    for pack in [&live, &staged] {
        write_guide_pack_fixture(pack);
    }
    let staged_meta = staged.join("meta.json");
    let live_meta = std::fs::read_to_string(live.join("meta.json")).unwrap();
    let folder = home.join("custom-guide");
    std::fs::create_dir(&folder).unwrap();
    edit_path(&mut opened, SettingKey::GuideDir, folder.to_str().unwrap());

    for (patch, guide, restart) in [
        (
            "3.28.0.0",
            include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml"),
            false,
        ),
        (
            "3.30.0.0",
            include_str!("../../../core/tests/fixtures/guide/datapack_too_old.toml"),
            true,
        ),
    ] {
        let meta = live_meta.replace("3.29.3.4", patch);
        std::fs::write(&staged_meta, &meta).unwrap();
        std::fs::write(folder.join("act-1.toml"), guide).unwrap();
        assert_eq!(
            DataPack::load(&staged, Game::Poe1).unwrap().meta.patch,
            patch
        );

        opened.click("settings-apply");
        opened.cx.run_until_parked();
        let outcomes = opened.outcomes.take();
        let saved = std::fs::read_to_string(&path).unwrap();
        if restart {
            assert_eq!(
                outcomes,
                [ApplyResult::RestartStarted(SettingsSection::Advanced)]
            );
            assert_eq!(
                Settings::parse(&path, &saved).unwrap().paths.guide_dir,
                folder.to_str().unwrap()
            );
        } else {
            assert!(
                matches!(&outcomes[..], [ApplyResult::SaveFailed(message)] if message.contains(patch)),
                "expected rejection against the staged pack, got {outcomes:?}",
            );
            assert!(saved.is_empty());
        }
        assert_eq!(std::fs::read_to_string(&staged_meta).unwrap(), meta);
        assert_eq!(
            std::fs::read_to_string(live.join("meta.json")).unwrap(),
            live_meta
        );
        assert!(!home.join("datapack.prev").exists());
    }
}

#[test]
fn custom_guide_is_checked_against_live_pack_when_staged_pack_is_damaged() {
    use exile_core::datapack::DataPack;

    let source = "# keep existing settings\n";
    let (mut opened, dir, path) = open_pending_on(source, SettingsSection::Advanced);
    let home = dir.path();
    let live = home.join("datapack");
    let staged = home.join("datapack.staged/datapack");
    let previous = home.join("datapack.prev");
    for pack in [&live, &staged, &previous] {
        write_guide_pack_fixture(pack);
    }
    let damaged = staged.join("game/gems.json");
    std::fs::write(&damaged, "{").unwrap();
    let live_patch = DataPack::load(&live, Game::Poe1).unwrap().meta.patch;
    assert!(DataPack::load(&staged, Game::Poe1).is_err());
    let before = [
        live.join("meta.json"),
        staged.join("meta.json"),
        damaged,
        previous.join("meta.json"),
    ]
    .map(|file| {
        let bytes = std::fs::read(&file).unwrap();
        (file, bytes)
    });
    let folder = home.join("custom-guide");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("act-1.toml"),
        include_str!("../../../core/tests/fixtures/guide/datapack_too_old.toml"),
    )
    .unwrap();
    edit_path(&mut opened, SettingKey::GuideDir, folder.to_str().unwrap());
    opened.click("settings-apply");
    opened.cx.run_until_parked();

    let outcomes = opened.outcomes.take();
    assert!(
        matches!(&outcomes[..], [ApplyResult::SaveFailed(message)] if message.contains(&live_patch)),
        "expected guide rejection against the live pack, got {outcomes:?}",
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    assert!(opened.shows("settings-apply-error"));
    for (file, bytes) in before {
        assert_eq!(std::fs::read(file).unwrap(), bytes);
    }
}

fn write_guide_pack_fixture(dir: &std::path::Path) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    for file in [
        "meta.json",
        "game/names.json",
        "game/gems.json",
        "game/quest_rewards.json",
        "game/regex_ko.json",
        "guide/act-1.toml",
    ] {
        let source = if file.starts_with("guide/") {
            fixtures.join("guide/valid/act-1.toml")
        } else {
            fixtures.join("datapack-mini").join(file)
        };
        let dest = dir.join(file);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(source, dest).unwrap();
    }
}

#[test]
fn path_probe_waits_for_the_latest_edit_in_each_field() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::LogFile, "?:/first.log");
    advance(&mut opened, 100);
    edit_path(&mut opened, SettingKey::GameDir, "?:/game");
    advance(&mut opened, 199);
    assert!(!opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-game_dir-warning"));

    edit_path(&mut opened, SettingKey::LogFile, "?:/latest.log");
    advance(&mut opened, 1);
    assert!(!opened.shows("settings-log_file-warning"));
    advance(&mut opened, 100);
    assert!(opened.shows("settings-game_dir-warning"));
    assert!(!opened.shows("settings-log_file-warning"));
    advance(&mut opened, 198);
    assert!(!opened.shows("settings-log_file-warning"));
    advance(&mut opened, 1);
    assert!(opened.shows("settings-log_file-warning"));
    assert!(opened.shows("settings-game_dir-warning"));
}

#[test]
fn clearing_and_reverting_paths_cancel_waiting_probes() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    edit_path(&mut opened, SettingKey::LogFile, "?:/cleared.log");
    edit_path(&mut opened, SettingKey::GameDir, "?:/reverted");
    advance(&mut opened, 299);
    edit_path(&mut opened, SettingKey::LogFile, "");
    opened.click("settings-revert");
    advance(&mut opened, 300);
    assert!(!opened.shows("settings-log_file-warning"));
    assert!(!opened.shows("settings-game_dir-warning"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn inactive_window_does_not_transfer_focus_after_composition() {
    assert_inactive_window_keeps_root_focus(false);
}

#[test]
fn inactive_window_draw_outside_a_platform_frame_does_not_transfer_focus() {
    assert_inactive_window_keeps_root_focus(true);
}

fn assert_inactive_window_keeps_root_focus(draw_before_platform_frame: bool) {
    use exile_core::settings::SettingKey;
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Advanced);
    let root_focus = opened.cx.update(|window, cx| {
        assert!(!window.is_window_active());
        window.focused(cx).unwrap()
    });
    let [source, target] = opened.view.read_with(opened.cx, |view, _| {
        [SettingKey::CopyWaitMs, SettingKey::PasteDelayMs]
            .map(|key| view.edit_input(key).unwrap().clone())
    });
    let target_before = target.read_with(opened.cx, |input, _| input.text().to_owned());

    opened.click("settings-copy_wait_ms");
    source.update_in(opened.cx, |input, window, cx| {
        assert!(input.focus_handle(cx).is_focused(window));
        input.replace_and_mark_text_in_range(Some(0..3), "120", None, window, cx);
    });
    let position = opened
        .cx
        .debug_bounds("settings-paste_delay_ms")
        .unwrap()
        .center();
    opened.cx.update(|window, cx| {
        let event = MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        let result = window.dispatch_event(PlatformInput::MouseDown(event), cx);
        assert!(!result.propagate);
        assert!(root_focus.is_focused(window));
        assert!(source.read(cx).is_composing());
        if !draw_before_platform_frame {
            assert_eq!(window.simulate_next_frame(cx), 2);
            assert!(root_focus.is_focused(window));
        }
    });

    opened.cx.simulate_input("9");
    assert!(opened.cx.update(|window, _| root_focus.is_focused(window)));
    source.read_with(opened.cx, |input, _| {
        assert_eq!(input.text(), "120");
        assert!(!input.is_composing());
    });
    if draw_before_platform_frame {
        opened.cx.update(|window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 2);
            assert!(root_focus.is_focused(window));
        });
    }
    opened.cx.update(|window, cx| {
        assert_eq!(window.simulate_next_frame(cx), 0);
        assert!(root_focus.is_focused(window));
    });
    opened
        .cx
        .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    target.read_with(opened.cx, |input, _| {
        assert_eq!(input.text(), target_before);
        assert!(!input.is_composing());
    });
    assert!(opened.shows("settings-change-count:변경 1개"));
}

#[test]
fn hotkey_controls_and_numeric_steppers_require_a_left_click_outside_composition() {
    let (mut opened, _dir, _) =
        open_pending_on("[hotkeys]\nuniversal = 'F8'\n", SettingsSection::General);
    let input = settings_edit_input(&mut opened, SettingKey::PasteDelayMs);
    for (section, selector, value) in [
        (
            "settings-section-고급",
            "settings-paste_delay_ms-minus",
            None,
        ),
        (
            "settings-section-고급",
            "settings-paste_delay_ms-plus",
            None,
        ),
        (
            "settings-section-검색 목록",
            "settings-universal",
            Some("settings-universal-value:F8"),
        ),
        (
            "settings-section-액트 가이드",
            "settings-guide_next",
            Some("settings-guide_next-value:F4"),
        ),
    ] {
        opened.click(section);
        assert_settings_button_guards(&mut opened, selector, &input, |opened| {
            opened.cx.update(|window, cx| {
                let input = input.read(cx);
                if input.is_composing() {
                    assert_eq!(input.text(), "100명");
                    assert!(input.focus_handle(cx).is_focused(window));
                } else {
                    assert_eq!(input.text(), "100");
                }
            });
            if let Some(value) = value {
                assert!(opened.shows(value));
            }
            assert!(!opened.shows("settings-recording"));
            assert!(!opened.shows("settings-apply-band"));
            assert!(opened.events.borrow().is_empty());
        });
    }
}

struct OnScreen {
    opened: Opened,
    _dir: TempDir,
    work: PhysicalRect,
    window: PhysicalRect,
    scale: f32,
}

impl OnScreen {
    fn new(font_size: u8, work: PhysicalRect) -> Self {
        let (opened, dir) = open(live("Gulim", font_size));
        let scale = opened.cx.update(|window, cx| {
            cx.global_mut::<Theme>().font_size = font_size;
            cx.refresh_windows();
            window.scale_factor()
        });
        let window = settings_rect(work, SettingsWindow::content_size(font_size), None);
        let mut screen = Self {
            opened,
            _dir: dir,
            work,
            window,
            scale,
        };
        screen.lay_out();
        screen
    }

    fn lay_out(&mut self) {
        self.opened.cx.simulate_resize(gpui::size(
            gpui::px(self.window.width as f32 / self.scale),
            gpui::px(self.window.height as f32 / self.scale),
        ));
        self.opened.cx.run_until_parked();
    }

    fn button(&mut self, selector: &'static str) -> [f32; 4] {
        let bounds = self.opened.cx.debug_bounds(selector).unwrap();
        let (x, y) = (self.window.x as f32, self.window.y as f32);
        [
            x + f32::from(bounds.left()) * self.scale,
            y + f32::from(bounds.top()) * self.scale,
            x + f32::from(bounds.right()) * self.scale,
            y + f32::from(bounds.bottom()) * self.scale,
        ]
    }

    fn click(&mut self, (x, y): (f32, f32)) {
        self.opened.cx.simulate_click(
            gpui::point(
                gpui::px((x - self.window.x as f32) / self.scale),
                gpui::px((y - self.window.y as f32) / self.scale),
            ),
            Modifiers::default(),
        );
        let live = self.opened.changes().last().unwrap().clone();
        self.opened
            .settings
            .update(self.opened.cx, |settings, cx| settings.apply_live(live, cx));
        let (anchor, size) = self.opened.view.update(self.opened.cx, |view, _| {
            (
                view.take_size_anchor().expect("the click must hit a step"),
                SettingsWindow::content_size(view.live().ui.font_size),
            )
        });
        let before = self.window;
        self.window = settings_rect(self.work, size, Some(before));
        self.lay_out();
        let moved = anchor.moved_origin(before, self.scale);
        self.window = settings_rect(self.work, size, Some(moved));
    }
}

#[gpui::test]
fn font_size_steps_grow_the_window_and_stay_under_the_cursor() {
    let work = PhysicalRect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1400,
    };
    for (start, end, selector) in [
        (14_u8, 24_u8, "settings-size-plus"),
        (24, 10, "settings-size-minus"),
    ] {
        for (fx, fy) in [(0.5, 0.5), (0.1, 0.1), (0.9, 0.9)] {
            let mut screen = OnScreen::new(start, work);
            let [left, top, right, bottom] = screen.button(selector);
            let cursor = (left + (right - left) * fx, top + (bottom - top) * fy);
            let mut size = start;
            while size != end {
                let window = screen.window;
                let [left, _, right, _] = screen.button(selector);
                let width = right - left;
                screen.click(cursor);
                size = if end > start { size + 1 } else { size - 1 };
                assert_eq!(screen.opened.changes().last(), Some(&live("Gulim", size)));
                assert_eq!(
                    screen
                        .opened
                        .cx
                        .update(|_, cx| cx.global::<Theme>().font_size),
                    size
                );

                let [left, top, right, bottom] = screen.button(selector);
                if fx == 0.5 && (16..=21).contains(&size) {
                    assert!(
                        ((left + right) / 2. - cursor.0).abs() <= 1.,
                        "{size}: {left} {right} {cursor:?}"
                    );
                    assert!(
                        ((top + bottom) / 2. - cursor.1).abs() <= 1.,
                        "{size}: {top} {bottom} {cursor:?}"
                    );
                }
                assert!(
                    (left..right).contains(&cursor.0) && (top..bottom).contains(&cursor.1),
                    "{size}: {cursor:?} outside {:?}",
                    (left, top, right, bottom),
                );

                let grew = |before: f32, after: f32| {
                    if end > start {
                        after > before
                    } else {
                        after < before
                    }
                };
                assert!(
                    grew(window.width as f32, screen.window.width as f32),
                    "{size}"
                );
                assert!(
                    grew(window.height as f32, screen.window.height as f32),
                    "{size}"
                );
                assert!(grew(width, right - left), "{size}");
            }
        }
    }
}

#[gpui::test]
fn font_size_steps_never_push_the_window_off_the_work_area() {
    let work = PhysicalRect {
        x: -1280,
        y: 40,
        width: 1280,
        height: 984,
    };
    let mut screen = OnScreen::new(14, work);
    for _ in 14..48 {
        let [left, top, right, bottom] = screen.button("settings-size-plus");
        screen.click(((left + right) / 2., (top + bottom) / 2.));
        let window = screen.window;
        assert!(window.x >= work.x && window.y >= work.y, "{window:?}");
        assert!(
            window.x + window.width as i32 <= work.x + work.width as i32
                && window.y + window.height as i32 <= work.y + work.height as i32,
            "{window:?}"
        );
    }
    assert_eq!(screen.opened.changes().last(), Some(&live("Gulim", 48)));
}

fn preset_name_text(opened: &mut Opened) -> String {
    opened.cx.run_until_parked();
    let input = opened.view.read_with(opened.cx, |view, _| {
        view.rendered_text_input().unwrap().clone()
    });
    input.read_with(opened.cx, |input, _| input.text().to_owned())
}

fn type_preset_name(opened: &mut Opened, name: &str) {
    opened.cx.run_until_parked();
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    if !name.is_empty() {
        opened.cx.simulate_input(name);
    }
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
}

fn add_preset(opened: &mut Opened, kind: &str, name: &str) {
    opened.click(match kind {
        "map" => "settings-preset-map-new",
        "betrayal" => "settings-preset-betrayal-new",
        _ => panic!("unknown preset kind {kind}"),
    });
    type_preset_name(opened, name);
}

#[test]
fn map_presets_are_added_duplicated_renamed_and_deleted_without_touching_the_settings_file() {
    let (mut opened, _dir, path) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    assert!(opened.shows("settings-preset-map-title"));
    assert!(opened.shows("settings-preset-map-chip-default"));
    open_preset_menu(&mut opened, "map", "default");
    assert!(opened.shows("settings-menu-delete-disabled"));
    assert!(opened.shows("settings-menu-reset-disabled"));
    close_menu(&mut opened);

    add_preset(&mut opened, "map", "두 번째");
    assert!(opened.shows("settings-preset-map-chip-p1"));
    assert!(!opened.shows("settings-preset-map-name"));
    opened.click(MAP_MOD_PHYS);
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));
    open_preset_menu(&mut opened, "map", "p1");
    assert!(opened.shows("settings-menu-delete-hold"));
    assert!(opened.shows("settings-menu-reset-hold"));
    close_menu(&mut opened);
    opened.click("settings-preset-map-chip-default");
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:치명"));
    opened.click("settings-preset-map-chip-p1");
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));

    menu_click(&mut opened, "map", "p1", "duplicate");
    assert_eq!(preset_name_text(&mut opened), "두 번째 복사");
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-preset-map-chip-p2"));
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:무해"));

    menu_click(&mut opened, "map", "p2", "rename");
    assert_eq!(preset_name_text(&mut opened), "두 번째 복사");
    type_preset_name(&mut opened, "이름 바꿈");
    assert!(!opened.shows("settings-preset-map-name"));
    menu_click(&mut opened, "map", "p2", "rename");
    assert_eq!(preset_name_text(&mut opened), "이름 바꿈");
    opened.click("settings-preset-map-cancel");

    menu_hold(&mut opened, "map", "p2", "delete", 500);
    assert!(!opened.shows("settings-preset-map-chip-p2"));
    assert!(opened.shows("settings-preset-map-chip-p1"));
    open_preset_menu(&mut opened, "map", "default");
    assert!(opened.shows("settings-menu-delete-disabled"));
    close_menu(&mut opened);
    assert!(opened.shows("map-mod-chip-reflect_phys-badge:치명"));
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), MAP_SETTINGS);
}

#[test]
fn duplicating_a_max_length_preset_saves_the_suggested_name_on_enter() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    let prefix = "지도용".repeat(7);
    add_preset(&mut opened, "map", &format!("{prefix}프리셋"));
    menu_click(&mut opened, "map", "p1", "duplicate");
    let suggested = preset_name_text(&mut opened);
    opened.cx.simulate_keystrokes("enter");
    opened.cx.run_until_parked();

    assert!(
        opened.shows("settings-preset-map-chip-p2"),
        "Enter did not save the suggested name: {suggested}"
    );
    assert_eq!(suggested, format!("{prefix} 복사"));
}

#[test]
fn preset_name_errors_stay_in_the_card_and_a_full_book_disables_new_and_duplicate() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    opened.click("settings-preset-map-new");
    type_preset_name(&mut opened, "");
    assert!(opened.shows("settings-preset-map-name"));
    assert!(opened.shows("settings-preset-map-error:프리셋 이름을 입력하세요."));
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-preset-map-name"));
    assert!(!opened.shows("settings-preset-map-error:프리셋 이름을 입력하세요."));
    assert!(opened.events.borrow().is_empty());

    for index in 0..8 {
        assert!(opened.shows("settings-preset-map-new"), "{index}");
        add_preset(&mut opened, "map", &format!("프리셋 {index}"));
    }
    assert!(opened.shows("settings-preset-map-new-disabled"));
    open_preset_menu(&mut opened, "map", "p1");
    assert!(opened.shows("settings-menu-duplicate-disabled"));
    assert!(opened.shows("settings-menu-rename"));
    assert!(opened.shows("settings-menu-delete-hold"));
    close_menu(&mut opened);
}

#[test]
fn an_open_preset_name_draft_counts_as_unsaved_until_saved_cancelled_or_discarded() {
    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    menu_click(&mut opened, "map", "default", "rename");
    assert!(opened.shows("settings-preset-map-name"));
    opened.click("settings-close");
    assert!(opened.shows("settings-close-warning"));
    assert!(opened.events.borrow().is_empty());
    opened.click("settings-close-keep");
    assert!(!opened.shows("settings-close-warning"));
    assert!(opened.shows("settings-preset-map-name"));

    opened.click("settings-preset-map-cancel");
    assert!(!opened.shows("settings-preset-map-name"));
    menu_click(&mut opened, "map", "default", "rename");
    opened.click("settings-preset-map-save");
    assert!(!opened.shows("settings-preset-map-name"));
    opened.click("settings-close");
    assert!(!opened.shows("settings-close-warning"));
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);

    let (mut opened, _dir, _) = open_pending_on(MAP_SETTINGS, SettingsSection::MapInfo);
    opened.click("settings-preset-map-new");
    opened.click("settings-close");
    opened.click("settings-close-discard");
    assert_eq!(opened.events.borrow().as_slice(), [SettingsEvent::Close]);
}

#[test]
fn betrayal_presets_are_managed_only_for_poe1_and_share_the_map_preset_controls() {
    let dir = tempfile::tempdir().unwrap();
    for game in [Game::Poe1, Game::Poe2] {
        let base = Settings {
            game,
            ..Default::default()
        };
        let settings = SettingsStore::new(
            base,
            dir.path().join("settings.toml"),
            dir.path().join("search_strings.toml"),
            |_| Ok(()),
        );
        let mut opened = open_configured_for_game(settings, SettingsSection::CheatSheets, game);
        let poe1 = game == Game::Poe1;
        assert_eq!(opened.shows("settings-preset-betrayal-card"), poe1);
        if !poe1 {
            continue;
        }
        assert!(opened.shows("settings-preset-betrayal-title"));
        open_preset_menu(&mut opened, "betrayal", "default");
        assert!(opened.shows("settings-menu-delete-disabled"));
        close_menu(&mut opened);
        add_preset(&mut opened, "betrayal", "순위 2");
        assert!(opened.shows("settings-preset-betrayal-chip-p1"));
        menu_click(&mut opened, "betrayal", "p1", "duplicate");
        type_preset_name(&mut opened, "순위 3");
        assert!(opened.shows("settings-preset-betrayal-chip-p2"));
        menu_hold(&mut opened, "betrayal", "p2", "delete", 500);
        assert!(!opened.shows("settings-preset-betrayal-chip-p2"));
        assert!(!opened.shows("settings-preset-map-card"));
        assert!(!opened.shows("settings-apply-band"));
    }
}

#[test]
fn inactive_notepad_tab_menu_keeps_the_active_editor() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Qol);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1060.), gpui::px(1000.)));
    #[allow(clippy::disallowed_methods)]
    opened.cx.update(|window, _| window.activate_window());
    opened.click("qol-add-tab");
    opened.click("qol-add-line");
    opened.click("qol-line-1");
    opened.cx.simulate_input("Active text");
    opened.cx.run_until_parked();

    right_click(&mut opened, "qol-tab-0");
    opened.cx.run_until_parked();
    opened.click("settings-menu-pin");
    assert!(opened.shows("qol-tab-0-pinned"));
    assert!(opened.shows("qol-line-value:Active text"));

    right_click(&mut opened, "qol-tab-0");
    opened.cx.run_until_parked();
    hold_open_menu(&mut opened, "settings-menu-delete-hold", 500);
    assert!(!opened.shows("qol-tab-1"));
    assert!(!opened.shows("qol-tab-0-pinned"));
    assert!(opened.shows("qol-line-value:Active text"));
}

#[test]
fn pending_list_row_menus_move_and_delete_items() {
    let source = "[paths]\ngame_exe_names = ['first.exe', 'second.exe']\n";
    let (mut exe, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    right_click(&mut exe, "settings-game_exe_names-0");
    exe.cx.run_until_parked();
    assert!(exe.shows("settings-menu-title:first.exe"));
    assert!(exe.shows("settings-menu-move-up-disabled"));
    exe.click("settings-menu-move-down");
    right_click(&mut exe, "settings-game_exe_names-1");
    exe.cx.run_until_parked();
    assert!(exe.shows("settings-menu-title:first.exe"));
    assert!(exe.shows("settings-menu-move-down-disabled"));
    exe.click("settings-menu-move-up");
    right_click(&mut exe, "settings-game_exe_names-1");
    exe.cx.run_until_parked();
    exe.click("settings-menu-delete");
    exe.click("settings-apply");
    let applied = std::fs::read_to_string(path).unwrap();
    assert!(applied.contains("first.exe"));
    assert!(!applied.contains("second.exe"));

    let (mut macros, _dir, _) =
        open_pending_on(CUSTOM_TIMING_AND_MACROS, SettingsSection::ChatMacros);
    right_click(&mut macros, "settings-fast_travel-1:heist");
    macros.cx.run_until_parked();
    macros.click("settings-menu-move-up");
    assert!(macros.shows("settings-fast_travel-0:heist"));
    right_click(&mut macros, "settings-custom-0:/afk test");
    macros.cx.run_until_parked();
    macros.click("settings-menu-move-down");
    assert!(macros.shows("settings-custom-1:/afk test"));
    right_click(&mut macros, "settings-custom-1:/afk test");
    macros.cx.run_until_parked();
    macros.click("settings-menu-delete");
    assert!(!macros.shows("settings-custom-1:/afk test"));
    macros.click("settings-custom-undo");
    assert!(macros.shows("settings-custom-1:/afk test"));
}

fn list_row_menu_click(opened: &mut Opened, row: &'static str, slug: &str) {
    right_click(opened, row);
    opened.cx.run_until_parked();
    opened.click(match slug {
        "duplicate" => "settings-menu-duplicate",
        "rename" => "settings-menu-rename",
        "delete" => "settings-menu-delete",
        _ => panic!("unknown menu action {slug}"),
    });
}

fn open_rune_settings() -> (Opened, TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, DEFAULT_SETTINGS_TOML).unwrap();
    let store = SettingsStore::new(
        Settings::parse(&path, DEFAULT_SETTINGS_TOML).unwrap(),
        path.clone(),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured_for_game(store, SettingsSection::General, Game::Poe2);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(1450.)));
    opened.cx.run_until_parked();
    opened.click("settings-section-룬 닌자");
    opened.click("settings-rune_ninja-enabled");
    (opened, dir, path)
}

#[test]
fn rune_ninja_edits_validate_revert_and_save() {
    use SettingKey::*;
    let (mut o, _dir, path) = open_rune_settings();
    let set = |o: &mut Opened, key, text: &str| {
        settings_edit_input(o, key).update(o.cx, |input, cx| input.set_text(text, cx));
        o.cx.run_until_parked();
    };
    set(&mut o, RuneNinjaLeague, "Test");
    set(&mut o, RuneNinjaAutocorrect, "abc=>def");
    set(&mut o, RuneNinjaColorHigh, "ZZ");
    o.click("settings-revert");
    o.click("settings-rune_ninja-enabled");
    for (key, text) in [
        (RuneNinjaLeague, ""),
        (RuneNinjaAutocorrect, ""),
        (RuneNinjaColorHigh, "00FF00"),
    ] {
        assert_eq!(
            settings_edit_input(&mut o, key).read_with(o.cx, |i, _| i.text().to_owned()),
            text
        );
    }
    for selector in [
        "rune-ocr-en",
        "rune-ocr-auto",
        "rune-ocr-ko",
        "settings-hold_ctrl",
        "settings-controller_mode",
        "settings-troubleshoot",
        "settings-font_size-plus",
    ] {
        o.click(selector);
    }
    set(&mut o, RuneNinjaLeague, "Standard");
    set(&mut o, RuneNinjaColorHigh, "ZZ");
    set(&mut o, RuneNinjaFontSize, "9");
    o.click("settings-rune_ninja-enabled");
    assert!(!o.shows("settings-apply-disabled"));
    o.click("settings-rune_ninja-enabled");
    assert!(o.shows("settings-color_high-value:00FF00"));
    assert!(o.shows("settings-font_size-value:21"));
    set(&mut o, RuneNinjaFontSize, "49");
    assert!(o.shows("settings-apply-disabled"));
    set(&mut o, RuneNinjaFontSize, "48");
    for (key, selector) in [
        (
            RuneNinjaColorHigh,
            "settings-color_high-error:색상은 6자리 16진수여야 합니다",
        ),
        (
            RuneNinjaColorStack,
            "settings-color_stack-error:색상은 6자리 16진수여야 합니다",
        ),
        (
            RuneNinjaColorUnknown,
            "settings-color_unknown-error:색상은 6자리 16진수여야 합니다",
        ),
    ] {
        set(&mut o, key, "ZZZZZZ");
        assert!(o.shows(selector));
        assert!(o.shows("settings-apply-disabled"));
        set(&mut o, key, "AA11CC");
        assert!(!o.shows(selector));
    }
    o.click("rune-reset-color_high");
    set(&mut o, RuneNinjaAutocorrect, "bad");
    o.click("rune-add");
    assert!(!o.shows("rune-delete-4"));
    set(&mut o, RuneNinjaAutocorrect, "abc,xyz=>def");
    o.click("rune-add");
    assert!(o.shows("rune-delete-4"));
    o.click("rune-delete-0");
    assert!(!o.shows("rune-delete-4"));
    o.click("rune-defaults");
    assert!(o.shows("settings-change-count:변경 9개"));
    set(&mut o, RuneNinjaAutocorrect, "abc,xyz=>def");
    o.click("settings-autocorrect");
    o.cx.simulate_keystrokes("enter");
    assert!(o.shows("settings-change-count:변경 10개"));
    o.click("settings-apply");
    o.cx.run_until_parked();
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .rune_ninja;
    assert!(saved.enabled && saved.hold_ctrl && saved.controller_mode && saved.troubleshoot);
    assert_eq!(saved.ocr_language, "ko");
    assert_eq!(saved.league, "Standard");
    assert_eq!(saved.font_size, 48);
    assert_eq!(saved.color_high, "00FF00");
    assert_eq!(saved.color_stack, "AA11CC");
    assert_eq!(saved.color_unknown, "AA11CC");
    let mut rules = exile_core::rune_ninja::default_autocorrect_entries();
    rules.push("abc,xyz=>def".into());
    assert_eq!(saved.autocorrect, rules);
}

#[test]
fn rune_ninja_calibration_follows_mode_and_ignores_composition() {
    use exile_app::{
        calibration_store::Template, omni::cache_templates,
        ui::settings_window::CalibrationTestResult,
    };
    use exile_core::{
        detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
        rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID},
        search_strings::SearchStrings,
    };
    let (mut o, _dir, path) = open_rune_settings();
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.,
    };
    let ids = [RUNESHAPING_ID, RUNESHAPING_CONTROLLER_ID];
    let templates = cache_templates(
        ids.map(|id| {
            (
                id.into(),
                vec![Ok(Template {
                    entry: CalibrationEntry {
                        id: id.into(),
                        rect: PhysicalRect {
                            x: 0,
                            y: 0,
                            width: 8,
                            height: 8,
                        }
                        .into(),
                        saved_at: String::new(),
                        context: context.clone(),
                    },
                    image: Image::new(8, 8, vec![0; 256]).unwrap(),
                })],
            )
        })
        .into(),
    );
    let saved = SearchStrings::parse(&path, "").unwrap();
    o.view.update(o.cx, |view, cx| {
        view.update_search_calibration(&saved, &templates, true, true, Some(&context), cx)
    });
    o.cx.run_until_parked();
    let input = settings_edit_input(&mut o, SettingKey::RuneNinjaLeague);
    assert_settings_button_guards(&mut o, "rune-calibrate", &input, |o| {
        assert!(o.events.borrow().is_empty())
    });
    for id in ids {
        assert!(!o.shows("search-calibration-test-Found"));
        for (selector, test) in [("rune-calibrate", false), ("rune-test", true)] {
            o.click(selector);
            assert_eq!(
                o.events.borrow_mut().pop(),
                Some(SettingsEvent::Calibrate {
                    list_id: id.into(),
                    test
                })
            );
        }
        o.view.update(o.cx, |view, cx| {
            view.set_calibration_test(id.into(), CalibrationTestResult::Found, cx)
        });
        o.cx.run_until_parked();
        assert!(o.shows("search-calibration-test-Found"));
        o.click("settings-controller_mode");
    }
}

#[test]
fn rune_ninja_poe1_only_shows_a_notice() {
    let (mut o, _dir, _) = open_pending(DEFAULT_SETTINGS_TOML);
    o.click("settings-section-룬 닌자");
    assert!(o.shows("rune-poe2-only"));
    assert!(!o.shows("settings-rune_ninja-enabled"));
}
