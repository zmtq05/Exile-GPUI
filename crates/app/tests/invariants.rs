use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/app must live two levels under workspace root")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

fn strip_comments_strings_and_tests(source: &str) -> String {
    let stripped = scan_rust(source, |_| {});
    strip_cfg_test_items(&stripped)
}

#[test]
fn settings_disabled_opacity_belongs_to_the_widget() {
    let ui = repo_root().join("crates/app/src/ui");
    let mut files = vec![
        ui.join("character_settings.rs"),
        ui.join("widgets/settings.rs"),
    ];
    for dir in ["settings_window", "settings_edit", "character_settings"] {
        collect_rs_files(&ui.join(dir), &mut files);
    }
    let mut uses = Vec::new();
    for file in files {
        let code = strip_comments_strings_and_tests(&fs::read_to_string(&file).unwrap());
        let code: String = code.split_whitespace().collect();
        assert!(!code.contains(".opacity="), "{}", file.display());
        for call in code.split(".opacity(").skip(1) {
            let value = call.split_once(')').unwrap().0;
            uses.push(format!("{} {value}", rel_path(&ui, &file)));
        }
    }
    uses.sort();
    assert_eq!(
        uses,
        [
            "settings_edit/reorder.rs 0.9",
            "settings_edit/stash_tabs.rs ifselected{1.}else{0.45}",
        ]
    );
}

fn strip_cfg_test_items(code: &str) -> String {
    static CFG_TEST: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"#\s*\[\s*cfg\s*\(\s*test\s*,?\s*\)\s*\]").unwrap()
    });

    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut cursor = 0;

    for m in CFG_TEST.find_iter(code) {
        if m.start() < cursor {
            continue;
        }
        out.push_str(&code[cursor..m.start()]);
        let end = skip_cfg_test_target(bytes, m.end());
        for &b in &bytes[m.start()..end] {
            out.push(if b == b'\n' { '\n' } else { ' ' });
        }
        cursor = end;
    }

    out.push_str(&code[cursor..]);
    out
}

fn skip_cfg_test_target(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    loop {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i + 1 < len && bytes[i] == b'#' && bytes[i + 1] == b'[' {
            if let Some(close) = find_matching_delim(bytes, i + 1, b'[', b']') {
                i = close + 1;
                continue;
            }
            return len;
        }
        break;
    }

    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    while i < len {
        match bytes[i] {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b';' if paren_depth == 0 && bracket_depth == 0 => return i + 1,
            b'{' if paren_depth == 0 && bracket_depth == 0 => {
                let close = find_matching_delim(bytes, i, b'{', b'}').unwrap_or(len - 1);
                let mut next = close + 1;
                while next < len && bytes[next].is_ascii_whitespace() {
                    next += 1;
                }
                if bytes[next..].starts_with(b"else")
                    && !bytes
                        .get(next + 4)
                        .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    i = next + 4;
                    continue;
                }
                return close + 1;
            }
            _ => {}
        }
        i += 1;
    }
    len
}

struct RustLiteral<'a> {
    stripped_offset: usize,
    source_offset: usize,
    text: &'a str,
}

fn scan_rust<'a>(prod: &'a str, mut literal: impl FnMut(RustLiteral<'a>)) -> String {
    let bytes = prod.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(prod.len());
    let mut i = 0;

    while i < len {
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push(' ');
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            }
            continue;
        }
        if (bytes[i] == b'r' || (bytes[i] == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
            && let Some(end) = skip_raw_string(bytes, i)
        {
            literal(RustLiteral {
                stripped_offset: out.len(),
                source_offset: i,
                text: &prod[i..end],
            });
            for &b in &bytes[i..end] {
                if b == b'\n' {
                    out.push('\n');
                }
            }
            out.push_str("\"\"");
            i = end;
            continue;
        }
        if bytes[i] == b'"' {
            let start = i;
            let position = out.len();
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    if bytes[i + 1] == b'\n' {
                        out.push('\n');
                    }
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            literal(RustLiteral {
                stripped_offset: position,
                source_offset: start,
                text: &prod[start..i],
            });
            out.push_str("\"\"");
            continue;
        }
        if bytes[i] == b'\'' {
            if i + 2 < len && bytes[i + 1] == b'\\' {
                let mut j = i + 3;
                while j < len && bytes[j] != b'\'' && bytes[j] != b'\n' {
                    j += 1;
                }
                if j < len && bytes[j] == b'\'' {
                    literal(RustLiteral {
                        stripped_offset: out.len(),
                        source_offset: i,
                        text: &prod[i..=j],
                    });
                    out.push_str("''");
                    i = j + 1;
                    continue;
                }
            } else if let Some(ch) = prod[i + 1..].chars().next()
                && bytes.get(i + 1 + ch.len_utf8()) == Some(&b'\'')
            {
                let end = i + 2 + ch.len_utf8();
                literal(RustLiteral {
                    stripped_offset: out.len(),
                    source_offset: i,
                    text: &prod[i..end],
                });
                out.push_str("''");
                i = end;
                continue;
            }
        }

        let ch = prod[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn skip_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start;
    if bytes[j] == b'b' {
        j += 1;
    }
    if bytes.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let mut hashes = 0usize;
    while j < bytes.len() && bytes[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if bytes.get(j) != Some(&b'"') {
        return None;
    }
    j += 1;
    while j < bytes.len() {
        if bytes[j] == b'"' {
            let mut matched = 0;
            while matched < hashes && bytes.get(j + 1 + matched) == Some(&b'#') {
                matched += 1;
            }
            if matched == hashes {
                return Some(j + 1 + hashes);
            }
        }
        j += 1;
    }
    Some(bytes.len())
}

fn cargo_metadata(root: &Path) -> serde_json::Value {
    let output = std::process::Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--locked",
            "--offline",
        ])
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed in {}: {}",
        root.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("parse Cargo metadata")
}

fn non_dev_dependency_names<'a>(metadata: &'a serde_json::Value, package: &str) -> Vec<&'a str> {
    let member = metadata["packages"]
        .as_array()
        .expect("Cargo packages")
        .iter()
        .find(|p| p["name"] == package)
        .unwrap_or_else(|| panic!("missing workspace package: {package}"));
    member["dependencies"]
        .as_array()
        .expect("Cargo dependencies")
        .iter()
        .filter(|d| d["kind"] != "dev")
        .map(|d| d["name"].as_str().expect("Cargo dependency package name"))
        .collect()
}

fn locked_package<'a>(lock: &'a str, name: &str) -> &'a str {
    let header = format!("name = \"{name}\"");
    let mut packages = lock
        .split("[[package]]")
        .filter(|block| block.trim_start().lines().next() == Some(header.as_str()));
    let package = packages
        .next()
        .unwrap_or_else(|| panic!("Cargo.lock is missing {name}"));
    assert!(packages.next().is_none(), "Cargo.lock lists {name} twice");
    package
}

#[test]
fn dependency_policy_uses_package_names_across_targets_and_excludes_dev() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("lib.rs"), "").unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        r#"[package]
name = "fixture"
version = "0.1.0"
edition = "2024"
[lib]
path = "lib.rs"
[workspace.dependencies]
win_api = { package = "windows", version = "0.62" }
[target.'cfg(windows)'.build-dependencies]
win_api.workspace = true
[target.'cfg(unix)'.dependencies]
ui = { package = "gpui", version = "0.2" }
[target.'cfg(windows)'.dev-dependencies]
test_app = { package = "exile-app", version = "0.1" }
"#,
    )
    .unwrap();
    let metadata = cargo_metadata(dir.path());
    let mut names = non_dev_dependency_names(&metadata, "fixture");
    names.sort_unstable();
    assert_eq!(names, ["gpui", "windows"]);
}

#[test]
fn crate_dependency_boundaries() {
    let root = repo_root();

    let metadata = cargo_metadata(&root);
    let ui_and_os: &[&str] = &[
        "gpui",
        "gpui_platform",
        "windows",
        "exile-platform",
        "exile-app",
    ];
    for (package, forbidden) in [
        ("exile-core", ui_and_os),
        ("datapack-build", ui_and_os),
        ("exile-platform", &["gpui", "gpui_platform", "exile-app"]),
        ("exile-app", &["windows"]),
    ] {
        let deps = non_dev_dependency_names(&metadata, package);
        for name in forbidden {
            assert!(
                !deps.contains(name),
                "{package} must not declare a normal or build dependency on `{name}`"
            );
        }
    }

    let workspace_toml = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    for forbidden in ["gpui-component", "gpui-kit", "crates/ui"] {
        assert!(
            !workspace_toml.contains(forbidden),
            "workspace Cargo.toml must not pull incompatible/GPL UI crate `{forbidden}`"
        );
    }
}

#[test]
fn gpui_pinned_rev_matches_lockfile() {
    let root = repo_root();
    let metadata = cargo_metadata(&root);
    let app = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "exile-app")
        .unwrap();
    let dependency = |name: &str| {
        app["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap_or_else(|| panic!("exile-app is missing {name}"))
    };
    let lock = fs::read_to_string(root.join("Cargo.lock")).unwrap();
    let check_git = |name: &str, repo: &str| {
        let source = dependency(name)["source"].as_str().unwrap();
        let rev = source
            .strip_prefix(&format!(
                "git+https://github.com/zed-industries/{repo}?rev="
            ))
            .unwrap_or_else(|| panic!("{name} must pin a git rev from zed-industries/{repo}"));
        assert!(
            rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()),
            "{name} rev must be a 40-char SHA"
        );
        let expected = format!("source = \"{source}#{rev}\"");
        assert!(
            locked_package(&lock, name)
                .lines()
                .any(|line| line == expected),
            "Cargo.lock must resolve {name} to {source}#{rev}"
        );
        rev
    };
    let gpui_rev = check_git("gpui", "gpui");
    for name in ["gpui_platform", "gpui_renderer_wgpu"] {
        assert_eq!(check_git(name, "gpui"), gpui_rev, "{name} must match gpui");
    }
    check_git("reqwest_client", "zed");

    let http = dependency("gpui_http_client");
    assert_eq!(http["rename"], "http_client");
    let registry = "registry+https://github.com/rust-lang/crates.io-index";
    assert_eq!(http["source"], registry);
    let version = http["req"]
        .as_str()
        .unwrap()
        .strip_prefix('=')
        .expect("http_client must pin an exact gpui_http_client version");
    let package = locked_package(&lock, "gpui_http_client");
    for field in [
        format!("version = \"{version}\""),
        format!("source = \"{registry}\""),
    ] {
        assert!(
            package.lines().any(|line| line == field),
            "expected {field}"
        );
    }
}

#[test]
fn disallowed_methods_exemptions_are_strictly_allowlisted() {
    let root = repo_root();
    let mut files = Vec::new();
    for crate_dir in ["core", "platform", "app", "datapack-build"] {
        collect_rs_files(&root.join("crates").join(crate_dir).join("src"), &mut files);
    }

    let mut found: Vec<(String, usize)> = Vec::new();
    for file in files {
        let raw = fs::read_to_string(&file).unwrap();
        let prod = strip_comments_strings_and_tests(&raw);
        let count = prod.matches("clippy::disallowed_methods").count();
        if count > 0 {
            found.push((rel_path(&root, &file), count));
        }
    }

    found.sort();
    let expected = vec![
        ("crates/app/src/overlay.rs".to_string(), 1),
        // tooltip: `Hinted`
        ("crates/app/src/ui/widgets/hover_hint.rs".to_string(), 1),
        // on_click: `Pressable`과 커서 없는 모달 배경 막
        ("crates/app/src/ui/widgets/interaction.rs".to_string(), 1),
        ("crates/app/src/ui/widgets/modal.rs".to_string(), 1),
        ("crates/app/src/ui/widgets/scroll.rs".to_string(), 3),
        ("crates/platform/src/window.rs".to_string(), 2),
    ];
    assert_eq!(
        found, expected,
        "only overlay::open_hidden, the tooltip and on_click owners above, widgets::{{scroll_area_bare, tab_strip, uniform_scroll_area}} and platform::window::{{show_settings_window, activate_game_after_settings}} may exempt clippy::disallowed_methods"
    );
}

static SETTINGS_HOVER: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"\.\s*settings_control_hover\b").unwrap());

#[test]
fn overlay_window_kinds_and_win32_style_invariants() {
    let root = repo_root();

    let mut app_files = Vec::new();
    collect_rs_files(&root.join("crates/app/src"), &mut app_files);
    for file in &app_files {
        let rel = rel_path(&root, file);
        let code = strip_comments_strings_and_tests(&fs::read_to_string(file).unwrap());
        assert!(
            !code.contains("WindowKind::Normal") && !code.contains("WindowKind::Floating"),
            "{rel}: all windows must use WindowKind::PopUp to avoid exposing taskbar over fullscreen game"
        );
        if rel.starts_with("crates/app/src/ui/") && rel != "crates/app/src/ui/text_input.rs" {
            assert!(
                !code.contains(".on_key_down("),
                "{rel}: game foreground input uses OS hook path; only text_input.rs may bind on_key_down"
            );
        }
        if rel.starts_with("crates/app/src/ui/")
            && rel != "crates/app/src/ui/theme.rs"
            && rel != "crates/app/src/ui/widgets/settings.rs"
            // `Surface`가 설정 창과 오버레이의 면을 가른다.
            && rel != "crates/app/src/ui/widgets/controls.rs"
            && !rel.starts_with("crates/app/src/ui/settings_window/")
        {
            assert!(
                !SETTINGS_HOVER.is_match(&code),
                "{rel}: use widgets::settings_choice for selection instead of the settings_control_hover color"
            );
        }
    }

    let mut platform_files = Vec::new();
    collect_rs_files(&root.join("crates/platform/src"), &mut platform_files);
    for file in &platform_files {
        let rel = rel_path(&root, file);
        let code = strip_comments_strings_and_tests(&fs::read_to_string(file).unwrap());
        assert!(
            !code.contains("MA_NOACTIVATEANDEAT"),
            "{rel}: use MA_NOACTIVATE, never MA_NOACTIVATEANDEAT (which drops clicks)"
        );
    }
}

#[test]
fn render_images_are_dropped_to_prevent_atlas_leaks() {
    let root = repo_root();
    let mut ui_files = Vec::new();
    collect_rs_files(&root.join("crates/app/src/ui"), &mut ui_files);

    for file in ui_files {
        let rel = rel_path(&root, &file);
        let code = strip_comments_strings_and_tests(&fs::read_to_string(&file).unwrap());
        if code.contains("RenderImage") {
            assert!(
                code.contains("drop_image("),
                "{rel}: UI views holding RenderImage must call drop_image(...) on replacement/clear to prevent atlas leaks"
            );
        }
    }
}

const SYNC_WIN32_WINDOW_CALLS: &[&str] = &[
    "window::show(",
    "window::try_show(",
    "window::hide(",
    "window::adopt(",
    "window::set_mode(",
    "window::place_now(",
    "window::flush_deferred(",
    "window::show_settings_window(",
    "window::activate_game_after_settings(",
    "adopt_overlay(",
    "place_overlay_and_measure(",
];

fn find_matching_delim(bytes: &[u8], open_idx: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, &b) in bytes.iter().enumerate().skip(open_idx) {
        if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn find_sync_win32_reentrancy_violations(code: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let bytes = code.as_bytes();

    let mut pos = 0;
    while let Some(rel_idx) = code[pos..].find("fn render(") {
        let start = pos + rel_idx;
        if let Some(body_rel) = code[start..].find('{') {
            let body_open = start + body_rel;
            if let Some(body_close) = find_matching_delim(bytes, body_open, b'{', b'}') {
                let body = &code[body_open..=body_close];
                for call in SYNC_WIN32_WINDOW_CALLS {
                    if body.contains(call) {
                        violations.push(format!("`{call}` inside `fn render(...)`"));
                    }
                }
                pos = body_close + 1;
                continue;
            }
        }
        pos = start + 10;
    }

    for marker in [
        "cx.update(",
        ".update_window(",
        ".defer(",
        ".defer_in(",
        ".on_next_frame(",
        ".observe(",
        ".observe_in(",
        ".subscribe(",
        ".subscribe_in(",
    ] {
        let mut search_from = 0;
        while let Some(rel_idx) = code[search_from..].find(marker) {
            let open_paren = search_from + rel_idx + marker.len() - 1;
            if let Some(close_paren) = find_matching_delim(bytes, open_paren, b'(', b')') {
                let arg_slice = &code[open_paren..=close_paren];
                for call in SYNC_WIN32_WINDOW_CALLS {
                    if arg_slice.contains(call) {
                        violations.push(format!("`{call}` inside `{marker}...)`"));
                    }
                }
                search_from = open_paren + 1;
            } else {
                break;
            }
        }
    }

    violations
}

#[test]
fn no_sync_win32_window_calls_inside_app_borrow() {
    let root = repo_root();
    let mut app_files = Vec::new();
    collect_rs_files(&root.join("crates/app/src"), &mut app_files);

    let mut all_violations = Vec::new();
    for file in app_files {
        let rel = rel_path(&root, &file);
        let code = strip_comments_strings_and_tests(&fs::read_to_string(&file).unwrap());
        for violation in find_sync_win32_reentrancy_violations(&code) {
            all_violations.push(format!("{rel}: {violation}"));
        }
    }

    assert!(
        all_violations.is_empty(),
        "synchronous Win32 window calls must happen outside GPUI App borrows:\n{}",
        all_violations.join("\n")
    );
}

#[test]
fn reentrancy_scanner_catches_sync_calls_and_allows_deferred_place() {
    let bad_render = "impl Render for V { fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement { window::show(hwnd); div() } }";
    assert!(!find_sync_win32_reentrancy_violations(bad_render).is_empty());

    let bad_update = "cx.update(|cx| { adopt_overlay(hwnd, WindowMode::Passive)?; Ok(()) });";
    assert!(!find_sync_win32_reentrancy_violations(bad_update).is_empty());

    let bad_defer = "cx.defer(|cx| { window::flush_deferred(); });";
    assert!(!find_sync_win32_reentrancy_violations(bad_defer).is_empty());

    let safe_place = "cx.update(|cx| { request_place(cx, hwnd, rect); window::place(hwnd, rect); }); window::flush_deferred(); window::show(hwnd);";
    assert!(find_sync_win32_reentrancy_violations(safe_place).is_empty());
}

#[test]
fn cfg_test_items_do_not_hide_following_production_code() {
    let source = r#"
        fn before() {
            #[cfg(test)]
            {
                WindowKind::Normal;
                cx.update(|cx| { window::show(hwnd); });
                #[allow(clippy::disallowed_methods)]
                let _ = 1;
            }
            WindowKind::Normal;
        }

        #[cfg(test)]
        #[allow(dead_code)]
        impl Helper {
            fn fake() {
                MA_NOACTIVATEANDEAT;
            }
        }

        #[cfg(test)]
        #[path = "external_tests.rs"]
        mod external_tests;

        #[cfg(test)]
        mod inline_tests {
            fn fake() { MA_NOACTIVATEANDEAT; }
        }

        fn after_impl() {
            cx.update(|cx| { window::show(hwnd); });
            MA_NOACTIVATEANDEAT;
        }
    "#;

    let stripped = strip_comments_strings_and_tests(source);
    assert_eq!(stripped.matches("WindowKind::Normal").count(), 1);
    assert_eq!(stripped.matches("MA_NOACTIVATEANDEAT").count(), 1);
    assert!(!stripped.contains("clippy::disallowed_methods"));
    assert_eq!(find_sync_win32_reentrancy_violations(&stripped).len(), 1);
    assert!(stripped.contains("fn after_impl()"));

    assert!(!stripped.contains("external_tests"));
    assert!(!stripped.contains("inline_tests"));
}

fn literal_value(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.starts_with(['"', '\'']) {
        return text[text.find('"').unwrap() + 1..text.rfind('"').unwrap()].into();
    }
    let body = &text[1..text.len() - 1];
    if !body.contains(r"\u{") {
        return body.into();
    }
    static ESCAPE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\\\\|\\u\{([0-9a-fA-F_]+)\}").unwrap());
    ESCAPE.replace_all(body, |m: &regex::Captures| {
        m.get(1)
            .and_then(|hex| u32::from_str_radix(&hex.as_str().replace('_', ""), 16).ok())
            .and_then(char::from_u32)
            .map_or_else(|| m[0].to_owned(), |c| c.to_string())
    })
}

/// 오버레이는 스크롤바로만 움직인다. `▲`·`▼`는 펼침 목록에만 쓴다.
const ARROW_HINT: &str =
    "▲/▼ 스크롤 버튼 금지. 스크롤은 스크롤바로, 펼침 목록은 widgets::select_box로 만드세요";

/// 바꾸기 전의 기능 이름과 동사 라벨. 새 이름은 `exile_core::names`에만 적는다.
const RETIRED: &[(&str, &str)] = &[
    ("검색 목록", "names::REGEX (정규식)"),
    ("빠른 검색", "names::REGEX (정규식)"),
    ("검색 문자열", "names::REGEX (정규식)"),
    ("범용 목록", "범용 정규식"),
    ("범용 문자열", "범용 정규식"),
    ("아이템 메뉴", "names::ITEM_MENU_GROUP (메뉴 / 젬 링크)"),
    ("아이템 링크 메뉴", "names::ITEM_LINK (아이템 링크)"),
    ("만능 키", "names::OMNI_KEY (스마트키)"),
    ("모아 보기", "names::HOLD_VIEW (퀵뷰)"),
    ("빠른 메뉴", "names::QUICK_MENU (퀵메뉴)"),
    ("빠른 메모", "names::QUICK_NOTE (퀵메모)"),
    ("그림 힌트", "names::GUIDE_HINT (이미지 가이드)"),
    ("Omni 키", "names::OMNI_KEY (스마트키)"),
    ("omni 키", "names::OMNI_KEY (스마트키)"),
    ("옴니 키", "names::OMNI_KEY (스마트키)"),
    ("omni-key", "names::OMNI_KEY (스마트키)"),
    ("길게 눌러 보기", "names::HOLD_VIEW (퀵뷰)"),
    ("함께 보기", "names::HOLD_VIEW (퀵뷰)"),
    ("거르는", "names::MOD_RISK (모드 위험도)"),
    ("맵모드", "names::MOD_RISK (모드 위험도)"),
    ("지도 모드 위험", "names::MOD_RISK (모드 위험도)"),
    ("지도 정보", "names::MAP_INFO (맵 정보)"),
    ("맵핑", "names::MAP_TRACKER (맵 기록)"),
    ("매크로", "names::CHAT_COMMANDS (채팅 명령)"),
    ("사용자 명령", "names::CHAT_COMMANDS (채팅 명령)"),
    ("캐릭터 / PoB", "names::SLOT (슬롯)"),
    ("메모장", "names::MEMO (메모)"),
    ("고정 메모", "names::STICKY_NOTE (스티커 메모)"),
    ("성유 / 감정", "names::anoints (성유 조합, 감정 조합)"),
    ("감정 / 성유", "names::anoints (성유 조합, 감정 조합)"),
    ("룬 닌자", "names::RUNE_PRICES (탐험 시세)"),
    ("룬형성 시세", "names::RUNE_PRICES (탐험 시세)"),
    ("룬 시세", "names::RUNE_PRICES (탐험 시세)"),
    ("창고 시세", "names::STASH_PRICES (보관함 시세)"),
    ("창고 탭", "보관함"),
    ("창고의", "보관함"),
    ("구매 팝업", "names::ACQUIRE (젬 획득)"),
    ("획득 표시", "names::ACQUIRE (젬 획득)"),
    ("획득함", "names::ACQUIRE (젬 획득)"),
    ("표시 전환", "동사 없는 기능 이름"),
    ("띄우기", "고정, 고정 해제"),
    ("내리기", "고정, 고정 해제"),
    ("(길게 누르기)", "widgets가 `길게`를 그린다"),
    ("보세요", "`~하세요`"),
    ("Esc", "ESC"),
    ("다시 켜면", "재시작하면"),
    ("다시 켜야", "재시작해야"),
    ("다시 켰", "재시작했"),
];

/// 단축키 칸이 스스로 보이는 글과, 디버그 창이 적는 감시 이름.
const NOT_HINTS: [&str; 3] = ["ESC 취소", "ESC 길게", "휠 넘기기"];

/// 조작 안내를 글로 적은 것(R9). 키나 마우스로 시작하는 짧은 말이거나, 그런 말을 `|`로 이은 줄이다.
fn plain_input_hint(value: &str) -> bool {
    static HINT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"^(?:ESC|Enter|Shift|Ctrl|Alt|Tab|Space|화살표|방향키|좌클릭|우클릭|휠)",
            r"(?:\+\S+)?(?:으로|로)?\s\S+$"
        ))
        .unwrap()
    });
    !NOT_HINTS.contains(&value) && value.split('|').any(|part| HINT.is_match(part.trim()))
}

/// 옛 이름과 같은 글자를 쓰는 게임 용어.
const GAME_TERMS: [&str; 2] = [
    "젬 레벨 내리기",
    "혼돈: Petrification Statues / Escalating Damage Taken",
];

const NAME_SOURCES: [&str; 2] = ["crates/core/src/names.rs", "crates/app/src/copy.rs"];

/// 지금 쓰는 기능 이름. 이름 상수에서 읽으므로 이름을 더하거나 바꿔도 따로 적지 않는다.
static FEATURE_NAMES: std::sync::LazyLock<std::collections::HashSet<String>> =
    std::sync::LazyLock::new(|| {
        let [names, copy] = NAME_SOURCES.map(|path| {
            fs::read_to_string(repo_root().join(path))
                .unwrap()
                .replace("\r\n", "\n")
        });
        let start = copy.find("pub(crate) mod feature {").unwrap();
        let feature = &copy[start..start + copy[start..].find("\n}").unwrap()];
        let mut found = std::collections::HashSet::new();
        for source in [names.as_str(), feature] {
            scan_rust(source, |literal| {
                found.insert(literal_value(literal.text).into_owned());
            });
        }
        found
    });

fn check_ui_literals(path: &Path, source: &str, excluded: &mut Vec<PathBuf>) -> Vec<String> {
    static TEST_MOD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"#\s*\[\s*cfg\s*\(\s*test\s*,?\s*\)\s*\]\s*",
            r"(?:#\s*\[[^\]]*\]\s*)*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])"
        ))
        .unwrap()
    });
    let mut strings = Vec::new();
    let code = scan_rust(source, |literal| strings.push(literal));
    let mut tests = Vec::new();
    for m in TEST_MOD.captures_iter(&code) {
        let decl = m.get(0).unwrap();
        if &m[2] == "{" {
            let end = find_matching_delim(code.as_bytes(), decl.end() - 1, b'{', b'}').unwrap();
            tests.push(decl.start()..end);
        } else {
            let parent = path.parent().unwrap();
            if let Some(literal) = strings
                .iter()
                .find(|literal| decl.range().contains(&literal.stripped_offset))
            {
                excluded.push(parent.join(literal.text.trim_matches('"')));
            } else {
                let dir = match path.file_stem().unwrap().to_str().unwrap() {
                    "lib" | "main" | "mod" => parent.to_path_buf(),
                    stem => parent.join(stem),
                };
                let module = dir.join(&m[1]);
                excluded.push(module.with_extension("rs"));
                excluded.push(module);
            }
        }
    }
    let app = path.starts_with("crates/app/src");
    let core = path.starts_with("crates/core/src");
    let check_arrow = app && path != Path::new("crates/app/src/ui/theme.rs");
    let check_glyph = check_arrow && path != Path::new("crates/app/src/copy.rs");
    let is_test = |pos| tests.iter().any(|r| r.contains(&pos));
    let mut hits = Vec::new();
    static NOTICE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?:UiNotice::new|calibration_notice|\.with_detail|",
            r"\.(?:shortcut|save|paste)_error\s*=\s*(?:Some|[^;]*?\.map))\s*\("
        ))
        .unwrap()
    });
    static RAW: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\{(?:error|err|e)(?::[^}]*)?\}").unwrap());
    static ARG: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^\s*,\s*&?(?:error|err|e)\s*[,)]").unwrap()
    });
    let notices: Vec<_> = NOTICE
        .find_iter(&code)
        .filter_map(|m| {
            let end = find_matching_delim(code.as_bytes(), m.end() - 1, b'(', b')')?;
            Some(m.end()..end)
        })
        .collect();
    for RustLiteral {
        stripped_offset: pos,
        source_offset: start,
        text,
    } in strings
    {
        if is_test(pos) {
            continue;
        }
        let value = literal_value(text);
        let line = || source[..start].bytes().filter(|&b| b == b'\n').count() + 1;
        if app
            && notices.iter().any(|range| range.contains(&pos))
            && code[..pos].trim_end().ends_with("format!(")
            && (RAW.is_match(&value)
                || value.contains("{}") && ARG.is_match(&source[start + text.len()..]))
        {
            hits.push(format!(
                "{}: 알림에 오류 원문을 넣지 마세요. {text}",
                line()
            ));
        }
        if !text.starts_with('\'') && value.contains(['·', '‧', '・', '∙']) {
            hits.push(format!("{}: {text}", line()));
        }
        if (app || core)
            && !NAME_SOURCES.iter().any(|source| path == Path::new(source))
            && FEATURE_NAMES.contains(value.as_ref())
        {
            hits.push(format!(
                "{}: {text} → 기능 이름은 exile_core::names나 crate::copy::feature를 쓰세요",
                line()
            ));
        }
        if app || core {
            let replacement = match value.as_ref() {
                "알람 열기" if app => Some("crate::copy::feature::ALARM"),
                s if s.contains("다시 시작") => Some("재시작 (crate::copy::action::RESTART)"),
                _ => None,
            };
            if let Some(hint) = replacement {
                hits.push(format!("{}: {text} → {hint}", line()));
            }
            if !GAME_TERMS.contains(&value.as_ref())
                && let Some((old, new)) = RETIRED.iter().find(|(old, _)| value.contains(old))
                && !(path == Path::new("crates/app/src/ui/settings_window/finder/aliases.rs")
                    && value == *old)
            {
                hits.push(format!("{}: {text} → 옛 이름 '{old}' 대신 {new}", line()));
            }
        }
        if check_glyph && plain_input_hint(&value) {
            hits.push(format!(
                "{}: {text} → 키와 마우스 안내는 widgets::input_hint 사용",
                line()
            ));
        }
        if check_arrow && value.contains(['▲', '▼']) {
            hits.push(format!("{}: {text} → {ARROW_HINT}", line()));
        }
        if check_glyph {
            for c in value.chars() {
                let name = match c {
                    '✕' => "Close",
                    '▸' => "Forward",
                    '▾' => "Expand",
                    '◆' | '◇' => "Mark",
                    '✓' => "Check",
                    '⌕' => "Search",
                    '↗' if path == Path::new("crates/app/src/ui/widgets/rich_text.rs")
                        && value == "↗"
                        && code[pos + 2..].trim_start().starts_with("=>") =>
                    {
                        continue;
                    }
                    '↗' => {
                        hits.push(format!("{}: {text} → widgets::Icon::Browser 사용", line()));
                        continue;
                    }
                    '−' => "Minus",
                    '↵' => {
                        hits.push(format!("{}: {text} → widgets::input_hint 사용", line()));
                        continue;
                    }
                    '†' => "Skull",
                    // 가이드 파일의 방향 글자는 Icon으로 변환할 때만 허용한다.
                    '→' if path == Path::new("crates/app/src/ui/widgets/rich_text.rs")
                        && value == "→"
                        && code[pos + 2..].trim_start().starts_with("=>") =>
                    {
                        continue;
                    }
                    '→' => "Right",
                    '⋮' => "Grip",
                    '●' => "Dot",
                    '⬆' | '⬈' | '➡' | '⬊' | '⬇' | '⬋' | '⬅' | '⬉' => {
                        "Up 등 방향 아이콘"
                    }
                    '☑' | '☐' => {
                        hits.push(format!("{}: {text} → widgets::checkbox 사용", line()));
                        continue;
                    }
                    _ => continue,
                };
                hits.push(format!("{}: {text} → widgets::Icon::{name} 사용", line()));
            }
        }
    }
    if check_arrow && path != Path::new("crates/app/src/ui/widgets/controls.rs") {
        static ARROW: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"\b(?:DROPUP|DROPDOWN)\b").unwrap());
        for m in ARROW.find_iter(&code) {
            if !is_test(m.start()) {
                let line = code[..m.start()].bytes().filter(|&b| b == b'\n').count() + 1;
                hits.push(format!("{line}: {} → {ARROW_HINT}", m.as_str()));
            }
        }
    }
    if app {
        static BORDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"\bBORDER_WIDTH\s*\*\s*(?:\w+\s*\.\s*)*scale(?:_factor)?\b|\bscale(?:_factor\s*\(\s*\))?\s*\*\s*(?:\w+\s*::\s*)*BORDER_WIDTH\b",
            )
            .unwrap()
        });
        for m in BORDER.find_iter(&code) {
            if !is_test(m.start()) {
                let line = code[..m.start()].bytes().filter(|&b| b == b'\n').count() + 1;
                hits.push(format!(
                    "{line}: theme::px(theme::BORDER_WIDTH, scale) 사용"
                ));
            }
        }
    }
    hits
}

#[test]
fn ui_strings_have_no_middle_dots_and_follow_shared_ui_rules() {
    let root = repo_root();
    let mut files = Vec::new();
    for package in ["app", "core", "platform"] {
        collect_rs_files(&root.join("crates").join(package).join("src"), &mut files);
    }
    let mut excluded = Vec::new();
    let mut hits = Vec::new();
    for path in &files {
        if path
            .strip_prefix(&root)
            .unwrap()
            .iter()
            .any(|p| p == "tests")
        {
            continue;
        }
        for hit in check_ui_literals(
            path.strip_prefix(&root).unwrap(),
            &fs::read_to_string(path).unwrap(),
            &mut excluded,
        ) {
            hits.push((path.strip_prefix(&root).unwrap(), hit));
        }
    }
    let errors: Vec<_> = hits
        .into_iter()
        .filter(|(path, _)| !excluded.iter().any(|dir| path.starts_with(dir)))
        .map(|(path, hit)| format!("{}:{hit}", path.display()))
        .collect();
    assert!(
        errors.is_empty(),
        "공용 UI 규칙 위반. 가운뎃점 대신 쉼표, ' / ', ': ', ' | ' 또는 줄바꿈을 사용하세요.\n{}",
        errors.join("\n")
    );
}

#[test]
fn middle_dot_scanner_handles_test_modules_and_escapes() {
    let src = r##"/// "·"
        /* /* "∙" */ "‧" */
        #[cfg(test)] mod examples { fn f() { println!("}・"); } }
        #[cfg(test)] mod fixtures;
        const _: &str = "\\u{b7}";
        const _: &str = r"\u{b7}";
        println!("·", r#"‧"#, "・", "∙", "\u{00B7}");
    "##;
    let mut excluded = Vec::new();
    let hits = check_ui_literals(Path::new("mod.rs"), src, &mut excluded);
    assert_eq!(excluded, [Path::new("fixtures.rs"), Path::new("fixtures")]);
    assert_eq!(
        hits,
        [
            r#"7: "·""#,
            r##"7: r#"‧"#"##,
            r#"7: "・""#,
            r#"7: "∙""#,
            r#"7: "\u{00B7}""#
        ]
    );
}

fn ui_hits(path: &str, source: &str) -> Vec<String> {
    check_ui_literals(Path::new(path), source, &mut Vec::new())
}

#[test]
fn notice_scanner_distinguishes_errors_from_logs_and_public_text() {
    let source = r#"
        log::warn!("{error:#}");
        UiNotice::new("ok", format!("{label} 복사했습니다"), level);
        UiNotice::new("a", format!("실패: {error}"), level);
        calibration_notice(format!("실패: {e}"), level);
        UiNotice::new("b", format!("{error:?}"), level).with_detail(format!("{error:#}"));
        UiNotice::new("c", format!("실패: {}", error), level);
        view.shortcut_error = Some(format!("열기 실패: {error}"));
        store.save_error = result.err().map(|error| {
            log::warn!("저장 실패: {error}");
            format!("저장 실패: {error}")
        });
        view.paste_error = Some(format!("그림 저장 실패: {}", &e));
    "#;
    assert_eq!(ui_hits("crates/app/src/example.rs", source).len(), 8);
}

#[test]
fn obsolete_label_scanner() {
    let src = r##"// "맵 모드"
        #[cfg(test)] mod examples { const X: &str = "맵 기록"; }
        ("맵 기록 폴더 열기", "완료된 맵 기록이 없습니다");
        ("지금 다시 시작", "맵 기록", r#"맵 기록"#, "알람 열기", "\u{B9F5} 기록");
    "##;
    let hits = ui_hits("crates/app/src/menu.rs", src);
    assert_eq!(hits.len(), 5);
    assert!(
        hits.iter()
            .all(|h| h.starts_with("4:") && h.contains("crate::copy::"))
    );
    assert_eq!(ui_hits("crates/core/src/settings.rs", src).len(), 4);
    assert!(ui_hits("crates/core/src/settings.rs", "\"알람 열기\"").is_empty());
}

#[test]
fn retired_name_scanner() {
    let src = r#"// 룬 닌자
        #[cfg(test)] mod examples { const X: &str = "룬 닌자"; }
        ("룬 닌자 창", "Omni 키를 누르세요", "젬 레벨 내리기", "보물 창고", "Esc로 닫기");
    "#;
    for path in [
        "crates/app/src/menu.rs",
        "crates/core/src/menu.rs",
        "crates/core/src/names.rs",
    ] {
        let hits = ui_hits(path, src);
        assert_eq!(hits.len(), 3, "{path}: {hits:?}");
        assert!(
            hits.iter()
                .all(|h| h.starts_with("3:") && h.contains("옛 이름"))
        );
    }
    assert!(ui_hits("crates/core/src/names.rs", "\"맵 기록\"").is_empty());
}

#[test]
fn plain_input_hint_scanner() {
    for bad in [
        "화살표 이동 | Shift+화살표 크기",
        "Enter 저장",
        "3곳 고름 | ESC로 닫기",
        "우클릭 기본값",
    ] {
        let source = format!(r#"fn f() {{ hint("{bad}"); }}"#);
        assert_eq!(ui_hits("crates/app/src/ui/x.rs", &source).len(), 1, "{bad}");
    }
    for good in [
        "ESC 취소",
        "휠 간격 (ms)",
        "Enter",
        "완료 3 | 평균 2:10",
        "Shift나 Ctrl과 1~5로 묶음을 고릅니다.",
    ] {
        assert!(!plain_input_hint(good), "{good}");
    }
}

/// 설정 화면의 코드. 시험 파일은 뺀다.
fn settings_sources() -> Vec<(String, String)> {
    let ui = repo_root().join("crates/app/src/ui");
    let mut files = vec![ui.join("character_settings.rs")];
    for dir in ["settings_window", "settings_edit", "character_settings"] {
        collect_rs_files(&ui.join(dir), &mut files);
    }
    files
        .into_iter()
        .filter(|file| !file.ends_with("apply_lifetime_tests.rs"))
        .map(|file| (rel_path(&ui, &file), fs::read_to_string(&file).unwrap()))
        .collect()
}

/// 툴팁이 아니라 화면에 늘 보이게 적은 문장.
fn written_out_sentences(source: &str) -> Vec<String> {
    static CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"\b(?:settings_secondary|sentence|\w+_note|dim|child)\(\s*",
            r#"("[^"]*니다[^"]*"|[A-Z]+_[A-Z_]+\b)"#
        ))
        .unwrap()
    });
    let constant = |name: &str| {
        regex::Regex::new(&format!(r#"const {name}: &str\s*=\s*"([^"]*니다[^"]*)""#))
            .unwrap()
            .captures(source)
            .map(|found| found[1].to_owned())
    };
    CALL.captures_iter(source)
        .filter_map(|found| match found[1].strip_prefix('"') {
            Some(text) => Some(text.trim_end_matches('"').to_owned()),
            None => constant(&found[1]),
        })
        .collect()
}

#[test]
fn settings_rows_explain_themselves_in_tooltips() {
    assert_eq!(
        written_out_sentences(
            r#"const A_HELP: &str = "나옵니다."; a.child(sentence("고릅니다.")).child(dim(A_HELP)).child("목록")"#
        ),
        ["고릅니다.", "나옵니다."]
    );
    assert!(
        written_out_sentences(r#"setting_label("테마", Some("화면이 바뀝니다."), theme, scale)"#)
            .is_empty()
    );
    assert_eq!(
        written_out_sentences(r#"widgets::settings_secondary("화면이 바뀝니다.", theme, scale)"#),
        ["화면이 바뀝니다."]
    );
    let mut written: Vec<_> = settings_sources()
        .iter()
        .flat_map(|(file, source)| {
            written_out_sentences(source)
                .into_iter()
                .map(move |text| format!("{file}: {text}"))
        })
        .collect();
    written.sort();
    // 현재 상태와 조작 전에 알아야 하는 가독성 경고만 드러낸다. 설정 설명은 툴팁에 적는다.
    assert_eq!(
        written,
        [
            "settings_edit/search/render.rs: 바꾸면 바로 저장됩니다.",
            "settings_edit/search/render.rs: 저장하면 주석, 서식이 정리됩니다.",
            "settings_edit/search/render.rs: 줄바꿈이나 탭 같은 제어 문자가 있어 search_strings.toml에서 직접 편집해야 합니다.",
            "settings_edit/stash_tabs.rs: 게임에 연결하면 탭 설정과 프로필을 고칠 수 있습니다.",
            "settings_window/character_modal.rs: 읽기 전용 슬롯입니다.",
            "settings_window/character_modal.rs: 읽기 전용 슬롯입니다.",
            "settings_window/feature_sections.rs: .png, .jpg, .jpeg 파일을 폴더에 넣거나 캡처한 그림을 붙여넣으면 치트시트 탭에 표시됩니다.",
            "settings_window/sections.rs: 60% 아래에서는 밝은 화면에서 글자가 흐릴 수 있습니다.",
        ]
    );
}

fn presses_and_tab_stops(code: &str) -> [usize; 2] {
    [
        &[".pressable(", ".pressable_fill(", "::bind_press("][..],
        &[
            "::tab_stop(",
            "::framed_tab_stop(",
            "::switch_stop(",
            ".option_switch(",
        ][..],
    ]
    .map(|calls| calls.iter().map(|call| code.matches(call).count()).sum())
}

#[test]
fn settings_buttons_that_skip_tab_are_allowlisted() {
    assert_eq!(
        presses_and_tab_stops(
            "a.pressable(id); widgets::switch_stop(Self::bind_press(b)); b.tab_pressable(id); Self::bind_button(c)"
        ),
        [2, 1]
    );
    let mut found: Vec<_> = settings_sources()
        .into_iter()
        .map(|(file, source)| {
            let code = strip_comments_strings_and_tests(&source);
            (file, presses_and_tab_stops(&code))
        })
        .filter(|&(_, counts)| counts != [0, 0])
        .collect();
    found.sort();
    let found: Vec<_> = found
        .iter()
        .map(|(file, counts)| (file.as_str(), *counts))
        .collect();
    assert_eq!(
        found,
        [
            ("character_settings.rs", [5, 6]),
            ("character_settings/gems.rs", [1, 0]),
            ("settings_edit/apply.rs", [4, 0]),
            ("settings_edit/datapack_row.rs", [1, 1]),
            ("settings_edit/map_info_rows.rs", [1, 0]),
            ("settings_edit/omni_guide.rs", [2, 0]),
            ("settings_edit/preset_bar.rs", [2, 0]),
            ("settings_edit/prices.rs", [1, 0]),
            ("settings_edit/rows.rs", [4, 1]),
            ("settings_edit/search/render.rs", [2, 0]),
            ("settings_edit/stash_tabs.rs", [2, 3]),
            ("settings_window/character_modal.rs", [3, 0]),
            ("settings_window/color_palette.rs", [1, 1]),
            ("settings_window/context_menu.rs", [1, 0]),
            ("settings_window/finder.rs", [4, 0]),
            ("settings_window/font_list.rs", [2, 0]),
            ("settings_window/frame.rs", [3, 1]),
            ("settings_window/home.rs", [1, 1]),
            ("settings_window/live_number.rs", [1, 0]),
            ("settings_window/messages.rs", [3, 0]),
            ("settings_window/mod.rs", [2, 1]),
            ("settings_window/note_editor.rs", [2, 0]),
            ("settings_window/sections.rs", [5, 1]),
            ("settings_window/window_overrides.rs", [1, 0]),
        ],
        "설정 단추는 tab_pressable이나 bind_button으로 만드세요. 탭, 제목줄, 메뉴처럼 Tab으로 닿지 않아야 하는 것만 수를 고치세요"
    );
}

fn restore_buttons_outside_the_list_foot(code: &str) -> usize {
    const FOOT: &str = "below_list(";
    let mut outside = String::new();
    let mut rest = code;
    while let Some(at) = rest.find(FOOT) {
        outside.push_str(&rest[..at]);
        let open = at + FOOT.len() - 1;
        let close = find_matching_delim(rest.as_bytes(), open, b'(', b')').unwrap();
        rest = &rest[close + 1..];
    }
    outside.push_str(rest);
    outside.matches("hold_button(").count() + outside.matches("RESTORE_DEFAULTS").count()
}

#[test]
fn settings_restore_buttons_sit_below_the_list() {
    assert_eq!(
        restore_buttons_outside_the_list_foot(
            "below_list(self.page_hold_button(A, action::RESTORE_DEFAULTS)); row(action::RESTORE_DEFAULTS)"
        ),
        1
    );
    let found: Vec<_> = settings_sources()
        .into_iter()
        .filter(|(file, _)| file != "settings_window/page_hold.rs")
        .map(|(file, source)| {
            let code = strip_comments_strings_and_tests(&source);
            (file, restore_buttons_outside_the_list_foot(&code))
        })
        .filter(|&(_, count)| count > 0)
        .collect();
    assert_eq!(
        found,
        [("settings_edit/search/render.rs".to_owned(), 1)],
        "기본값으로 복원은 page_hold::below_list에 넣으세요. 정규식 화면의 바닥줄에 있는 단추만 예외입니다"
    );
}

#[test]
fn browser_icons_come_from_external_link() {
    let ui = repo_root().join("crates/app/src/ui");
    let mut files = Vec::new();
    collect_rs_files(&ui, &mut files);
    let mut found: Vec<_> = files
        .into_iter()
        .map(|file| {
            let code = strip_comments_strings_and_tests(&fs::read_to_string(&file).unwrap());
            (rel_path(&ui, &file), code.matches("Icon::Browser").count())
        })
        .filter(|&(_, count)| count > 0)
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            ("item_menu.rs".to_owned(), 1),
            ("lab.rs".to_owned(), 1),
            ("widgets/controls.rs".to_owned(), 1),
        ],
        "브라우저를 여는 단추는 widgets::external_link로 아이콘을 넣으세요. 아이템 링크의 줄과 글자 없는 미궁 단추만 예외입니다"
    );
}

static ERROR_OUTLINE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"\.border_color\(\s*(?:\w+\s*\.\s*)+danger\w*\b|\.\s*danger_border\b")
        .unwrap()
});

#[test]
fn settings_error_outlines_come_from_the_shared_frame() {
    for (file, source) in settings_sources() {
        let code = strip_comments_strings_and_tests(&source);
        assert!(
            !ERROR_OUTLINE.is_match(&code),
            "{file}: 오류 테두리는 widgets::invalid_frame으로 그리세요"
        );
    }
}

#[test]
fn current_name_scanner() {
    for name in ["지역 배치도", "성유 조합", "채팅 묶음 3", "젬 계획"] {
        let src = format!("(\"{name}\", \"{name}를 여세요\");");
        for path in ["crates/app/src/ui/menu.rs", "crates/core/src/menu.rs"] {
            assert_eq!(ui_hits(path, &src).len(), 1, "{path} {name}");
        }
        for path in NAME_SOURCES {
            assert!(ui_hits(path, &src).is_empty(), "{path} {name}");
        }
    }
    assert_eq!(ui_hits("crates/core/src/map_info.rs", "\"메모\"").len(), 1);
}

#[test]
fn glyph_scanner() {
    let src = r#"/* '▼' */ #[cfg(test)] mod examples { const X: char = '✓'; }
        ("✕", '▼', "▲", "▸", "▾", "◆", "◇", "✓", "⌕", "↗", '−', "⋮", "☑", "☐", '\u{2713}', "↵", "†", " → ");
        (r"\u{2713}", "\\u{2713}", '가');
    "#;
    let hits = ui_hits("crates/app/src/ui/menu.rs", src);
    assert_eq!(hits.len(), 18);
    assert!(hits.iter().all(|h| h.starts_with("2:")
        && (h.contains("widgets::Icon::")
            || h.contains("widgets::checkbox")
            || h.contains("widgets::input_hint")
            || h.contains("widgets::select_box"))));
    assert!(ui_hits("crates/app/src/ui/theme.rs", src).is_empty());
    assert_eq!(ui_hits("crates/app/src/copy.rs", src).len(), 2);
    let rich = "crates/app/src/ui/widgets/rich_text.rs";
    assert!(ui_hits(rich, r#""↗"=>Icon::UpRight,"→"=>Icon::Right,"#).is_empty());
    assert_eq!(ui_hits(rich, r#""↗"=>"⬈","#).len(), 1);
    assert_eq!(ui_hits(rich, r#""↗✓→""#).len(), 3);
    assert_eq!(ui_hits(rich, r#""●""#).len(), 1);
}

#[test]
fn arrow_scroll_button_scanner() {
    let src = r#"// glyph::DROPUP
        #[cfg(test)] mod examples { const X: &str = glyph::DROPUP; }
        ("DROPUP", MY_DROPUP);
        button(glyph::DROPUP);
        button(theme::glyph::DROPDOWN);
        use theme::glyph::{CLOSE, DROPUP};
    "#;
    let hits = ui_hits("crates/app/src/ui/overlay.rs", src);
    assert_eq!(hits.len(), 3, "{hits:?}");
    for (hit, line) in hits.iter().zip(["4:", "5:", "6:"]) {
        assert!(hit.starts_with(line) && hit.contains("widgets::select_box"));
    }
    for path in [
        "crates/app/src/ui/theme.rs",
        "crates/app/src/ui/widgets/controls.rs",
    ] {
        assert!(ui_hits(path, src).is_empty());
    }
}

#[test]
fn border_scale_scanner() {
    let src = r#"// BORDER_WIDTH * scale
        #[cfg(test)] mod examples { fn f() { BORDER_WIDTH * scale; } }
        ("BORDER_WIDTH * scale", theme::px(theme::BORDER_WIDTH, scale));
        (MY_BORDER_WIDTH * scale, BORDER_WIDTH * scales, 2. * BORDER_WIDTH);
        theme::BORDER_WIDTH *
            scale;
        scale*theme :: BORDER_WIDTH;
        scale * BORDER_WIDTH;
        BORDER_WIDTH * window.scale_factor();
        window.scale_factor() * theme::BORDER_WIDTH;
    "#;
    assert_eq!(
        ui_hits("crates/app/src/ui/menu.rs", src),
        [5, 7, 8, 9, 10].map(|line| format!("{line}: theme::px(theme::BORDER_WIDTH, scale) 사용"))
    );
}

/// 상태 점과 직각을 제외한 모서리는 테마가 정한다. 공백을 제거한 소스를 받는다.
fn loose_corners(code: &str) -> Vec<&str> {
    static CALL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\.rounded(?:_\w+)?\(").unwrap());
    CALL.find_iter(code)
        .filter(|call| match call.as_str() {
            ".rounded_full(" | ".rounded_none(" => false,
            ".rounded(" | ".rounded_t(" | ".rounded_b(" | ".rounded_l(" | ".rounded_r("
            | ".rounded_tl(" | ".rounded_tr(" | ".rounded_bl(" | ".rounded_br(" => {
                let arg = &code[call.end()..];
                !arg.starts_with("theme.radius(") && !arg.starts_with("self.theme.radius(")
            }
            _ => true,
        })
        .map(|call| call.as_str())
        .collect()
}

/// 굵기를 이름에 적은 테두리와, 글자 크기를 따르거나 1픽셀을 직접 적은 테두리.
fn loose_borders(code: &str) -> Vec<&str> {
    static CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"\.border(?:_[xytblr])?(?:_[1-9]\w*\(|\(\s*(?:(?:theme|self)\.px\(|(?:gpui::)?px\(\s*[\d.]+\s*\)|(?:theme::)?px\(\s*(?:1(?:\.0*)?|theme::BORDER_WIDTH|BORDER_WIDTH)\s*,))",
        )
        .unwrap()
    });
    CALL.find_iter(code)
        .map(|call| call.as_str().trim())
        .collect()
}

#[test]
fn corner_and_border_scanners_see_every_direction() {
    for bad in [
        ".rounded(px(4.))",
        ".rounded(radius(scale))",
        ".rounded(theme::radius(scale))",
        ".rounded(metrics.radius)",
        ".rounded_bl(theme::radius(scale))",
        ".rounded_md()",
        ".rounded_tl_md()",
        ".rounded_b(px(3.))",
        ".rounded_t_none()",
    ] {
        assert_eq!(loose_corners(bad).len(), 1, "{bad}");
    }
    for good in [
        ".rounded_full().rounded_none()",
        ".rounded(theme.radius(Radius::Key,scale))",
        ".rounded_t(theme.radius(Radius::Window,scale))",
        ".rounded_bl(theme.radius(Radius::Card,scale))",
        ".rounded(self.theme.radius(theme::Radius::Control,self.scale))",
    ] {
        assert!(loose_corners(good).is_empty(), "{good}");
    }
    for bad in [
        ".border_1()",
        ".border_x_1()",
        ".border_y_2()",
        ".border_x(theme.px(1., scale))",
        ".border_y(px(1., scale))",
        ".border_x(gpui::px(1.))",
        ".border(self.px(2.))",
        ".border_t(theme::px(theme::BORDER_WIDTH, scale))",
    ] {
        assert_eq!(loose_borders(bad).len(), 1, "{bad}");
    }
    for good in [
        ".border_x(theme::border_width(scale))",
        ".border_l(theme::px(2., scale))",
        ".border_color(theme.colors.line)",
        ".border_dashed()",
        ".border_0()",
    ] {
        assert!(loose_borders(good).is_empty(), "{good}");
    }
}

#[test]
fn ui_corners_and_borders_follow_r3_and_physical_border_width() {
    let root = repo_root();
    let ui = root.join("crates/app/src/ui");
    let mut files = Vec::new();
    collect_rs_files(&ui, &mut files);

    let mut bad_rounded = Vec::new();
    let mut rounded_full = Vec::new();
    let mut bad_borders = Vec::new();

    for file in files {
        let rel = rel_path(&ui, &file);
        let code = strip_comments_strings_and_tests(&fs::read_to_string(&file).unwrap());
        let compact: String = code.split_whitespace().collect();

        for name in loose_corners(&compact) {
            bad_rounded.push(format!("{rel}: {name}"));
        }
        for _ in compact.matches(".rounded_full()") {
            rounded_full.push(rel.clone());
        }
        for call in loose_borders(&code) {
            bad_borders.push(format!("{rel}: {call}"));
        }
    }

    assert!(
        bad_rounded.is_empty(),
        "R3 위반: 모서리 반지름은 theme.radius(단계, scale)만 씁니다:\n{}",
        bad_rounded.join("\n")
    );
    rounded_full.sort();
    assert_eq!(
        rounded_full,
        [
            "gem_links.rs",
            "guide_panel.rs",
            "settings_edit/datapack_row.rs",
            "settings_edit/map_info_rows.rs",
            "widgets/settings.rs",
            "widgets/settings.rs",
        ],
        "R3 위반: rounded_full()은 상태 점과 6px 이하 막대만 허용합니다"
    );
    assert!(
        bad_borders.is_empty(),
        "1px 테두리는 theme::border_width(scale)를, 2px 이상은 물리 theme::px를 씁니다:\n{}",
        bad_borders.join("\n")
    );
}

/// 본문에 끼운 띠는 뜨는 순간 아래 줄을 민다(R7). 창을 연 뒤에 뜨는 말은 `footer_line`에 둔다.
#[test]
fn overlay_messages_go_to_the_footer_line() {
    let ui = repo_root().join("crates/app/src/ui");
    let mut files = Vec::new();
    collect_rs_files(&ui, &mut files);
    let mut used: Vec<_> = files
        .iter()
        .filter(|file| {
            strip_comments_strings_and_tests(&fs::read_to_string(file).unwrap())
                .contains("widgets::warning_banner(")
        })
        .map(|file| rel_path(&ui, file))
        .collect();
    used.sort();
    // 차례로: 아래쪽을 붙여 위로 늘어나는 창, 창을 열 때 정해지는 경고, 못 쓰는 단추의 자리.
    assert_eq!(used, ["guide_panel.rs", "map_info.rs", "notepad.rs"]);
}

fn base_text_colors(code: &str) -> impl Iterator<Item = regex::Match<'_>> {
    static BASE_TEXT_COLOR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"\.text_color\(\s*(?:if [^{}]*\{\s*(?:[^{}]*\}\s*else\s*\{\s*)?)?(?:\w+\s*\.\s*)+(danger|warning|info|accent|positive)\b",
        )
        .unwrap()
    });
    BASE_TEXT_COLOR.find_iter(code).filter(|m| {
        let call: String = m.as_str().split_whitespace().collect();
        !(code[..m.start()].trim_end().ends_with("icon")
            && call == ".text_color(theme.colors.accent")
    })
}

#[test]
fn palette_scanners_distinguish_fields_from_helpers_and_text_colors() {
    assert!(SETTINGS_HOVER.is_match(".bg(theme.colors.settings_control_hover)"));
    assert!(!SETTINGS_HOVER.is_match("widgets::settings_control_hover(row, selected, theme)"));
    for bad in [
        ".border_color(theme.colors.danger)",
        ".border_color(\n colors.danger_text)",
        "let outline = colors.danger_border;",
    ] {
        assert!(ERROR_OUTLINE.is_match(bad), "{bad}");
    }
    assert!(!ERROR_OUTLINE.is_match(".border_color(theme.colors.line)"));
    for bad in [
        ".text_color(theme.colors.warning)",
        ".text_color(colors.info)",
        ".text_color(if active { colors.positive } else { colors.text })",
        ".text_color(if ok { theme.colors.text } else { theme.colors.danger })",
        ".text_color(theme.colors.accent)",
        ".text_color(if active { theme.colors.accent } else { theme.colors.text }).child(label)",
    ] {
        assert_eq!(base_text_colors(bad).count(), 1, "{bad}");
    }
    for good in [
        ".text_color(theme.colors.warning_text)",
        "icon.text_color(theme.colors.accent)",
    ] {
        assert_eq!(base_text_colors(good).count(), 0, "{good}");
    }
}

fn left_accent(code: &str) -> bool {
    static LEFT_ACCENT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"\bselection_rail\b",
            r"|\.border_l(?:_\d+)?\([^;{}]*\.border_color\((?:\w+\.)*(?:accent|settings_selected|warning|danger|rail)(?:_\w+)?\b",
            r"|\.left_0\(\)[^;{}]*\.w\((?:theme::|theme\.)?px\((?:[1-4]\.?|(?:\w+::)*\w+_W),",
            r"[^;{}]*?\.bg\((?:\w+\.)*(?:accent|rail)\b",
        )).unwrap()
    });
    LEFT_ACCENT.is_match(&code.split_whitespace().collect::<String>())
}

#[test]
fn left_accent_scanner_allows_columns_and_indentation() {
    for bad in [
        "widgets::selection_rail(theme, scale)",
        ".border_l(theme::border_width(scale))\n .border_color(theme.colors.accent)",
        ".border_l(px(2., scale)).border_color(look.rail)",
        ".left_0().top_0().bottom_0().w(theme::px(3., scale)).bg(colors.accent)",
        ".left_0().top_0().bottom_0().w(theme::px(3., scale)).bg(rail)",
        ".left_0().top_0().bottom_0().w(theme::px(theme::TOAST_BAR_W, scale)).bg(look.rail)",
    ] {
        assert!(left_accent(bad), "{bad}");
    }
    for good in [
        ".when(right_col, |cell| cell.border_l(border)).border_color(theme.colors.line)",
        "cell.border_l(theme::border_width(scale)).border_color(theme.colors.line)",
        ".pl(theme.px(16., scale)).border_l(border_width(scale)).border_color(theme.colors.line_strong)",
        ".border_l(line).border_r(line).border_color(gpui::transparent_black())",
        ".left_0().w(relative(fill)).bg(theme.colors.accent)",
        ".border_b(px(2., scale)).border_color(theme.colors.accent)",
    ] {
        assert!(!left_accent(good), "{good}");
    }
}

#[test]
fn ui_text_colors_and_palette_follow_design_tokens() {
    let root = repo_root();
    let ui = root.join("crates/app/src/ui");
    let mut files = Vec::new();
    collect_rs_files(&ui, &mut files);

    static SCALED_RAIL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\.w\(\s*theme\.px\(\s*3\.").unwrap());
    // 다른 색 이름을 그대로 옮긴 상수.
    static ALIAS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\bconst\s+(\w+)\s*:\s*Rgba\s*=\s*\w+\s*;").unwrap()
    });

    let mut violations = Vec::new();
    for file in files {
        let rel = rel_path(&ui, &file);
        let code = strip_comments_strings_and_tests(&fs::read_to_string(&file).unwrap());
        for m in base_text_colors(&code) {
            let line = code[..m.start()].bytes().filter(|&b| b == b'\n').count() + 1;
            violations.push(format!(
                "{rel}:{line}: 글자에는 *_text 색을 씁니다: {}",
                m.as_str()
            ));
        }
        if code.contains("gpui::white()") {
            violations.push(format!("{rel}: gpui::white() 대신 팔레트 색을 씁니다"));
        }
        if left_accent(&code) {
            violations.push(format!(
                "{rel}: 선택한 항목은 왼쪽 막대 대신 면과 글자 굵기로 구분합니다"
            ));
        }
        if SCALED_RAIL.is_match(&code) {
            violations.push(format!(
                "{rel}: 3px 레일은 물리 theme::px(3., scale)를 씁니다"
            ));
        }
        if rel == "theme.rs" {
            for cap in ALIAS.captures_iter(&code) {
                violations.push(format!(
                    "theme.rs: 색 하나에는 이름도 하나입니다: {}",
                    &cap[1]
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "W1-05/W1-06 색·팔레트 규칙 위반:\n{}",
        violations.join("\n")
    );
}
