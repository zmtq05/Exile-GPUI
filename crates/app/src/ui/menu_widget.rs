use crate::ui::widgets::Pressable as _;
use std::time::Duration;

use exile_core::game::Game;
use exile_core::settings::OverlayKind;
use gpui::{Context, EventEmitter, MouseButton, Task, Window, div, prelude::*};

use super::{
    settings_window::SettingsSection,
    theme::{self, Theme},
    widgets::{self, ButtonKind, Icon, Surface},
};
use crate::copy::{action, feature};

const HOLD_TIME: Duration = Duration::from_millis(250);
// 296×188 카드에서 양쪽 테두리·여백과 두 간격을 뺀 세 칸의 합.
const TILES_WIDTH: f32 = 272.;
const TILES_HEIGHT: f32 = 164.;
const CELL_GAP: f32 = 4.;
const CARD_PAD: f32 = 7.;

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
    QuickNote,
}

#[derive(Clone, Copy)]
enum Submenu {
    Settings,
    Guide,
}

struct SubmenuHint;

impl Render for SubmenuHint {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = &cx.global::<Theme>().for_overlay(OverlayKind::ItemMenu);
        // 툴팁은 루트 뷰 바깥 레이어에서 그려지므로 글꼴을 직접 지정한다.
        widgets::panel(theme, scale)
            .font(theme.font())
            .text_size(theme.px(theme::TEXT_SUB, scale))
            .text_color(theme.colors.muted_text)
            .whitespace_nowrap()
            .child(widgets::hint_pair(
                &[
                    widgets::HintInput::Hold(widgets::MousePart::Left),
                    widgets::HintInput::Mouse(widgets::MousePart::Right),
                ],
                "하위 메뉴",
                theme,
                scale,
            ))
    }
}

impl WidgetCommand {
    fn icon(self, size: gpui::Pixels) -> gpui::Div {
        use SettingsSection as Section;
        match self {
            Self::Settings => widgets::section_icon(Section::General, size),
            Self::Guide => widgets::section_icon(Section::Guide, size),
            Self::Calibrate => widgets::icon(Icon::Calibrate, size),
            Self::Restart => widgets::icon(Icon::Restart, size),
            Self::Quit => widgets::icon(Icon::Power, size),
            Self::GuideSelect => widgets::icon(Icon::User, size),
            Self::CheatSheet => widgets::section_icon(Section::CheatSheets, size),
            Self::Anoints => widgets::section_icon(Section::Anoints, size),
            Self::Notepad => widgets::section_icon(Section::Memo, size),
            Self::Alarm => widgets::section_icon(Section::Alarm, size),
            Self::MapTracker => widgets::section_icon(Section::MapTracker, size),
            Self::QuickNote => widgets::icon(Icon::Pencil, size),
        }
    }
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
            | Command::QuickNote => false,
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
        let whole = |base| theme::whole_px(base, font_size);
        let size = |tiles| whole(tiles) + 2 * (whole(CELL_GAP) + whole(CARD_PAD) + 1);
        (size(TILES_WIDTH), size(TILES_HEIGHT))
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
        if self.finished {
            return;
        }
        self.hold = None;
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
        let length = |base| theme::px(theme::whole_px(base, theme.font_size) as f32, scale);
        let gap = length(CELL_GAP);
        // 세 칸에 똑같이 나눌 수 없는 1px은 중앙 칸에서 조정해 설정을 커서에 맞춘다.
        let split = |base| {
            let total = theme::whole_px(base, theme.font_size);
            let side = (total + 1) / 3;
            [side, total - 2 * side, side].map(|px| theme::px(px as f32, scale))
        };
        let widths = split(TILES_WIDTH);
        let heights = split(TILES_HEIGHT);
        let submenu = self.submenu.map(|state| match state {
            SubmenuState::Held(submenu) | SubmenuState::Pinned(submenu) => submenu,
        });
        let cells: [Option<(&str, Command)>; 9] = match submenu {
            None => [
                self.modules
                    .notepad
                    .then_some((feature::STICKY_NOTE, Command::Notepad)),
                self.modules
                    .notepad
                    .then_some((feature::QUICK_NOTE, Command::QuickNote)),
                self.modules
                    .alarm
                    .then_some((feature::ALARM, Command::Alarm)),
                self.modules
                    .guide
                    .then_some((feature::ACT_GUIDE, Command::Guide)),
                Some((feature::SETTINGS, Command::Settings)),
                Some((feature::CALIBRATION, Command::Calibrate)),
                self.modules
                    .anoints
                    .map(|game| (feature::anoints(game), Command::Anoints)),
                self.modules
                    .cheatsheets
                    .then_some((feature::CHEAT_SHEETS, Command::CheatSheet)),
                self.modules
                    .map_tracker
                    .then_some((feature::MAP_TRACKER, Command::MapTracker)),
            ],
            Some(Submenu::Settings) => [
                None,
                Some((action::RESTART, Command::Restart)),
                None,
                None,
                Some((feature::SETTINGS, Command::Settings)),
                None,
                None,
                Some((action::QUIT, Command::Quit)),
                None,
            ],
            Some(Submenu::Guide) => [
                Some((feature::SLOT_SELECT, Command::GuideSelect)),
                None,
                None,
                Some((feature::ACT_GUIDE, Command::Guide)),
                None,
                None,
                None,
                None,
                None,
            ],
        };
        let grid = cells.as_chunks::<3>().0;
        let pinned = matches!(self.submenu, Some(SubmenuState::Pinned(_)));
        let visible_rows = grid
            .iter()
            .zip(heights)
            .filter(|(row, _)| !pinned || row.iter().any(Option::is_some));
        let rows = visible_rows.map(|(row, height)| {
            let slots = row
                .iter()
                .zip(widths)
                .filter(|(cell, _)| !pinned || cell.is_some());
            div()
                .flex()
                .when(pinned, |line| line.flex_1())
                .when(!pinned, |line| line.flex_none().h(height))
                .gap(gap)
                .children(slots.map(|(cell, width)| {
                    let slot = if pinned {
                        div().flex_1()
                    } else {
                        div().flex_none().w(width)
                    };
                    let Some((label, item)) = *cell else {
                        return slot;
                    };
                    let parent_submenu = match item {
                        Command::Settings => Some(Submenu::Settings),
                        Command::Guide => Some(Submenu::Guide),
                        Command::Calibrate
                        | Command::Restart
                        | Command::Quit
                        | Command::GuideSelect
                        | Command::CheatSheet
                        | Command::Anoints
                        | Command::Notepad
                        | Command::Alarm
                        | Command::MapTracker
                        | Command::QuickNote => None,
                    };
                    let command = (submenu.is_none() || parent_submenu.is_none()).then_some(item);
                    let on = command.is_some_and(|c| self.active.is_on(c));
                    let slot = slot.when(on, |slot| {
                        slot.debug_selector(move || format!("menu-on-{label}"))
                    });
                    let kind = if on {
                        ButtonKind::On
                    } else {
                        ButtonKind::Normal
                    };
                    let look = kind.look(Surface::Overlay.fills(theme));
                    let returning = command.is_none() && !self.selecting_submenu();
                    let title = if returning { action::BACK } else { label };
                    let icon_size = theme.px(16., scale);
                    let icon = if returning {
                        widgets::icon(Icon::Left, icon_size)
                    } else {
                        item.icon(icon_size)
                    };
                    let caption = div()
                        .flex()
                        .items_center()
                        .gap(theme.px(1., scale))
                        .child(
                            div()
                                .debug_selector(move || format!("menu-label-{title}"))
                                .child(title),
                        )
                        .when(parent_submenu.is_some() && !returning, |row| {
                            row.child(
                                widgets::icon(Icon::Forward, theme.px(10., scale))
                                    .debug_selector(move || format!("menu-chevron-{label}")),
                            )
                        });
                    let button = look
                        .apply(div())
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(gap)
                        .rounded(theme.radius(theme::Radius::Control, scale))
                        .when(on, |el| {
                            el.border(theme::border_width(scale))
                                .border_color(theme.colors.accent)
                        })
                        .text_size(theme.px(theme::TEXT_SUB, scale))
                        .line_height(theme.px(16., scale))
                        .whitespace_nowrap()
                        .child(icon.debug_selector(move || format!("menu-icon-{label}")))
                        .child(caption)
                        .debug_selector(move || label.into());
                    slot.child(match command {
                        Some(command) if self.selecting_submenu() => button.id(label).on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.finish(Some(command), cx);
                            }),
                        ),
                        Some(command) => button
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
                                button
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
                            }),
                        None => match submenu {
                            Some(submenu) if !self.selecting_submenu() => {
                                let button = button.pressable(
                                    label,
                                    true,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_pinned(submenu, cx);
                                    }),
                                );
                                button.on_mouse_down(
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
            .debug_selector(|| "menu-card".into())
            .size_full()
            .gap(gap)
            .p(length(CARD_PAD))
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
        app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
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
        cx.run_until_parked_with_frame();
    }

    #[test]
    fn left_click_runs_primary_immediately() {
        let mut app = test_app();
        let (view, ref mut cx) = app.add_window_view(|_, _| {
            MenuWidget::new(WidgetModules::default(), WidgetActive::default())
        });
        for label in [
            "액트 가이드",
            "스티커 메모",
            "빠른 메모",
            "알람",
            "치트시트",
            "맵 기록",
        ] {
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
        let (_view, mut cx) = app.add_window_view(|_, _| MenuWidget::new(modules, active));
        for selector in [
            "menu-on-액트 가이드",
            "menu-on-맵 기록",
            "menu-on-스티커 메모",
        ] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        for selector in [
            "menu-on-빠른 메모",
            "menu-on-알람",
            "menu-on-치트시트",
            "menu-on-성유 조합",
            "menu-on-설정",
            "menu-on-화면 보정",
        ] {
            assert!(cx.debug_bounds(selector).is_none(), "{selector}");
        }
    }

    #[test]
    fn right_click_pins_submenu_and_left_click_runs_its_command() {
        let mut app = test_app();
        let (view, ref mut cx) = app.add_window_view(|_, _| {
            MenuWidget::new(WidgetModules::default(), WidgetActive::default())
        });
        let (commands, _subscription) = track_commands(&view, cx);
        let tile = cx.debug_bounds("설정").unwrap();
        click(cx, "설정", MouseButton::Right);
        assert!(commands.borrow().is_empty());
        cx.read(|cx| assert!(!view.read(cx).selecting_submenu()));
        let quit = cx.debug_bounds("종료").unwrap();
        let parent = cx.debug_bounds("설정").unwrap();
        assert!(quit.size.width > tile.size.width * 2., "{quit:?}");
        assert_eq!(quit.center().x, parent.center().x);
        click(cx, "종료", MouseButton::Left);
        assert!(matches!(
            commands.borrow().as_slice(),
            [Some(WidgetCommand::Quit)]
        ));
    }

    #[test]
    fn tiles_follow_the_enabled_features_in_grid_order() {
        for (notepad, alarm) in [(true, true), (true, false), (false, true)] {
            let mut app = test_app();
            let (_view, ref mut cx) = app.add_window_view(|_, _| {
                MenuWidget::new(
                    WidgetModules {
                        guide: true,
                        cheatsheets: true,
                        anoints: Some(Game::Poe1),
                        notepad,
                        alarm,
                        map_tracker: true,
                    },
                    WidgetActive::default(),
                )
            });
            let guide = cx.debug_bounds("액트 가이드").unwrap();
            let settings = cx.debug_bounds("설정").unwrap();
            let calibrate = cx.debug_bounds("화면 보정").unwrap();
            for (label, shown, below) in [
                ("스티커 메모", notepad, guide),
                ("빠른 메모", notepad, settings),
                ("알람", alarm, calibrate),
            ] {
                let tile = cx.debug_bounds(label);
                assert_eq!(tile.is_some(), shown, "{label}");
                if let Some(tile) = tile {
                    assert_eq!(tile.left(), below.left(), "{label}");
                    assert!(tile.bottom() < below.top(), "{label}");
                }
            }
            assert!(cx.debug_bounds("타이머").is_none());
            click(cx, "설정", MouseButton::Right);
            for label in ["스티커 메모", "빠른 메모", "알람"] {
                assert!(cx.debug_bounds(label).is_none(), "{label}");
            }
        }
    }

    #[test]
    fn note_tiles_run_their_own_commands() {
        for (label, quick) in [("스티커 메모", false), ("빠른 메모", true)] {
            let mut app = test_app();
            let (view, ref mut cx) = app.add_window_view(|_, _| {
                MenuWidget::new(
                    WidgetModules {
                        notepad: true,
                        ..WidgetModules::default()
                    },
                    WidgetActive::default(),
                )
            });
            let (commands, _subscription) = track_commands(&view, cx);
            click(cx, label, MouseButton::Left);
            let commands = commands.borrow();
            assert!(
                match commands.as_slice() {
                    [Some(WidgetCommand::QuickNote)] => quick,
                    [Some(WidgetCommand::Notepad)] => !quick,
                    _ => false,
                },
                "{label}"
            );
        }
    }

    #[test]
    fn either_button_on_pinned_parent_returns_to_main_grid() {
        let mut app = test_app();
        let (view, ref mut cx) = app.add_window_view(|_, _| {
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
            let (view, ref mut cx) = app.add_window_view(|_, _| {
                MenuWidget::new(WidgetModules::default(), WidgetActive::default())
            });
            let (commands, _subscription) = track_commands(&view, cx);
            let center = cx.debug_bounds("설정").unwrap().center();
            let mods = Modifiers::default();
            cx.simulate_mouse_down(center, MouseButton::Left, mods);
            cx.advance_clock(HOLD_TIME);
            cx.run_until_parked_with_frame();
            cx.read(|cx| assert!(view.read(cx).selecting_submenu()));
            assert!(cx.debug_bounds("menu-label-뒤로").is_none());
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
