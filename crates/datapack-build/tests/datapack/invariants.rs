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

#[test]
fn datapack_build_has_no_disallowed_methods_exemptions() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src, &mut files);
    let mut found: Vec<String> = files
        .into_iter()
        .filter(|file| {
            let raw = fs::read_to_string(file).unwrap();
            let prod = raw
                .find("#[cfg(test)]")
                .map_or(raw.as_str(), |idx| &raw[..idx]);
            prod.contains("clippy::disallowed_methods")
        })
        .map(|file| file.display().to_string())
        .collect();
    found.sort();
    assert!(
        found.is_empty(),
        "datapack-build may not exempt clippy::disallowed_methods: {found:?}"
    );
}
