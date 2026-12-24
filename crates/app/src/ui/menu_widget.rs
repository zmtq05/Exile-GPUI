use crate::ui::widgets::Pressable as _;
use std::time::{Duration, Instant};

use exile_core::game::Game;
use exile_core::settings::OverlayKind;
use gpui::{
    Context, EventEmitter, MouseButton, PathBuilder, Task, Window, canvas, div, prelude::*,
};

use super::{
    theme::{self, Theme},
    widgets::{self, ButtonKind},
};
use crate::copy::{action, feature};

const HOLD_TIME: Duration = Duration::from_millis(250);
const CELL_WIDTH: u32 = 88;
const CELL_HEIGHT: u32 = 52;

#[derive(Clone, Copy)]
pub(crate) enum WidgetCommand {
    Settings,
    Guide,
    Calibrate,
    Restart,
    Quit,
    GuideSelect,
    CheatSheet,
    Anoints,
    Notepad,
    Alarm,
    MapTracker,
    ToggleTimer,
    ResetTimer,
}

#[derive(Clone, Copy)]
enum Submenu {
    Settings,
    Guide,
    Timer,
}

const SUBMENU_HINT: &str = "길게 누르거나 우클릭: 하위 메뉴";

/// 빠른 메뉴의 `초기화`를 누른 뒤 이 시간 안에 한 번 더 눌러야 초기화한다.
const RESET_CONFIRM: Duration = Duration::from_secs(3);

struct SubmenuHint;

impl Render for SubmenuHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::ItemMenu);
        // 툴팁은 루트 뷰 바깥 레이어에서 그려지므로 글꼴을 직접 지정한다.
        widgets::panel(theme, scale)
            .font(theme.font())
            .text_size(theme.px(theme::TEXT_MD, scale))
            .text_color(theme::BODY_TEXT)
            .whitespace_nowrap()
            .child(SUBMENU_HINT)
    }
}

fn with_corner_mark(
    button: gpui::Stateful<gpui::Div>,
    label: &'static str,
    theme: &Theme,
    scale: f32,
) -> gpui::Stateful<gpui::Div> {
    button.relative().child(
        div()
            .absolute()
            .top_0()
            .right_0()
            .size(theme.px(7., scale))
            .debug_selector(move || format!("menu-corner-{label}"))
            .child(
                canvas(
                    |_, _, _| (),
                    |bounds, (), window, _| {
                        let mut path = PathBuilder::fill();
                        path.move_to(bounds.origin);
                        path.line_to(bounds.top_right());
                        path.line_to(bounds.bottom_right());
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, theme::MUTED_TEXT);
                        }
                    },
                )
                .size_full(),
            ),
    )
}

#[derive(Clone, Copy)]
enum SubmenuState {
    Held(Submenu),
    Pinned(Submenu),
    /// 초기화를 한 번 골랐다. 이 시각 전에 다시 골라야 실행한다.
    ConfirmReset(Instant),
}

pub(crate) struct WidgetEvent(pub(crate) Option<WidgetCommand>);

#[derive(Default)]
pub struct WidgetModules {
    pub guide: bool,
    pub campaign_timer: bool,
    pub cheatsheets: bool,
    /// 칸 이름이 게임마다 다르다. 꺼져 있으면 `None`.
    pub anoints: Option<Game>,
    pub notepad: bool,
    pub alarm: bool,
    pub map_tracker: bool,
}

#[derive(Default)]
pub struct WidgetActive {
    pub guide: bool,
    pub campaign_timer: bool,
    pub cheatsheets: bool,
    pub anoints: bool,
    pub notepad: bool,
    pub alarm: bool,
    pub map_tracker: bool,
}

impl WidgetActive {
    fn is_on(&self, command: WidgetCommand) -> bool {
        use WidgetCommand as Command;
        match command {
            Command::Guide => self.guide,
            Command::ToggleTimer => self.campaign_timer,
            Command::CheatSheet => self.cheatsheets,
            Command::Anoints => self.anoints,
            Command::Notepad => self.notepad,
            Command::Alarm => self.alarm,
            Command::MapTracker => self.map_tracker,
            Command::Settings
            | Command::Calibrate
            | Command::Restart
            | Command::Quit
            | Command::GuideSelect
            | Command::ResetTimer => false,
        }
    }
}

#[derive(Default)]
pub struct MenuWidget {
    hold: Option<Task<()>>,
    submenu: Option<SubmenuState>,
    finished: bool,
    modules: WidgetModules,
    active: WidgetActive,
}

impl MenuWidget {
    pub fn new(modules: WidgetModules, active: WidgetActive) -> Self {
        Self {
            modules,
            active,
            ..Self::default()
        }
    }

    pub fn physical_size(font_size: u8) -> (u32, u32) {
        let size = |cell: u32| {
            ((3 * cell + 4 * theme::GAP as u32) * u32::from(font_size))
                .div_ceil(theme::FONT_SIZE as u32)
        };
        (size(CELL_WIDTH), size(CELL_HEIGHT))
    }

    pub(crate) fn selecting_submenu(&self) -> bool {
        matches!(self.submenu, Some(SubmenuState::Held(_)))
    }

    fn begin_hold(&mut self, submenu: Submenu, cx: &mut Context<Self>) {
        if self.finished || self.submenu.is_some() || self.hold.is_some() {
            return;
        }
        let timer = cx.background_executor().timer(HOLD_TIME);
        self.hold = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |view, cx| {
                view.submenu = Some(SubmenuState::Held(submenu));
                cx.notify();
            });
        }));
    }

    fn toggle_pinned(&mut self, submenu: Submenu, cx: &mut Context<Self>) {
        if !self.finished && !self.selecting_submenu() {
            self.hold = None;
            self.submenu = if self.submenu.is_some() {
                None
            } else {
                Some(SubmenuState::Pinned(submenu))
            };
            cx.notify();
        }
    }

    fn confirming_reset(&self, now: Instant) -> bool {
        matches!(self.submenu, Some(SubmenuState::ConfirmReset(until)) if now < until)
    }

    fn finish(&mut self, command: Option<WidgetCommand>, cx: &mut Context<Self>) {
        if self.finished {
            return;
        }
        self.hold = None;
        let executor = cx.background_executor();
        let now = executor.now();
        if matches!(command, Some(WidgetCommand::ResetTimer)) && !self.confirming_reset(now) {
            self.submenu = Some(SubmenuState::ConfirmReset(now + RESET_CONFIRM));
            let timer = executor.timer(RESET_CONFIRM);
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
            cx.notify();
            return;
        }
        self.finished = true;
        cx.emit(WidgetEvent(command));
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        self.hold = None;
        if self.selecting_submenu() {
            self.finish(None, cx);
        }
    }
}

impl EventEmitter<WidgetEvent> for MenuWidget {}

impl Render for MenuWidget {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use WidgetCommand as Command;
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::ItemMenu);
        let scale = window.scale_factor();
        let gap = theme.px(theme::GAP, scale);
        let submenu = self.submenu.map(|state| match state {
            SubmenuState::Held(submenu) | SubmenuState::Pinned(submenu) => submenu,
            SubmenuState::ConfirmReset(_) => Submenu::Timer,
        });
        let confirming = self.confirming_reset(cx.background_executor().now());
        let reset_label = if confirming {
            "정말 초기화"
        } else {
            action::RESET
        };
        let cells: [Option<(&str, Option<Command>)>; 9] = match submenu {
            None => [
                None,
                (self.modules.guide && self.modules.campaign_timer)
                    .then_some(("타이머", Some(Command::ToggleTimer))),
                None,
                self.modules
                    .guide
                    .then_some((feature::ACT_GUIDE, Some(Command::Guide))),
                Some((feature::SETTINGS, Some(Command::Settings))),
                Some((feature::CALIBRATION, Some(Command::Calibrate))),
                self.modules
                    .anoints
                    .map(|game| (feature::anoints(game), Some(Command::Anoints))),
                self.modules
                    .cheatsheets
                    .then_some((feature::CHEAT_SHEETS, Some(Command::CheatSheet))),
                self.modules
                    .map_tracker
                    .then_some((feature::MAP_TRACKER, Some(Command::MapTracker))),
            ],
            Some(Submenu::Settings) => [
                None,
                Some((action::RESTART, Some(Command::Restart))),
                self.modules
                    .notepad
                    .then_some((feature::STICKY_NOTE, Some(Command::Notepad))),
                self.modules
                    .alarm
                    .then_some((feature::ALARM, Some(Command::Alarm))),
                Some((feature::SETTINGS, None)),
                None,
                None,
                Some((action::QUIT, Some(Command::Quit))),
                None,
            ],
            Some(Submenu::Guide) => [
                Some((feature::SLOT_SELECT, Some(Command::GuideSelect))),
                None,
                None,
                Some((feature::ACT_GUIDE, None)),
                None,
                None,
                None,
                None,
                None,
            ],
            Some(Submenu::Timer) => [
                None,
                Some(("타이머", None)),
                None,
                None,
                Some((reset_label, Some(Command::ResetTimer))),
                None,
                None,
                None,
                None,
            ],
        };
        let rows = cells.as_chunks::<3>().0.iter().map(|row| {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(gap)
                .children(row.iter().map(|cell| {
                    let slot = div().flex_1().min_w_0();
                    let Some((label, command)) = *cell else {
                        return slot;
                    };
                    let on = command.is_some_and(|c| self.active.is_on(c));
                    let slot = slot.when(on, |slot| {
                        slot.debug_selector(move || format!("menu-on-{label}"))
                    });
                    let button = if on {
                        widgets::button(label, ButtonKind::On, theme, scale)
                    } else if confirming && matches!(command, Some(Command::ResetTimer)) {
                        widgets::button(label, ButtonKind::DangerConfirm, theme, scale)
                    } else {
                        widgets::tile_button(label, theme, scale)
                    }
                    .size_full()
                    .px(theme.px(4., scale))
                    .debug_selector(move || label.into());
                    slot.child(match command {
                        Some(command) if self.selecting_submenu() => button.id(label).on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.finish(Some(command), cx);
                            }),
                        ),
                        Some(command) => {
                            let parent_submenu = match command {
                                Command::Settings => Some(Submenu::Settings),
                                Command::Guide => Some(Submenu::Guide),
                                Command::ToggleTimer => Some(Submenu::Timer),
                                Command::Calibrate
                                | Command::Restart
                                | Command::Quit
                                | Command::GuideSelect
                                | Command::CheatSheet
                                | Command::Anoints
                                | Command::Notepad
                                | Command::Alarm
                                | Command::MapTracker
                                | Command::ResetTimer => None,
                            };
                            button
                                .pressable(
                                    label,
                                    true,
                                    cx.listener(move |this, _, _, cx| {
                                        if !this.selecting_submenu()
                                            && (parent_submenu.is_none() || this.submenu.is_none())
                                        {
                                            this.finish(Some(command), cx);
                                        }
                                    }),
                                )
                                .when_some(parent_submenu, |button, submenu| {
                                    with_corner_mark(button, label, theme, scale)
                                        .tooltip(|_, cx| cx.new(|_| SubmenuHint).into())
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_pinned(submenu, cx);
                                            }),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.begin_hold(submenu, cx);
                                            }),
                                        )
                                })
                        }
                        None => match submenu {
                            Some(submenu) if !self.selecting_submenu() => {
                                let button = button.pressable(
                                    label,
                                    true,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_pinned(submenu, cx);
                                    }),
                                );
                                with_corner_mark(button, label, theme, scale).on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_pinned(submenu, cx);
                                    }),
                                )
                            }
                            _ => button.id(label),
                        },
                    })
                }))
        });
        widgets::panel_frame(theme, scale)
            .size_full()
            .gap(gap)
            .p(gap)
            .border_0()
            .bg(gpui::transparent_black())
            .children(rows)
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.release(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;

    fn test_app() -> TestAppContext {
        let app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
                overlay_opacities: Default::default(),
                overlay_font_sizes: Default::default(),
            })
        });
        app
    }

    type Commands = Rc<RefCell<Vec<Option<WidgetCommand>>>>;

    fn track_commands(
        view: &gpui::Entity<MenuWidget>,
        cx: &mut VisualTestContext,
    ) -> (Commands, gpui::Subscription) {
        let commands = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&commands);
        let subscription = cx.update(|_, app| {
            app.subscribe(view, move |_, &WidgetEvent(command), _| {
                received.borrow_mut().push(command)
            })
        });
        (commands, subscription)
    }

    fn click(cx: &mut VisualTestContext, label: &'static str, button: MouseButton) {
        let center = cx.debug_bounds(label).unwrap().center();
        cx.simulate_mouse_down(center, button, Modifiers::default());
        cx.simulate_mouse_up(center, button, Modifiers::default());
        cx.run_until_parked();
    }

    #[test]
    fn left_click_runs_primary_immediately() {
        let mut app = test_app();
        let (view, cx) = app.add_window_view(|_, _| {
            MenuWidget::new(WidgetModules::default(), WidgetActive::default())
        });
        for label in ["액트 가이드", "타이머", "치트시트", "맵 기록"] {
            assert!(cx.debug_bounds(label).is_none(), "{label}");
        }
        assert!(cx.debug_bounds("화면 보정").is_some());
        let (commands, _subscription) = track_commands(&view, cx);
        click(cx, "설정", MouseButton::Left);
        assert!(matches!(
            commands.borrow().as_slice(),
            [Some(WidgetCommand::Settings)]
        ));
    }

    #[test]
    fn submenu_mark_touches_the_top_right_corner_inside_the_tile_border() {
        let mut app = test_app();
        let (_view, cx) = app.add_window_view(|_, _| {
            MenuWidget::new(WidgetModules::default(), WidgetActive::default())
        });
        let border = theme::border_width(cx.update(|window, _| window.scale_factor()));
        let tile = cx.debug_bounds("설정").unwrap();
        let mark = cx.debug_bounds("menu-corner-설정").unwrap();
        assert_eq!(mark.top(), tile.top() + border);
        assert_eq!(mark.right(), tile.right() - border);
    }

    #[test]
    fn only_active_toggles_are_marked_on() {
        let mut app = test_app();
        let modules = WidgetModules {
            guide: true,
            campaign_timer: true,
            cheatsheets: true,
            anoints: Some(exile_core::game::Game::Poe1),
            notepad: true,
            alarm: true,
            map_tracker: true,
        };
        let active = WidgetActive {
            guide: true,
            map_tracker: true,
            notepad: true,
            ..WidgetActive::default()
        };
        let (_view, cx) = app.add_window_view(|_, _| MenuWidget::new(modules, active));
        for selector in ["menu-on-액트 가이드", "menu-on-맵 기록"] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        for selector in [
            "menu-on-타이머",
            "menu-on-치트시트",
            "menu-on-성유 조합",
            "menu-on-설정",
            "menu-on-화면 보정",
        ] {
            assert!(cx.debug_bounds(selector).is_none(), "{selector}");
        }
        click(cx, "설정", MouseButton::Right);
        assert!(cx.debug_bounds("menu-on-스티커 메모").is_some());
        for selector in ["menu-on-알람", "menu-on-재시작", "menu-on-종료"] {
            assert!(cx.debug_bounds(selector).is_none(), "{selector}");
        }
    }

    #[test]
    fn right_click_pins_submenu_and_left_click_runs_its_command() {
        let mut app = test_app();
        let (view, cx) = app.add_window_view(|_, _| {
            MenuWidget::new(WidgetModules::default(), WidgetActive::default())
        });
        let (commands, _subscription) = track_commands(&view, cx);
        click(cx, "설정", MouseButton::Right);
        assert!(commands.borrow().is_empty());
        cx.read(|cx| assert!(!view.read(cx).selecting_submenu()));
        click(cx, "종료", MouseButton::Left);
        assert!(matches!(
            commands.borrow().as_slice(),
            [Some(WidgetCommand::Quit)]
        ));
    }

    #[test]
    fn held_and_pinned_timer_reset_require_a_second_pick_within_three_seconds() {
        for held in [true, false] {
            let mut app = test_app();
            let (view, cx) = app.add_window_view(|_, _| {
                MenuWidget::new(
                    WidgetModules {
                        guide: true,
                        campaign_timer: true,
                        ..WidgetModules::default()
                    },
                    WidgetActive::default(),
                )
            });
            let (commands, _subscription) = track_commands(&view, cx);
            if held {
                let mods = Modifiers::default();
                let timer = cx.debug_bounds("타이머").unwrap().center();
                cx.simulate_mouse_down(timer, MouseButton::Left, mods);
                cx.executor().advance_clock(HOLD_TIME);
                cx.run_until_parked();
                let reset = cx.debug_bounds("초기화").unwrap().center();
                cx.simulate_mouse_move(reset, Some(MouseButton::Left), mods);
                cx.simulate_mouse_up(reset, MouseButton::Left, mods);
                cx.run_until_parked();
            } else {
                click(cx, "타이머", MouseButton::Right);
                click(cx, "초기화", MouseButton::Left);
            }
            assert!(commands.borrow().is_empty());

            cx.executor().advance_clock(RESET_CONFIRM);
            cx.run_until_parked();
            click(cx, "초기화", MouseButton::Left);
            assert!(commands.borrow().is_empty());

            click(cx, "정말 초기화", MouseButton::Left);
            assert!(matches!(
                commands.borrow().as_slice(),
                [Some(WidgetCommand::ResetTimer)]
            ));
        }
    }

    #[test]
    fn either_button_on_pinned_parent_returns_to_main_grid() {
        let mut app = test_app();
        let (view, cx) = app.add_window_view(|_, _| {
            MenuWidget::new(WidgetModules::default(), WidgetActive::default())
        });
        let (commands, _subscription) = track_commands(&view, cx);
        for button in [MouseButton::Right, MouseButton::Left] {
            click(cx, "설정", MouseButton::Right);
            assert!(cx.debug_bounds("종료").is_some());
            click(cx, "설정", button);
            assert!(cx.debug_bounds("화면 보정").is_some());
            assert!(cx.debug_bounds("종료").is_none());
        }
        assert!(commands.borrow().is_empty());
    }

    #[test]
    fn left_hold_release_picks_a_submenu_command_or_dismisses() {
        for pick in [true, false] {
            let mut app = test_app();
            let (view, cx) = app.add_window_view(|_, _| {
                MenuWidget::new(WidgetModules::default(), WidgetActive::default())
            });
            let (commands, _subscription) = track_commands(&view, cx);
            let center = cx.debug_bounds("설정").unwrap().center();
            let mods = Modifiers::default();
            cx.simulate_mouse_down(center, MouseButton::Left, mods);
            cx.executor().advance_clock(HOLD_TIME);
            cx.run_until_parked();
            cx.read(|cx| assert!(view.read(cx).selecting_submenu()));
            let release = if pick {
                cx.debug_bounds("종료").unwrap().center()
            } else {
                center
            };
            cx.simulate_mouse_move(release, Some(MouseButton::Left), mods);
            cx.simulate_mouse_up(release, MouseButton::Left, mods);
            if pick {
                assert!(matches!(
                    commands.borrow().as_slice(),
                    [Some(WidgetCommand::Quit)]
                ));
            } else {
                assert!(matches!(commands.borrow().as_slice(), [None]));
            }
        }
    }
}
