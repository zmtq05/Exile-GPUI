use std::sync::LazyLock;

use regex::{Captures, Regex};

#[cfg_attr(not(test), expect(clippy::expect_used, reason = "고정 정규식 리터럴"))]
static SECRET_REDACTIONS: LazyLock<[(Regex, &'static str); 4]> = LazyLock::new(|| {
    [
        (
            Regex::new(r#"(?i)Authorization["']?[ \t]*[:=][^\r\n]*"#)
                .expect("고정 정규식 리터럴"),
            "Authorization: <REDACTED>",
        ),
        (
            Regex::new(r#"(?i)POESESSID["']?\s*[:=]\s*(?:"(?:\\.|[^"\\\r\n])*"?|'(?:\\.|[^'\\\r\n])*'?|[^\s;,"']+)"#)
                .expect("고정 정규식 리터럴"),
            "POESESSID=<REDACTED>",
        ),
        (
            Regex::new(r#"(?i)\b(?:access_?token|api_?key|token)["']?\s*[:=]\s*(?:"(?:\\.|[^"\\\r\n])*"?|'(?:\\.|[^'\\\r\n])*'?|[^\s&;,"']+)"#)
                .expect("고정 정규식 리터럴"),
            "<REDACTED_TOKEN>",
        ),
        (
            Regex::new(r#"(?i)pobb\.in/u/[^\s"']+"#).expect("고정 정규식 리터럴"),
            "pobb.in/u/<USER>",
        ),
    ]
});

#[cfg_attr(not(test), expect(clippy::expect_used, reason = "고정 정규식 리터럴"))]
static WINDOWS_USER_DIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)[A-Z]:[\\/]+Users[\\/]+[^\\/\r\n"'<>|:,;)\]]+"#).expect("고정 정규식 리터럴")
});

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedactionContext {
    pub home_dir: Option<String>,
    pub user_profile: Option<String>,
    pub username: Option<String>,
    pub game_dirs: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiagnosticInput {
    pub app_version: String,
    pub build_commit: String,
    pub game_label: String,
    pub os_summary: String,
    pub crash_marker: Option<String>,
    pub safety_json: Option<String>,
    pub prev_log: Option<String>,
    pub current_log: Option<String>,
}

pub fn redact_text(text: &str, ctx: &RedactionContext) -> String {
    let mut result = text.to_owned();
    for (re, replacement) in &*SECRET_REDACTIONS {
        result = re.replace_all(&result, *replacement).into_owned();
    }

    let mut paths = Vec::new();
    if let Some(home) = &ctx.home_dir {
        paths.push((home, "<HOME>"));
    }
    if let Some(profile) = &ctx.user_profile {
        paths.push((profile, "<USERPROFILE>"));
    }
    paths.extend(ctx.game_dirs.iter().map(|dir| (dir, "<GAME_DIR>")));
    paths.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    for (path, label) in paths {
        let path = path.trim_end_matches(['/', '\\']);
        if path.is_empty() {
            continue;
        }
        let pattern = path
            .split(['/', '\\'])
            .map(regex::escape)
            .collect::<Vec<_>>()
            .join(r"[\\/]+");
        // 현재 프로필 이름이 이전 프로필의 첫 단어일 수도 있다.
        let boundary = if label == "<USERPROFILE>" {
            r#"([\\/\r\n"'<>|:,;)\]]|$)"#
        } else {
            r#"([\\/\s"'<>|:,;)\]]|$)"#
        };
        let Ok(re) = Regex::new(&format!("(?i){pattern}{boundary}")) else {
            return "<REDACTED>".into();
        };
        result = re.replace_all(&result, format!("{label}$1")).into_owned();
    }

    result = WINDOWS_USER_DIR
        .replace_all(&result, "<USER_DIR>")
        .into_owned();
    if let Some(name) = ctx.username.as_deref().filter(|name| name.len() >= 3) {
        let Ok(re) = Regex::new(&format!(r"(?i)([\\/=]){}", regex::escape(name))) else {
            return "<REDACTED>".into();
        };
        result = re
            .replace_all(&result, |caps: &Captures<'_>| {
                let Some(matched) = caps.get(0) else {
                    return String::new();
                };
                let rest = result.get(matched.end()..).unwrap_or("");
                if rest.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) {
                    matched.as_str().to_owned()
                } else {
                    let prefix = caps.get(1).map_or("", |m| m.as_str());
                    format!("{prefix}<USER>")
                }
            })
            .into_owned();
    }
    result
}

pub fn tail_lines(text: &str, max_lines: usize) -> &str {
    if max_lines == 0 {
        return "";
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    match body.rmatch_indices('\n').nth(max_lines - 1) {
        Some((index, _)) => &text[index + 1..],
        None => text,
    }
}

pub fn format_bundle(
    input: &DiagnosticInput,
    ctx: &RedactionContext,
    max_log_lines: usize,
) -> String {
    use std::fmt::Write;

    let mut report = format!(
        "[Exile-GPUI Diagnostics]\nversion: {}\ncommit: {}\ngame: {}\nos: {}\ncrash_marker: {}\n\n[safety.json]\n{}\n",
        input.app_version,
        input.build_commit,
        input.game_label,
        input.os_summary,
        input.crash_marker.as_deref().unwrap_or("(missing)"),
        input.safety_json.as_deref().unwrap_or("(missing)"),
    );
    if let Some(prev) = &input.prev_log {
        let _ = writeln!(
            report,
            "\n[exile-gpui.log.1 (tail)]\n{}",
            tail_lines(prev, max_log_lines)
        );
    }
    let current = input
        .current_log
        .as_deref()
        .map(|log| tail_lines(log, max_log_lines))
        .unwrap_or("(missing)");
    let _ = writeln!(report, "\n[exile-gpui.log (tail)]\n{current}");
    redact_text(&report, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_paths_win_across_case_and_separator_changes() {
        let ctx = RedactionContext {
            home_dir: Some(r"C:\Users\가나다\App.Data".into()),
            user_profile: Some("C:/Users/가나다".into()),
            game_dirs: vec![r"C:\Users\가나다\App.Data\게임".into(), "D:/PoE+".into()],
            username: Some("가나다".into()),
        };
        assert_eq!(
            redact_text(
                r"c:/users\가나다/app.data/게임/log C:\USERS\가나다\App.Data\x c:/users/가나다/a d:\poe+\logs",
                &ctx
            ),
            r"<GAME_DIR>/log <HOME>\x <USERPROFILE>/a <GAME_DIR>\logs"
        );
        assert_eq!(
            redact_text(
                r"D:\Users\Someone\x e:/users/테스트/y name=가나다 /가나다/ 가나다라",
                &ctx
            ),
            r"<USER_DIR>\x <USER_DIR>/y name=<USER> /<USER>/ 가나다라"
        );
        assert_eq!(
            redact_text(r"C:\Users\가나다라\data D:/PoE+backup", &ctx),
            r"<USER_DIR>\data D:/PoE+backup"
        );
    }

    #[test]
    fn username_matches_only_whole_components_and_assignments() {
        let mut ctx = RedactionContext {
            username: Some("Ann".into()),
            ..Default::default()
        };
        assert_eq!(
            redact_text(r"\ANN\ann/a user=Ann Ann /annual/ x=Anna", &ctx),
            r"\<USER>\<USER>/a user=<USER> Ann /annual/ x=Anna"
        );
        ctx.username = Some("ab".into());
        assert_eq!(redact_text("x=ab", &ctx), "x=ab");
    }

    #[test]
    fn quoted_credentials_and_non_bearer_headers_are_removed() {
        let text = r#"{"access_token":"first secret","apiKey": "second","POESESSID":"third"}
token='fourth secret' POESESSID="fifth"; keep
Authorization: Basic sixth
"Authorization": "Digest username=seventh, response=eighth"
next line"#;
        let report = redact_text(text, &Default::default());
        for secret in [
            "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
        ] {
            assert!(!report.contains(secret));
        }
        assert!(report.contains("; keep"));
        assert!(report.ends_with("next line"));
    }

    #[test]
    fn old_profiles_with_spaces_hide_the_whole_name() {
        let ctx = RedactionContext {
            user_profile: Some(r"C:\Users\Current".into()),
            ..Default::default()
        };
        assert_eq!(
            redact_text(
                "C:/Users/Current Name/log\nD:\\Users\\이전 사용자\\data",
                &ctx
            ),
            "<USER_DIR>/log\n<USER_DIR>\\data"
        );
    }

    #[test]
    fn removes_credentials_and_build_owner() {
        assert_eq!(
            redact_text(
                "poesessid=xyz; AUTHORIZATION: bearer abc\nAuthorization: xyz\napi_key: xyz&accessToken=xyz token=xyz https://pobb.in/u/abc/build",
                &Default::default()
            ),
            "POESESSID=<REDACTED>; Authorization: <REDACTED>\nAuthorization: <REDACTED>\n<REDACTED_TOKEN>&<REDACTED_TOKEN> <REDACTED_TOKEN> https://pobb.in/u/<USER>"
        );
    }

    #[test]
    fn tails_preserve_line_endings() {
        for end in ["", "\n", "\r\n"] {
            let text = format!("a\r\nb\n한글{end}");
            assert_eq!(tail_lines(&text, 0), "");
            assert_eq!(tail_lines(&text, 1), format!("한글{end}"));
            assert_eq!(tail_lines(&text, 2), format!("b\n한글{end}"));
            assert_eq!(tail_lines(&text, 3), text);
            assert_eq!(tail_lines(&text, 4), text);
        }
        assert_eq!(tail_lines("", 2), "");
        assert_eq!(tail_lines("a\n\n", 1), "\n");
    }

    #[test]
    fn redacts_entire_pobb_user_build_urls() {
        let text =
            r#""https://POBB.IN/U/name%23tag/build-id?view=private#tree" pobb.in/u/user/id next"#;
        assert_eq!(
            redact_text(text, &Default::default()),
            r#""https://pobb.in/u/<USER>" pobb.in/u/<USER> next"#
        );
    }

    #[test]
    fn report_scrubs_each_section_and_tails_both_files() {
        let empty = format_bundle(&DiagnosticInput::default(), &Default::default(), 1);
        assert!(empty.contains("[safety.json]"));
        assert!(empty.contains("[exile-gpui.log (tail)]"));
        assert!(!empty.contains("log.1"));
        let input = DiagnosticInput {
            app_version: "token=private".into(),
            build_commit: "apiKey=private".into(),
            game_label: "C:/Users/private".into(),
            os_summary: "Authorization: private".into(),
            crash_marker: Some("POESESSID=private".into()),
            safety_json: Some("pobb.in/u/private".into()),
            prev_log: Some("discard\nprev token=private".into()),
            current_log: Some("discard\ncurrent token=private".into()),
        };
        let report = format_bundle(&input, &Default::default(), 1);
        assert!(!report.contains("private"));
        assert!(!report.contains("discard"));
        assert!(report.contains("[exile-gpui.log.1 (tail)]\nprev <REDACTED_TOKEN>"));
        assert!(report.contains("[exile-gpui.log (tail)]\ncurrent <REDACTED_TOKEN>"));
    }
}
