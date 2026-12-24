use crate::ui::widgets::Pressable as _;
use exile_core::{
    search_strings::UNIVERSAL_ID,
    settings::{Feature, OverlayKind, SettingKey},
    state::DEFAULT_PRESET_ID,
};
use gpui::{
    App, Context, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Window, div, point,
    prelude::*, px,
};

use super::{
    SettingsWindow,
    editing::{PresetKind, SearchAction, SearchTarget, move_item},
    qol::note_tab_title,
};
use crate::copy::{action, menu, overlay_name, preset};
use crate::session::SlotDeleteAction;
use crate::ui::{
    character_settings::{CharacterEvent, guide_row_label},
    theme::{self, Theme},
    widgets::{self, HoldButton, HoldOwner},
};

pub(super) struct ContextMenu {
    target: MenuTarget,
    position: Point<gpui::Pixels>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MenuTarget {
    Search(SearchTarget),
    NoteTab(usize),
    ListRow {
        key: SettingKey,
        index: usize,
    },
    Preset {
        kind: PresetKind,
        id: String,
    },
    Slot {
        number: u8,
        generation: u64,
    },
    /// 연 때의 이름들. 열려 있는 동안 레벨업이 순서를 바꿔도 누른 이름을 고른다.
    SeenCharacters {
        slot: u8,
        generation: u64,
        names: Vec<String>,
    },
    AddWindow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuPress {
    Click,
    Hold,
}

#[derive(Clone)]
enum MenuAction {
    Search(SearchAction),
    MoveListRow(SettingKey, usize, usize),
    DeleteListRow(SettingKey, usize),
    PinNoteTab(usize),
    DeleteNoteTab(usize),
    RenamePreset(PresetKind, String),
    DuplicatePreset(PresetKind, String),
    ResetPreset(PresetKind, String),
    DeletePreset(PresetKind, String),
    AddWindow(OverlayKind),
    RenameSlot(u8),
    Track(u8, String),
    DeleteSlot {
        number: u8,
        generation: u64,
        expected: Option<SlotDeleteAction>,
    },
    Character {
        event: CharacterEvent,
        generation: u64,
    },
}

struct MenuItem {
    slug: SharedString,
    label: SharedString,
    enabled: bool,
    press: MenuPress,
    separated: bool,
    action: MenuAction,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct MenuHoldTarget {
    index: usize,
    slot_delete: Option<(u8, SlotDeleteAction)>,
}

impl MenuHoldTarget {
    fn is_current(self, view: &SettingsWindow, cx: &App) -> bool {
        view.menu_hold_scroll_y == view.menu_scroll_y()
            && self.slot_delete.is_none_or(|(number, expected)| {
                view.session.read(cx).session.slot_delete_action(number) == Some(expected)
            })
    }
}

fn item(
    slug: impl Into<SharedString>,
    label: &str,
    enabled: bool,
    press: MenuPress,
    separated: bool,
    action: MenuAction,
) -> MenuItem {
    MenuItem {
        slug: slug.into(),
        label: label.to_owned().into(),
        enabled,
        press,
        separated,
        action,
    }
}

impl SettingsWindow {
    const MENU_HOLD: HoldOwner<Self, MenuHoldTarget> = HoldOwner {
        hold: |view| &mut view.menu_hold,
        generation: |_, _| 0,
        button: MouseButton::Left,
        valid: |_, window, _| window.is_window_active(),
        confirmed: |view, target, window, cx| {
            if target.is_current(view, cx) {
                view.run_menu_item(target.index, window, cx);
            }
        },
    };

    fn menu_scroll_y(&self) -> Pixels {
        // GPUI accumulates wheel deltas during dispatch and clamps them during prepaint.
        self.menu_scroll
            .offset()
            .y
            .clamp(-self.menu_scroll.max_offset().y, px(0.))
    }

    pub(super) fn cancel_scrolled_menu_hold(&mut self) -> bool {
        self.menu_hold_scroll_y != self.menu_scroll_y() && self.menu_hold.clear()
    }

    pub(super) fn slot_menu_session_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(ContextMenu {
            target:
                MenuTarget::Slot { generation, .. } | MenuTarget::SeenCharacters { generation, .. },
            ..
        }) = self.context_menu
        {
            if self.session.read(cx).session.view_generation() != generation {
                self.close_menu(cx);
                return;
            }
            if self
                .menu_hold
                .target()
                .is_some_and(|target| !target.is_current(self, cx))
            {
                self.menu_hold.clear();
            }
            cx.notify();
        }
    }

    pub(super) fn open_menu(
        &mut self,
        target: MenuTarget,
        position: Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocks_menu() || cx.has_active_drag() {
            return;
        }
        self.menu_hold.clear();
        self.menu_scroll.set_offset(point(px(0.), px(0.)));
        self.context_menu = Some(ContextMenu { target, position });
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn close_menu(&mut self, cx: &mut Context<Self>) {
        let held = self.menu_hold.clear();
        if self.context_menu.take().is_some() || held {
            cx.notify();
        }
    }

    fn menu_content(&self, target: &MenuTarget, cx: &App) -> Option<(SharedString, Vec<MenuItem>)> {
        match target {
            MenuTarget::ListRow { key, index } => {
                let (key, index) = (*key, *index);
                let settings = self.edits.pending.pending();
                let rows = if key == SettingKey::GameExeNames {
                    &settings.paths.game_exe_names
                } else {
                    return None;
                };
                let title = widgets::single_line(rows.get(index)?);
                let enabled = !self.is_applying(cx);
                let items = vec![
                    item(
                        "move-up",
                        menu::MOVE_UP,
                        enabled && index > 0,
                        MenuPress::Click,
                        false,
                        MenuAction::MoveListRow(key, index, index.saturating_sub(1)),
                    ),
                    item(
                        "move-down",
                        menu::MOVE_DOWN,
                        enabled && index + 1 < rows.len(),
                        MenuPress::Click,
                        false,
                        MenuAction::MoveListRow(key, index, index + 1),
                    ),
                    item(
                        "delete",
                        action::DELETE,
                        enabled,
                        MenuPress::Click,
                        true,
                        MenuAction::DeleteListRow(key, index),
                    ),
                ];
                Some((title.into(), items))
            }
            MenuTarget::NoteTab(index) => {
                let index = *index;
                let tab = self.qol.read(cx).notes.tabs.get(index)?;
                let enabled = self.feature_on(Feature::Notepad);
                Some((
                    note_tab_title(&tab.title).to_owned().into(),
                    vec![
                        item(
                            "pin",
                            if tab.pinned {
                                menu::UNPIN_NOTE
                            } else {
                                menu::PIN_NOTE
                            },
                            enabled,
                            MenuPress::Click,
                            false,
                            MenuAction::PinNoteTab(index),
                        ),
                        item(
                            "delete",
                            menu::NOTE_DELETE_HOLD,
                            enabled,
                            MenuPress::Hold,
                            true,
                            MenuAction::DeleteNoteTab(index),
                        ),
                    ],
                ))
            }
            MenuTarget::Search(target) => {
                let enabled = self.search_menu_enabled(cx);
                let search = MenuAction::Search;
                match *target {
                    SearchTarget::List(index) => {
                        let list = self.search_menu_list(index)?;
                        Some((
                            widgets::single_line(&list.name).into(),
                            vec![
                                item(
                                    "toggle",
                                    if list.enabled {
                                        menu::DISABLE
                                    } else {
                                        menu::ENABLE
                                    },
                                    enabled,
                                    MenuPress::Click,
                                    false,
                                    search(SearchAction::ToggleEnabled(index)),
                                ),
                                item(
                                    "duplicate",
                                    menu::LIST_DUPLICATE,
                                    enabled && !self.search_add_pending(),
                                    MenuPress::Click,
                                    false,
                                    search(SearchAction::DuplicateList(index)),
                                ),
                                item(
                                    "delete",
                                    menu::LIST_DELETE_HOLD,
                                    enabled && list.id != UNIVERSAL_ID,
                                    MenuPress::Hold,
                                    true,
                                    search(SearchAction::DeleteList(index)),
                                ),
                            ],
                        ))
                    }
                    SearchTarget::Entry { list, entry } => {
                        let record = self.search_menu_list(list)?.entries.get(entry)?;
                        Some((
                            widgets::single_line(&record.name).into(),
                            vec![
                                item(
                                    "duplicate",
                                    menu::DUPLICATE_ITEM,
                                    enabled,
                                    MenuPress::Click,
                                    false,
                                    search(SearchAction::DuplicateEntry(list, entry)),
                                ),
                                item(
                                    "delete",
                                    menu::DELETE_HOLD,
                                    enabled,
                                    MenuPress::Hold,
                                    true,
                                    search(SearchAction::DeleteEntry(list, entry)),
                                ),
                            ],
                        ))
                    }
                }
            }
            MenuTarget::Preset { kind, id } => {
                let kind = *kind;
                let model = self.presets.read(cx);
                let view = kind.view(model);
                let name = view.chips.iter().find(|chip| chip.id == *id)?.name.clone();
                let editable = view.writable;
                let draftable = editable && !self.is_applying(cx);
                let items = vec![
                    item(
                        "rename",
                        menu::RENAME,
                        draftable,
                        MenuPress::Click,
                        false,
                        MenuAction::RenamePreset(kind, id.clone()),
                    ),
                    item(
                        "duplicate",
                        menu::DUPLICATE,
                        draftable && view.can_add,
                        MenuPress::Click,
                        false,
                        MenuAction::DuplicatePreset(kind, id.clone()),
                    ),
                    item(
                        "reset",
                        preset::RESET_HOLD,
                        editable && kind.can_reset(model, id),
                        MenuPress::Hold,
                        true,
                        MenuAction::ResetPreset(kind, id.clone()),
                    ),
                    item(
                        "delete",
                        menu::DELETE_HOLD,
                        editable && id != DEFAULT_PRESET_ID,
                        MenuPress::Hold,
                        false,
                        MenuAction::DeletePreset(kind, id.clone()),
                    ),
                ];
                Some((name.into(), items))
            }
            MenuTarget::SeenCharacters {
                slot,
                generation,
                names,
            } => {
                let session = &self.session.read(cx).session;
                if session.view_generation() != *generation {
                    return None;
                }
                let items = names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        item(
                            format!("seen-{index}"),
                            &widgets::single_line(name),
                            true,
                            MenuPress::Click,
                            false,
                            MenuAction::Track(*slot, name.clone()),
                        )
                    })
                    .collect();
                Some(("추적 캐릭터".into(), items))
            }
            MenuTarget::AddWindow => {
                let items: Vec<_> = self
                    .windows_to_add(cx)
                    .into_iter()
                    .map(|kind| {
                        item(
                            format!("add-window-{}", kind.name()),
                            overlay_name(kind, self.game()),
                            true,
                            MenuPress::Click,
                            false,
                            MenuAction::AddWindow(kind),
                        )
                    })
                    .collect();
                (!items.is_empty()).then(|| ("창 추가".into(), items))
            }
            MenuTarget::Slot { number, generation } => {
                let (number, generation) = (*number, *generation);
                let session = &self.session.read(cx).session;
                if session.view_generation() != generation {
                    return None;
                }
                let summaries = session.slot_summaries();
                let summary = summaries
                    .iter()
                    .find(|summary| summary.number == number && summary.occupied)?;
                let writable = summary.writable;
                let can_add = summaries.iter().any(|summary| !summary.occupied);
                let delete_action = summary.delete_action;
                let delete_label = match delete_action {
                    Some(SlotDeleteAction::Delete) => menu::DELETE_HOLD.to_owned(),
                    Some(SlotDeleteAction::Clear) => action::CLEAR.to_owned(),
                    None if summaries.iter().filter(|summary| summary.occupied).count() <= 1 => {
                        action::CLEAR.to_owned()
                    }
                    None => menu::DELETE_HOLD.to_owned(),
                };
                let character = |event| MenuAction::Character { event, generation };
                let items = vec![
                    item(
                        "rename",
                        menu::RENAME,
                        writable,
                        MenuPress::Click,
                        false,
                        MenuAction::RenameSlot(number),
                    ),
                    item(
                        "duplicate",
                        menu::SLOT_DUPLICATE,
                        writable && can_add,
                        MenuPress::Click,
                        false,
                        character(CharacterEvent::Duplicate(number)),
                    ),
                    item(
                        "copy-pob",
                        menu::COPY_POB,
                        session.raw_pob(number).is_some(),
                        MenuPress::Click,
                        false,
                        character(CharacterEvent::CopyPob {
                            slot: number,
                            generation,
                        }),
                    ),
                    item(
                        "new-character",
                        menu::NEW_CHARACTER_HOLD,
                        writable,
                        MenuPress::Hold,
                        true,
                        character(CharacterEvent::ResetProgress(number)),
                    ),
                    item(
                        "delete",
                        &delete_label,
                        delete_action.is_some(),
                        MenuPress::Hold,
                        false,
                        MenuAction::DeleteSlot {
                            number,
                            generation,
                            expected: delete_action,
                        },
                    ),
                ];
                Some((guide_row_label(number, &summary.label).into(), items))
            }
        }
    }

    pub(super) fn run_menu_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &self.context_menu else {
            return;
        };
        let Some((_, mut items)) = self.menu_content(&menu.target, cx) else {
            self.close_menu(cx);
            return;
        };
        if index >= items.len() || !items[index].enabled {
            return;
        }
        let MenuItem { action, .. } = items.swap_remove(index);
        self.close_menu(cx);
        match action {
            MenuAction::MoveListRow(key, from, to) => {
                self.edits.edit_string_list(key, |rows| {
                    move_item(rows, from, to);
                });
                cx.notify();
            }
            MenuAction::DeleteListRow(key, index) => {
                self.edits.remove_list_item(key, index);
                cx.notify();
            }
            MenuAction::PinNoteTab(index) => self.pin_note_tab(index, cx),
            MenuAction::DeleteNoteTab(index) => self.delete_note_tab(index, cx),
            MenuAction::Search(action) => self.search_action(action, window, cx),
            MenuAction::RenamePreset(kind, id) => self.start_preset_rename(kind, id, cx),
            MenuAction::DuplicatePreset(kind, id) => self.create_preset(kind, Some(&id), cx),
            MenuAction::ResetPreset(kind, id) => {
                self.edit_preset(kind, cx, |model| kind.reset(model, &id));
            }
            MenuAction::DeletePreset(kind, id) => {
                self.edit_preset(kind, cx, |model| kind.delete(model, &id));
            }
            MenuAction::Track(slot, name) => {
                self.character
                    .update(cx, |view, cx| view.track(slot, &name, cx));
            }
            MenuAction::AddWindow(kind) => {
                self.added_windows.push(kind);
                cx.notify();
            }
            MenuAction::RenameSlot(slot) => {
                self.character
                    .update(cx, |view, cx| view.start_rename(slot, window, cx));
            }
            MenuAction::DeleteSlot {
                number, generation, ..
            } => {
                self.character.update(cx, |view, cx| {
                    view.emit_action(CharacterEvent::Delete(number), generation, cx);
                });
            }
            MenuAction::Character { event, generation } => {
                self.character
                    .update(cx, |view, cx| view.emit_action(event, generation, cx));
            }
        }
    }

    pub(super) fn render_context_menu(
        &self,
        window: &Window,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self.context_menu.as_ref()?;
        let (title, items) = self.menu_content(&menu.target, cx)?;
        let theme = cx.global::<Theme>();
        let viewport = window.viewport_size();
        let margin = theme.px(theme::MENU_EDGE_MARGIN, scale);
        let max_width = (viewport.width - margin * 2.).max(px(0.));
        let max_height = (viewport.height - margin * 2.).max(px(0.));
        let selector = format!("settings-menu-title:{title}");
        let header = div()
            .flex_shrink_0()
            .px(theme.px(10., scale))
            .py(theme.px(6., scale))
            .text_color(theme::BONE)
            .truncate()
            .debug_selector(move || selector.clone())
            .child(title);
        // 입력칸에 딸린 목록은 칸과 너비를 맞춘다. 누른 자리에 있는 이름은 되풀이하지 않는다.
        let (titled, width) = match menu.target {
            MenuTarget::SeenCharacters { .. } => (false, theme::SETTINGS_FIELD_WIDTH),
            MenuTarget::AddWindow => (false, theme::MENU_WIDTH),
            MenuTarget::Search(_)
            | MenuTarget::NoteTab(_)
            | MenuTarget::ListRow { .. }
            | MenuTarget::Preset { .. }
            | MenuTarget::Slot { .. } => (true, theme::MENU_WIDTH),
        };
        let header = titled
            .then(|| [header, widgets::divider(scale).flex_shrink_0()])
            .into_iter()
            .flatten();
        let rows = items.into_iter().enumerate().map(|(index, item)| {
            let MenuItem {
                slug,
                label,
                enabled,
                press,
                separated,
                action,
            } = item;
            let id = SharedString::from(format!("settings-menu-{slug}"));
            let row = widgets::settings_choice(false, theme, scale)
                .min_w_0()
                .overflow_hidden();
            let element = match press {
                MenuPress::Click => {
                    let selector = if enabled {
                        format!("settings-menu-{slug}")
                    } else {
                        format!("settings-menu-{slug}-disabled")
                    };
                    div().child(
                        row.when(enabled, |row| widgets::settings_control_hover(row, false))
                            .when(!enabled, |row| {
                                row.cursor_default().text_color(theme::DIM_TEXT)
                            })
                            .debug_selector(move || selector.clone())
                            .child(div().min_w_0().truncate().child(label))
                            .pressable(
                                id,
                                enabled,
                                cx.listener(move |this, _, window, cx| {
                                    this.run_menu_item(index, window, cx);
                                }),
                            ),
                    )
                }
                MenuPress::Hold => {
                    let slot_delete = if let MenuAction::DeleteSlot {
                        number, expected, ..
                    } = action
                    {
                        expected.map(|expected| (number, expected))
                    } else {
                        None
                    };
                    let selector = if enabled {
                        format!("settings-menu-{slug}-hold")
                    } else {
                        format!("settings-menu-{slug}-disabled")
                    };
                    self.menu_hold.button(
                        row.when(enabled, |row| {
                            widgets::settings_control_hover(row, false).capture_any_mouse_down(
                                cx.listener(|this, event: &MouseDownEvent, _, _| {
                                    if event.button == MouseButton::Left {
                                        this.menu_hold_scroll_y = this.menu_scroll_y();
                                    }
                                }),
                            )
                        }),
                        HoldButton {
                            target: MenuHoldTarget { index, slot_delete },
                            label,
                            id: id.into(),
                            selector,
                            fill_selector: format!("settings-menu-{slug}-fill"),
                            generation: 0,
                            enabled,
                        },
                        Self::MENU_HOLD,
                        scale,
                        cx,
                    )
                }
            };
            div()
                .flex_shrink_0()
                .min_w_0()
                .when(separated, |row| {
                    row.mt(theme.px(4., scale))
                        .pt(theme.px(4., scale))
                        .border_t(theme::border_width(scale))
                        .border_color(theme::LINE)
                })
                .child(element)
        });
        let panel = widgets::popup_panel(theme, scale)
            .w(theme.px(width, scale).min(max_width))
            .max_h(max_height)
            .debug_selector(|| "settings-menu".into())
            .children(header)
            .child(widgets::scroll_area(
                div()
                    .id("settings-menu-scroll")
                    .debug_selector(|| "settings-menu-scroll".into())
                    .flex()
                    .flex_col()
                    .pt(theme.px(4., scale))
                    .pr(theme::px(widgets::TRACK_WIDTH, scale))
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        // The tracked scroll handler runs first in GPUI's bubble phase.
                        if this.cancel_scrolled_menu_hold() {
                            cx.notify();
                        }
                    }))
                    .children(rows),
                &self.menu_scroll,
                "settings-menu",
                scale,
            ))
            .child(widgets::hold_tracker(Self::MENU_HOLD, cx));
        Some(widgets::popup(
            widgets::PopupAt::Pointer(menu.position),
            panel,
            theme,
            scale,
        ))
    }
}
