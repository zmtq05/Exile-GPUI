use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{HashMap, HashSet, VecDeque},
    fmt::Write as _,
    fs, io,
    ops::Range,
    path::Path,
    sync::Arc,
};

use toml_edit::{Array, Document, Item, RawString, Table, Value};

use crate::chat_macros::ChatGroup;
use crate::game::Game;
use crate::input::bindings::{BindingScope, ResolvedKey};
use crate::state::store::{ConditionalSave, recover_backup_if_missing, save_atomic_if_matches};

use super::draft::ListConflict;
use super::fields::{changed_values, chat_groups_to_toml};
use super::validate::{
    build_shared_tables, check_game_executables, check_layout_keys, checked_font_size,
    checked_overlay_opacity,
};
use super::{
    AUTO_CLOSE_MINUTES_RANGE, FONT_SIZE_RANGE, GUIDE_FADE_SECONDS_RANGE, Hotkey, Hotkeys,
    LiveSettings, OverlayFontSizes, OverlayOpacities, SettingEdit, Settings, SettingsSaveError,
    changed_edits,
};

pub const DEFAULT_SETTINGS_TOML: &str = r#"# PoE2 상점 갱신 표시: off / town / level_up
vendor_alert = "town"
vendor_alert_max_level = 65

[paths]
game_dir = ""        # 비우면 실행 중인 게임 프로세스 경로
log_file = ""        # 비우면 <game_dir>\logs\KakaoClient.txt
datapack_dir = ""    # 비우면 실행 파일 옆, 그다음 사용자 폴더의 datapack(PoE1) 또는 datapack-poe2(PoE2)
guide_dir = ""       # 유지관리자용
game_exe_names = ["PathOfExile_KG.exe", "PathOfExile_x64_KG.exe"]

[hotkeys]
guide_prev = "F3"
guide_next = "F4"
guide_hint = "Tab"      # 누르는 동안 [hold_view]에서 고른 창을 표시
omni = "CapsLock"
game_passive_tree = "P"   # 게임 설정 파일을 읽지 못할 때만 쓴다
universal = ""           # 범용 정규식 키. 비우면 끈다
toggle_guide = ""
toggle_guide_select = ""
toggle_settings = ""
menu_widget = ""         # 퀵메뉴 키. 비우면 ESC 길게 누르기로 연다
toggle_debug = ""
toggle_cheatsheet = ""
toggle_anoints = ""
toggle_notepad = ""
quick_note = ""          # 게임 안에서 퀵메모를 적는다
toggle_alarm = ""
toggle_map_tracker = ""
map_info_recall = ""
portal_reminder = ""     # 맵 안에서 누르면 감지한 콘텐츠를 알린다. 비우면 게임 설정의 포털 주문서 키

[guide]
enabled = true
layout_scale = 70  # 지역 배치도 크기 (50~100%, 10% 단위)
hint_scale = 70    # 이미지 가이드 크기 (50~100%, 10% 단위)
guide_fade_seconds = 0   # 가이드 자동 숨김 (0=끔, 1~60초)
campaign_timer = false  # 캠페인 타이머
guide_xp_penalty = true  # 경험치 패널티
zone_layouts = true     # 지역 배치도
lab_layout = false      # 미궁 배치 오버레이(PoE1)
slot_switch = true      # 자동 추적

[chat_macros]
enabled = true
groups = [
  { name = "빠른 이동", key = "F5", commands = ["/hideout", "/kingsmarch", "/monastery", "/menagerie", "/heist", "/sanctum", "/delve", "/guild"] },
]

[map_info]
enabled = true
min_quantity = 0
min_rarity = 0
min_pack_size = 0
recall_hold = true

[map_tracker]
enabled = true
hide_when_paused = false
track_side_areas = true
untracked_mechanics = []

[map_events]           # PoE1 맵 이벤트 알림
enabled = false
hideout = false
hideout_t1 = true
hideout_t2 = true
hideout_t3 = true
infamous = false
graftblood = false
notice_secs = 5           # 알림 표시 시간(초), 3~10

[qol]
notepad_enabled = true
alarm_enabled = true
stash_wheel = false
stash_wheel_reverse = false

[hold_view]            # guide_hint 키를 누르는 동안 함께 볼 창
guide_hint = true      # 이미지 가이드
zone_layout = true     # 지역 배치도 (미궁 포함)
faded_guide = true     # 자동으로 숨은 가이드
notepad = true         # 숨긴 스티커 메모
alarm = true           # 진행 중인 알람
map_info = true        # 맵과 은신처에서 마지막 맵 정보
map_tracker = true     # 맵과 은신처에서 맵 기록

[anoints]
enabled = true

[search_strings]        # 정규식 창. 목록은 search_strings.toml에 있다
enabled = true

[cheatsheets]
enabled = true
essence_tooltip = true

[timing]
long_press_ms = 1000
omni_long_press_ms = 200
guide_hint_hold_ms = 200  # guide_hint와 zone_layout 길게 누르기 (1~60000ms)
copy_wait_ms = 100
paste_delay_ms = 100
wheel_throttle_ms = 300

[progress]
lookahead_steps = 3

[capture]
tolerance = 15

[debug]
panel = false
force_redraw = false
save_failed_captures = false

[prices]            # 탐험 시세와 보관함 시세가 함께 씀
league = ""         # PoE2. 비우면 활성 리그 자동 선택
league_poe1 = ""    # PoE1. 비우면 활성 리그 자동 선택
controller_mode = false

[rune_ninja]
enabled = false
hold_ctrl = false
troubleshoot = false
ocr_language = "auto"
font_size = 20
theme_badges = true     # 빈 색상 값은 현재 테마를 따름
color_high = ""
color_stack = ""
color_unknown = ""
autocorrect = ["ix ,lx =>1x ", "iox ,lox ,i0x ,l0x ,1ox =>10x ", "greatwolfs=>greatwolf's", "ofthe=>of the", "분해의 수호하는 룬=>Warding Rune of Disintegration"]

[stash_ninja]
enabled = false
font_size = 0       # 0이면 앱 글자 크기
history = true      # 7일 시세 흐름
show_exalt = true   # 엑잘티드 오브 환산
theme_badges = true     # 빈 색상 값은 현재 테마를 따름
text_color = ""
background_color = ""
bookmark_text_color = ""
bookmark_background_color = ""
open_breach_tab = false     # 조각 탭과 겹치는 아이템을 균열 탭으로 열기 (PoE2)
open_delirium_tab = false   # 환영 탭으로 열기
open_ritual_tab = false     # 의식 탭으로 열기
open_abyss_tab = false      # 심연 탭으로 열기

[app]
auto_close_minutes = 0
datapack_auto_restart = true  # 새 앱 버전이나 데이터 팩을 받으면 자동 재시작

[ui]
theme_preset = "carbon"
overlay_opacity = 100
font_family = "Pretendard"
font_size = 14        # 물리 픽셀, 8~48

[ui.overlay_opacities] # 0이면 전체 불투명도
guide = 0
pob_notes = 0
notepad = 0
search = 0
item_menu = 0
cheat_sheet = 0
anoints = 0
map_info = 0
map_tracker = 0
lab = 0
essence_table = 0
gem_cut = 0
acquire = 0
notices = 0
price_check = 0

[ui.overlay_font_sizes] # 0이면 font_size
guide = 0
pob_notes = 0
notepad = 0
search = 0
item_menu = 0
cheat_sheet = 0
anoints = 0
map_info = 0
map_tracker = 0
lab = 0
essence_table = 0
gem_cut = 0
acquire = 0
notices = 0
"#;

pub fn default_font_size_for_dpi(scale: f32) -> u8 {
    if !scale.is_finite() || scale <= 0.0 {
        return 14;
    }
    let scaled = (14.0 * scale).round();
    if scaled <= f32::from(*FONT_SIZE_RANGE.start()) {
        *FONT_SIZE_RANGE.start()
    } else if scaled >= f32::from(*FONT_SIZE_RANGE.end()) {
        *FONT_SIZE_RANGE.end()
    } else {
        scaled as u8
    }
}

pub fn default_settings_toml(font_size: u8) -> String {
    let clamped = font_size.clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end());
    if clamped == 14 {
        DEFAULT_SETTINGS_TOML.to_owned()
    } else {
        DEFAULT_SETTINGS_TOML.replacen("font_size = 14", &format!("font_size = {clamped}"), 1)
    }
}

struct TextEdit {
    span: Range<usize>,
    replacement: Range<usize>,
}

fn adjacent_line_end(text: &str, after: usize) -> (usize, &'static str) {
    let newline_at = |lf: usize| {
        if text[..lf].ends_with('\r') {
            "\r\n"
        } else {
            "\n"
        }
    };
    if let Some(relative) = text[after..].find('\n') {
        let lf = after + relative;
        let newline = newline_at(lf);
        (lf + 1 - newline.len(), newline)
    } else {
        (text.len(), text.rfind('\n').map_or("\n", newline_at))
    }
}

// 점으로 쓴 키만 같은 절에 속한다. 별도 헤더가 있는 하위 표 뒤에 부모 키를 넣으면 안 된다.
fn section_value_end(item: &Item) -> Option<usize> {
    if let Some(table) = item.as_table_like().filter(|table| table.is_dotted()) {
        table
            .iter()
            .filter_map(|(_, item)| section_value_end(item))
            .max()
    } else {
        item.as_value()?.span().map(|span| span.end)
    }
}

fn insert_into_section(
    text: &str,
    section: &str,
    item: &Item,
    edits: &[&SettingEdit],
    patch: &mut String,
) -> Result<Range<usize>, SettingsSaveError> {
    let last_value_end = item
        .as_table_like()
        .ok_or(SettingsSaveError::NotATable)?
        .iter()
        .filter_map(|(_, value)| section_value_end(value))
        .max();
    let (span, mut separator, next_separator, indent) = if item.is_inline_table() {
        let table = item.span().ok_or(SettingsSaveError::MissingSpan)?;
        if let Some(end) = last_value_end {
            let (at, newline) = adjacent_line_end(text, end);
            if at < table.end - 1
                && let Some((before_comment, _)) = text[end..at].split_once('#')
            {
                if !before_comment.contains(',') {
                    patch.push(',');
                }
                patch.push_str(&text[end..at]);
                let line = text[..end].rsplit('\n').next().unwrap_or("");
                let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
                let next_separator = if newline == "\r\n" { ",\r\n" } else { ",\n" };
                (end..at, newline, next_separator, indent)
            } else {
                (end..end, ", ", ", ", "")
            }
        } else {
            let at = table.start + 1;
            (at..at, "", ", ", "")
        }
    } else {
        let after = last_value_end
            .or_else(|| item.span().map(|span| span.end))
            .ok_or(SettingsSaveError::MissingSpan)?;
        let (at, newline) = adjacent_line_end(text, after);
        (at..at, newline, newline, "")
    };
    let dotted = item.as_table().is_some_and(Table::is_dotted);
    for edit in edits {
        patch.push_str(separator);
        patch.push_str(indent);
        if dotted {
            let _ = write!(patch, "{section}.");
        }
        if edit.section != section
            && let Some((_, key)) = edit.section.rsplit_once('.')
        {
            let _ = write!(patch, "{key}.");
        }
        if item.is_inline_table() {
            let _ = write!(patch, "{} = {}", edit.key, inline_value(&edit.value));
        } else {
            let _ = write!(
                patch,
                "{} = {}",
                edit.key,
                rendered(&edit.value, next_separator)
            );
        }
        separator = next_separator;
    }
    Ok(span)
}

/// 여러 줄로 쓰는 채팅 그룹 배열은 파일의 줄 끝을 따른다. 그 밖의 값에는 줄바꿈이 없다.
fn rendered(value: &Value, line_end: &str) -> String {
    let newline = if line_end.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    value.to_string().replace('\n', newline)
}

fn inline_value(value: &Value) -> Value {
    let Value::Array(array) = value else {
        return value.clone();
    };
    let mut flat = Array::new();
    for item in array.iter() {
        let mut item = item.clone();
        item.decor_mut().clear();
        flat.push(item);
    }
    Value::Array(flat)
}

fn raw<'a>(raw: &'a RawString, text: &'a str) -> Result<&'a str, SettingsSaveError> {
    if let Some(value) = raw.as_str() {
        return Ok(value);
    }
    raw.span()
        .and_then(|span| text.get(span))
        .ok_or(SettingsSaveError::MissingSpan)
}

fn split_inline_comment(decor: &str) -> (&str, &str) {
    if let Some(lf) = decor.find('\n') {
        let line = decor[..lf].trim_end_matches('\r');
        if line.contains('#') {
            return (line, &decor[line.len()..]);
        }
    }
    ("", decor)
}

#[derive(Clone, Copy)]
struct ChatGroupEdits<'a> {
    base: &'a [ChatGroup],
    pending: &'a [ChatGroup],
}

impl ChatGroupEdits<'_> {
    fn target(self, index: usize) -> Option<usize> {
        let source = &self.base[index].source.id;
        let unique = |groups: &[ChatGroup]| {
            let mut matches = groups
                .iter()
                .enumerate()
                .filter(|(_, group)| Arc::ptr_eq(source, &group.source.id));
            let (index, _) = matches.next()?;
            matches.next().is_none().then_some(index)
        };
        unique(self.base)?;
        unique(self.pending)
    }
}

// 출처가 없으면 원문과 새 목록 양쪽에서 같은 묶음을 하나로 정할 수 있을 때만 수정한다.
// 이름이 바뀌었으면 단축키와 명령 목록이 그대로인지 확인한다.
fn matching_group<'a>(old: &Value, before: &Array, after: &'a Array) -> Option<&'a Value> {
    let old = old.as_inline_table()?;
    let name = old.get("name")?.as_str()?;
    let key = old.get("key")?.as_str()?;
    fn group_name(v: &Value) -> Option<&str> {
        v.as_inline_table()?.get("name")?.as_str()
    }
    let unique = |matches: &dyn Fn(&Value) -> bool| {
        let mut found = after.iter().filter(|v| matches(v));
        let new = found.next()?;
        (found.next().is_none() && before.iter().filter(|v| matches(v)).count() == 1).then_some(new)
    };
    let same_key = |v: &Value| {
        v.as_inline_table()
            .and_then(|g| g.get("key"))
            .and_then(Value::as_str)
            == Some(key)
    };
    unique(&|v| group_name(v) == Some(name))
        .or_else(|| unique(&|v| !key.is_empty() && group_name(v) == Some(name) && same_key(v)))
        .or_else(|| {
            if after.iter().any(|v| group_name(v) == Some(name)) {
                return None;
            }
            let commands = old.get("commands")?.to_string();
            let renamed = unique(&|v| {
                same_key(v)
                    && v.as_inline_table()
                        .and_then(|g| g.get("commands"))
                        .is_some_and(|c| c.to_string() == commands)
            })?;
            (!before.iter().any(|v| group_name(v) == group_name(renamed))).then_some(renamed)
        })
}

fn edited_group(source: &str, original: &Value, old: &Value, new: &Value) -> Option<String> {
    let old = old.as_inline_table()?;
    let mut value = source[original.span()?].parse::<Value>().ok()?;
    let table = value.as_inline_table_mut()?;
    let mut changed = false;
    for (field, next) in new.as_inline_table()?.iter() {
        if old.get(field)?.to_string() == next.to_string() {
            continue;
        }
        changed = true;
        if let Some(current) = table.get_mut(field) {
            let decor = current.decor().clone();
            *current = next.clone();
            *current.decor_mut() = decor;
        } else {
            table.insert(field, next.clone());
        }
    }
    changed.then(|| value.to_string())
}

/// 예전 표기의 자동 교정 규칙도 지금 쓰는 표기로 견준다.
fn rune_rule_key(value: &Value) -> Value {
    match value.as_str().filter(|rule| rule.contains('§')) {
        Some(rule) => crate::rune_ninja::AutocorrectRule::parse(rule)
            .map_or_else(|| value.clone(), |rule| rule.to_string().into()),
        None => value.clone(),
    }
}

struct ArrayEntry<'a> {
    edited: Option<String>,
    value: &'a Value,
    prefix: &'a str,
    suffix: &'a str,
    inline_comment: &'a str,
    first: bool,
}

// Array의 Display는 장식에서 CR을 제거한다. 남은 값은 원문 범위로 써서
// 줄 끝과 리터럴 표기까지 보존하고, 새 값만 TOML로 인코딩한다.
fn edit_array<'a>(
    text: &'a str,
    old: &'a Array,
    old_keys: &Array,
    new: &Array,
    rune_rules: bool,
    groups: Option<ChatGroupEdits<'_>>,
    out: &mut String,
) -> Result<(), SettingsSaveError> {
    fn key(value: &Value) -> Cow<'_, str> {
        value
            .as_str()
            .map_or_else(|| Cow::Owned(value.to_string()), Cow::Borrowed)
    }

    let prefix = |value: &'a Value| value.decor().prefix().map_or(Ok(""), |p| raw(p, text));
    let suffix = |value: &'a Value| value.decor().suffix().map_or(Ok(""), |s| raw(s, text));
    let last = old.iter().last();
    let trailing = if !old.trailing_comma()
        && let Some(last) = last
    {
        suffix(last)?
    } else {
        raw(old.trailing(), text)?
    };
    let (opening_comment, first_prefix, last_comment, trailing) = if let Some(first) = old.get(0) {
        let (opening_comment, first_prefix) = split_inline_comment(prefix(first)?);
        let (last_comment, trailing) = split_inline_comment(trailing);
        (opening_comment, first_prefix, last_comment, trailing)
    } else {
        let (opening_comment, trailing) = split_inline_comment(trailing);
        (opening_comment, "", "", trailing)
    };
    let mut entry_prefix = first_prefix;
    let mut multiline_prefix = None;
    let mut entries = HashMap::<_, VecDeque<_>>::new();
    let mut by_source = HashMap::new();
    for (index, (value, old_key)) in old.iter().zip(old_keys.iter()).enumerate() {
        let next = old.get(index + 1);
        // 쉼표 뒤 같은 줄 주석은 파서가 다음 값의 prefix에 넣는다.
        let (inline_comment, next_prefix) = match next {
            Some(value) => split_inline_comment(prefix(value)?),
            None => (last_comment, ""),
        };
        if let Some(lf) = entry_prefix.rfind('\n') {
            let start = entry_prefix[..lf].trim_end_matches('\r').len();
            multiline_prefix = Some(&entry_prefix[start..]);
        }
        let target = groups.and_then(|groups| groups.target(index));
        let matched = target
            .and_then(|i| new.get(i))
            .or_else(|| matching_group(old_key, old_keys, new));
        let entry = ArrayEntry {
            edited: matched.and_then(|new| edited_group(text, value, old_key, new)),
            value,
            prefix: entry_prefix,
            suffix: if next.is_some() || old.trailing_comma() {
                suffix(value)?
            } else {
                ""
            },
            inline_comment,
            first: index == 0,
        };
        if let Some(target) = target {
            by_source.insert(target, entry);
        } else {
            let key_value = matched
                .filter(|_| entry.edited.is_some())
                .unwrap_or(old_key);
            entries.entry(key(key_value)).or_default().push_back(entry);
        }
        entry_prefix = next_prefix;
    }
    let old_span = old.span().ok_or(SettingsSaveError::MissingSpan)?;
    let (_, newline) = adjacent_line_end(text, old_span.start);
    let line_prefix = multiline_prefix.unwrap_or(if newline == "\r\n" { "\r\n  " } else { "\n  " });
    let (opening_prefix, separator) = if multiline_prefix.is_some() || trailing.contains('\n') {
        let opening = if old.is_empty() || first_prefix.contains('\n') {
            line_prefix
        } else {
            first_prefix
        };
        (opening, line_prefix)
    } else {
        (
            first_prefix,
            match old.get(1) {
                Some(value) => prefix(value)?,
                None => " ",
            },
        )
    };

    out.push('[');
    out.push_str(opening_comment);
    let mut after_comment = !opening_comment.is_empty();
    for (index, value) in new.iter().enumerate() {
        let existing = by_source.remove(&index).or_else(|| {
            entries
                .get_mut(key(value).as_ref())
                .and_then(VecDeque::pop_front)
        });
        let first = index == 0;
        let prefix = match &existing {
            Some(entry) if entry.prefix.contains('\n') || entry.first == first => entry.prefix,
            _ if first => opening_prefix,
            _ => separator,
        };
        out.push_str(if after_comment && !prefix.contains('\n') {
            line_prefix
        } else {
            prefix
        });
        if let Some(entry) = &existing {
            let value_text = match entry.edited.as_deref() {
                Some(edited) => edited,
                None => entry
                    .value
                    .span()
                    .and_then(|span| text.get(span))
                    .ok_or(SettingsSaveError::MissingSpan)?,
            };
            out.push_str(value_text);
            out.push_str(entry.suffix);
        } else if let Value::String(string) = value {
            out.push_str(&string.display_repr());
        } else {
            let mut value = value.clone();
            value.decor_mut().clear();
            let _ = write!(out, "{value}");
        }
        if index + 1 < new.len() || old.trailing_comma() {
            out.push(',');
        }
        let comment = existing.map_or("", |entry| entry.inline_comment);
        out.push_str(comment);
        after_comment = !comment.is_empty();
    }
    // 같은 규칙을 하나만 지우면 어느 쪽이었는지 알 수 없다. 남은 주석은 별도 줄에 둔다.
    if rune_rules {
        for key in new.iter().filter_map(Value::as_str) {
            if let Some(unused) = entries.remove(key) {
                for entry in unused.into_iter().filter(|e| !e.inline_comment.is_empty()) {
                    out.push_str(line_prefix);
                    out.push_str(entry.inline_comment.trim_start());
                    after_comment = true;
                }
            }
        }
    }
    if after_comment && !trailing.contains('\n') {
        out.push_str(newline);
    }
    out.push_str(trailing);
    out.push(']');
    Ok(())
}

fn edit_settings_text(
    text: &mut String,
    edits: &[SettingEdit],
    original: Option<&Settings>,
    game: Game,
    groups: Option<ChatGroupEdits<'_>>,
) -> Result<(), SettingsSaveError> {
    let document = Document::parse(text.as_str())?;
    let merged_hotkey = |key: &str, default| {
        let edit = edits
            .iter()
            .rfind(|e| e.section == "hotkeys" && e.key == key);
        let value = edit
            .map(|e| &e.value)
            .or_else(|| document.get("hotkeys")?.get(key)?.as_value());
        (
            edit.is_some(),
            value.map_or(default, |v| Hotkey::parse(v.as_str()?).ok()),
        )
    };
    let (edits_hint, hint) = merged_hotkey("guide_hint", Hotkeys::default().guide_hint);
    let (edits_layout, layout) = merged_hotkey("zone_layout", None);
    // 파일에 키가 있는데 읽을 때 비워졌다면 예전 공용 키다. 퀵뷰 키를 바꿔도 되살리지 않는다.
    let clear_equal_layout = if edits_hint
        && !edits_layout
        && layout.is_some()
        && original.is_some_and(|s| s.hotkeys.zone_layout.is_none())
    {
        Some(SettingEdit {
            section: "hotkeys",
            key: "zone_layout",
            value: Value::from(""),
        })
    } else {
        // 바깥에서 바꾼 키와 합친 결과도 공용 키로 해석되기 전에 검사한다.
        if edits_hint || edits_layout {
            check_layout_keys(hint, layout)
                .map_err(|error| SettingsSaveError::Binding(error, game))?;
        }
        None
    };
    // hold_view.zone_layout이 없으면 배치도 키에서 읽으므로, 키를 바꾸기 전에 지금 값을 적는다.
    let pinned_hold_layout = original
        .map(|s| s.hold_view.zone_layout)
        .filter(|_| {
            (edits_hint || edits_layout)
                && document
                    .get("hold_view")
                    .and_then(|table| table.get("zone_layout"))
                    .is_none()
                && !edits
                    .iter()
                    .any(|e| e.section == "hold_view" && e.key == "zone_layout")
        })
        .map(|value| SettingEdit {
            section: "hold_view",
            key: "zone_layout",
            value: Value::from(value),
        });
    // map_events.enabled가 없으면 켠 알림에서 읽으므로, 알림을 바꾸기 전에 지금 값을 적는다.
    let pinned_map_events = original
        .filter(|_| {
            edits.iter().any(|e| e.section == "map_events")
                && !edits
                    .iter()
                    .any(|e| e.section == "map_events" && e.key == "enabled")
                && document
                    .get("map_events")
                    .and_then(|table| table.get("enabled"))
                    .is_none()
        })
        .map(|s| SettingEdit {
            section: "map_events",
            key: "enabled",
            value: Value::from(s.map_events.enabled),
        });
    // 처음 색을 편집할 때 테마로 옮긴 다른 색이 옛 기본값으로 돌아가지 않게 한다.
    let mut theme_edits = Vec::new();
    if let Some(old) = original {
        for keys in super::SettingKey::THEME_COLOR_GROUPS {
            let section = keys[0].section();
            let field = |key: &str| document.get(section)?.get(key)?.as_value();
            let edited = |key: &str| edits.iter().any(|e| e.section == section && e.key == key);
            if !keys.iter().any(|key| edited(key.name()))
                || field("theme_badges").and_then(Value::as_bool) == Some(true)
            {
                continue;
            }
            if !edited("theme_badges") {
                theme_edits.push(SettingEdit {
                    section,
                    key: "theme_badges",
                    value: Value::from(true),
                });
            }
            for key in keys {
                if key.text(old).is_empty()
                    && !edited(key.name())
                    && field(key.name())
                        .and_then(Value::as_str)
                        .is_some_and(|v| !v.is_empty())
                {
                    theme_edits.push(SettingEdit {
                        section,
                        key: key.name(),
                        value: Value::from(""),
                    });
                }
            }
        }
    }
    let (_, newline) = adjacent_line_end(text, text.len());
    let mut patches = Vec::with_capacity(edits.len());
    let mut replacement = String::new();
    let mut missing: Vec<(&str, Vec<&SettingEdit>)> = Vec::new();
    let section_item = |section: &str| {
        section
            .split('.')
            .try_fold(document.as_item(), |item, key| item.get(key))
    };
    let mut seen_keys = HashSet::new();
    let last_edits: Vec<_> = edits
        .iter()
        .chain(clear_equal_layout.iter())
        .chain(pinned_hold_layout.iter())
        .chain(pinned_map_events.iter())
        .chain(theme_edits.iter())
        .rev()
        .filter(|edit| seen_keys.insert((edit.section, edit.key)))
        .collect();
    for edit in last_edits.into_iter().rev() {
        let item = if edit.section.is_empty() {
            Some(document.as_item())
        } else {
            section_item(edit.section)
        };
        let value = item.and_then(|table| table.get(edit.key));

        if value.is_some_and(Item::is_array_of_tables) {
            return Err(SettingsSaveError::ChatGroupTables);
        }
        if let Some(value) = value {
            let span = value.span().ok_or(SettingsSaveError::MissingSpan)?;
            let start = replacement.len();
            if let (Some(old), Some(new)) = (value.as_array(), edit.value.as_array())
                && old.iter().all(Value::is_str)
                && new.iter().all(Value::is_str)
            {
                if edit.section == "rune_ninja" && edit.key == "autocorrect" {
                    let keys = old.iter().map(rune_rule_key).collect();
                    edit_array(text, old, &keys, new, true, None, &mut replacement)?;
                } else {
                    edit_array(text, old, old, new, false, None, &mut replacement)?;
                }
            } else if edit.section == "chat_macros"
                && edit.key == "groups"
                && let Some(settings) = original
                && let (Some(old), Some(new)) = (value.as_array(), edit.value.as_array())
                && new.iter().all(Value::is_inline_table)
            {
                if groups.is_some_and(|g| g.pending == settings.chat_macros.groups) {
                    continue;
                }
                // 편집기가 아는 필드만 같은 형식으로 견주고, 남은 묶음은 모르는 필드까지 원문을 쓴다.
                let keys = chat_groups_to_toml(&settings.chat_macros.groups);
                edit_array(text, old, &keys, new, false, groups, &mut replacement)?;
            } else if item.is_some_and(Item::is_inline_table) {
                let _ = write!(replacement, "{}", inline_value(&edit.value));
            } else {
                replacement.push_str(&rendered(&edit.value, newline));
            }
            patches.push(TextEdit {
                span,
                replacement: start..replacement.len(),
            });
            continue;
        }

        // 인라인 표는 밖에서 확장할 수 없으므로 하위 키도 부모 표 안에 함께 쓴다.
        let mut section = edit.section;
        if let Some((parent, _)) = section.rsplit_once('.') {
            let dotted = item
                .and_then(Item::as_table_like)
                .is_some_and(|table| table.is_dotted());
            if dotted || (item.is_none() && section_item(parent).is_some_and(Item::is_inline_table))
            {
                section = parent;
            }
        }
        if let Some((_, edits)) = missing.iter_mut().find(|(name, _)| *name == section) {
            edits.push(edit);
        } else {
            missing.push((section, vec![edit]));
        }
    }

    let has_final_newline = text.ends_with('\n');
    let mut new_sections = String::new();
    for (section, section_edits) in missing {
        if section.is_empty() {
            let start = replacement.len();
            let last_value = document
                .iter()
                .filter_map(|(_, item)| item.as_value()?.span())
                .map(|span| span.end)
                .max();
            let at = if let Some(end) = last_value {
                let (at, newline) = adjacent_line_end(text, end);
                for edit in section_edits {
                    let _ = write!(replacement, "{newline}{} = {}", edit.key, edit.value);
                }
                at
            } else {
                for edit in section_edits {
                    let _ = write!(replacement, "{} = {}{newline}", edit.key, edit.value);
                }
                text.strip_prefix('\u{feff}')
                    .map_or(0, |_| '\u{feff}'.len_utf8())
            };
            patches.push(TextEdit {
                span: at..at,
                replacement: start..replacement.len(),
            });
        } else if let Some(item) = section_item(section).filter(|item| {
            !item
                .as_table()
                .is_some_and(|t| t.is_implicit() && !t.is_dotted())
        }) {
            let start = replacement.len();
            let span = insert_into_section(text, section, item, &section_edits, &mut replacement)?;
            patches.push(TextEdit {
                span,
                replacement: start..replacement.len(),
            });
        } else {
            if !new_sections.is_empty() || (!text.is_empty() && !has_final_newline) {
                new_sections.push_str(newline);
            }
            let _ = write!(new_sections, "[{section}]");
            for edit in section_edits {
                let value = rendered(&edit.value, newline);
                let _ = write!(new_sections, "{newline}{} = {value}", edit.key);
            }
        }
    }
    drop(document);

    patches.sort_unstable_by_key(|patch| {
        (Reverse(patch.span.start), Reverse(patch.replacement.start))
    });
    let was_empty = text.is_empty();
    for patch in patches {
        text.replace_range(patch.span, &replacement[patch.replacement]);
    }
    if !new_sections.is_empty() {
        text.push_str(&new_sections);
        if was_empty || has_final_newline {
            text.push_str(newline);
        }
    }
    Ok(())
}

fn save_with_retry(
    path: &Path,
    edits: &[SettingEdit],
    game: Game,
    groups: Option<ChatGroupEdits<'_>>,
    check_file: impl Fn(&Settings) -> Result<(), SettingsSaveError>,
    validate: impl Fn(&mut Settings) -> Result<(), SettingsSaveError>,
) -> Result<Settings, SettingsSaveError> {
    for _ in 0..2 {
        recover_backup_if_missing(path).map_err(SettingsSaveError::Backup)?;
        let (original, previous) = match fs::read_to_string(path) {
            Ok(text) => {
                let old =
                    Settings::parse(path, &text).map_err(SettingsSaveError::InvalidSettings)?;
                check_file(&old)?;
                (Some(text), Some(old))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (None, None),
            Err(error) => return Err(SettingsSaveError::Read(error)),
        };
        let apply = |edits: &[SettingEdit]| -> Result<_, SettingsSaveError> {
            let mut text = original
                .as_deref()
                .unwrap_or(DEFAULT_SETTINGS_TOML)
                .to_owned();
            edit_settings_text(&mut text, edits, previous.as_ref(), game, groups)?;
            let parsed =
                Settings::parse(path, &text).map_err(SettingsSaveError::InvalidSettings)?;
            Ok((text, parsed))
        };
        let (mut text, mut parsed) = apply(edits)?;
        // 다른 설정을 바꿨는데 파일에 적힌 예전 힌트 키가 되살아나면, 공유 배치도 키까지
        // 기존 단축키 편집 경로로 함께 정리한다. 생략한 기본 키는 계속 생략한다.
        if previous
            .as_ref()
            .is_some_and(|old| old.hotkeys.guide_hint.is_none())
            && parsed.hotkeys.guide_hint.is_some()
            && !edits
                .iter()
                .any(|e| e.section == "hotkeys" && e.key == "guide_hint")
            && Document::parse(text.as_str())?
                .get("hotkeys")
                .and_then(|table| table.get("guide_hint"))
                .is_some()
        {
            let mut pinned = edits.to_vec();
            pinned.push(SettingEdit {
                section: "hotkeys",
                key: "guide_hint",
                value: Value::from(""),
            });
            (text, parsed) = apply(&pinned)?;
        }
        validate(&mut parsed)?;
        let expected = original.as_deref().map(str::as_bytes);
        if save_atomic_if_matches(path, expected, text.as_bytes())? == ConditionalSave::Saved {
            return Ok(parsed);
        }
    }
    Err(SettingsSaveError::ConcurrentEdit)
}

/// 원문의 다른 값을 보존하며 편집한 설정을 원자적으로 저장하고, 재해석 결과를 돌려준다.
pub fn save_edits(path: &Path, edits: &[SettingEdit]) -> Result<Settings, SettingsSaveError> {
    save_with_retry(path, edits, Game::default(), None, |_| Ok(()), |_| Ok(()))
}

/// 바꾼 키만 최신 파일에 병합하고, 바꾼 값과 병합된 단축키를 확인한 뒤 저장한다.
pub fn save_settings(
    path: &Path,
    base: &Settings,
    pending: &Settings,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<Settings, SettingsSaveError> {
    let normalized = pending
        .normalized_chat_commands()
        .map_err(SettingsSaveError::InvalidChatGroup)?;
    let pending = normalized.as_ref();
    let check_file = |file: &Settings| {
        if let Some(key) = super::draft::conflict(base, pending, file) {
            let mut file = file.clone();
            file.game = base.game;
            return Err(SettingsSaveError::ListChanged(ListConflict {
                key,
                file: file.into(),
            }));
        }
        Ok(())
    };
    save_with_retry(
        path,
        &changed_edits(base, pending),
        base.game,
        Some(ChatGroupEdits {
            base: &base.chat_macros.groups,
            pending: &pending.chat_macros.groups,
        }),
        check_file,
        |parsed| {
            parsed.game = base.game;
            if changed_values(base, pending).any(|(key, value)| key.value(parsed) != value) {
                return Err(SettingsSaveError::Mismatch);
            }
            parsed.check_for_apply(base, &resolve)?;
            let saved_groups = &mut parsed.chat_macros.groups;
            if *saved_groups == pending.chat_macros.groups {
                for (saved, edited) in saved_groups.iter_mut().zip(&pending.chat_macros.groups) {
                    saved.source.id.clone_from(&edited.source.id);
                }
            }
            Ok(())
        },
    )
}

impl Settings {
    pub fn check_for_apply(
        &self,
        base: &Settings,
        resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
    ) -> Result<(), SettingsSaveError> {
        check_game_executables(self)?;
        build_shared_tables(self, self.game, BindingScope::Changes(base), resolve)
            .map_err(|error| SettingsSaveError::Binding(error, self.game))
    }
}

/// 이전에 저장한 실시간 설정과 비교해 바뀐 키만 최신 파일에 원자적으로 병합한다.
pub fn save_live_settings(
    path: &Path,
    previous: &LiveSettings,
    next: &LiveSettings,
) -> Result<(), SettingsSaveError> {
    checked_font_size(next.ui.font_size)?;
    checked_overlay_opacity(next.ui.overlay_opacity)?;
    if !AUTO_CLOSE_MINUTES_RANGE.contains(&next.app.auto_close_minutes) {
        return Err(SettingsSaveError::InvalidAutoCloseMinutes(
            next.app.auto_close_minutes,
        ));
    }
    if !GUIDE_FADE_SECONDS_RANGE.contains(&next.guide.guide_fade_seconds) {
        return Err(SettingsSaveError::InvalidGuideFadeSeconds(
            next.guide.guide_fade_seconds,
        ));
    }
    let mut edits = Vec::new();
    macro_rules! live {
        ($section:ident.$key:ident $($conversion:tt)*) => {
            if previous.$section.$key != next.$section.$key {
                edits.push(SettingEdit {
                    section: stringify!($section),
                    key: stringify!($key),
                    value: Value::from(next.$section.$key $($conversion)*),
                });
            }
        };
    }
    live!(ui.theme_preset.token());
    live!(ui.font_family.as_str());
    live!(ui.font_size as i64);
    live!(ui.overlay_opacity as i64);
    live!(app.auto_close_minutes as i64);
    live!(app.datapack_auto_restart);
    live!(guide.guide_fade_seconds as i64);
    live!(guide.campaign_timer);
    live!(guide.guide_xp_penalty);
    live!(guide.zone_layouts);
    live!(guide.lab_layout);
    live!(guide.slot_switch);
    macro_rules! overrides {
        ($key:ident: $kinds:ty, $check:path) => {
            for &kind in <$kinds>::KINDS {
                let value = next.ui.$key.get(kind);
                if let Some(value) = value {
                    $check(value)?;
                }
                if previous.ui.$key.get(kind) != value {
                    edits.push(SettingEdit {
                        section: concat!("ui.", stringify!($key)),
                        key: kind.name(),
                        value: Value::from(i64::from(value.unwrap_or_default())),
                    });
                }
            }
        };
    }
    overrides!(overlay_opacities: OverlayOpacities, checked_overlay_opacity);
    overrides!(overlay_font_sizes: OverlayFontSizes, checked_font_size);
    if !edits.is_empty() {
        save_edits(path, &edits)?;
    }
    Ok(())
}
