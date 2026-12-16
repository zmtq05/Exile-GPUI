use std::{
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use exile_core::{
    geometry::{PhysicalRect, clamp_into},
    notepad::{AlarmClock, MAX_ACTIVE_ALARMS, NotepadStore, alarm_length_label, format_remaining},
    state::store::StoreError,
};
use exile_platform::{window, window::WindowMode};
use gpui::{prelude::*, *};

use super::theme::{self, Theme};
use super::widgets::{self, ButtonKind, is_left_click};
use crate::copy::{action, feature};
use crate::overlay::{
    OverlayWindow, adopt_overlay, open_hidden_overlay, place_overlay_and_measure,
};

#[derive(Default)]
pub struct QolModel {
    pub notes: NotepadStore,
    pub clock: AlarmClock,
    path: Option<PathBuf>,
    read_only: bool,
    pub(crate) load_warning: Option<String>,
}

impl QolModel {
    pub(crate) fn load(path: PathBuf) -> Self {
        let loaded = NotepadStore::load(&path);
        let mut clock = AlarmClock::default();
        clock.restore(&loaded.value.alarms, Instant::now(), unix_now());
        Self {
            notes: loaded.value,
            path: Some(path),
            read_only: !loaded.writable,
            load_warning: loaded
                .notices
                .into_iter()
                .next()
                .map(|notice| notice.message),
            clock,
        }
    }

    pub(crate) fn update_alarms<T>(
        &mut self,
        now: Instant,
        edit: impl FnOnce(&mut AlarmClock) -> Option<T>,
    ) -> Option<T> {
        let mut clock = self.clock.clone();
        let result = edit(&mut clock)?;
        let mut notes = self.notes.clone();
        notes.alarms = clock.saved(now, unix_now());
        if let Err(error) = self.save(notes) {
            log::warn!("알람 저장 실패: {error}");
            return None;
        }
        self.clock = clock;
        Some(result)
    }

    pub(crate) fn save(&mut self, notes: NotepadStore) -> Result<bool, StoreError> {
        if self.notes == notes {
            return Ok(false);
        }
        if let Some(path) = &self.path {
            if self.read_only {
                return Err(StoreError::NotWritable(path.clone()));
            }
            notes.save(path)?;
        }
        self.notes = notes;
        Ok(true)
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub struct PinnedNotepadView {
    model: Entity<QolModel>,
}

impl PinnedNotepadView {
    pub fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self { model }
    }
}

impl Render for PinnedNotepadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let notes = &self.model.read(cx).notes;
        div()
            .size_full()
            .overflow_hidden()
            .bg(theme.background())
            .font(theme.font())
            .text_color(theme::TEXT)
            .text_size(theme.px(theme::FONT_SIZE, scale))
            .line_height(theme.px(20., scale))
            .p(theme.px(8., scale))
            .children(notes.pinned_tabs().map(|tab| {
                div()
                    .child(
                        widgets::section_title(tab.title.clone(), theme, scale)
                            .truncate()
                            .text_size(theme.px(theme::FONT_SIZE, scale))
                            .text_color(theme::BONE)
                            .debug_selector(|| format!("pinned-note:{}", tab.title)),
                    )
                    .children(tab.lines.iter().map(|line| {
                        div()
                            .truncate()
                            .debug_selector(|| format!("pinned-line:{line}"))
                            .child(if line.is_empty() {
                                " ".to_owned()
                            } else {
                                line.clone()
                            })
                    }))
            }))
    }
}

pub(crate) struct AlarmClose;

pub struct AlarmView {
    model: Entity<QolModel>,
    scroll: gpui::ScrollHandle,
}

impl AlarmView {
    pub fn new(model: Entity<QolModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self {
            model,
            scroll: gpui::ScrollHandle::new(),
        }
    }
}

impl EventEmitter<AlarmClose> for AlarmView {}

impl Render for AlarmView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let data = self.model.read(cx);
        let now = Instant::now();
        let full = data.clock.active().len() >= MAX_ACTIVE_ALARMS;
        let read_only = data.read_only;
        let presets = data.notes.alarm_presets_mins.iter().map(|&mins| {
            widgets::button(alarm_length_label(mins), ButtonKind::Normal, theme, scale)
                .id(("alarm-start", usize::from(mins)))
                .debug_selector(move || format!("alarm-start-{mins}"))
                .when_else(
                    full || read_only,
                    |button| button.opacity(0.5),
                    |button| {
                        button.on_click(cx.listener(move |this, click, _, cx| {
                            if is_left_click(click) {
                                this.model.update(cx, |data, cx| {
                                    let now = Instant::now();
                                    if data
                                        .update_alarms(now, |clock| clock.start(now, mins, None))
                                        .is_some()
                                    {
                                        cx.notify();
                                    }
                                });
                            }
                        }))
                    },
                )
        });
        let running = data.clock.active().iter().map(|alarm| {
            let id = alarm.id;
            let secs = alarm.remaining_secs(now);
            div()
                .flex()
                .items_center()
                .gap(theme.px(10., scale))
                .px(theme.px(10., scale))
                .py(theme.px(6., scale))
                .rounded(theme.px(theme::RADIUS, scale))
                .border(theme::px(theme::BORDER_WIDTH, scale))
                .border_color(theme::LINE)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme::BODY_TEXT)
                        .child(alarm.label.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(theme.px(theme::TEXT_LG, scale))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::TEXT)
                        .child(format_remaining(secs)),
                )
                .child(
                    widgets::button(action::CANCEL, ButtonKind::Normal, theme, scale)
                        .id(("alarm-cancel", id as usize))
                        .debug_selector(move || format!("alarm-cancel-{id}"))
                        .when_else(
                            read_only,
                            |button| button.opacity(0.5),
                            |button| {
                                button.on_click(cx.listener(move |this, click, _, cx| {
                                    if is_left_click(click) {
                                        this.model.update(cx, |data, cx| {
                                            if data
                                                .update_alarms(Instant::now(), |clock| {
                                                    clock.cancel(id).then_some(())
                                                })
                                                .is_some()
                                            {
                                                cx.notify();
                                            }
                                        });
                                    }
                                }))
                            },
                        ),
                )
        });
        let active = data.clock.active().len();
        let count = if read_only {
            format!(
                "진행 중 {active}/{MAX_ACTIVE_ALARMS} | 알람 파일을 저장할 수 없어 바꿀 수 없습니다"
            )
        } else if full {
            format!(
                "진행 중 {active}/{MAX_ACTIVE_ALARMS} | 하나를 취소해야 새로 시작할 수 있습니다"
            )
        } else {
            format!("진행 중 {active}/{MAX_ACTIVE_ALARMS}")
        };
        let has_presets = !data.notes.alarm_presets_mins.is_empty();
        let header = widgets::overlay_header(feature::ALARM, None, theme, scale)
            .child(div().flex_1())
            .child(widgets::close_button(
                "alarm-close",
                cx.listener(|_, _, _, cx| cx.emit(AlarmClose)),
                theme,
                scale,
            ));
        let body = div()
            .flex_1()
            .id("alarm-body")
            .flex()
            .flex_col()
            .gap(theme.px(8., scale))
            .p(theme.px(12., scale))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_shrink_0()
                    .gap(theme.px(6., scale))
                    .children(presets),
            )
            .when(!has_presets, |body| {
                body.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .child("편의 도구에서 알람 프리셋을 추가할 수 있습니다."),
                )
            })
            .when(active > 0 || has_presets, |body| {
                body.child(
                    div()
                        .flex_shrink_0()
                        .mt(theme.px(2., scale))
                        .pt(theme.px(8., scale))
                        .border_t(theme::px(theme::BORDER_WIDTH, scale))
                        .border_color(theme::LINE)
                        .flex()
                        .flex_col()
                        .gap(theme.px(6., scale))
                        .when_else(
                            active == 0,
                            |section| {
                                section.when(has_presets, |section| {
                                    section.child(widgets::empty_state_with_hint(
                                        "진행 중인 알람 없음",
                                        if read_only {
                                            "알람 파일을 저장할 수 없어 새로 시작할 수 없습니다"
                                        } else {
                                            "위 버튼을 누르면 바로 시작합니다"
                                        },
                                        theme,
                                        scale,
                                    ))
                                })
                            },
                            |section| {
                                section
                                    .child(
                                        widgets::section_title(count.clone(), theme, scale)
                                            .text_color(if full || read_only {
                                                theme::WARNING_TEXT
                                            } else {
                                                theme::MUTED_TEXT
                                            })
                                            .debug_selector(move || {
                                                format!("alarm-running-count:{count}")
                                            }),
                                    )
                                    .children(running)
                            },
                        ),
                )
            });
        widgets::overlay_panel(
            header,
            widgets::scroll_area(body, &self.scroll, "alarm", scale).flex_1(),
            None,
            theme,
            scale,
        )
        .size_full()
    }
}

pub(crate) struct AlarmWindow {
    window: OverlayWindow<AlarmView>,
    _close_subscription: Subscription,
    placed: Option<PhysicalRect>,
}

fn alarm_rect(client: PhysicalRect, font_size: u8) -> PhysicalRect {
    clamp_into(
        PhysicalRect {
            x: client
                .x
                .saturating_add_unsigned(client.width.saturating_sub(380) / 2),
            y: client.y.saturating_add(48),
            width: (380 * u32::from(font_size)).div_ceil(14),
            height: (260 * u32::from(font_size)).div_ceil(14),
        },
        client,
    )
}

impl AlarmWindow {
    pub(crate) fn open(
        cx: &mut AsyncApp,
        model: Entity<QolModel>,
        client: PhysicalRect,
        scale: f32,
        mut on_close: impl FnMut(WindowId) + 'static,
    ) -> anyhow::Result<Self> {
        let mut subscription = None;
        let window = cx.update(|cx| {
            let rect = alarm_rect(client, cx.global::<Theme>().font_size);
            open_hidden_overlay(cx, rect, scale, |window, cx| {
                let id = window.window_handle().window_id();
                subscription = Some(cx.subscribe(&cx.entity(), move |_, _, _: &AlarmClose, _| {
                    on_close(id);
                }));
                AlarmView::new(model, cx)
            })
        })?;
        if let Err(error) = adopt_overlay(window.hwnd(), WindowMode::Interactive) {
            window.close(cx);
            return Err(error);
        }
        Ok(Self {
            window,
            _close_subscription: subscription.expect("alarm close subscription"),
            placed: None,
        })
    }

    pub(crate) fn id(&self) -> WindowId {
        self.window.handle().window_id()
    }

    pub(crate) fn refresh(&self, cx: &mut AsyncApp) {
        let _ = self.window.handle().update(cx, |_, _, cx| cx.notify());
    }

    pub(crate) fn place(
        &mut self,
        client: PhysicalRect,
        font_size: u8,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = alarm_rect(client, font_size);
        let hwnd = self.window.hwnd();
        if self.placed == Some(rect)
            || rect.width == 0
            || rect.height == 0
            || !foreground()
            || place_overlay_and_measure(hwnd, rect) != Some(rect)
        {
            return false;
        }
        let first = self.placed.is_none();
        if first && (!foreground() || window::try_show(hwnd).is_err()) {
            return false;
        }
        self.placed = Some(rect);
        first
    }

    pub(crate) fn close(self, cx: &mut AsyncApp) {
        window::hide(self.window.hwnd());
        self.window.close(cx);
    }
}

#[cfg(test)]
mod persistence_tests {
    use std::time::Instant;

    use super::QolModel;

    #[test]
    fn corrupt_notepad_warning_names_only_the_backup_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        std::fs::write(&path, b"{").unwrap();

        let warning = QolModel::load(path).load_warning.unwrap();
        let backup = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name();
        let name = backup.to_str().unwrap();
        assert!(name.starts_with(&format!("{}.broken-", exile_core::notepad::FILE)));
        assert!(warning.contains(name));
        assert!(!warning.contains(dir.path().to_str().unwrap()));
    }

    #[test]
    fn running_alarms_survive_a_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let mut model = QolModel::load(path.clone());
        let now = Instant::now();
        model
            .update_alarms(now, |clock| clock.start(now, 5, None))
            .unwrap();

        let reloaded = QolModel::load(path.clone());
        let [alarm] = reloaded.clock.active() else {
            panic!("restored {} alarms", reloaded.clock.active().len());
        };
        assert_eq!(alarm.label, "5분 알람");
        assert!((298..=300).contains(&alarm.remaining_secs(Instant::now())));

        let mut model = reloaded;
        let id = model.clock.active()[0].id;
        model
            .update_alarms(Instant::now(), |clock| clock.cancel(id).then_some(()))
            .unwrap();
        assert!(QolModel::load(path).clock.active().is_empty());
    }

    #[test]
    fn failed_alarm_save_keeps_the_last_committed_clock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::notepad::FILE);
        let mut model = QolModel::load(path.clone());
        let now = Instant::now();
        model.read_only = true;
        assert!(
            model
                .update_alarms(now, |clock| clock.start(now, 5, None))
                .is_none()
        );
        assert!(model.clock.active().is_empty());

        model.read_only = false;
        let id = model
            .update_alarms(now, |clock| clock.start(now, 5, None))
            .unwrap();
        model.read_only = true;
        assert!(
            model
                .update_alarms(now, |clock| clock.cancel(id).then_some(()))
                .is_none()
        );
        let deadline = model.clock.active()[0].deadline;
        let expire = |clock: &mut exile_core::notepad::AlarmClock| {
            let expired = clock.expired(deadline);
            (!expired.is_empty()).then_some(expired)
        };
        assert!(model.update_alarms(deadline, expire).is_none());
        assert_eq!(model.clock.active()[0].id, id);
        assert_eq!(
            QolModel::load(path.clone()).notes.alarms,
            model.notes.alarms
        );

        model.read_only = false;
        assert_eq!(model.update_alarms(deadline, expire).unwrap()[0].id, id);
        assert!(model.update_alarms(deadline, expire).is_none());
        assert!(QolModel::load(path).clock.active().is_empty());
    }
}

#[cfg(test)]
mod view_tests {
    use std::time::Instant;

    use gpui::{AppContext as _, Modifiers, TestAppContext, px, size};

    use super::{AlarmView, QolModel};
    use crate::ui::theme::Theme;

    #[test]
    fn read_only_alarm_window_says_alarms_cannot_start_or_change() {
        let mut app = TestAppContext::single();
        app.update(|cx| {
            cx.set_global(Theme {
                font_family: "Malgun Gothic".into(),
                font_size: 14,
                overlay_opacity: 100,
            })
        });
        let model = app.new(|_| QolModel {
            read_only: true,
            ..QolModel::default()
        });
        let source = model.clone();
        let (_, cx) = app.add_window_view(move |_, cx| AlarmView::new(source, cx));
        cx.simulate_resize(size(px(380.), px(260.)));
        assert!(
            cx.debug_bounds("알람 파일을 저장할 수 없어 새로 시작할 수 없습니다")
                .is_some()
        );
        assert!(
            cx.debug_bounds("위 버튼을 누르면 바로 시작합니다")
                .is_none()
        );
        let preset = cx.debug_bounds("alarm-start-5").unwrap().center();
        cx.simulate_click(preset, Modifiers::default());
        cx.run_until_parked();
        assert!(model.read_with(cx, |data, _| data.clock.active().is_empty()));

        model.update(cx, |data, cx| {
            data.clock.start(Instant::now(), 5, None);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            cx.debug_bounds(
                "alarm-running-count:진행 중 1/4 | 알람 파일을 저장할 수 없어 바꿀 수 없습니다"
            )
            .is_some()
        );
        let cancel = cx.debug_bounds("alarm-cancel-1").unwrap().center();
        cx.simulate_click(cancel, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(model.read_with(cx, |data, _| data.clock.active().len()), 1);
    }
}
