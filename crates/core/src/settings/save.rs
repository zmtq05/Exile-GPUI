use std::{cmp::Reverse, fmt::Write as _, fs, io, ops::Range, path::Path};

use toml_edit::{Array, Document, Item, RawString, Table, Value};

use crate::input::bindings::{ResolvedKey, build_tables};
use crate::state::store::save_atomic_bytes;

use super::fields::changed_values;
use super::validate::{check_game_executables, map_info_errors};
use super::{
    FONT_SIZE_RANGE, GUIDE_FADE_SECONDS_RANGE, Hotkey, SettingEdit, Settings, SettingsSaveError,
    Ui, changed_edits,
};

pub const DEFAULT_SETTINGS_TOML: &str = r#"[paths]
game_dir = ""        # 비우면 실행 중인 게임 프로세스 경로
log_file = ""        # 비우면 <game_dir>\logs\KakaoClient.txt
datapack_dir = ""    # 비우면 실행 파일 옆, 그다음 사용자 폴더의 datapack(PoE1) 또는 datapack-poe2(PoE2)
guide_dir = ""       # 유지관리자용
game_exe_names = ["PathOfExile_KG.exe", "PathOfExile_x64_KG.exe"]

[hotkeys]
guide_prev = "F3"
guide_next = "F4"
guide_hint = "Tab"
omni = "CapsLock"
game_passive_tree = "P"   # 게임 설정과 같게 맞춘다
universal = ""           # 범용 목록 키. 비우면 끈다
toggle_guide = ""
toggle_guide_select = ""
toggle_settings = ""
toggle_debug = ""
toggle_cheatsheet = ""
fast_travel = ""
custom_macros = ""

[chat_macros]
fast_travel = ["kingsmarch", "monastery", "menagerie", "heist", "sanctum", "delve", "guild"]
custom = ["/exit", "/dnd"]

[map_info]
enabled = true
critical = []
warn = []
ignored = []

[timing]
long_press_ms = 1000
omni_long_press_ms = 200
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

[ui]
font_family = "Spoqa Han Sans Neo"
font_size = 14        # 물리 픽셀, 8~48
guide_fade = false       # 가이드 자동 숨김
guide_fade_seconds = 5   # 자동 숨김까지의 시간(초), 1~60
campaign_timer = false  # 캠페인 타이머
zone_layouts = true     # 지역 배치 그림
lab_layout = false      # 미궁 배치 오버레이(PoE1)
"#;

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

fn insert_into_section(
    text: &str,
    section: &str,
    item: &Item,
    edits: &[&SettingEdit],
    patch: &mut String,
) -> Result<usize, SettingsSaveError> {
    let last_value_end = item
        .as_table_like()
        .ok_or(SettingsSaveError::NotATable)?
        .iter()
        .filter_map(|(_, value)| value.span().map(|span| span.end))
        .max();
    let (at, mut separator, next_separator) = if item.is_inline_table() {
        match last_value_end {
            Some(end) => (end, ", ", ", "),
            None => {
                let start = item.span().ok_or(SettingsSaveError::MissingSpan)?.start;
                (start + 1, "", ", ")
            }
        }
    } else {
        let after = last_value_end
            .or_else(|| item.span().map(|span| span.end))
            .ok_or(SettingsSaveError::MissingSpan)?;
        let (at, newline) = adjacent_line_end(text, after);
        (at, newline, newline)
    };
    let dotted = item.as_table().is_some_and(Table::is_dotted);
    for edit in edits {
        patch.push_str(separator);
        if dotted {
            write!(patch, "{section}.").unwrap();
        }
        write!(patch, "{} = {}", edit.key, edit.value).unwrap();
        separator = next_separator;
    }
    Ok(at)
}

fn raw<'a>(raw: &'a RawString, text: &'a str) -> &'a str {
    raw.as_str()
        .unwrap_or_else(|| &text[raw.span().expect("원문 장식 범위")])
}

// Array의 Display는 장식에서 CR을 제거한다. 기존 슬롯은 원문 범위로 써서
// 줄 끝과 리터럴 표기까지 보존하고, 새 값만 TOML 문자열로 인코딩한다.
fn edit_string_array(text: &str, old: &Array, new: &Array, out: &mut String) {
    let mut slots = old.clone();
    while slots.len() > new.len() {
        slots.remove(slots.len() - 1);
    }
    let mut trailing = raw(old.trailing(), text);
    let last = old.len().checked_sub(1).and_then(|i| old.get(i));
    let last_suffix = last
        .and_then(|v| v.decor().suffix())
        .map_or("", |s| raw(s, text));
    let mut retained_comment = "";
    let mut comment_newline = "";
    if let Some(removed) = old.get(new.len()) {
        // 쉼표 뒤 같은 줄 주석은 다음 값의 prefix에 저장된다. 그 값을 잘라도
        // 남은 마지막 이름의 주석과 닫는 괄호 앞 장식은 버리지 않는다.
        let prefix = removed.decor().prefix().map_or("", |p| raw(p, text));
        if let Some(lf) = prefix.find('\n') {
            let line = prefix[..lf].trim_end_matches('\r');
            if !new.is_empty() && line.contains('#') {
                retained_comment = line;
                comment_newline = &prefix[line.len()..=lf];
            }
        }
        if !old.trailing_comma() && !last_suffix.is_empty() {
            trailing = last_suffix;
        }
    }
    let mut new_prefix = " ";
    if new.len() > old.len() {
        let prefix = last
            .and_then(|v| v.decor().prefix())
            .map_or("", |p| raw(p, text));
        if !old.trailing_comma()
            && !last_suffix.is_empty()
            && let Some(last) = slots.len().checked_sub(1)
        {
            trailing = last_suffix;
            slots.get_mut(last).unwrap().decor_mut().set_suffix("");
        }
        if let Some(lf) = prefix.rfind('\n') {
            new_prefix = &prefix[lf - usize::from(prefix[..lf].ends_with('\r'))..];
        }
    }
    for (index, value) in new.iter().enumerate() {
        if let Some(previous) = slots.get(index) {
            if previous.as_str() != value.as_str() {
                slots.replace(index, value.clone());
            }
        } else {
            let mut value = value.clone();
            if index == old.len()
                && let Some(lf) = trailing.find('\n')
            {
                let line = trailing[..lf].trim_end_matches('\r');
                let newline = if trailing[..lf].ends_with('\r') {
                    "\r\n"
                } else {
                    "\n"
                };
                let indent = new_prefix.rsplit('\n').next().unwrap_or("");
                value
                    .decor_mut()
                    .set_prefix(format!("{line}{newline}{indent}"));
                trailing = &trailing[lf + 1 - newline.len()..];
            } else if index != 0 {
                value.decor_mut().set_prefix(new_prefix);
            }
            slots.push_formatted(value);
        }
    }
    out.push('[');
    for (i, value) in slots.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        if let Some(prefix) = value.decor().prefix() {
            out.push_str(raw(prefix, text));
        }
        if let Some(span) = value.span() {
            out.push_str(&text[span]);
        } else if let Value::String(string) = value {
            out.push_str(&string.display_repr());
        } else {
            write!(out, "{value}").unwrap();
        }
        if let Some(suffix) = value.decor().suffix() {
            out.push_str(raw(suffix, text));
        }
    }
    if slots.trailing_comma() && !slots.is_empty() {
        out.push(',');
    }
    out.push_str(retained_comment);
    if !retained_comment.is_empty() && !trailing.starts_with(['\r', '\n']) {
        out.push_str(comment_newline);
    }
    out.push_str(trailing);
    out.push(']');
}

fn edit_settings_text(text: &mut String, edits: &[SettingEdit]) -> Result<(), SettingsSaveError> {
    let document = Document::parse(text.as_str())?;
    let mut patches = Vec::with_capacity(edits.len());
    let mut replacement = String::new();
    let mut missing: Vec<(&str, Vec<&SettingEdit>)> = Vec::new();
    for edit in edits {
        let value = document
            .get(edit.section)
            .map(|item| item.as_table_like().ok_or(SettingsSaveError::NotATable))
            .transpose()?
            .and_then(|table| table.get(edit.key));
        if let Some(value) = value {
            let span = value.span().ok_or(SettingsSaveError::MissingSpan)?;
            let start = replacement.len();
            if let (Some(old), Some(new)) = (value.as_array(), edit.value.as_array()) {
                edit_string_array(text, old, new, &mut replacement);
            } else {
                write!(replacement, "{}", edit.value).unwrap();
            }
            patches.push(TextEdit {
                span,
                replacement: start..replacement.len(),
            });
        } else if let Some((_, section_edits)) = missing
            .iter_mut()
            .find(|(section, _)| *section == edit.section)
        {
            section_edits.push(edit);
        } else {
            missing.push((edit.section, vec![edit]));
        }
    }

    let (_, newline) = adjacent_line_end(text, text.len());
    let has_final_newline = text.ends_with('\n');
    let mut new_sections = String::new();
    for (section, section_edits) in missing {
        if let Some(item) = document.get(section) {
            let start = replacement.len();
            let at = insert_into_section(text, section, item, &section_edits, &mut replacement)?;
            patches.push(TextEdit {
                span: at..at,
                replacement: start..replacement.len(),
            });
        } else {
            if !new_sections.is_empty() || (!text.is_empty() && !has_final_newline) {
                new_sections.push_str(newline);
            }
            write!(new_sections, "[{section}]").unwrap();
            for edit in section_edits {
                write!(new_sections, "{newline}{} = {}", edit.key, edit.value).unwrap();
            }
        }
    }
    drop(document);

    patches.sort_unstable_by_key(|patch| {
        (Reverse(patch.span.start), Reverse(patch.replacement.start))
    });
    patches.dedup_by(|later, earlier| later.span == earlier.span && !later.span.is_empty());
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

fn prepare_save(
    path: &Path,
    edits: &[SettingEdit],
) -> Result<(String, Settings), SettingsSaveError> {
    let mut text = match fs::read_to_string(path) {
        Ok(text) => {
            Settings::parse(path, &text).map_err(SettingsSaveError::InvalidSettings)?;
            text
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_SETTINGS_TOML.to_owned(),
        Err(error) => return Err(SettingsSaveError::Read(error)),
    };
    edit_settings_text(&mut text, edits)?;
    let parsed = Settings::parse(path, &text).map_err(SettingsSaveError::InvalidSettings)?;
    if edits.iter().any(|edit| {
        edit.section == "map_info" && matches!(edit.key, "critical" | "warn" | "ignored")
    }) && let Some(error) = map_info_errors(&parsed.map_info).into_iter().next()
    {
        return Err(SettingsSaveError::InvalidMapInfoOverride(error.message));
    }
    Ok((text, parsed))
}

/// 원문의 다른 값을 보존하며 편집한 설정을 원자적으로 저장하고, 재해석 결과를 돌려준다.
pub fn save_edits(path: &Path, edits: &[SettingEdit]) -> Result<Settings, SettingsSaveError> {
    let (text, parsed) = prepare_save(path, edits)?;
    save_atomic_bytes(path, text.as_bytes())?;
    Ok(parsed)
}

/// 바꾼 키만 최신 파일에 병합하고, 바꾼 값과 병합된 단축키를 확인한 뒤 저장한다.
pub fn save_settings(
    path: &Path,
    base: &Settings,
    pending: &Settings,
    resolve: impl Fn(&Hotkey) -> Result<ResolvedKey, String>,
) -> Result<Settings, SettingsSaveError> {
    let (text, mut parsed) = prepare_save(path, &changed_edits(base, pending))?;
    parsed.game = base.game;
    if changed_values(base, pending).any(|(key, value)| key.value(&parsed) != value) {
        return Err(SettingsSaveError::Mismatch);
    }
    check_game_executables(&parsed)?;
    build_tables(&parsed, resolve).map_err(SettingsSaveError::Binding)?;
    save_atomic_bytes(path, text.as_bytes())?;
    Ok(parsed)
}

/// 주석이나 다른 설정을 보존하며 즉시 적용하는 UI 설정만 원자적으로 저장한다.
pub fn save_ui(path: &Path, ui: &Ui) -> Result<(), SettingsSaveError> {
    if !FONT_SIZE_RANGE.contains(&ui.font_size) {
        return Err(SettingsSaveError::InvalidFontSize(ui.font_size));
    }
    if !GUIDE_FADE_SECONDS_RANGE.contains(&ui.guide_fade_seconds) {
        return Err(SettingsSaveError::InvalidGuideFadeSeconds(
            ui.guide_fade_seconds,
        ));
    }
    let edit_for = |key, value| SettingEdit {
        section: "ui",
        key,
        value,
    };
    save_edits(
        path,
        &[
            edit_for("font_family", Value::from(ui.font_family.as_str())),
            edit_for("font_size", Value::from(i64::from(ui.font_size))),
            edit_for("guide_fade", Value::from(ui.guide_fade)),
            edit_for(
                "guide_fade_seconds",
                Value::from(i64::from(ui.guide_fade_seconds)),
            ),
            edit_for("campaign_timer", Value::from(ui.campaign_timer)),
            edit_for("zone_layouts", Value::from(ui.zone_layouts)),
            edit_for("lab_layout", Value::from(ui.lab_layout)),
        ],
    )?;
    Ok(())
}
