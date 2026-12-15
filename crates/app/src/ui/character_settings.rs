use super::{
    SessionModel,
    map_info::is_left_click,
    scrollbar::{TRACK_WIDTH, vertical_scrollbar},
    text_input::{TextInput, TextInputEvent},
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
    Add,
    Rename(String),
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
    rename: Option<Entity<TextInput>>,
    unacquired_only: bool,
    draft: Option<Conditions>,
    error: Option<String>,
    mode: CharacterViewMode,
    standalone_scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
    _rename_submit: Option<Subscription>,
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
            rename: None,
            unacquired_only: false,
            draft: None,
            error: None,
            mode: CharacterViewMode::default(),
            standalone_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
            _rename_submit: None,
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
        self.rename = None;
        self._rename_submit = None;
    }

    pub(crate) fn is_renaming_guide(&self) -> bool {
        self.rename.is_some()
    }

    fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.model.read(cx).session.active_state();
        let name = if state.guide_name.is_empty() {
            state.character_name.clone()
        } else {
            state.guide_name.clone()
        };
        let input = cx.new(|cx| TextInput::new(name, cx));
        window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx), cx);
        self._rename_submit = Some(cx.subscribe(&input, |this, _, event, cx| match event {
            TextInputEvent::Submit => this.commit_rename(cx),
        }));
        self.rename = Some(input);
        self.confirm_reset = false;
        cx.notify();
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        if let Some(input) = self.rename.take() {
            self._rename_submit = None;
            cx.emit(CharacterEvent::Rename(input.read(cx).text().to_owned()));
            cx.notify();
        }
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self._rename_submit = None;
        if self.rename.take().is_some() {
            cx.notify();
        }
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
            CharacterEvent::Add => "add-guide".into(),
            CharacterEvent::Rename(_) => "rename-guide".into(),
            CharacterEvent::Delete(_) => unreachable!("삭제 버튼은 길게 누르기로 별도 구성"),
            CharacterEvent::ResetProgress => "confirm-reset-progress".into(),
            CharacterEvent::Import(_) => "import-pob".into(),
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
        if selected {
            status.push("사용 중".into());
        }
        if !row.writable {
            status.push("읽기 전용".into());
        }
        if let Some(act) = row.guide_max_act {
            status.push(format!("{act}막"));
        }
        let label = guide_row_label(number, &row.label);
        let pick = theme::settings_control_hover(
            div()
                .flex()
                .items_center()
                .self_stretch()
                .pl(theme.px(8., scale)),
            selected,
        )
        .gap(theme.px(6., scale))
        .flex_1()
        .min_w_0()
        .debug_selector(|| format!("character-slot-{number}"))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .debug_selector({
                    let label = label.clone();
                    move || format!("character-slot-name-{number}:{label}")
                })
                .child(label),
        )
        .when(!status.is_empty(), |pick| {
            let status = status.join(" | ");
            pick.child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_right()
                    .text_size(theme.px(theme::TEXT_SM, scale))
                    .text_color(if selected {
                        theme::ACCENT_TEXT
                    } else {
                        theme::MUTED_TEXT
                    })
                    .debug_selector(|| format!("character-slot-status-{number}"))
                    .child(
                        div()
                            .debug_selector(|| format!("character-slot-status-{number}:{status}"))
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
                true,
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

const PERMANENT_BONUS_HELP: &str =
    "퀘스트, 보스 보상으로 얻는 영구 보너스입니다. 로그로 자동 체크되고 가이드 진행에 반영됩니다.";
const BONUS_SOURCE_WIDTH: f32 = 112.;

/// `1. 이름` — the number reads as a list index, with the name after it.
fn guide_row_label(number: u8, label: &str) -> String {
    format!("{number}. {}", label.replace(['\r', '\n'], " "))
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
        let button = |label: &'static str, event, enabled| {
            Self::action(
                theme::settings_control(label, button_kind(enabled), theme, scale),
                event,
                generation,
                enabled,
                cx,
            )
        };
        let summaries = session.slot_summaries();
        let can_add = summaries.iter().any(|summary| !summary.occupied);
        // Each titled part of the page becomes its own card, like the other settings pages.
        let mut sections: Vec<(&'static str, Div)> = Vec::new();
        let mut title = "저장된 가이드";
        let mut character = column()
            .flex_shrink_0()
            .children(
                summaries
                    .into_iter()
                    .filter(|summary| summary.occupied)
                    .map(|summary| self.slot_row(summary, active, generation, scale, cx)),
            )
            .when(self.delete_hint, |left| {
                left.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .child("0.5초 길게 누르기"),
                )
            })
            .child(match &self.rename {
                Some(input) => row(theme, scale)
                    .flex_nowrap()
                    .debug_selector(|| "character-rename".into())
                    .child(div().flex().flex_1().min_w_0().child(input.clone()))
                    .child(
                        theme::settings_control("저장", ButtonKind::Primary, theme, scale)
                            .id("rename-save")
                            .debug_selector(|| "character-rename-save".into())
                            .on_click(cx.listener(|this, click, _, cx| {
                                if is_action_click(click) {
                                    this.commit_rename(cx);
                                }
                            })),
                    )
                    .child(
                        theme::settings_control("취소", ButtonKind::Quiet, theme, scale)
                            .id("rename-cancel")
                            .debug_selector(|| "character-rename-cancel".into())
                            .on_click(cx.listener(|this, click, _, cx| {
                                if is_action_click(click) {
                                    this.cancel_rename(cx);
                                }
                            })),
                    ),
                None => row(theme, scale)
                    .debug_selector(|| "character-guide-actions".into())
                    .child(
                        button("가이드 추가", CharacterEvent::Add, can_add)
                            .debug_selector(|| "character-add-guide".into()),
                    )
                    .child(
                        button(
                            "PoB 가져오기",
                            CharacterEvent::Import(ImportTarget::Current),
                            writable,
                        )
                        .debug_selector(|| "character-import-pob".into()),
                    )
                    .child(
                        theme::settings_control("이름 변경", button_kind(writable), theme, scale)
                            .id("rename-guide")
                            .debug_selector(|| "character-rename-start".into())
                            .when(writable, |item| {
                                item.on_click(cx.listener(move |view, click, window, cx| {
                                    if is_action_click(click)
                                        && view.model.read(cx).session.view_generation()
                                            == generation
                                    {
                                        view.start_rename(window, cx);
                                    }
                                }))
                            }),
                    )
                    .child(
                        button(
                            "PoB 코드 복사",
                            CharacterEvent::CopyPob { generation },
                            can_copy_pob,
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
            })
            .child(if state.character_name.is_empty() {
                row(theme, scale)
                    .text_color(theme::MUTED_TEXT)
                    .child("다음 레벨업 시 해당 캐릭터를 추적합니다")
            } else {
                let tracked = state.character_name.clone();
                row(theme, scale)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("추적 중: {tracked}")),
                    )
                    .child(
                        theme::settings_control(
                            "다음 레벨업으로 변경",
                            button_kind(writable),
                            theme,
                            scale,
                        )
                        .id("rebind-character")
                        .debug_selector(|| "character-rebind".into())
                        .when(writable, |item| {
                            item.on_click(cx.listener(move |view, click, _, cx| {
                                if is_action_click(click) {
                                    view.model.update(cx, |model, cx| {
                                        if model.session.view_generation() == generation
                                            && model.session.active_state().character_name
                                                == tracked
                                        {
                                            model.session.unbind_character();
                                            cx.notify();
                                        }
                                    });
                                }
                            }))
                        }),
                    )
            })
            .when(self.confirm_reset && writable, |left| {
                left.child(if poe1 {
                    "진행, 젬, 트리, 캐릭터 이름 초기화?"
                } else {
                    "진행, 캐릭터 이름 초기화?"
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
            }));
        sections.push((title, std::mem::replace(&mut character, column())));
        title = "가이드 조건";
        character = character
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
                    condition_toggle("선택사항", draft.optionals, theme, scale),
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
            sections.push((title, std::mem::replace(&mut character, column())));
            title = "빌드 선택";
        }
        if let Some(pob) = session.active_pob() {
            let selection_header = |title, group, enabled, event: fn(bool) -> CharacterEvent| {
                row(theme, scale)
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_size(theme.px(theme::TEXT_MD, scale))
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
                                .text_size(theme.px(theme::TEXT_SM, scale))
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
            sections.push((title, std::mem::replace(&mut character, column())));
            title = "캠페인 영구 보너스";
            character = character.child(
                div()
                    .text_size(theme.px(theme::TEXT_MD, scale))
                    .text_color(theme::MUTED_TEXT)
                    .child(super::keep_all::keep_all(PERMANENT_BONUS_HELP)),
            );
            for bonuses in exile_core::permanent_bonuses::BONUSES.chunk_by(|a, b| a.act == b.act) {
                let act = bonuses[0].act;
                character = character.child(
                    div()
                        .pt(theme.px(6., scale))
                        .text_size(theme.px(theme::TEXT_MD, scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::BODY_TEXT)
                        .debug_selector(move || format!("character-bonus-act-{act}"))
                        .child(format!("{act}막")),
                );
                for bonus in bonuses {
                    let checked = state.permanent_bonuses.contains(bonus.id);
                    let label = div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .gap(theme.px(theme::SETTINGS_GAP, scale))
                        .child(
                            div()
                                .w(theme.px(BONUS_SOURCE_WIDTH, scale))
                                .flex_shrink_0()
                                .truncate()
                                .text_color(theme::MUTED_TEXT)
                                .child(bonus.source),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(bonus.effect));
                    character = character.child(
                        ruled_row(theme, scale).child(
                            Self::action(
                                checkbox(label, checked, theme, scale).flex_1().min_w_0(),
                                CharacterEvent::PermanentBonus(bonus.id, !checked),
                                generation,
                                writable,
                                cx,
                            )
                            .flex_1()
                            .debug_selector(move || format!("character-bonus-{}", bonus.id)),
                        ),
                    );
                }
            }
        }
        sections.push((title, character));
        column()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .children(sections.into_iter().map(|(title, body)| {
                theme::settings_group(
                    title,
                    theme::settings_card(theme, scale)
                        .py(theme.px(10., scale))
                        .gap(theme.px(4., scale))
                        .child(body),
                    theme,
                    scale,
                )
            }))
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

    #[test]
    fn guide_rows_put_a_period_after_the_number() {
        assert_eq!(guide_row_label(1, "이름"), "1. 이름");
        assert_eq!(guide_row_label(9, "두\r\n줄"), "9. 두  줄");
    }
}
