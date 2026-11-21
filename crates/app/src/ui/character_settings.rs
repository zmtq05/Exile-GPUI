//! Character editing lives in the active settings window, not in an overlay.
use super::{
    SessionModel,
    icon_set::IconSet,
    theme::{self, ButtonKind, Theme},
};
use crate::{
    session::{Session, SlotSummary},
    slots::ImportTarget,
};
use exile_core::{
    acquire::{Availability, GemPlan, Source},
    datapack::GemColor,
    guide::{Bandit, Conditions, LineIcon, SpanKind},
    ids::GemId,
    state::GemChoice,
};
use exile_platform::hook::tick_ms;
use gpui::{
    Bounds, Context, Div, Entity, EventEmitter, MouseButton, MouseMoveEvent, Pixels, Point,
    Subscription, Window, canvas, div, prelude::*,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Debug)]
pub enum CharacterEvent {
    Select(u8),
    Delete(u8),
    Import(ImportTarget),
    ConfirmConditions(Conditions),
    SkillSet(usize, bool),
    Tree(usize, bool),
    Choice(GemId, Option<GemChoice>),
    Acquired(GemId, bool),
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
    ) -> Option<u8> {
        self.track(position, active, generation);
        self.0
            .take()
            .filter(|p| now.wrapping_sub(p.start) >= 500)
            .map(|p| p.slot)
    }
}

/// The clock and window-activity sources of the delete hold. The defaults are the real
/// millisecond clock and the settings window's OS activation state; windows tests supply
/// deterministic ones (GPUI's test platform has no public way to activate a window).
#[derive(Clone, Copy)]
pub struct HoldEnv {
    pub clock_ms: fn() -> u32,
    pub window_active: fn(&Window) -> bool,
}

impl Default for HoldEnv {
    fn default() -> Self {
        Self {
            clock_ms: tick_ms,
            window_active: Window::is_window_active,
        }
    }
}

/// Painted geometry shared between prepaint and paint of one frame: where the rule between
/// the character list and the conditions sits, and the horizontal extent of both columns.
#[derive(Default)]
struct RuleLayout {
    separator: Cell<Option<Bounds<Pixels>>>,
    columns: Cell<Option<Bounds<Pixels>>>,
}

pub struct CharacterSettings {
    model: Entity<SessionModel>,
    hold: DeleteHold,
    env: HoldEnv,
    bounds: Rc<[Cell<Option<Bounds<Pixels>>>; 9]>,
    rule: Rc<RuleLayout>,
    draft: Option<Conditions>,
    error: Option<String>,
    _subscriptions: [Subscription; 2],
}
impl EventEmitter<CharacterEvent> for CharacterSettings {}
impl CharacterSettings {
    pub fn new(model: Entity<SessionModel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_env(model, HoldEnv::default(), window, cx)
    }

    pub fn with_env(
        model: Entity<SessionModel>,
        env: HoldEnv,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
                if !(this.env.window_active)(window) && this.hold.0.take().is_some() {
                    cx.notify();
                }
            }),
        ];
        Self {
            model,
            hold: Default::default(),
            env,
            bounds: Rc::new(Default::default()),
            rule: Rc::default(),
            draft: None,
            error: None,
            _subscriptions: subscriptions,
        }
    }
    pub(crate) fn reset(&mut self) {
        self.hold.0 = None;
        self.draft = None;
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
        // Gem controls are scoped by the gem row; document indices identify sets and trees.
        let id: gpui::ElementId = match &event {
            CharacterEvent::Select(n) => ("slot", usize::from(*n)).into(),
            CharacterEvent::Delete(n) => ("delete", usize::from(*n)).into(),
            CharacterEvent::Import(ImportTarget::New) => "import-new".into(),
            CharacterEvent::Import(ImportTarget::Current) => "import-current".into(),
            CharacterEvent::ConfirmConditions(_) => "confirm-conditions".into(),
            CharacterEvent::Tree(i, _) => ("tree", *i).into(),
            CharacterEvent::SkillSet(i, _) => ("set", *i).into(),
            CharacterEvent::Acquired(..) => "acquired".into(),
            CharacterEvent::Choice(_, choice) => match choice {
                None => "auto".into(),
                Some(GemChoice::Skip) => "skip".into(),
                Some(GemChoice::Act(act)) => usize::from(*act).into(),
            },
        };
        item.id(id).when(enabled, |item| {
            item.cursor_pointer()
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.model.read(cx).session.view_generation() == generation {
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
        let pick = theme::selectable(number == active, theme, scale)
            .flex_1()
            .child(format!("{number} · {}", row.label));
        let row = div().flex().items_center().child(Self::action(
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
                (self.env.clock_ms)().wrapping_sub(p.start).min(500) as f32 / 500.
            });
        let bounds = self.bounds.clone();
        row.child(
            div()
                .on_children_prepainted(move |children, _, _| {
                    bounds[index].set(children.first().copied())
                })
                .child(
                    theme::selectable(false, theme, scale)
                        .relative()
                        .border_color(theme::BUTTON_BORDER)
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .h_full()
                                .w(gpui::relative(fill))
                                .bg(theme::ACCENT),
                        )
                        .child(div().relative().child("삭제"))
                        .id(("delete", index))
                        .debug_selector(move || format!("character-delete-{number}"))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                if (this.env.window_active)(window)
                                    && this.model.read(cx).session.view_generation() == generation
                                    && let Some(bounds) = this.bounds[index].get()
                                {
                                    this.hold.begin(
                                        number,
                                        generation,
                                        (this.env.clock_ms)(),
                                        bounds,
                                    );
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui::MouseUpEvent, window, cx| {
                                if let Some(slot) = this.hold.release(
                                    event.position,
                                    (this.env.window_active)(window),
                                    this.model.read(cx).session.view_generation(),
                                    (this.env.clock_ms)(),
                                ) && slot == number
                                {
                                    cx.emit(CharacterEvent::Delete(slot));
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
fn checkbox(label: impl gpui::IntoElement, checked: bool, theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme.px(4., scale))
        .child(theme::checkbox(checked, theme, scale))
        .child(label)
}
fn column() -> Div {
    div().flex().flex_col().min_w_0().flex_1()
}
fn row(theme: &Theme, scale: f32) -> Div {
    div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(theme.px(4., scale))
}
impl Render for CharacterSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let session = &self.model.read(cx).session;
        let generation = session.view_generation();
        let active = session.active_slot();
        let rows = session.slot_summaries();
        let writable = rows[usize::from(active - 1)].writable;
        let state = session.active_state();
        let draft = self.draft.unwrap_or(state.conditions);
        let stage = |id: &'static str, item: Div, conditions| {
            item.id(id).when(writable, |item| {
                item.on_click(cx.listener(move |view, _, _, cx| {
                    if view.model.read(cx).session.view_generation() == generation {
                        view.draft = Some(conditions);
                        cx.notify();
                    }
                }))
            })
        };
        let kind = if writable {
            ButtonKind::Normal
        } else {
            ButtonKind::Disabled
        };
        let mut left = div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_shrink_0()
            .gap(theme.px(3., scale))
            .child(
                row(theme, scale)
                    .child(Self::action(
                        theme::button("PoB 가져오기", ButtonKind::Normal, theme, scale),
                        CharacterEvent::Import(ImportTarget::New),
                        generation,
                        true,
                        cx,
                    ))
                    .child(Self::action(
                        theme::button("PoB 교체", kind, theme, scale),
                        CharacterEvent::Import(ImportTarget::Current),
                        generation,
                        writable,
                        cx,
                    )),
            )
            .children(
                self.error
                    .as_ref()
                    .map(|e| div().text_color(gpui::rgb(0xF2C2B8)).child(e.clone())),
            )
            .children(
                rows.into_iter()
                    .map(|r| self.slot_row(r, active, generation, scale, cx)),
            )
            .child({
                let prepaint = self.rule.clone();
                canvas(
                    move |bounds, _, _| prepaint.separator.set(Some(bounds)),
                    |_, _, _, _| (),
                )
                .w_full()
                .h(theme::px(1., scale))
                .flex_shrink_0()
            })
            .child("조건")
            .child(
                row(theme, scale).child("도적:").children(
                    [
                        (Bandit::None, "모두 처치"),
                        (Bandit::Alira, "알리라"),
                        (Bandit::Kraityn, "크레이틴"),
                        (Bandit::Oak, "오크"),
                    ]
                    .into_iter()
                    .map(|(bandit, label)| {
                        stage(
                            label,
                            theme::selectable(bandit == draft.bandit, theme, scale).child(label),
                            Conditions { bandit, ..draft },
                        )
                    }),
                ),
            )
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
                    .child(stage(
                        "library",
                        checkbox("도서관", draft.library, theme, scale),
                        Conditions {
                            library: !draft.library,
                            ..draft
                        },
                    )),
            );
        if self.draft.is_some() && draft != state.conditions {
            left = left.child("진행 위치가 처음으로 돌아갑니다").child(
                row(theme, scale)
                    .child(Self::action(
                        theme::button("적용", ButtonKind::Primary, theme, scale),
                        CharacterEvent::ConfirmConditions(draft),
                        generation,
                        writable,
                        cx,
                    ))
                    .child(
                        theme::button("취소", ButtonKind::Normal, theme, scale)
                            .id("cancel-conditions")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.draft = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        if let Some(pob) = session.active_pob() {
            let sets = column()
                .child("스킬 세트")
                .children(pob.skill_sets.iter().enumerate().map(|(i, set)| {
                    let checked = state.skill_set_selection.get(i).copied().unwrap_or(false);
                    Self::action(
                        checkbox(set.title.clone(), checked, theme, scale),
                        CharacterEvent::SkillSet(i, !checked),
                        generation,
                        writable && state.skill_set_selection.len() == pob.skill_sets.len(),
                        cx,
                    )
                    .debug_selector(move || format!("character-set-{i}"))
                }));
            let trees = column()
                .child("트리")
                .children(pob.specs.iter().enumerate().map(|(i, tree)| {
                    let checked = state.tree_selection.get(i).copied().unwrap_or(false);
                    Self::action(
                        checkbox(tree.title.clone(), checked, theme, scale),
                        CharacterEvent::Tree(i, !checked),
                        generation,
                        writable && state.tree_selection.len() == pob.specs.len(),
                        cx,
                    )
                    .debug_selector(move || format!("character-tree-{i}"))
                }));
            left = left.child(div().flex().child(sets).child(trees));
        }
        let right = column()
            .min_h_0()
            .id("character-gems")
            .debug_selector(|| "character-gems".into())
            .overflow_y_scroll()
            .child("젬")
            .children(
                session
                    .active_plan()
                    .into_iter()
                    .flat_map(|plan| plan.gems.values())
                    .map(|gem| gem_row(session, gem, writable, generation, scale, cx)),
            );
        // Win32 captures the mouse on button down. Listen in the capture phase,
        // including moves outside our element/window, rather than using hover.
        let view = cx.weak_entity();
        let env = self.env;
        let columns = self.rule.clone();
        let paint = self.rule.clone();
        if self
            .hold
            .0
            .as_ref()
            .is_some_and(|p| (env.clock_ms)().wrapping_sub(p.start) < 500)
        {
            window.request_animation_frame();
        }
        div()
            .size_full()
            .flex()
            .gap(theme.px(8., scale))
            .on_children_prepainted(move |children, _, _| {
                if let [left, right, ..] = children.as_slice() {
                    columns.columns.set(Some(left.union(right)));
                }
            })
            .child(
                column()
                    .min_h_0()
                    .id("character-controls")
                    .overflow_y_scroll()
                    .child(left),
            )
            .child(right)
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        // Paint outside the left scroll mask, but not above/below its viewport.
                        if let (Some(rule), Some(columns)) =
                            (paint.separator.get(), paint.columns.get())
                            && rule.top() >= columns.top()
                            && rule.bottom() <= columns.bottom()
                        {
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    gpui::point(columns.left(), rule.top()),
                                    gpui::size(columns.size.width, rule.size.height),
                                ),
                                theme::BORDER,
                            ));
                        }
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Capture {
                                let _ = view.update(cx, |this, cx| {
                                    if this.hold.0.is_some() {
                                        this.hold.track(
                                            e.position,
                                            (env.window_active)(window),
                                            this.model.read(cx).session.view_generation(),
                                        );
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
                Some(LineIcon::Quest),
                Some(format!(
                    "{}막 {} · 보상",
                    c.act,
                    names
                        .quests
                        .get(&c.quest)
                        .map_or(c.quest.as_str(), |n| n.ko.as_str())
                )),
            ),
            Source::Vendor => (
                Some(LineIcon::Buy),
                Some(format!(
                    "{}막 {} 판매",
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
        Availability::No => Some("해당 직업 획득 불가".into()),
        Availability::Unknown => Some("획득처 미상".into()),
    });
    header = header
        .child(
            div()
                .text_color(theme::span_color(SpanKind::Gem(color)))
                .child(name.to_owned()),
        )
        .children(source.map(|s| div().text_color(theme::MUTED_TEXT).child(s)));
    let choose = |label: String, value| {
        CharacterSettings::action(
            theme::selectable(
                session.active_state().gem_choices.get(&gem.gem).copied() == value,
                theme,
                scale,
            )
            .child(label),
            CharacterEvent::Choice(gem.gem.clone(), value),
            generation,
            writable,
            cx,
        )
    };
    let mut acts = [false; 11];
    for c in &gem.candidates {
        if let Some(act) = acts.get_mut(usize::from(c.act)) {
            *act = true;
        }
    }
    let choices = row(theme, scale)
        .child(choose("자동".into(), None))
        .children(
            acts.into_iter()
                .enumerate()
                .skip(1)
                .filter(|(_, yes)| *yes)
                .map(|(i, _)| choose(format!("{i}막"), Some(GemChoice::Act(i as u8)))),
        )
        .child(choose("건너뛰기".into(), Some(GemChoice::Skip)))
        .child(CharacterSettings::action(
            checkbox("획득함", gem.acquired, theme, scale),
            CharacterEvent::Acquired(gem.gem.clone(), !gem.acquired),
            generation,
            writable,
            cx,
        ));
    div()
        .id(gem.gem.as_str().to_owned())
        .flex_shrink_0()
        .child(header)
        .child(choices)
}
