use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn has_disallowed_methods_exemption(raw: &str) -> bool {
    let tokens = rust_tokens(raw);
    let mut rest = tokens.as_slice();
    while !rest.is_empty() {
        if rest.starts_with(&["#", "["]) {
            let mut attrs = Vec::new();
            let mut test_only = false;
            while rest.starts_with(&["#", "["]) {
                let end = skip_group(&rest[1..]) + 1;
                let body = &rest[2..end - 1];
                test_only |= is_cfg_test(body);
                attrs.push(body);
                rest = &rest[end..];
            }
            if test_only {
                rest = skip_test_item(rest);
            } else if attrs.into_iter().any(attribute_exempts_disallowed_methods) {
                return true;
            }
        } else if rest.starts_with(&["#", "!", "["]) {
            let end = skip_group(&rest[2..]) + 2;
            let body = &rest[3..end - 1];
            if attribute_exempts_disallowed_methods(body) {
                return true;
            }
            rest = &rest[end..];
        } else {
            rest = &rest[1..];
        }
    }
    false
}

fn is_cfg_test(body: &[&str]) -> bool {
    matches!(
        body,
        ["cfg", "(", "test", ")"] | ["cfg", "(", "test", ",", ")"]
    )
}

fn attribute_exempts_disallowed_methods(body: &[&str]) -> bool {
    if let ["allow" | "expect", "(", inner @ .., ")"] = body {
        return inner
            .windows(3)
            .any(|path| path == ["clippy", "::", "disallowed_methods"]);
    }
    if let ["cfg_attr", "(", inner @ .., ")"] = body {
        let mut items = split_top_level_commas(inner);
        let Some(condition) = items.next() else {
            return false;
        };
        if matches!(condition, ["test"]) {
            return false;
        }
        return items.any(attribute_exempts_disallowed_methods);
    }
    false
}

fn split_top_level_commas<'a, 'src>(
    tokens: &'a [&'src str],
) -> impl Iterator<Item = &'a [&'src str]> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            "(" | "[" | "{" => i += skip_group(&tokens[i..]),
            "," => {
                if start < i {
                    parts.push(&tokens[start..i]);
                }
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < tokens.len() {
        parts.push(&tokens[start..]);
    }
    parts.into_iter()
}

fn skip_test_item<'a, 'src>(mut tokens: &'a [&'src str]) -> &'a [&'src str] {
    let is_item = item_starts_with_declaration_keyword(tokens);
    while let Some(&token) = tokens.first() {
        match token {
            ";" => return &tokens[1..],
            "," if !is_item => return &tokens[1..],
            "}" if !is_item => return tokens,
            "{" => return &tokens[skip_group(tokens)..],
            "(" | "[" => tokens = &tokens[skip_group(tokens)..],
            _ => tokens = &tokens[1..],
        }
    }
    tokens
}

fn item_starts_with_declaration_keyword(mut tokens: &[&str]) -> bool {
    loop {
        match tokens {
            ["pub", "(", ..] => tokens = &tokens[1 + skip_group(&tokens[1..])..],
            ["pub" | "default" | "unsafe" | "async" | "const", rest @ ..] => {
                if matches!(tokens[0], "const")
                    && !matches!(rest.first().copied(), Some("fn" | "unsafe" | "extern"))
                {
                    return true;
                }
                tokens = rest;
            }
            ["extern", "<literal>", rest @ ..] => tokens = rest,
            ["extern", rest @ ..] => {
                if matches!(rest.first().copied(), Some("crate" | "{")) {
                    return true;
                }
                tokens = rest;
            }
            _ => break,
        }
    }
    matches!(
        tokens.first().copied(),
        Some(
            "fn" | "struct"
                | "enum"
                | "union"
                | "trait"
                | "impl"
                | "type"
                | "static"
                | "mod"
                | "use"
                | "macro_rules"
        )
    )
}

fn skip_group(tokens: &[&str]) -> usize {
    let open = tokens[0];
    let close = match open {
        "(" => ")",
        "[" => "]",
        "{" => "}",
        _ => unreachable!(),
    };
    let mut depth = 1;
    for (index, &token) in tokens.iter().enumerate().skip(1) {
        if token == open {
            depth += 1;
        } else if token == close {
            depth -= 1;
            if depth == 0 {
                return index + 1;
            }
        }
    }
    panic!("unclosed Rust delimiter {open}");
}

fn rust_tokens(mut source: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    loop {
        source = source.trim_start();
        if source.is_empty() {
            return tokens;
        }
        if source.starts_with("//") {
            source = &source[source.find('\n').unwrap_or(source.len())..];
            continue;
        }
        if let Some(rest) = source.strip_prefix("/*") {
            source = skip_block_comment(rest);
            continue;
        }
        if let Some(rest) = after_literal(source) {
            tokens.push("<literal>");
            source = rest;
            continue;
        }
        let len = if source.starts_with("::") {
            2
        } else {
            let word = source
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(source.len());
            if word == 0 {
                source.chars().next().unwrap().len_utf8()
            } else {
                word
            }
        };
        tokens.push(&source[..len]);
        source = &source[len..];
    }
}

fn skip_block_comment(mut source: &str) -> &str {
    let mut depth = 1;
    while let Some(index) = source.find(['/', '*']) {
        source = &source[index..];
        if let Some(rest) = source.strip_prefix("/*") {
            depth += 1;
            source = rest;
        } else if let Some(rest) = source.strip_prefix("*/") {
            depth -= 1;
            if depth == 0 {
                return rest;
            }
            source = rest;
        } else {
            source = &source[1..];
        }
    }
    ""
}

fn after_literal(source: &str) -> Option<&str> {
    let source = source
        .strip_prefix(['b', 'c'])
        .filter(|rest| rest.starts_with(['"', '\'', 'r']))
        .unwrap_or(source);
    if let Some(raw) = source.strip_prefix('r') {
        let body = raw.trim_start_matches('#');
        let hashes = &raw[..raw.len() - body.len()];
        let body = body.strip_prefix('"')?;
        return Some(
            body.match_indices('"')
                .find_map(|(i, _)| body[i + 1..].strip_prefix(hashes))
                .unwrap_or(""),
        );
    }
    if let Some(body) = source.strip_prefix('"') {
        let mut escaped = false;
        for (i, ch) in body.char_indices() {
            if ch == '"' && !escaped {
                return Some(&body[i + 1..]);
            }
            escaped = ch == '\\' && !escaped;
        }
        return Some("");
    }
    let body = source.strip_prefix('\'')?;
    let rest = if let Some(escape) = body.strip_prefix('\\') {
        if let Some(unicode) = escape.strip_prefix("u{") {
            unicode.split_once('}')?.1
        } else if escape.starts_with('x') {
            escape.get(3..)?
        } else {
            &escape[escape.chars().next()?.len_utf8()..]
        }
    } else {
        &body[body.chars().next()?.len_utf8()..]
    };
    rest.strip_prefix('\'')
}

#[test]
fn detects_product_exemption_after_test_items() {
    let test_items = r"
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod empty {}
#[cfg(test)]
mod tests {
    mod nested {
        #[allow(clippy::disallowed_methods)]
        fn test_only() {}
    }
}
";
    assert!(!has_disallowed_methods_exemption(test_items));
    let product = "#[allow(clippy::disallowed_methods)]\nfn product() {}";
    assert!(has_disallowed_methods_exemption(&format!(
        "#[cfg(test)]\nmod fixtures;\n{product}"
    )));
    assert!(has_disallowed_methods_exemption(&format!(
        "{test_items}{product}"
    )));
}

#[test]
fn detects_product_exemption_after_commented_test_declaration() {
    assert!(has_disallowed_methods_exemption(
        "#[cfg(test)]\nmod tests; // test helpers\n#[allow(clippy::disallowed_methods)]\nfn product() {}"
    ));
}

#[test]
fn ignores_exemption_in_string_literal() {
    assert!(!has_disallowed_methods_exemption(
        r#"const EXAMPLE: &str = "clippy::disallowed_methods";"#
    ));
}

#[test]
fn ignores_exemption_in_attribute_before_cfg_test() {
    assert!(!has_disallowed_methods_exemption(
        "#[allow(clippy::disallowed_methods)]\n#[cfg(test)]\nfn test_only() {}"
    ));
}

#[test]
fn allows_lint_strengthening_and_catches_expect_inner_and_cfg_attr_exemptions() {
    assert!(!has_disallowed_methods_exemption(
        "#[deny(clippy::disallowed_methods)]\nfn product() {}"
    ));
    assert!(!has_disallowed_methods_exemption(
        "#[forbid(clippy::disallowed_methods)]\nfn product() {}"
    ));
    assert!(!has_disallowed_methods_exemption(
        "#![warn(clippy::disallowed_methods)]\nfn product() {}"
    ));
    assert!(!has_disallowed_methods_exemption(
        "#[cfg_attr(test, allow(clippy::disallowed_methods))]\nfn product() {}"
    ));
    assert!(has_disallowed_methods_exemption(
        "#[expect(clippy::disallowed_methods)]\nfn product() {}"
    ));
    assert!(has_disallowed_methods_exemption(
        "#![allow(clippy::disallowed_methods)]\nfn product() {}"
    ));
    assert!(has_disallowed_methods_exemption(
        "#[cfg_attr(windows, allow(clippy::disallowed_methods))]\nfn product() {}"
    ));
}

#[test]
fn detects_product_exemption_after_cfg_test_struct_field_and_keeps_generic_fn_commas() {
    assert!(has_disallowed_methods_exemption(
        r#"
struct Example {
    #[cfg(test)]
    fixture: bool,
    #[allow(clippy::disallowed_methods)]
    production: bool,
}
"#
    ));
    assert!(!has_disallowed_methods_exemption(
        r#"
#[cfg(test)]
fn helper<T, U>()
where
    T: Copy,
    U: Copy,
{
    #[allow(clippy::disallowed_methods)]
    let _ = 1;
}
"#
    ));
}

#[test]
fn handles_multiline_items_and_ignores_comments_and_literals() {
    let test_source = r###"
// clippy::disallowed_methods
/* outer /* clippy::disallowed_methods */ still a comment */
const EXAMPLE: &str = r#"#[cfg(test)] } " clippy::disallowed_methods"#;
#[cfg(
    test, // test helpers
)]
#[allow(clippy::disallowed_methods)]
fn test_only<'a>(
    _name: &'a str,
) {
    let _chars = ['}', '\'', '\u{7b}', '한'];
    let _string = "\"}";
    let _raw = br#""}"#;
    /* } ; */
    if true {
  }
}
"###;
    assert!(!has_disallowed_methods_exemption(test_source));
    assert!(has_disallowed_methods_exemption(&format!(
        "{test_source}\n#[allow(\nclippy /* lint namespace */ ::\ndisallowed_methods\n)]\nfn product() {{}}"
    )));
}

#[test]
fn datapack_build_has_no_disallowed_methods_exemptions() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src, &mut files);
    let mut found: Vec<String> = files
        .into_iter()
        .filter(|file| {
            let raw = fs::read_to_string(file).unwrap();
            has_disallowed_methods_exemption(&raw)
        })
        .map(|file| file.display().to_string())
        .collect();
    found.sort();
    assert!(
        found.is_empty(),
        "datapack-build may not exempt clippy::disallowed_methods: {found:?}"
    );
}
