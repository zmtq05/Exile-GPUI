//! Deterministic properties. Run with PROP_CASES=200000 for a longer sweep.

mod prop_tests {
    use exile_core::datapack::DataPack;
    use exile_core::game::Game;
    use std::path::Path;
    use std::sync::LazyLock;

    mod datapack;
    mod harness;
    mod images;
    mod input;
    mod items;
    mod log;
    mod numbers;
    mod ocr;
    mod pob;
    mod queries;
    mod records;
    mod search;
    mod sequences;
    mod streams;
    mod text;

    fn mini_pack(game: Game) -> DataPack {
        static FIXTURE: LazyLock<DataPack> = LazyLock::new(|| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini");
            DataPack::load(&path, Game::Poe1).unwrap()
        });
        let mut pack = FIXTURE.clone();
        pack.meta.game = game;
        pack
    }
}
