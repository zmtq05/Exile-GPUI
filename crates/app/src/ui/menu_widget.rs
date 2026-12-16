use std::time::Duration;

use gpui::{
    ClickEvent, Context, EventEmitter, MouseButton, PathBuilder, Task, Window, canvas, div,
    prelude::*,
};

use super::{
    map_info::is_left_click,
    theme::{self, ButtonKind, Theme},
};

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

/// 모서리 초록 삼각형(하위 메뉴 있음)의 뜻을 알려 주는 툴팁.
const SUBMENU_HINT: &str = "길게 누르거나 우클릭: 하위 메뉴";

struct SubmenuHint;

impl Render for SubmenuHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        theme::panel(theme, scale)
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
            .top(theme.px(3., scale))
            .right(theme.px(3., scale))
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
                            window.paint_path(path, theme::ACCENT_TEXT);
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
}

pub(crate) struct WidgetEvent(pub(crate) Option<WidgetCommand>);

#[derive(Default)]
pub struct WidgetModules {
    pub guide: bool,
    pub campaign_timer: bool,
    pub cheatsheets: bool,
    pub anoints: bool,
    pub notepad: bool,
    pub alarm: bool,
    pub map_tracker: bool,
}

/// 메뉴를 연 순간 켜져 있는 기능. 켜진 버튼은 초록으로 채운다.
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
    /// 켜고 끄는 버튼이면 지금 켜져 있는지, 한 번 실행하고 끝나는 버튼이면 `None`.
    fn state(&self, command: WidgetCommand) -> Option<bool> {
        use WidgetCommand as Command;
        match command {
            Command::Guide => Some(self.guide),
            Command::ToggleTimer => Some(self.campaign_timer),
            Command::CheatSheet => Some(self.cheatsheets),
            Command::Anoints => Some(self.anoints),
            Command::Notepad => Some(self.notepad),
            Command::Alarm => Some(self.alarm),
            Command::MapTracker => Some(self.map_tracker),
            Command::Settings
            | Command::Calibrate
            | Command::Restart
            | Command::Quit
            | Command::GuideSelect
            | Command::ResetTimer => None,
        }
    }
}

/// 오버레이 배경(검정)에 초록을 `amount`만큼 섞은 색. 투명도는 오버레이 설정을 따른다.
fn accent_fill(theme: &Theme, amount: f32) -> gpui::Rgba {
    let background = theme.background();
    gpui::Rgba {
        r: background.r + (theme::ACCENT.r - background.r) * amount,
        g: background.g + (theme::ACCENT.g - background.g) * amount,
        b: background.b + (theme::ACCENT.b - background.b) * amount,
        a: background.a,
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

    fn finish(&mut self, command: Option<WidgetCommand>, cx: &mut Context<Self>) {
        if !self.finished {
            self.finished = true;
            self.hold = None;
            cx.emit(WidgetEvent(command));
        }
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
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        let gap = theme.px(theme::GAP, scale);
        let submenu = self.submenu.map(|state| match state {
            SubmenuState::Held(submenu) | SubmenuState::Pinned(submenu) => submenu,
        });
        let cells: [Option<(&str, Option<Command>)>; 9] = match submenu {
            None => [
                None,
                (self.modules.guide && self.modules.campaign_timer)
                    .then_some(("타이머", Some(Command::ToggleTimer))),
                None,
                self.modules
                    .guide
                    .then_some(("가이드", Some(Command::Guide))),
                Some(("설정", Some(Command::Settings))),
                Some(("화면 보정", Some(Command::Calibrate))),
                self.modules
                    .anoints
                    .then_some(("성유 / 감정", Some(Command::Anoints))),
                self.modules
                    .cheatsheets
                    .then_some(("치트시트", Some(Command::CheatSheet))),
                self.modules
                    .map_tracker
                    .then_some(("맵 기록", Some(Command::MapTracker))),
            ],
            Some(Submenu::Settings) => [
                None,
                Some(("재시작", Some(Command::Restart))),
                self.modules
                    .notepad
                    .then_some(("고정 메모", Some(Command::Notepad))),
                self.modules.alarm.then_some(("알람", Some(Command::Alarm))),
                Some(("설정", None)),
                None,
                None,
                Some(("종료", Some(Command::Quit))),
                None,
            ],
            Some(Submenu::Guide) => [
                Some(("가이드 선택", Some(Command::GuideSelect))),
                None,
                None,
                Some(("가이드", None)),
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
                Some(("초기화", Some(Command::ResetTimer))),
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
                    let on = command
                        .and_then(|command| self.active.state(command))
                        .unwrap_or(false);
                    let slot = slot.when(on, |slot| {
                        slot.debug_selector(move || format!("menu-on-{label}"))
                    });
                    let button = if on {
                        theme::button(label, ButtonKind::On, theme, scale)
                            .bg(accent_fill(theme, 0.12))
                    } else {
                        theme::button(label, ButtonKind::Normal, theme, scale)
                            .bg(theme.background())
                            .border_color(theme::LINE_STRONG)
                    }
                    .size_full()
                    .px(theme.px(4., scale))
                    .id(label)
                    .debug_selector(move || label.into());
                    slot.child(match command {
                        Some(command) if self.selecting_submenu() => button.on_mouse_up(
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
                                _ => None,
                            };
                            button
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
                                .on_click(cx.listener(move |this, click: &ClickEvent, _, cx| {
                                    if is_left_click(click)
                                        && !this.selecting_submenu()
                                        && (parent_submenu.is_none() || this.submenu.is_none())
                                    {
                                        this.finish(Some(command), cx);
                                    }
                                }))
                        }
                        None => match self.submenu {
                            Some(SubmenuState::Pinned(submenu)) => {
                                with_corner_mark(button, label, theme, scale)
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |this, _, _, cx| {
                                            this.toggle_pinned(submenu, cx);
                                        }),
                                    )
                                    .on_click(cx.listener(move |this, click, _, cx| {
                                        if is_left_click(click) {
                                            this.toggle_pinned(submenu, cx);
                                        }
                                    }))
                            }
                            _ => button,
                        },
                    })
                }))
        });
        theme::panel_frame(theme, scale)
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
        for label in ["가이드", "타이머", "치트시트", "맵 기록"] {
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
    fn only_active_toggles_are_marked_on() {
        let mut app = test_app();
        let modules = WidgetModules {
            guide: true,
            campaign_timer: true,
            cheatsheets: true,
            anoints: true,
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
        for selector in ["menu-on-가이드", "menu-on-맵 기록"] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        for selector in [
            "menu-on-타이머",
            "menu-on-치트시트",
            "menu-on-성유 / 감정",
            "menu-on-설정",
            "menu-on-화면 보정",
        ] {
            assert!(cx.debug_bounds(selector).is_none(), "{selector}");
        }
        click(cx, "설정", MouseButton::Right);
        assert!(cx.debug_bounds("menu-on-고정 메모").is_some());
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
