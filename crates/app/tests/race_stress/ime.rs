use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use super::{activate, delayed, settings::open_search};
use crate::leak_check::LeakCheck;
use exile_app::ui::text_input::TextInputClipboard;
use gpui::{
    EntityInputHandler as _, Modifiers, MouseButton, TestAppContext, TestBackgroundExecutorExt as _,
};

#[gpui::test]
async fn ime_right_click_and_refocus_reject_a_paste_from_the_old_selection(
    app: &mut TestAppContext,
) {
    let _leaks = LeakCheck::new(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let lists = dir.path().join("search_strings.toml");
    std::fs::write(&path, "").unwrap();
    std::fs::write(&lists, "# keep\n[[list]]\nid='vendor'\nname='가😀'\n").unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let (release, gate) = async_channel::bounded(1);
    app.update(|cx| {
        cx.set_global(TextInputClipboard::new(
            move || {
                let (sequence, value) = match count.fetch_add(1, Ordering::Relaxed) {
                    0 => (2, "이전"),
                    1 => (3, "글"),
                    _ => panic!("예상하지 않은 읽기"),
                };
                Ok((sequence, Some(value.to_owned())))
            },
            move |text| {
                let gate = gate.clone();
                async move {
                    assert_eq!(text, "가😀");
                    gate.recv().await.unwrap();
                    Some(1)
                }
            },
        ))
    });
    let (_, view, mut cx) = open_search(app, path, lists);
    activate(&mut cx);
    let list = cx.debug_bounds("search-list-0").unwrap().center();
    cx.simulate_click(list, Modifiers::default());
    cx.run_until_parked_with_frame();
    let name = view.read_with(&cx, |view, _| {
        view.search_input("search-list-name").unwrap().clone()
    });
    let field = cx.debug_bounds("search-list-name").unwrap().center();
    cx.simulate_click(field, Modifiers::default());
    cx.simulate_keystrokes("ctrl-a ctrl-c end ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 0);

    name.update_in(&mut cx, |input, window, cx| {
        assert_eq!(input.text_length_utf16(window, cx), Some(3));
        for mark in ["ㅎ", "하", "한"] {
            input.replace_and_mark_text_in_range(None, mark, Some(1..1), window, cx);
            assert_eq!(input.marked_text_range(window, cx), Some(3..4));
        }
        assert_eq!(input.text(), "가😀한");
    });
    let row = cx.debug_bounds("search-list-0").unwrap().center();
    cx.simulate_mouse_down(row, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(row, MouseButton::Right, Modifiers::default());
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-menu").is_some());
    assert!(!name.read_with(&cx, |input, _| input.is_composing()));
    cx.deactivate_window();
    cx.run_until_parked_with_frame();
    activate(&mut cx);
    cx.advance_clock(Duration::from_millis(100));
    cx.run_until_parked_with_frame();
    cx.advance_clock(Duration::from_millis(100));
    cx.run_until_parked_with_frame();
    assert!(cx.debug_bounds("settings-menu").is_none());
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    name.read_with(&cx, |input, _| assert_eq!(input.text(), "가😀한"));

    let field = cx.debug_bounds("search-list-name").unwrap().center();
    cx.simulate_click(field, Modifiers::default());
    cx.simulate_keystrokes("end");
    let unlock = delayed(app, move |_| release.try_send(()).unwrap());
    app.background_executor().simulate_random_delay().await;
    cx.simulate_keystrokes("ctrl-v");
    unlock.await;
    cx.run_until_parked_with_frame();
    name.update_in(&mut cx, |input, window, cx| {
        assert_eq!(input.text(), "가😀한글");
        assert_eq!(input.marked_text_range(window, cx), None);
        assert_eq!(
            input.selected_text_range(false, window, cx).unwrap().range,
            5..5
        );
    });
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    assert!(cx.debug_bounds("search-dirty").is_some());
}
