//! 공개 API와 내부 조정기 테스트를 함께 실행한다.
//! `cargo test -p exile-app --lib --test race_stress race_stress::`

#[path = "../src/ui/leak_check.rs"]
mod leak_check;

mod race_stress {
    mod ime;
    mod omni;
    mod settings;

    use std::{path::Path, sync::Arc};

    use exile_app::{session::Session, slots::SlotBank};
    use exile_core::{
        datapack::DataPack,
        game::Game,
        guide::{guide_files_in, read_guide_files},
        settings::Settings,
    };
    use gpui::{AsyncApp, Task, TestAppContext, TestBackgroundExecutorExt as _, VisualTestContext};

    fn session() -> Session {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
        let slots = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        Session::new(pack, guide, slots, &Settings::default()).unwrap()
    }

    fn delayed<T: 'static>(
        app: &TestAppContext,
        deliver: impl FnOnce(&mut AsyncApp) -> T + 'static,
    ) -> Task<T> {
        app.spawn(async move |mut cx| {
            cx.background_executor().simulate_random_delay().await;
            deliver(&mut cx)
        })
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "시험 창에서 포커스와 길게 누르기를 처리한다"
    )]
    fn activate(cx: &mut VisualTestContext) {
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked_with_frame();
    }
}
