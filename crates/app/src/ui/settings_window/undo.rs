//! 지운 한 줄을 그 자리에서 되돌리는 줄(R6). 설정 창의 모든 목록이 [`DeletedRow`] 하나를 함께 쓴다.

use exile_core::{
    chat_macros::{ChatGroup, MAX_CHAT_COMMANDS},
    map_tracker::MapNote,
    notepad::{ActiveAlarm, SavedTimer},
    settings::{OverlayKind, SettingKey, Settings},
};
use gpui::{App, Context, Div, div, prelude::*};

use super::{
    SettingsEvent, SettingsWindow,
    editing::{SettingsEdits, move_item},
};
use crate::copy::action;
use crate::ui::{
    map_tracker::{MapDisplay, MapNoteAction},
    theme::{self, Theme},
    widgets,
};

/// 방금 지운 줄과 있던 자리. 다음에 지우거나 화면을 떠날 때까지 되돌릴 수 있다.
pub(super) struct DeletedRow {
    name: String,
    index: usize,
    content: Deleted,
}

pub(super) enum Deleted {
    Timer {
        timer: SavedTimer,
        /// 이 타이머가 시작해 지울 때 함께 멈춘 알람.
        alarm: Option<ActiveAlarm>,
    },
    MapNote(MapNote),
    Window {
        kind: OverlayKind,
        font_size: Option<u8>,
        opacity: Option<u8>,
    },
    Text {
        list: TextList,
        text: String,
        /// 지운 뒤에도 남은 같은 글의 수. 더 늘었으면 다시 적은 것이다.
        twins: usize,
    },
    /// 정규식 항목의 문자열. 같은 글을 다시 적었어도 되돌린다. 같은 문자열을 거듭 붙여넣는 차례도
    /// 쓸 수 있고, 적는 도중에 되돌리기 줄이 사라졌다 나타나면 아래 줄이 밀린다.
    SearchString {
        list: usize,
        entry: usize,
        text: String,
    },
}

/// 지운 문자열이 있던 자리.
pub(super) struct StringPlace {
    pub(super) list: usize,
    pub(super) entry: usize,
    pub(super) index: usize,
}

/// 글 한 줄씩 담은 설정 목록.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextList {
    GameExeNames,
    RuneRules,
    ChatCommands { group: usize },
}

impl TextList {
    fn rows(self, settings: &Settings) -> Option<&Vec<String>> {
        match self {
            Self::GameExeNames => Some(&settings.paths.game_exe_names),
            Self::RuneRules => Some(&settings.rune_ninja.autocorrect),
            Self::ChatCommands { group } => {
                let group: &ChatGroup = settings.chat_macros.groups.get(group)?;
                Some(&group.commands)
            }
        }
    }

    fn edit(self, edits: &mut SettingsEdits, change: impl FnOnce(&mut Vec<String>)) {
        match self {
            Self::GameExeNames => edits.edit_string_list(SettingKey::GameExeNames, change),
            Self::RuneRules => edits.edit_string_list(SettingKey::RuneNinjaAutocorrect, change),
            Self::ChatCommands { group } => edits.edit_chat_groups(|groups| {
                if let Some(group) = groups.get_mut(group) {
                    change(&mut group.commands);
                }
            }),
        }
    }

    fn capacity(self) -> usize {
        match self {
            Self::GameExeNames | Self::RuneRules => usize::MAX,
            Self::ChatCommands { .. } => MAX_CHAT_COMMANDS,
        }
    }

    /// 묶음은 번호로만 가리키므로 묶음 목록이 바뀌면 같은 묶음인지 알 수 없다.
    fn same_in(self, before: &Settings, after: &Settings) -> bool {
        match self {
            Self::GameExeNames | Self::RuneRules => self.rows(before) == self.rows(after),
            Self::ChatCommands { .. } => before.chat_macros.groups == after.chat_macros.groups,
        }
    }
}

/// `from`에서 `to`로 한 줄을 옮긴 뒤 `index`번 줄의 번호.
pub(super) fn moved_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

/// 지운 자리는 줄과 줄 사이이므로, 그 사이를 넘어간 줄만큼 옮긴다.
pub(super) fn moved_gap(gap: usize, from: usize, to: usize) -> usize {
    if from < gap && to >= gap {
        gap - 1
    } else if from >= gap && to < gap {
        gap + 1
    } else {
        gap
    }
}

fn count(rows: &[String], text: &str) -> usize {
    rows.iter().filter(|row| *row == text).count()
}

impl DeletedRow {
    pub(super) fn search_string(list: usize, entry: usize, index: usize, text: String) -> Self {
        let name = widgets::single_line(&text);
        Self {
            name: if name.trim().is_empty() {
                format!("#{}", index + 1)
            } else {
                name.to_string()
            },
            index,
            content: Deleted::SearchString { list, entry, text },
        }
    }
}

/// 목록, 항목, 문자열의 차례가 바뀌면 지운 문자열의 자리도 따라간다.
pub(super) fn shift_deleted_string(
    deleted: &mut Option<DeletedRow>,
    shift: impl FnOnce(&mut StringPlace),
) {
    if let Some(DeletedRow {
        index,
        content: Deleted::SearchString { list, entry, .. },
        ..
    }) = deleted
    {
        let mut place = StringPlace {
            list: *list,
            entry: *entry,
            index: *index,
        };
        shift(&mut place);
        (*list, *entry, *index) = (place.list, place.entry, place.index);
    }
}

impl SettingsWindow {
    pub(super) fn row_deleted(
        &mut self,
        index: usize,
        name: String,
        content: Deleted,
        cx: &mut Context<Self>,
    ) {
        self.deleted_row = Some(DeletedRow {
            name,
            index,
            content,
        });
        cx.notify();
    }

    /// 지운 뒤에 같은 것을 다시 만들었거나 목록을 채웠으면 되돌릴 수 없다.
    fn can_undo(&self, deleted: &DeletedRow, cx: &App) -> bool {
        match &deleted.content {
            Deleted::Timer { timer, .. } => self.qol.read(cx).notes.accepts_timer(timer),
            Deleted::MapNote(note) => note.fits_in(&cx.global::<MapDisplay>().snapshot.notes),
            Deleted::Window { kind, .. } => !self.has_window_row(*kind, cx),
            Deleted::Text { list, text, twins } => list
                .rows(self.edits.pending.pending())
                .is_some_and(|rows| rows.len() < list.capacity() && count(rows, text) <= *twins),
            Deleted::SearchString { list, entry, .. } => {
                self.search_strings_at(*list, *entry).is_some()
            }
        }
    }

    /// `own`에 드는 것을 방금 지웠으면, 있던 자리와 거기 놓을 되돌리기 줄. 부르는 쪽이 지운 줄과
    /// 같은 상자에 담아 높이를 맞춘다.
    pub(super) fn undo_row(
        &self,
        own: impl FnOnce(&Deleted) -> bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<(usize, Div)> {
        let deleted = self
            .deleted_row
            .as_ref()
            .filter(|deleted| own(&deleted.content) && self.can_undo(deleted, cx))?;
        let theme = cx.global::<Theme>();
        let enabled = match &deleted.content {
            Deleted::Text { .. } => !self.is_applying(cx),
            Deleted::SearchString { .. } => self.search_menu_enabled(cx),
            Deleted::Timer { .. } | Deleted::MapNote(_) | Deleted::Window { .. } => true,
        };
        let selector = format!("settings-deleted:{}", deleted.name);
        let row = widgets::settings_single_row(theme, scale)
            .w_full()
            .text_color(theme::MUTED_TEXT)
            .debug_selector(move || selector)
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .gap(theme.px(4., scale))
                    .child(div().min_w_0().truncate().child(deleted.name.clone()))
                    .child(div().flex_shrink_0().child("삭제됨")),
            )
            .child(self.settings_button(
                "settings-undo",
                action::REVERT,
                enabled,
                scale,
                cx,
                Self::undo_delete,
            ));
        Some((deleted.index, row))
    }

    pub(super) fn undo_text_row(
        &self,
        list: TextList,
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<(usize, Div)> {
        let own =
            |row: &Deleted| matches!(row, Deleted::Text { list: deleted, .. } if *deleted == list);
        self.undo_row(own, scale, cx)
    }

    fn undo_delete(&mut self, cx: &mut Context<Self>) {
        let Some(deleted) = self.deleted_row.take() else {
            return;
        };
        if !(self.can_undo(&deleted, cx) && self.restore_row(&deleted, cx)) {
            self.deleted_row = Some(deleted);
        }
        cx.notify();
    }

    /// 저장하지 못했으면 false. 되돌리기 줄이 남는다.
    fn restore_row(&mut self, deleted: &DeletedRow, cx: &mut Context<Self>) -> bool {
        let index = deleted.index;
        match &deleted.content {
            Deleted::Timer { timer, alarm } => {
                return self.restore_timer(index, timer.clone(), alarm.clone(), cx);
            }
            Deleted::MapNote(note) => cx.emit(SettingsEvent::MapNote(MapNoteAction::Restore {
                index,
                note: note.clone(),
            })),
            Deleted::Window {
                kind,
                font_size,
                opacity,
            } => self.restore_window_row(*kind, *font_size, *opacity, cx),
            Deleted::Text { list, text, .. } => {
                if self.is_applying(cx) {
                    return false;
                }
                list.edit(&mut self.edits, |rows| {
                    rows.insert(index.min(rows.len()), text.clone());
                });
            }
            Deleted::SearchString { list, entry, text } => {
                return self.restore_search_string(*list, *entry, index, text, cx);
            }
        }
        true
    }

    pub(super) fn delete_text_row(&mut self, list: TextList, index: usize, cx: &mut Context<Self>) {
        if self.is_applying(cx) {
            return;
        }
        let mut text = None;
        list.edit(&mut self.edits, |rows| {
            text = (index < rows.len()).then(|| rows.remove(index));
        });
        let Some(text) = text else {
            return;
        };
        let twins = list
            .rows(self.edits.pending.pending())
            .map_or(0, |rows| count(rows, &text));
        let name = widgets::single_line(&text).to_string();
        self.row_deleted(index, name, Deleted::Text { list, text, twins }, cx);
    }

    pub(super) fn move_text_row(
        &mut self,
        list: TextList,
        from: usize,
        to: usize,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying(cx) {
            return;
        }
        list.edit(&mut self.edits, |rows| {
            move_item(rows, from, to);
        });
        if let Some(DeletedRow { index, content, .. }) = &mut self.deleted_row
            && matches!(content, Deleted::Text { list: deleted, .. } if *deleted == list)
        {
            *index = moved_gap(*index, from, to);
        }
        cx.notify();
    }

    /// 묶음을 옮기면 그 안에서 지운 명령도 따라간다.
    pub(super) fn chat_group_moved(&mut self, from: usize, to: usize) {
        if let Some(DeletedRow {
            content:
                Deleted::Text {
                    list: TextList::ChatCommands { group },
                    ..
                },
            ..
        }) = &mut self.deleted_row
        {
            *group = moved_index(*group, from, to);
        }
    }

    /// 이 창 밖에서 목록이 바뀌었으면 지운 자리를 믿을 수 없으므로 되돌리지 않는다.
    pub(super) fn drop_stale_undo(&mut self, before: &Settings) {
        let after = self.edits.pending.pending();
        if self.deleted_row.as_ref().is_some_and(|deleted| {
            matches!(&deleted.content, Deleted::Text { list, .. } if !list.same_in(before, after))
        }) {
            self.deleted_row = None;
        }
    }
}
