use super::{
    SessionModel,
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    theme::{self, ButtonKind, Theme},
};
use crate::{
    session::{NoticeLevel, Session, SlotSummary},
    slots::ImportTarget,
};
use exile_core::{
    game::Game,
    guide::{Bandit, Conditions},
    ids::GemId,
    pob::milestones::title_level,
    state::GemChoice,
};
use exile_platform::hook::tick_ms;
use gpui::{
    Bounds, ClickEvent, Context, Div, Entity, EventEmitter, FontWeight, MouseButton,
    MouseMoveEvent, Pixels, Point, ScrollHandle, Subscription, Window, canvas, div, prelude::*,
};
use std::{cell::Cell, rc::Rc};

mod gems;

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CharacterViewMode {
    #[default]
    All,
    Character,
    Gems,
}

pub struct CharacterSettings {
    model: Entity<SessionModel>,
    hold: DeleteHold,
    bounds: Rc<[Cell<Option<Bounds<Pixels>>>; 9]>,
    delete_hint: bool,
    confirm_reset: bool,
    show_empty_slots: bool,
    unacquired_only: bool,
    draft: Option<Conditions>,
    error: Option<String>,
    mode: CharacterViewMode,
    standalone_scroll: ScrollHandle,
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
            show_empty_slots: false,
            unacquired_only: false,
            draft: None,
            error: None,
            mode: CharacterViewMode::default(),
            standalone_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }
    pub(crate) fn set_mode(&mut self, mode: CharacterViewMode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    pub(crate) fn cancel_delete_hold(&mut self) {
        self.hold.0 = None;
    }

    pub(crate) fn reset(&mut self) {
        self.cancel_delete_hold();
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
        let pick = div()
            .flex()
            .items_center()
            .self_stretch()
            .pl(theme.px(8., scale))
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
        let row = theme::settings_choice(selected, theme, scale)
            .pl_0()
            .w_full()
            .min_w_0()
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
            .map(|p| tick_ms().wrapping_sub(p.start).min(500) as f32 / 500.);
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
                        .children(fill.map(|fill| {
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .h_full()
                                .w(gpui::relative(fill))
                                .bg(theme::DANGER_BG)
                                .debug_selector(move || format!("character-delete-hold-{number}"))
                        }))
                        .child(
                            div()
                                .relative()
                                .text_color(theme::DANGER_TEXT)
                                .child("삭제"),
                        )
                        .id(("delete", index))
                        .debug_selector(move || format!("character-delete-{number}"))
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

    fn empty_slots_toggle(
        &self,
        label: String,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        let selector_label = label.clone();
        theme::settings_control_hover(theme::settings_choice(false, theme, scale), false)
            .w_full()
            .min_w_0()
            .id("character-empty-slots-toggle")
            .debug_selector(|| "character-empty-slots-toggle".into())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(theme::MUTED_TEXT)
                    .debug_selector(move || {
                        format!("character-empty-slots-toggle:{selector_label}")
                    })
                    .child(label),
            )
            .on_click(cx.listener(move |this, click, _, cx| {
                if is_action_click(click)
                    && this.model.read(cx).session.view_generation() == generation
                {
                    this.show_empty_slots = !this.show_empty_slots;
                    cx.notify();
                }
            }))
    }
}
fn is_action_click(click: &ClickEvent) -> bool {
    matches!(click, ClickEvent::Keyboard(_)) || is_left_click(click)
}
fn checkbox(label: impl gpui::IntoElement, checked: bool, theme: &Theme, scale: f32) -> Div {
    theme::settings_toggle(checked, theme, scale)
        .gap(theme.px(8., scale))
        .child(label)
}
fn button_kind(enabled: bool) -> ButtonKind {
    if enabled {
        ButtonKind::Normal
    } else {
        ButtonKind::Disabled
    }
}

fn current_slot_import_label(active: u8) -> String {
    format!("PoB → {active}번 슬롯")
}

/// Slots are `(number, occupied)`. Populated slots and the active slot always
/// show. Other empty slots show only when `show_empty` is set.
fn visible_slot_numbers(slots: &[(u8, bool)], active: u8, show_empty: bool) -> Vec<u8> {
    slots
        .iter()
        .filter(|&&(number, occupied)| occupied || number == active || show_empty)
        .map(|&(number, _)| number)
        .collect()
}

/// Empty slots other than the active one; these are what the toggle hides.
fn collapsible_empty_slot_count(slots: &[(u8, bool)], active: u8) -> usize {
    slots
        .iter()
        .filter(|&&(number, occupied)| !occupied && number != active)
        .count()
}

fn empty_slots_toggle_label(collapsible: usize, show_empty: bool) -> Option<String> {
    if collapsible == 0 {
        None
    } else if show_empty {
        Some("빈 슬롯 접기".into())
    } else {
        Some(format!("빈 슬롯 {collapsible}개 펼치기"))
    }
}

fn condition_toggle(label: &'static str, checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .flex_1()
        .min_w_0()
        .gap(theme.px(theme::SETTINGS_GAP, scale))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .child(theme::settings_toggle(checked, theme, scale))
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

fn ruled_row(theme: &Theme, scale: f32) -> Div {
    row(theme, scale)
        .min_h(theme.px(28., scale))
        .border_b(theme::px(1., scale))
        .border_color(theme::LINE)
}

impl CharacterSettings {
    fn character_section(
        &self,
        session: &Session,
        writable: bool,
        generation: u64,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let poe1 = session.game() == Game::Poe1;
        let active = session.active_slot();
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
        let import_button = |label, target, enabled| {
            Self::action(
                theme::settings_control(label, button_kind(enabled), theme, scale),
                CharacterEvent::Import(target),
                generation,
                enabled,
                cx,
            )
        };
        let summaries = session.slot_summaries();
        let slot_flags: Vec<(u8, bool)> = summaries
            .iter()
            .map(|summary| (summary.number, summary.occupied))
            .collect();
        let visible_slots = visible_slot_numbers(&slot_flags, active, self.show_empty_slots);
        let empty_toggle_label = empty_slots_toggle_label(
            collapsible_empty_slot_count(&slot_flags, active),
            self.show_empty_slots,
        );
        let mut character = column()
            .flex_shrink_0()
            .child(theme::section_rule("캐릭터 슬롯", theme, scale))
            .child(
                row(theme, scale)
                    .debug_selector(|| "character-pob-actions".into())
                    .child(
                        import_button("PoB → 새 슬롯", ImportTarget::New, true)
                            .debug_selector(|| "character-import-new".into()),
                    )
                    .child(
                        import_button(
                            &current_slot_import_label(active),
                            ImportTarget::Current,
                            writable,
                        )
                        .debug_selector(|| "character-import-current".into()),
                    )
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
                                theme::settings_control(
                                    "초기화",
                                    ButtonKind::DangerConfirm,
                                    theme,
                                    scale,
                                ),
                                CharacterEvent::ResetProgress,
                                generation,
                                writable,
                                cx,
                            )
                            .debug_selector(|| "character-reset-confirm".into()),
                        )
                        .child(
                            theme::settings_control("취소", ButtonKind::Quiet, theme, scale)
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
                summaries
                    .into_iter()
                    .filter(|r| visible_slots.contains(&r.number))
                    .map(|r| self.slot_row(r, active, generation, scale, cx)),
            )
            .when(empty_toggle_label.is_some(), |left| {
                left.child(self.empty_slots_toggle(
                    empty_toggle_label.unwrap_or_default(),
                    generation,
                    scale,
                    cx,
                ))
            })
            .when(self.delete_hint, |left| {
                left.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .child("0.5초 길게 누르기"),
                )
            })
            .child(theme::section_rule("가이드 조건", theme, scale))
            .when(poe1, |left| {
                left.child(
                    ruled_row(theme, scale)
                        .justify_between()
                        .child(div().flex_shrink_0().child("도적"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme.px(theme::SETTINGS_GAP, scale))
                                .children(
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
                                            theme::settings_choice(selected, theme, scale)
                                                .child(label),
                                            Conditions { bandit, ..draft },
                                        )
                                    }),
                                ),
                        ),
                )
            })
            .child(ruled_row(theme, scale).child(stage(
                "league-start",
                condition_toggle("리그 시작", draft.league_start, theme, scale),
                Conditions {
                    league_start: !draft.league_start,
                    ..draft
                },
            )))
            .when(session.guide_uses_optionals(), |section| {
                section.child(ruled_row(theme, scale).child(stage(
                    "optionals",
                    condition_toggle("선택 항목", draft.optionals, theme, scale),
                    Conditions {
                        optionals: !draft.optionals,
                        ..draft
                    },
                )))
            })
            .when(poe1, |section| {
                section.child(ruled_row(theme, scale).child(stage(
                    "library",
                    condition_toggle("도서관", draft.library, theme, scale),
                    Conditions {
                        library: !draft.library,
                        ..draft
                    },
                )))
            });
        if self.draft.is_some() && draft != state.conditions {
            character = character
                .when(draft.requires_progress_reset(state.conditions), |left| {
                    left.child("진행 초기화됨")
                })
                .child(
                    ruled_row(theme, scale)
                        .child(Self::action(
                            theme::settings_control("적용", ButtonKind::Primary, theme, scale),
                            CharacterEvent::ConfirmConditions(draft),
                            generation,
                            writable,
                            cx,
                        ))
                        .child(
                            theme::settings_control("취소", ButtonKind::Quiet, theme, scale)
                                .id("cancel-conditions")
                                .debug_selector(|| "character-conditions-cancel".into())
                                .on_click(cx.listener(|this, click, _, cx| {
                                    if is_action_click(click) {
                                        this.draft = None;
                                        cx.notify();
                                    }
                                })),
                        ),
                );
        }
        if session.active_pob().is_some() || !poe1 {
            character = character.child(theme::section_rule("빌드 선택", theme, scale));
        }
        if let Some(pob) = session.active_pob() {
            let selection_header = |title, group, enabled, event: fn(bool) -> CharacterEvent| {
                row(theme, scale)
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_size(theme.px(12., scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::BODY_TEXT)
                            .flex_1()
                            .child(title),
                    )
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
            // Shows the level a title switches at, so users see which titles the level alert reads.
            let label = |title: &str, fallback: String, selector: String| {
                let shown = if title.trim().is_empty() {
                    fallback
                } else {
                    title.to_owned()
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(theme.px(6., scale))
                    .child(div().min_w_0().truncate().child(shown))
                    .when_some(title_level(title), |label, level| {
                        label.child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme.px(11., scale))
                                .text_color(theme::DIM_TEXT)
                                .debug_selector(move || selector)
                                .child(format!("Lv {level}")),
                        )
                    })
            };
            let sets_enabled = writable && state.skill_set_selection.len() == pob.skill_sets.len();
            let sets = column()
                .child(selection_header(
                    "스킬 세트",
                    "sets",
                    sets_enabled,
                    CharacterEvent::SkillSetsAll,
                ))
                .children(pob.skill_sets.iter().enumerate().map(|(i, set)| {
                    let checked = state.skill_set_selection.get(i).copied().unwrap_or(false);
                    let item = checkbox(
                        label(
                            &set.title,
                            format!("스킬 세트 {}", i + 1),
                            format!("character-set-level-{i}"),
                        ),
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
            character = character.child(
                div()
                    .flex()
                    .items_start()
                    .gap(theme.px(12., scale))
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
                                let item = checkbox(
                                    label(
                                        &tree.title,
                                        format!("트리 {}", i + 1),
                                        format!("character-tree-level-{i}"),
                                    ),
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
            character = character.child(
                div()
                    .text_size(theme.px(12., scale))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::BODY_TEXT)
                    .child("영구 보너스"),
            );
            for bonus in exile_core::permanent_bonuses::BONUSES {
                let checked = state.permanent_bonuses.contains(bonus.id);
                character = character.child(ruled_row(theme, scale).child(Self::action(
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
                )));
            }
        }
        character
    }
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
        let content = column()
            .flex_shrink_0()
            .when(self.mode != CharacterViewMode::Gems, |content| {
                content.child(self.character_section(session, writable, generation, scale, cx))
            })
            .when(
                poe1 && self.mode != CharacterViewMode::Character,
                |content| content.child(self.gem_section(session, writable, generation, scale, cx)),
            )
            .when(self.delete_hint, |root| {
                root.capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                    this.dismiss_delete_hint(cx);
                }))
                .on_scroll(cx.listener(|this, _, _, cx| this.dismiss_delete_hint(cx)))
            })
            .pb(theme.px(10., scale));
        let root = div().relative();
        let root = if self.mode == CharacterViewMode::All {
            root.size_full()
                .child(
                    div()
                        .size_full()
                        .id("character-controls")
                        .overflow_y_scroll()
                        .track_scroll(&self.standalone_scroll)
                        .pr(theme::px(TRACK_WIDTH, scale))
                        .child(content),
                )
                .child(vertical_scrollbar(
                    &self.standalone_scroll,
                    "character-controls",
                    scale,
                ))
        } else {
            root.child(content)
        };
        root.child(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(occupied: &[u8]) -> Vec<(u8, bool)> {
        (1..=9)
            .map(|number| (number, occupied.contains(&number)))
            .collect()
    }

    #[test]
    fn current_slot_import_label_names_the_active_slot() {
        assert_eq!(current_slot_import_label(1), "PoB → 1번 슬롯");
        assert_eq!(current_slot_import_label(3), "PoB → 3번 슬롯");
        assert_eq!(current_slot_import_label(9), "PoB → 9번 슬롯");
        assert_ne!(current_slot_import_label(3), "PoB → 새 슬롯");
        assert_ne!(current_slot_import_label(3), "PoB → 현재");
    }

    #[test]
    fn collapsed_slots_hide_empty_slots_except_the_active_one() {
        let slots = flags(&[1, 2]);
        assert_eq!(visible_slot_numbers(&slots, 1, false), vec![1, 2]);
        assert_eq!(collapsible_empty_slot_count(&slots, 1), 7);
        assert_eq!(
            empty_slots_toggle_label(7, false).as_deref(),
            Some("빈 슬롯 7개 펼치기")
        );
    }

    #[test]
    fn collapsed_slots_keep_an_empty_active_slot_visible() {
        let slots = flags(&[2]);
        assert_eq!(visible_slot_numbers(&slots, 5, false), vec![2, 5]);
        assert_eq!(collapsible_empty_slot_count(&slots, 5), 7);
        assert_eq!(
            empty_slots_toggle_label(collapsible_empty_slot_count(&slots, 5), false).as_deref(),
            Some("빈 슬롯 7개 펼치기")
        );
    }

    #[test]
    fn expanded_slots_show_every_slot_and_offer_an_collapse_row() {
        let slots = flags(&[1, 2]);
        assert_eq!(
            visible_slot_numbers(&slots, 1, true),
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9]
        );
        assert_eq!(collapsible_empty_slot_count(&slots, 1), 7);
        assert_eq!(
            empty_slots_toggle_label(7, true).as_deref(),
            Some("빈 슬롯 접기")
        );
    }

    #[test]
    fn no_toggle_row_when_every_slot_is_populated() {
        let slots = flags(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(collapsible_empty_slot_count(&slots, 4), 0);
        assert_eq!(empty_slots_toggle_label(0, false), None);
    }

    #[test]
    fn no_collapse_row_when_expanded_but_only_the_active_slot_is_empty() {
        let slots = flags(&[1, 2, 3, 4, 6, 7, 8, 9]);
        assert_eq!(collapsible_empty_slot_count(&slots, 5), 0);
        assert_eq!(
            empty_slots_toggle_label(collapsible_empty_slot_count(&slots, 5), true),
            None
        );
    }

    #[test]
    fn no_populated_slots_still_shows_only_the_active_slot_when_collapsed() {
        let slots = flags(&[]);
        assert_eq!(visible_slot_numbers(&slots, 1, false), vec![1]);
        assert_eq!(collapsible_empty_slot_count(&slots, 1), 8);
    }
}
