use super::{
    SessionModel,
    icon_set::IconSet,
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, ButtonKind, Theme},
};
use crate::{
    session::{NoticeLevel, Session, SlotSummary},
    slots::ImportTarget,
};
use exile_core::{
    acquire::{Availability, GemPlan, Source},
    datapack::GemColor,
    game::Game,
    guide::{Bandit, Conditions, Icon, SpanKind},
    ids::GemId,
    state::GemChoice,
};
use exile_platform::hook::tick_ms;
use gpui::{
    Bounds, ClickEvent, Context, Div, Entity, EventEmitter, MouseButton, MouseMoveEvent, Pixels,
    Point, ScrollHandle, Subscription, Window, canvas, div, prelude::*,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Debug)]
pub enum CharacterEvent {
    PermanentBonus(&'static str, bool),
    Select(u8),
    Delete(u8),
    ResetProgress,
    Import(ImportTarget),
    CopyPob { generation: u64 },
    ConfirmConditions(Conditions),
    SkillSet(usize, bool),
    SkillSetsAll(bool),
    Tree(usize, bool),
    TreesAll(bool),
    Choice(GemId, Option<GemChoice>),
    Acquired(GemId, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteRelease {
    Confirmed(u8),
    TooShort,
    Canceled,
}

#[derive(Default)]
pub struct DeleteHold(Option<Press>);
struct Press {
    slot: u8,
    generation: u64,
    start: u32,
    bounds: Bounds<Pixels>,
}
impl DeleteHold {
    pub fn begin(&mut self, slot: u8, generation: u64, start: u32, bounds: Bounds<Pixels>) {
        self.0 = Some(Press {
            slot,
            generation,
            start,
            bounds,
        });
    }
    pub fn track(&mut self, position: Point<Pixels>, active: bool, generation: u64) {
        if self
            .0
            .as_ref()
            .is_some_and(|p| !active || p.generation != generation || !p.bounds.contains(&position))
        {
            self.0 = None;
        }
    }
    pub fn release(
        &mut self,
        position: Point<Pixels>,
        active: bool,
        generation: u64,
        now: u32,
    ) -> DeleteRelease {
        self.track(position, active, generation);
        match self.0.take() {
            Some(press) if now.wrapping_sub(press.start) >= 500 => {
                DeleteRelease::Confirmed(press.slot)
            }
            Some(_) => DeleteRelease::TooShort,
            None => DeleteRelease::Canceled,
        }
    }
}

pub struct CharacterSettings {
    model: Entity<SessionModel>,
    hold: DeleteHold,
    bounds: Rc<[Cell<Option<Bounds<Pixels>>>; 9]>,
    delete_hint: bool,
    confirm_reset: bool,
    unacquired_only: bool,
    draft: Option<Conditions>,
    error: Option<String>,
    controls_scroll: ScrollHandle,
    gems_scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}
impl EventEmitter<CharacterEvent> for CharacterSettings {}
impl CharacterSettings {
    pub fn new(model: Entity<SessionModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut generation = model.read(cx).session.view_generation();
        let subscriptions = [
            cx.observe(&model, move |this, model, cx| {
                let current = model.read(cx).session.view_generation();
                if generation != current {
                    this.reset();
                    generation = current;
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.hold.0.take().is_some() {
                    cx.notify();
                }
            }),
        ];
        Self {
            model,
            hold: Default::default(),
            bounds: Rc::new(Default::default()),
            delete_hint: false,
            confirm_reset: false,
            unacquired_only: false,
            draft: None,
            error: None,
            controls_scroll: ScrollHandle::new(),
            gems_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }
    pub(crate) fn reset(&mut self) {
        self.hold.0 = None;
        self.delete_hint = false;
        self.confirm_reset = false;
        self.draft = None;
    }

    fn dismiss_delete_hint(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.delete_hint) {
            cx.notify();
        }
    }
    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    fn action(
        item: Div,
        event: CharacterEvent,
        generation: u64,
        enabled: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let id: gpui::ElementId = match &event {
            CharacterEvent::Select(n) => ("slot", usize::from(*n)).into(),
            CharacterEvent::Delete(_) => unreachable!("삭제 버튼은 길게 누르기로 별도 구성"),
            CharacterEvent::ResetProgress => "confirm-reset-progress".into(),
            CharacterEvent::Import(ImportTarget::New) => "import-new".into(),
            CharacterEvent::Import(ImportTarget::Current) => "import-current".into(),
            CharacterEvent::CopyPob { .. } => "copy-pob".into(),
            CharacterEvent::ConfirmConditions(_) => "confirm-conditions".into(),
            CharacterEvent::Tree(i, _) => ("tree", *i).into(),
            CharacterEvent::TreesAll(selected) => ("trees-all", *selected as usize).into(),
            CharacterEvent::SkillSet(i, _) => ("set", *i).into(),
            CharacterEvent::SkillSetsAll(selected) => ("sets-all", *selected as usize).into(),
            CharacterEvent::PermanentBonus(id, _) => (*id).into(),
            CharacterEvent::Acquired(..) => "acquired".into(),
            CharacterEvent::Choice(_, choice) => match choice {
                None => "auto".into(),
                Some(GemChoice::Skip) => "skip".into(),
                Some(GemChoice::Act(act)) => usize::from(*act).into(),
            },
        };
        item.id(id).when(enabled, |item| {
            item.on_click(cx.listener(move |view, click, _, cx| {
                if is_action_click(click)
                    && view.model.read(cx).session.view_generation() == generation
                {
                    cx.emit(event.clone());
                }
            }))
        })
    }
    fn slot_row(
        &self,
        row: SlotSummary,
        active: u8,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let number = row.number;
        let can_delete = row.can_delete();
        let selected = number == active;
        let mut status = Vec::new();
        if row.occupied {
            if selected {
                status.push("사용 중".into());
            }
            if !row.writable {
                status.push("읽기 전용".into());
            }
            if let Some(act) = row.guide_max_act {
                status.push(format!("{act}막"));
            }
        }
        let label = if row.occupied {
            row.label.replace(['\r', '\n'], " ")
        } else {
            "빈 슬롯".into()
        };
        let pick = theme::settings_choice(selected, theme, scale)
            .when(row.occupied, |pick| {
                theme::settings_control_hover(pick, selected)
            })
            .gap(theme.px(6., scale))
            .flex_1()
            .min_w_0()
            .debug_selector(|| format!("character-slot-{number}"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(!row.occupied, |name| {
                        name.debug_selector(|| format!("character-slot-name-{number}:{label}"))
                    })
                    .child(format!("{number} · {label}")),
            )
            .when(!status.is_empty(), |pick| {
                let status = status.join(" · ");
                pick.child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_right()
                        .text_size(theme.px(11., scale))
                        .text_color(if selected {
                            theme::ACCENT_TEXT
                        } else {
                            theme::MUTED_TEXT
                        })
                        .debug_selector(|| format!("character-slot-status-{number}"))
                        .child(
                            div()
                                .debug_selector(|| {
                                    format!("character-slot-status-{number}:{status}")
                                })
                                .child(status),
                        ),
                )
            });
        let row = div()
            .flex()
            .items_center()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(Self::action(
                pick,
                CharacterEvent::Select(number),
                generation,
                row.occupied,
                cx,
            ));
        if !can_delete {
            return row;
        }
        let index = usize::from(number - 1);
        let fill = self
            .hold
            .0
            .as_ref()
            .filter(|p| p.slot == number)
            .map_or(0., |p| {
                tick_ms().wrapping_sub(p.start).min(500) as f32 / 500.
            });
        let bounds = self.bounds.clone();
        let delete =
            theme::settings_control_hover(theme::settings_choice(false, theme, scale), false);
        row.child(
            div()
                .flex_shrink_0()
                .on_children_prepainted(move |children, _, _| {
                    bounds[index].set(children.first().copied())
                })
                .child(
                    delete
                        .relative()
                        .whitespace_nowrap()
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .h_full()
                                .w(gpui::relative(fill))
                                .bg(theme::BUTTON_BORDER),
                        )
                        .child(div().relative().child("삭제"))
                        .id(("delete", index))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                if window.is_window_active()
                                    && this.model.read(cx).session.view_generation() == generation
                                    && let Some(bounds) = this.bounds[index].get()
                                {
                                    this.hold.begin(number, generation, tick_ms(), bounds);
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui::MouseUpEvent, window, cx| {
                                if this.hold.0.as_ref().is_none_or(|p| p.slot != number) {
                                    return;
                                }
                                match this.hold.release(
                                    event.position,
                                    window.is_window_active(),
                                    this.model.read(cx).session.view_generation(),
                                    tick_ms(),
                                ) {
                                    DeleteRelease::Confirmed(slot) => {
                                        this.delete_hint = false;
                                        cx.emit(CharacterEvent::Delete(slot));
                                    }
                                    DeleteRelease::TooShort => this.delete_hint = true,
                                    DeleteRelease::Canceled => {}
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if this.hold.0.as_ref().is_some_and(|p| p.slot == number) {
                                    this.hold.0 = None;
                                    cx.notify();
                                }
                            }),
                        ),
                ),
        )
    }
}
fn is_action_click(click: &ClickEvent) -> bool {
    matches!(click, ClickEvent::Keyboard(_)) || is_left_click(click)
}
fn checkbox(label: impl gpui::IntoElement, checked: bool, theme: &Theme, scale: f32) -> Div {
    theme::settings_toggle(checked, theme, scale).child(label)
}
fn column() -> Div {
    div().flex().flex_col().min_w_0().flex_1()
}
fn row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(theme.px(theme::SETTINGS_GAP, scale))
}

impl Render for CharacterSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let session = &self.model.read(cx).session;
        let poe1 = session.game() == Game::Poe1;
        let generation = session.view_generation();
        let active = session.active_slot();
        let rows = session.slot_summaries();
        let writable = rows[usize::from(active - 1)].writable;
        let can_copy_pob = session.selected_raw_pob().is_some();
        let state = session.active_state();
        let draft = self.draft.unwrap_or(state.conditions);
        let stage = |id: &'static str, item: Div, conditions| {
            item.when(writable, |item| theme::settings_control_hover(item, false))
                .debug_selector(move || format!("character-condition-{id}"))
                .id(id)
                .when(writable, |item| {
                    item.on_click(cx.listener(move |view, click, _, cx| {
                        if is_action_click(click)
                            && view.model.read(cx).session.view_generation() == generation
                        {
                            view.confirm_reset = false;
                            view.draft = Some(conditions);
                            cx.notify();
                        }
                    }))
                })
        };
        let button_kind = |enabled| {
            if enabled {
                ButtonKind::Normal
            } else {
                ButtonKind::Disabled
            }
        };
        let import_button = |label, target, enabled| {
            Self::action(
                theme::settings_control(label, button_kind(enabled), theme, scale),
                CharacterEvent::Import(target),
                generation,
                enabled,
                cx,
            )
        };
        let mut left = div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(
                theme::settings_subtitle("캐릭터와 PoB")
                    .text_size(theme.px(12., scale))
                    .line_height(theme.px(16., scale)),
            )
            .child(
                row(theme, scale)
                    .debug_selector(|| "character-pob-actions".into())
                    .child(import_button("PoB → 새 슬롯", ImportTarget::New, true))
                    .child(import_button("PoB → 현재", ImportTarget::Current, writable))
                    .child(
                        Self::action(
                            theme::settings_control(
                                "PoB 코드 복사",
                                button_kind(can_copy_pob),
                                theme,
                                scale,
                            ),
                            CharacterEvent::CopyPob { generation },
                            generation,
                            can_copy_pob,
                            cx,
                        )
                        .debug_selector(|| "character-copy-pob".into()),
                    )
                    .child(
                        theme::settings_control("초기화", button_kind(writable), theme, scale)
                            .id("reset-progress")
                            .debug_selector(|| "character-reset-progress".into())
                            .when(writable, |item| {
                                item.on_click(cx.listener(move |view, click, _, cx| {
                                    if is_action_click(click)
                                        && view.model.read(cx).session.view_generation()
                                            == generation
                                    {
                                        view.draft = None;
                                        view.confirm_reset = !view.confirm_reset;
                                        cx.notify();
                                    }
                                }))
                            }),
                    ),
            )
            .when(self.confirm_reset && writable, |left| {
                left.child(if poe1 {
                    "진행·젬·트리·이름 초기화?"
                } else {
                    "진행·이름 초기화?"
                })
                .child(
                    row(theme, scale)
                        .child(
                            Self::action(
                                theme::settings_control("초기화", ButtonKind::Normal, theme, scale),
                                CharacterEvent::ResetProgress,
                                generation,
                                writable,
                                cx,
                            )
                            .debug_selector(|| "character-reset-confirm".into()),
                        )
                        .child(
                            theme::settings_control("취소", ButtonKind::Normal, theme, scale)
                                .id("cancel-reset-progress")
                                .debug_selector(|| "character-reset-cancel".into())
                                .on_click(cx.listener(|this, click, _, cx| {
                                    if is_action_click(click) {
                                        this.confirm_reset = false;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            .children(
                self.error
                    .as_ref()
                    .map(|e| theme::settings_notice(false, theme, scale).child(e.clone())),
            )
            .children(session.pob_copy_notice().map(|notice| {
                div()
                    .when(notice.level == NoticeLevel::Error, |line| {
                        line.text_color(theme::SETTINGS_ERROR)
                    })
                    .child(notice.text.clone())
            }))
            .children(
                rows.into_iter()
                    .map(|r| self.slot_row(r, active, generation, scale, cx)),
            )
            .when(self.delete_hint, |left| {
                left.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .child("0.5초 길게 누르기"),
                )
            })
            .child(
                div()
                    .w_full()
                    .h(theme::px(theme::BORDER_WIDTH, scale))
                    .mt(theme.px(6., scale))
                    .bg(theme::SETTINGS_DIVIDER)
                    .flex_shrink_0()
                    .debug_selector(|| "character-controls-rule".into()),
            )
            .child(theme::settings_subtitle("조건"))
            .when(poe1, |left| {
                left.child(
                    row(theme, scale).child("도적:").children(
                        [
                            (Bandit::None, "모두 처치"),
                            (Bandit::Alira, "알리라"),
                            (Bandit::Kraityn, "크레이틴"),
                            (Bandit::Oak, "오크"),
                        ]
                        .into_iter()
                        .map(|(bandit, label)| {
                            let selected = bandit == draft.bandit;
                            stage(
                                label,
                                theme::settings_choice(selected, theme, scale).child(label),
                                Conditions { bandit, ..draft },
                            )
                        }),
                    ),
                )
            })
            .child(
                row(theme, scale)
                    .child(stage(
                        "league-start",
                        checkbox("리그 시작", draft.league_start, theme, scale),
                        Conditions {
                            league_start: !draft.league_start,
                            ..draft
                        },
                    ))
                    .when(session.guide_uses_optionals(), |row| {
                        row.child(stage(
                            "optionals",
                            checkbox("선택 항목", draft.optionals, theme, scale),
                            Conditions {
                                optionals: !draft.optionals,
                                ..draft
                            },
                        ))
                    })
                    .when(poe1, |row| {
                        row.child(stage(
                            "library",
                            checkbox("도서관", draft.library, theme, scale),
                            Conditions {
                                library: !draft.library,
                                ..draft
                            },
                        ))
                    }),
            );
        if self.draft.is_some() && draft != state.conditions {
            left = left
                .when(draft.requires_progress_reset(state.conditions), |left| {
                    left.child("진행 초기화됨")
                })
                .child(
                    row(theme, scale)
                        .child(Self::action(
                            theme::settings_control("적용", ButtonKind::Normal, theme, scale),
                            CharacterEvent::ConfirmConditions(draft),
                            generation,
                            writable,
                            cx,
                        ))
                        .child(
                            theme::settings_control("취소", ButtonKind::Normal, theme, scale)
                                .id("cancel-conditions")
                                .on_click(cx.listener(|this, click, _, cx| {
                                    if is_action_click(click) {
                                        this.draft = None;
                                        cx.notify();
                                    }
                                })),
                        ),
                );
        }
        if let Some(pob) = session.active_pob() {
            let selection_header = |title, group, enabled, event: fn(bool) -> CharacterEvent| {
                row(theme, scale)
                    .whitespace_nowrap()
                    .child(theme::settings_subtitle(title))
                    .child(
                        div()
                            .flex()
                            .gap(theme.px(theme::SETTINGS_GAP, scale))
                            .children([("모두", true), ("해제", false)].map(
                                |(label, selected)| {
                                    Self::action(
                                        theme::settings_control(
                                            label,
                                            button_kind(enabled),
                                            theme,
                                            scale,
                                        ),
                                        event(selected),
                                        generation,
                                        enabled,
                                        cx,
                                    )
                                    .debug_selector(
                                        move || format!("character-{group}-all-{selected}"),
                                    )
                                },
                            )),
                    )
            };
            let sets_enabled = writable && state.skill_set_selection.len() == pob.skill_sets.len();
            let sets = column()
                .flex_grow(1.2)
                .child(selection_header(
                    "스킬 세트",
                    "sets",
                    sets_enabled,
                    CharacterEvent::SkillSetsAll,
                ))
                .children(pob.skill_sets.iter().enumerate().map(|(i, set)| {
                    let checked = state.skill_set_selection.get(i).copied().unwrap_or(false);
                    let title = if set.title.trim().is_empty() {
                        format!("스킬 세트 {}", i + 1)
                    } else {
                        set.title.clone()
                    };
                    let item = checkbox(
                        div().flex_1().min_w_0().truncate().child(title),
                        checked,
                        theme,
                        scale,
                    )
                    .when(sets_enabled, |item| {
                        theme::settings_control_hover(item, false)
                    });
                    Self::action(
                        item,
                        CharacterEvent::SkillSet(i, !checked),
                        generation,
                        sets_enabled,
                        cx,
                    )
                    .debug_selector(move || format!("character-set-{i}"))
                }));
            left = left.child(
                div()
                    .flex()
                    .items_start()
                    .gap(theme.px(8., scale))
                    .child(sets)
                    .when(poe1, |row| {
                        let selected = &state.tree_selection;
                        let trees_enabled = writable && selected.len() == pob.specs.len();
                        let trees = column()
                            .child(selection_header(
                                "트리",
                                "trees",
                                trees_enabled,
                                CharacterEvent::TreesAll,
                            ))
                            .children(pob.specs.iter().enumerate().map(|(i, tree)| {
                                let checked = selected.get(i).copied().unwrap_or(false);
                                let title = if tree.title.trim().is_empty() {
                                    format!("트리 {}", i + 1)
                                } else {
                                    tree.title.clone()
                                };
                                let item = checkbox(
                                    div().flex_1().min_w_0().truncate().child(title),
                                    checked,
                                    theme,
                                    scale,
                                )
                                .when(trees_enabled, |item| {
                                    theme::settings_control_hover(item, false)
                                });
                                Self::action(
                                    item,
                                    CharacterEvent::Tree(i, !checked),
                                    generation,
                                    trees_enabled,
                                    cx,
                                )
                                .debug_selector(move || format!("character-tree-{i}"))
                            }));
                        row.child(trees)
                    }),
            );
        }
        if !poe1 {
            left = left.child("영구 보너스");
            for bonus in exile_core::permanent_bonuses::BONUSES {
                let checked = state.permanent_bonuses.contains(bonus.id);
                left = left.child(Self::action(
                    checkbox(
                        format!("{}막 · {}", bonus.act, bonus.label),
                        checked,
                        theme,
                        scale,
                    ),
                    CharacterEvent::PermanentBonus(bonus.id, !checked),
                    generation,
                    writable,
                    cx,
                ));
            }
        }
        // Win32 captures the mouse on button down. Listen in the capture phase,
        // including moves outside our element/window, rather than using hover.
        let view = cx.weak_entity();
        if self
            .hold
            .0
            .as_ref()
            .is_some_and(|p| tick_ms().wrapping_sub(p.start) < 500)
        {
            window.request_animation_frame();
        }
        div()
            .size_full()
            .flex()
            .gap(theme.px(10., scale))
            .when(self.delete_hint, |root| {
                root.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                    this.dismiss_delete_hint(cx);
                }))
                .on_scroll(cx.listener(|this, _, _, cx| this.dismiss_delete_hint(cx)))
            })
            .child(
                column()
                    .min_h_0()
                    .relative()
                    .child(
                        column()
                            .min_h_0()
                            .id("character-controls")
                            .overflow_y_scroll()
                            .track_scroll(&self.controls_scroll)
                            .pr(theme::px(TRACK_WIDTH, scale))
                            .child(left),
                    )
                    .child(vertical_scrollbar(
                        &self.controls_scroll,
                        "character-controls",
                        scale,
                    )),
            )
            .when(poe1, |root| {
                root.child(
                    div()
                        .w(theme::px(theme::BORDER_WIDTH, scale))
                        .h_full()
                        .flex_shrink_0()
                        .bg(theme::SETTINGS_DIVIDER)
                        .debug_selector(|| "character-column-rule".into()),
                )
                .child(
                    div()
                        .relative()
                        .w(theme.px(270., scale))
                        .max_w(gpui::relative(0.5))
                        .flex_shrink_0()
                        .child(self.gem_column(session, writable, generation, scale, cx)),
                )
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Capture {
                                let _ = view.update(cx, |this, cx| {
                                    if this.hold.0.is_some() {
                                        if e.pressed_button == Some(MouseButton::Left) {
                                            this.hold.track(
                                                e.position,
                                                window.is_window_active(),
                                                this.model.read(cx).session.view_generation(),
                                            );
                                        } else {
                                            this.hold.0 = None;
                                        }
                                        if this.hold.0.is_none() {
                                            cx.notify();
                                        }
                                    }
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}

impl CharacterSettings {
    fn gem_column(
        &self,
        session: &Session,
        writable: bool,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let plan = session.active_plan();
        let mut visible_gems = plan
            .into_iter()
            .flat_map(|plan| plan.gems.values())
            .filter(|gem| !self.unacquired_only || !gem.acquired)
            .peekable();
        let no_unacquired = self.unacquired_only
            && plan.is_some_and(|plan| !plan.gems.is_empty())
            && visible_gems.peek().is_none();
        column()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .min_h_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .id("character-gems")
            .debug_selector(|| "character-gems".into())
            .child(
                row(theme, scale)
                    .flex_shrink_0()
                    .child(
                        theme::settings_subtitle("젬")
                            .text_size(theme.px(12., scale))
                            .line_height(theme.px(16., scale)),
                    )
                    .children([("전체", false), ("미획득", true)].map(
                        |(label, unacquired_only)| {
                            let kind = if self.unacquired_only == unacquired_only {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Normal
                            };
                            theme::settings_control(label, kind, theme, scale)
                                .id(("gem-filter", unacquired_only as usize))
                                .debug_selector(move || {
                                    format!("character-gem-filter-{unacquired_only}")
                                })
                                .on_click(cx.listener(move |this, click, _, cx| {
                                    if is_action_click(click)
                                        && this.unacquired_only != unacquired_only
                                    {
                                        this.unacquired_only = unacquired_only;
                                        cx.notify();
                                    }
                                }))
                        },
                    )),
            )
            .child({
                let list = column()
                    .min_h_0()
                    .id("character-gems-list")
                    .overflow_y_scroll()
                    .track_scroll(&self.gems_scroll)
                    .pr(theme::px(TRACK_WIDTH, scale))
                    .gap(theme.px(4., scale))
                    .when(no_unacquired, |list| {
                        list.child(
                            div()
                                .flex_shrink_0()
                                .text_color(theme::MUTED_TEXT)
                                .debug_selector(|| "character-gems-unacquired-empty".into())
                                .child("없음"),
                        )
                    })
                    .children(std::iter::from_fn(|| {
                        let gem = visible_gems.next()?;
                        Some(gem_row(session, gem, writable, generation, scale, cx).when(
                            visible_gems.peek().is_some(),
                            |row| {
                                row.pb(theme.px(4., scale))
                                    .border_b(theme::px(theme::BORDER_WIDTH, scale))
                                    .border_color(theme::SETTINGS_DIVIDER)
                            },
                        ))
                    }));
                column()
                    .relative()
                    .min_h_0()
                    .child(list)
                    .child(vertical_scrollbar(
                        &self.gems_scroll,
                        "character-gems-list",
                        scale,
                    ))
            })
    }
}
fn gem_row(
    session: &Session,
    gem: &GemPlan,
    writable: bool,
    generation: u64,
    scale: f32,
    cx: &Context<CharacterSettings>,
) -> gpui::Stateful<Div> {
    let theme = cx.global::<Theme>();
    let pack = session.pack();
    let names = &pack.names;
    let name = names
        .gems
        .get(&gem.gem)
        .map_or(gem.gem.as_str(), |n| n.ko.as_str());
    let color = pack.gems.get(&gem.gem).map_or(GemColor::White, |g| g.color);
    let mut header = row(theme, scale);
    let mut source = None;
    if let Some(c) = &gem.selected {
        let (icon, label) = match c.source {
            Source::Quest => (
                Some(Icon::Quest),
                Some(format!(
                    "{}막 {} 보상",
                    c.act,
                    names
                        .quests
                        .get(&c.quest)
                        .map_or(c.quest.as_str(), |n| n.ko.as_str())
                )),
            ),
            Source::Vendor => (
                Some(Icon::Buy),
                Some(format!(
                    "{}막 {}",
                    c.act,
                    names
                        .npcs
                        .get(&c.npc)
                        .map_or(c.npc.as_str(), |n| n.ko.as_str())
                )),
            ),
            Source::Unknown => (None, None),
        };
        header = header
            .children(icon.and_then(|i| cx.global::<IconSet>().image(i, theme.px(18., scale))));
        source = label;
    }
    let source = source.or_else(|| match gem.availability {
        Availability::Yes => None,
        Availability::No => Some("획득 불가".into()),
        Availability::Unknown => Some("미상".into()),
    });
    header = header
        .child(
            div()
                .text_color(theme::span_color(SpanKind::Gem(color)))
                .child(name.to_owned()),
        )
        .children(source.map(|s| div().text_color(theme::MUTED_TEXT).child(s)));
    let choose = |label: String, value| {
        let selected = session.active_state().gem_choices.get(&gem.gem).copied() == value;
        let item = theme::settings_gem_choice(label, selected, writable, theme, scale);
        CharacterSettings::action(
            item,
            CharacterEvent::Choice(gem.gem.clone(), value),
            generation,
            writable,
            cx,
        )
    };
    let candidate_acts = session
        .guide_acts()
        .filter(|&act| gem.candidates.iter().any(|candidate| candidate.act == act));
    let acquired = CharacterSettings::action(
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .child("획득")
            .child(theme::settings_toggle(gem.acquired, theme, scale))
            .when(writable, |item| theme::settings_control_hover(item, false)),
        CharacterEvent::Acquired(gem.gem.clone(), !gem.acquired),
        generation,
        writable,
        cx,
    );
    let choices = row(theme, scale)
        .child(choose("자동".into(), None))
        .children(candidate_acts.map(|act| choose(format!("{act}막"), Some(GemChoice::Act(act)))))
        .child(choose("제외".into(), Some(GemChoice::Skip)))
        .child(div().flex_1())
        .child(acquired);
    div()
        .id(gem.gem.as_str().to_owned())
        .debug_selector(|| format!("character-gem-{}", gem.gem.as_str()))
        .flex_shrink_0()
        .child(header)
        .child(choices)
}
