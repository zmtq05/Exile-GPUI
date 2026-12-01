use std::fs;
use std::path::{Path, PathBuf};

use datapack_build::check::read_checked;
use exile_core::datapack::DataPack;

struct TempPack(PathBuf);

impl Drop for TempPack {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn pack_check_rejects_nine_guide_lines() {
    let root = std::env::temp_dir().join(format!("exile-guide-limit-{}", std::process::id()));
    fs::create_dir_all(root.join("guide")).unwrap();
    let temp = TempPack(root);
    let pack = DataPack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini"),
        exile_core::game::Game::Poe1,
    )
    .unwrap();
    fs::write(
        temp.0.join("guide/act-1.toml"),
        r#"
[meta]
format_version = 3
act = 1
datapack_min = "3.29"

[[section]]
id = "start"

[[section.page]]
area = "1_1_1"

[[section.page.step]]
id = "long-page"
text = "첫 단계"
sub = ["a", "b", "c", "d", "e", "f", "g", "h"]
"#,
    )
    .unwrap();

    assert!(read_checked(&temp.0, &pack).is_err());
}
