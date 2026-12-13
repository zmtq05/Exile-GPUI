//! exile-app의 `disallowed_methods_exemptions_are_strictly_allowlisted`와 같은 검사를
//! datapack-build에만 적용한다. 데이터 팩 쪽만 바뀐 PR은 CI에서 앱 테스트를 건너뛰므로
//! 여기서도 확인한다. datapack-build에는 허용된 예외가 없다.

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
