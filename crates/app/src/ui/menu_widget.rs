use std::time::Duration;

use gpui::{ClickEvent, Context, EventEmitter, MouseButton, Task, Window, div, prelude::*};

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
    VendorSearch,
    ToggleTimer,
    ResetTimer,
}

#[derive(Clone, Copy)]
enum Submenu {
    Settings,
    Guide,
    Timer,
}

pub(crate) struct WidgetEvent(pub(crate) Option<WidgetCommand>);

#[derive(Default)]
pub(crate) struct WidgetModules {
    pub guide: bool,
    pub campaign_timer: bool,
    pub vendor_search: bool,
    pub cheatsheets: bool,
    pub anoints: bool,
    pub notepad: bool,
    pub alarm: bool,
    pub map_tracker: bool,
}

#[derive(Default)]
pub(crate) struct MenuWidget {
    hold: Option<Task<()>>,
    submenu: Option<Submenu>,
    finished: bool,
    modules: WidgetModules,
}

impl MenuWidget {
    pub(crate) fn new(modules: WidgetModules) -> Self {
        Self {
            modules,
            ..Self::default()
        }
    }

    pub(crate) fn physical_size(font_size: u8) -> (u32, u32) {
        let size = |cell: u32| {
            ((3 * cell + 4 * theme::GAP as u32) * u32::from(font_size))
                .div_ceil(theme::FONT_SIZE as u32)
        };
        (size(CELL_WIDTH), size(CELL_HEIGHT))
    }

    pub(crate) fn selecting_submenu(&self) -> bool {
        self.submenu.is_some()
    }

    fn begin_hold(&mut self, submenu: Submenu, cx: &mut Context<Self>) {
        if self.finished || self.hold.is_some() {
            return;
        }
        let timer = cx.background_executor().timer(HOLD_TIME);
        self.hold = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |view, cx| {
                view.submenu = Some(submenu);
                cx.notify();
            });
        }));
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
        let cells: [Option<(&str, Option<Command>)>; 9] = match self.submenu {
            None => [
                None,
                (self.modules.guide && self.modules.campaign_timer)
                    .then_some(("타이머", Some(Command::ToggleTimer))),
                (self.modules.guide && self.modules.vendor_search)
                    .then_some(("상점 검색", Some(Command::VendorSearch))),
                self.modules
                    .guide
                    .then_some(("가이드", Some(Command::Guide))),
                Some(("설정", Some(Command::Settings))),
                Some(("화면 보정", Some(Command::Calibrate))),
                self.modules
                    .anoints
                    .then_some(("성유 · 감정", Some(Command::Anoints))),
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
                    let button = theme::button(label, ButtonKind::Normal, theme, scale)
                        .size_full()
                        .px(theme.px(4., scale))
                        .bg(theme.background())
                        .border_color(theme::LINE_STRONG)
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
                            let submenu = match command {
                                Command::Settings => Some(Submenu::Settings),
                                Command::Guide => Some(Submenu::Guide),
                                Command::ToggleTimer => Some(Submenu::Timer),
                                _ => None,
                            };
                            button
                                .when_some(submenu, |button, submenu| {
                                    button.on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.begin_hold(submenu, cx);
                                        }),
                                    )
                                })
                                .on_click(cx.listener(move |this, click: &ClickEvent, _, cx| {
                                    if is_left_click(click) && !this.selecting_submenu() {
                                        this.finish(Some(command), cx);
                                    }
                                }))
                        }
                        None => button,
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

    use gpui::{Modifiers, TestAppContext};

    use super::*;

    #[test]
    fn settings_button_requires_a_left_button_press_and_release() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            })
        });
        let (view, cx) = app.add_window_view(|_, _| MenuWidget::new(WidgetModules::default()));
        for label in ["가이드", "타이머", "상점 검색", "치트시트", "맵 기록"] {
            assert!(cx.debug_bounds(label).is_none(), "{label}");
        }
        assert!(cx.debug_bounds("화면 보정").is_some());
        let commands = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&commands);
        let _subscription = cx.update(|_, app| {
            app.subscribe(&view, move |_, &WidgetEvent(command), _| {
                received.borrow_mut().push(command)
            })
        });
        let center = cx.debug_bounds("설정").unwrap().center();
        let modifiers = Modifiers::default();
        cx.simulate_mouse_down(center, MouseButton::Left, modifiers);
        cx.simulate_mouse_down(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Right, modifiers);
        cx.simulate_mouse_up(center, MouseButton::Left, modifiers);
        assert!(commands.borrow().is_empty());

        cx.simulate_click(center, modifiers);
        assert!(matches!(
            commands.borrow().as_slice(),
            [Some(WidgetCommand::Settings)]
        ));
    }
}
