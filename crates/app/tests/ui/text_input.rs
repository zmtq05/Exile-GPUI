use crate::activate_window;
use std::{
    cell::RefCell,
    ops::Range,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use exile_app::ui::{
    text_input::{Overflow, TextInput, TextInputClipboard, TextInputEvent},
    theme::{self, Theme},
};
use gpui::{
    Bounds, ClipboardItem, ClipboardKind, Context, Entity, EntityInputHandler as _, Focusable as _,
    KeyDownEvent, Keystroke, MouseButton, Platform as _, Render, ScrollDelta, ScrollEvent,
    ScrollHandle, TestAppContext, VisualTestContext, Window, div, point, prelude::*, px, size,
};

fn open(text: &str) -> (Entity<TextInput>, VisualTestContext) {
    let mut app = TestAppContext::single();
    install_theme(&mut app);
    open_in(&mut app, text)
}

fn install_theme(app: &mut TestAppContext) {
    app.update(|cx| cx.set_global(Theme::new("Malgun Gothic".into(), &Default::default())));
}

fn open_in(app: &mut TestAppContext, text: &str) -> (Entity<TextInput>, VisualTestContext) {
    let (input, mut cx) = app.add_window_view(|_, cx| TextInput::new(text, cx));
    cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
    cx.run_until_parked_with_frame();
    (input, cx)
}

fn narrow_viewport(cx: &mut VisualTestContext) -> Bounds<gpui::Pixels> {
    cx.simulate_resize(size(px(128.), px(64.)));
    cx.run_until_parked_with_frame();
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        let border = theme::px(theme::BORDER_WIDTH, scale);
        let inset = border + cx.global::<Theme>().px(8., scale);
        let top = (window.viewport_size().height - window.line_height()) / 2.;
        Bounds::new(
            point(inset, top),
            size(
                window.viewport_size().width - inset * 2.,
                window.line_height(),
            ),
        )
    })
}

#[test]
fn utf16_composition_roundtrips_with_korean_and_surrogates() {
    let (input, ref mut cx) = open("가😀");
    input.update_in(cx, |input, window, cx| {
        assert_eq!(input.text_length_utf16(window, cx), Some(3));
        let selection = input.selected_text_range(false, window, cx).unwrap();
        assert_eq!(selection.range, 3..3);

        let mut actual = None;
        assert_eq!(
            input
                .text_for_range(1..3, &mut actual, window, cx)
                .as_deref(),
            Some("😀")
        );
        assert_eq!(actual, Some(1..3));

        input.replace_and_mark_text_in_range(None, "ㅎ", Some(1..1), window, cx);
        assert_eq!(input.text(), "가😀ㅎ");
        assert_eq!(input.marked_text_range(window, cx), Some(3..4));
        input.replace_and_mark_text_in_range(None, "한", Some(1..1), window, cx);
        assert_eq!(input.text(), "가😀한");
        assert_eq!(input.marked_text_range(window, cx), Some(3..4));
        assert_eq!(
            input.selected_text_range(false, window, cx).unwrap().range,
            4..4
        );
        assert!(input.is_composing());

        input.replace_text_in_range(None, "한", window, cx);
        assert_eq!(input.text(), "가😀한");
        assert_eq!(input.marked_text_range(window, cx), None);
        assert_eq!(
            input.selected_text_range(false, window, cx).unwrap().range,
            4..4
        );

        input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
        assert_eq!(input.text(), "가😀한ㄱ");
        input.replace_and_mark_text_in_range(None, "", None, window, cx);
        assert_eq!(input.text(), "가😀한");
        assert!(!input.is_composing());

        input.replace_text_in_range(Some(1..3), "a", window, cx);
        assert_eq!(input.text(), "가a한");
        assert_eq!(
            input.selected_text_range(false, window, cx).unwrap().range,
            2..2
        );
    });
}

#[test]
fn composition_result_before_mouse_down_keeps_the_painted_caret_positions() {
    let (input, ref mut cx) = open("ab");
    let viewport = narrow_viewport(cx);
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "한", None, window, cx);
    });
    cx.run_until_parked_with_frame();
    cx.update(|window, cx| {
        let position = input.update(cx, |input, cx| {
            let caret = input.bounds_for_range(1..1, viewport, window, cx).unwrap();
            input.replace_text_in_range(None, "한", window, cx);
            assert!(!input.is_composing());
            caret.center()
        });
        window.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: MouseButton::Left,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        assert_eq!(input.read(cx).text(), "ab한");
        assert_eq!(input.read(cx).selection(), 1..1);
    });
}

#[test]
fn ime_geometry_is_unavailable_between_text_change_and_paint() {
    let (input, ref mut cx) = open("abcd");
    let bounds = gpui::Bounds::default();
    input.update_in(cx, |input, window, cx| {
        assert!(input.bounds_for_range(1..2, bounds, window, cx).is_some());
        input.replace_text_in_range(Some(0..4), "한글", window, cx);
        assert!(input.bounds_for_range(1..2, bounds, window, cx).is_none());
        assert_eq!(
            input.character_index_for_point(bounds.origin, window, cx),
            None
        );
        input.replace_text_in_range(Some(0..1), "", window, cx);
        assert_eq!(input.text(), "글");
    });
}

#[test]
fn backspace_and_delete_remove_whole_characters() {
    let (input, ref mut cx) = open("a😀가");
    cx.simulate_keystrokes("backspace");
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "a😀"
    );
    cx.simulate_keystrokes("backspace");
    assert_eq!(input.read_with(cx, |input, _| input.text().to_owned()), "a");
    input.update(cx, |input, cx| input.set_text("😀가b", cx));
    cx.simulate_keystrokes("home delete");
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "가b"
    );
    cx.simulate_keystrokes("end shift-left shift-left backspace");
    assert_eq!(input.read_with(cx, |input, _| input.text().to_owned()), "");
}

#[test]
fn typed_text_arrives_through_the_input_handler_not_key_presses() {
    let (input, ref mut cx) = open("");
    cx.simulate_input("Gulim");
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "Gulim"
    );
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Default::default(),
            key: "x".into(),
            key_char: Some("x".into()),
        },
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_keystrokes("tab");
    input.update_in(cx, |input, window, cx| {
        input.replace_text_in_range(None, "\r\n", window, cx)
    });
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "Gulim"
    );
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("굴림");
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "굴림"
    );
}

#[test]
fn enter_submits_only_after_composition_ends() {
    let (input, ref mut cx) = open("굴림");
    let submitted = Rc::new(RefCell::new(0));
    let count = Rc::clone(&submitted);
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&input, move |_, event: &TextInputEvent, _| {
            assert_eq!(*event, TextInputEvent::Submit);
            *count.borrow_mut() += 1;
        })
    });
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "체", None, window, cx);
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(*submitted.borrow(), 0);
    input.update_in(cx, |input, window, cx| {
        input.replace_text_in_range(None, "체", window, cx);
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(*submitted.borrow(), 1);
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "굴림체"
    );
}

#[test]
fn clipboard_copies_and_cuts_only_the_selection() {
    let (input, ref mut cx) = open("가😀나");
    cx.simulate_keystrokes("home right shift-right ctrl-c");
    assert_eq!(
        cx.platform()
            .read_clipboard(ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("😀")
    );
    input.read_with(cx, |input, _| {
        assert_eq!(input.text(), "가😀나");
        assert_eq!(input.selection(), 3..7);
    });

    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("기존".into()),
    );
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(
        cx.platform()
            .read_clipboard(ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("😀")
    );
    input.read_with(cx, |input, _| {
        assert_eq!(input.text(), "가나");
        assert_eq!(input.selection(), 3..3);
    });
}

#[test]
fn clipboard_paste_replaces_the_selection_and_filters_control_characters() {
    let (input, ref mut cx) = open("원본");
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("나\r\n\t😀\u{7f}\u{85}".into()),
    );
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    input.read_with(cx, |input, _| {
        assert_eq!(input.text(), "나😀");
        assert_eq!(input.selection(), 7..7);
    });
}

#[test]
fn clipboard_shortcuts_are_ignored_during_composition() {
    let (input, ref mut cx) = open("가");
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string("기존".into()),
    );
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "한글", Some(0..1), window, cx);
    });
    cx.simulate_keystrokes("ctrl-c ctrl-x ctrl-v");
    assert_eq!(
        cx.platform()
            .read_clipboard(ClipboardKind::Standard)
            .and_then(|item| item.text())
            .as_deref(),
        Some("기존")
    );
    input.update_in(cx, |input, window, cx| {
        assert_eq!(input.text(), "가한글");
        assert_eq!(input.selection(), 3..6);
        assert_eq!(input.marked_text_range(window, cx), Some(1..3));
    });
}

fn install_clipboard_writer(cx: &mut VisualTestContext, succeeds: bool) -> Arc<Mutex<Vec<String>>> {
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&writes);
    cx.update(|_, cx| {
        cx.set_global(TextInputClipboard::new(
            || panic!("unexpected clipboard read"),
            move |text| {
                recorded.lock().unwrap().push(text);
                std::future::ready(succeeds.then_some(1))
            },
        ));
    });
    writes
}

fn install_clipboard_reader(
    cx: &mut VisualTestContext,
    text: Option<&'static str>,
) -> Arc<AtomicUsize> {
    let reads = Arc::new(AtomicUsize::new(0));
    let recorded = Arc::clone(&reads);
    cx.update(|_, cx| {
        cx.set_global(TextInputClipboard::new(
            move || {
                recorded.fetch_add(1, Ordering::Relaxed);
                Ok((1, text.map(str::to_owned)))
            },
            |_| async { panic!("unexpected clipboard write") },
        ));
    });
    reads
}

fn assert_input(
    input: &Entity<TextInput>,
    cx: &VisualTestContext,
    text: &str,
    range: Range<usize>,
) {
    input.read_with(cx, |input, _| {
        assert_eq!(input.text(), text);
        assert_eq!(input.selection(), range);
    });
}

#[expect(
    clippy::disallowed_methods,
    reason = "정적 리터럴 테스트 단축키 전송 전용"
)]
fn run_clipboard_background(cx: &mut VisualTestContext, shortcut: &'static str) {
    cx.update(|window, cx| {
        window.dispatch_keystroke(Keystroke::parse(shortcut).unwrap(), cx);
    });
    while cx.scheduler().tick_background_only() {}
}

#[gpui::test]
fn platform_clipboard_orders_writes_and_reads_across_fields(app: &mut TestAppContext) {
    let _leaks = crate::leak_check::LeakCheck::new(app);
    install_theme(app);
    let (_, mut first) = open_in(app, "A");
    let (second_input, ref mut second) = open_in(app, "B");

    let clipboard = Arc::new(Mutex::new("before".to_owned()));
    let read_clipboard = clipboard.clone();
    let write_clipboard = clipboard.clone();
    let (release, gate) = async_channel::bounded::<()>(1);
    app.update(|cx| {
        cx.set_global(TextInputClipboard::new(
            move || Ok((1, Some(read_clipboard.lock().unwrap().clone()))),
            move |text| {
                let clipboard = write_clipboard.clone();
                let gate = gate.clone();
                async move {
                    if text == "A" {
                        gate.recv().await.unwrap();
                    }
                    *clipboard.lock().unwrap() = text;
                    Some(1)
                }
            },
        ));
    });

    first.simulate_keystrokes("ctrl-a ctrl-c");
    second.simulate_keystrokes("ctrl-a ctrl-c backspace ctrl-v");
    assert_eq!(clipboard.lock().unwrap().as_str(), "before");
    assert_input(&second_input, second, "", 0..0);

    release.try_send(()).unwrap();
    app.run_until_parked();
    assert_eq!(clipboard.lock().unwrap().as_str(), "B");
    assert_input(&second_input, second, "B", 1..1);
}

#[test]
fn platform_clipboard_rejects_overflow_without_reordering_or_cutting() {
    let (input, ref mut cx) = open("first");
    let (release, gate) = async_channel::bounded::<()>(1);
    let (started, starts) = async_channel::bounded(1);
    let writes = Arc::new(Mutex::new(Vec::new()));
    let completed = writes.clone();
    cx.update(|_, cx| {
        cx.set_global(TextInputClipboard::new(
            || panic!("overflow paste reached the clipboard reader"),
            move |text| {
                let (gate, started, completed) = (gate.clone(), started.clone(), completed.clone());
                async move {
                    if text == "first" {
                        started.try_send(()).unwrap();
                        gate.recv().await.unwrap();
                    }
                    completed.lock().unwrap().push(text);
                    Some(1)
                }
            },
        ));
    });

    cx.simulate_keystrokes("ctrl-a ctrl-c");
    cx.run_until_parked();
    starts.try_recv().unwrap();
    let waiting: Vec<_> = (1..=8).map(|index| format!("copy {index}")).collect();
    for text in &waiting {
        input.update(cx, |input, cx| input.set_text(text.as_str(), cx));
        cx.simulate_keystrokes("ctrl-a ctrl-c");
    }
    input.update(cx, |input, cx| input.set_text("keep 😀", cx));
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-x ctrl-v");
    assert_input(&input, cx, "keep 😀", 0.."keep 😀".len());
    assert!(writes.lock().unwrap().is_empty());

    release.try_send(()).unwrap();
    cx.run_until_parked();
    let expected: Vec<_> = std::iter::once("first".to_owned()).chain(waiting).collect();
    assert_eq!(*writes.lock().unwrap(), expected);
    assert_input(&input, cx, "keep 😀", 0.."keep 😀".len());
}

#[test]
fn platform_cut_preserves_selection_when_the_clipboard_write_fails() {
    let (input, ref mut cx) = open("가😀나");
    let writes = install_clipboard_writer(cx, false);
    cx.simulate_keystrokes("home right shift-right ctrl-x");

    assert_eq!(writes.lock().unwrap().as_slice(), ["😀"]);
    assert_input(&input, cx, "가😀나", 3..7);
}

#[test]
fn platform_cut_discards_a_successful_write_after_an_edit() {
    let (input, ref mut cx) = open("가😀나");
    let writes = install_clipboard_writer(cx, true);
    cx.simulate_keystrokes("home right shift-right");
    run_clipboard_background(cx, "ctrl-x");
    assert_eq!(writes.lock().unwrap().as_slice(), ["😀"]);
    assert_input(&input, cx, "가😀나", 3..7);

    input.update(cx, |input, cx| input.set_text("새😀값", cx));
    cx.simulate_keystrokes("home shift-right");
    assert_input(&input, cx, "새😀값", 0..3);
}

#[test]
fn platform_copy_and_cut_write_the_exact_hangul_and_emoji_selection() {
    let (input, ref mut cx) = open("가😀나");
    let writes = install_clipboard_writer(cx, true);
    cx.simulate_keystrokes("home shift-right shift-right ctrl-c");
    assert_eq!(writes.lock().unwrap().as_slice(), ["가😀"]);
    assert_input(&input, cx, "가😀나", 0..7);

    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(writes.lock().unwrap().as_slice(), ["가😀", "가😀"]);
    assert_input(&input, cx, "나", 0..0);
}

#[test]
fn pasting_empty_text_preserves_the_selection_for_backspace() {
    let (input, ref mut cx) = open("원본");
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(String::new()),
    );
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    assert_input(&input, cx, "원본", 0..6);

    let reads = install_clipboard_reader(cx, Some(""));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert_input(&input, cx, "원본", 0..6);

    cx.simulate_keystrokes("backspace");
    assert_input(&input, cx, "", 0..0);
}

#[test]
fn platform_paste_preserves_selection_for_private_text_and_filters_public_text() {
    let (input, ref mut cx) = open("원본");
    let reads = install_clipboard_reader(cx, None);
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert_input(&input, cx, "원본", 0..6);

    let reads = install_clipboard_reader(cx, Some("나\r\n\t😀\u{7f}\u{85}"));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert_input(&input, cx, "나😀", 7..7);
}

#[test]
fn platform_paste_discards_a_read_after_selection_moves() {
    let (input, ref mut cx) = open("원본");
    let reads = install_clipboard_reader(cx, Some("붙여넣기"));
    cx.simulate_keystrokes("ctrl-a");
    run_clipboard_background(cx, "ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 1);

    cx.simulate_keystrokes("home");
    assert_input(&input, cx, "원본", 0..0);
}

#[test]
fn platform_paste_discards_a_read_after_composition_and_commit() {
    let (input, ref mut cx) = open("가");
    let reads = install_clipboard_reader(cx, Some("붙여넣기"));
    run_clipboard_background(cx, "ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 1);

    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "한", None, window, cx);
        input.unmark_text(window, cx);
    });
    cx.run_until_parked();
    assert_input(&input, cx, "가한", 6..6);
}

#[test]
fn platform_paste_discards_a_read_after_focus_is_lost() {
    let (input, ref mut cx) = open("원본");
    let reads = install_clipboard_reader(cx, Some("붙여넣기"));
    cx.simulate_keystrokes("ctrl-a");
    run_clipboard_background(cx, "ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 1);

    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_input(&input, cx, "원본", 0..6);
}

#[test]
fn platform_paste_discards_a_read_after_blur_and_refocus() {
    let (input, ref mut cx) = open("원본");
    // GPUI TestPlatform opens windows inactive and only dispatches `on_blur` while active.
    activate_window(cx);
    cx.run_until_parked_with_frame();
    let reads = install_clipboard_reader(cx, Some("붙여넣기"));
    cx.simulate_keystrokes("ctrl-a");
    run_clipboard_background(cx, "ctrl-v");
    assert_eq!(reads.load(Ordering::Relaxed), 1);

    cx.update(|window, cx| {
        assert!(window.is_window_active());
        window.blur(cx);
        window.draw(cx).clear(cx);
        window.focus(&input.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    assert_input(&input, cx, "원본", 0..6);
}

#[test]
fn horizontal_scroll_keeps_ime_bounds_and_mouse_indices_aligned() {
    let text = format!("{}😀ab", "w".repeat(64));
    let (input, ref mut cx) = open(&text);
    let viewport = narrow_viewport(cx);
    let first_glyph_bounds = |cx: &mut VisualTestContext| {
        input.update_in(cx, |input, window, cx| {
            input.bounds_for_range(0..1, viewport, window, cx).unwrap()
        })
    };
    assert_eq!(first_glyph_bounds(cx).size.width, px(0.));

    let end = text.encode_utf16().count();
    let click = input.update_in(cx, |input, window, cx| {
        let caret = input
            .bounds_for_range(end..end, viewport, window, cx)
            .unwrap();
        assert!((caret.left() - (viewport.right() - px(1.))).as_f32().abs() < 0.01);

        let range = input
            .bounds_for_range(end - 2..end - 1, viewport, window, cx)
            .unwrap();
        let position = point(range.left() + range.size.width / 4., range.center().y);
        assert!(viewport.contains(&position));
        assert_eq!(
            input.character_index_for_point(position, window, cx),
            Some(end - 2)
        );
        position
    });
    cx.simulate_click(click, Default::default());
    let expected = text.len() - 2;
    assert_eq!(
        input.read_with(cx, |input, _| input.selection()),
        expected..expected
    );

    cx.simulate_keystrokes("home");
    assert!(first_glyph_bounds(cx).size.width > px(0.));
    cx.simulate_keystrokes("end");
    input.update(cx, |input, cx| input.set_text("짧음", cx));
    cx.run_until_parked_with_frame();
    assert!(first_glyph_bounds(cx).size.width > px(0.));
}

#[test]
fn losing_focus_shows_the_start_of_a_long_value() {
    let (input, ref mut cx) = open(&"w".repeat(64));
    let viewport = narrow_viewport(cx);
    let first_glyph = |cx: &mut VisualTestContext| {
        input.update_in(cx, |input, window, cx| {
            input.bounds_for_range(0..1, viewport, window, cx).unwrap()
        })
    };
    assert_eq!(first_glyph(cx).size.width, px(0.));

    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked_with_frame();
    let first = first_glyph(cx);
    assert_eq!(first.left(), viewport.left());
    assert!(first.size.width > px(0.));
    let click = point(first.left() + first.size.width / 4., first.center().y);
    cx.simulate_click(click, Default::default());
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 0..0);
}

#[test]
fn clicks_and_drags_in_vertical_padding_follow_the_mouse_x() {
    let (input, ref mut cx) = open("abcdef");
    let viewport = narrow_viewport(cx);
    let caret = input.update_in(cx, |input, window, cx| {
        input.bounds_for_range(2..2, viewport, window, cx).unwrap()
    });
    let start = point(viewport.left(), viewport.center().y);
    for y in [
        caret.center().y,
        caret.top() - px(2.),
        caret.bottom() + px(2.),
    ] {
        let position = point(caret.left(), y);
        cx.simulate_click(position, Default::default());
        assert_input(&input, cx, "abcdef", 2..2);

        cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(position, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(position, MouseButton::Left, Default::default());
        assert_input(&input, cx, "abcdef", 0..2);
    }
}

#[test]
fn drag_selects_outside_the_input_and_stops_when_the_button_is_up() {
    let (input, ref mut cx) = open("abcdef");
    let viewport = narrow_viewport(cx);
    let start = point(viewport.left(), viewport.center().y);
    let outside = point(viewport.right() + px(40.), viewport.bottom() + px(40.));
    let selection = |cx: &VisualTestContext| input.read_with(cx, |input, _| input.selection());

    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    assert_eq!(selection(cx), 0..0);
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Default::default());
    assert_eq!(selection(cx), 0..6);

    cx.simulate_mouse_move(start, None, Default::default());
    assert_eq!(selection(cx), 0..6);
    cx.simulate_mouse_move(
        start + point(px(4.), px(0.)),
        MouseButton::Left,
        Default::default(),
    );
    assert_eq!(selection(cx), 0..6);
}

#[test]
fn mouse_selection_does_not_resume_after_composition() {
    let (input, ref mut cx) = open("abcdef");
    let viewport = narrow_viewport(cx);
    let start = point(viewport.left(), viewport.center().y);
    let outside = point(viewport.right() + px(40.), viewport.bottom() + px(40.));
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 0..0);

    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "한", None, window, cx);
        input.replace_text_in_range(None, "한", window, cx);
    });
    cx.run_until_parked();
    cx.simulate_mouse_move(outside, MouseButton::Left, Default::default());
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 3..3);
}

#[test]
fn mouse_selection_stops_when_the_input_loses_focus() {
    let (input, ref mut cx) = open("abcdef");
    let viewport = narrow_viewport(cx);
    let start = point(viewport.left(), viewport.center().y);
    let outside = point(viewport.right() + px(40.), viewport.bottom() + px(40.));
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 0..0);

    cx.update(|window, cx| window.blur(cx));
    cx.simulate_mouse_move(outside, MouseButton::Left, Default::default());
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 0..0);

    cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
    cx.simulate_mouse_move(
        outside + point(px(1.), px(0.)),
        MouseButton::Left,
        Default::default(),
    );
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 0..0);
}

#[test]
fn long_ime_composition_after_select_all_has_bounds_inside_the_viewport() {
    let (input, ref mut cx) = open(&"a".repeat(64));
    let viewport = narrow_viewport(cx);
    cx.simulate_keystrokes("ctrl-a");
    let composition = "한".repeat(64);
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, &composition, None, window, cx);
    });
    cx.run_until_parked_with_frame();

    input.update_in(cx, |input, window, cx| {
        assert_eq!(input.text(), composition);
        let marked = input.marked_text_range(window, cx).unwrap();
        let bounds = input
            .bounds_for_range(marked, viewport, window, cx)
            .unwrap();
        assert_eq!(bounds.left(), viewport.left());
        assert!(bounds.right() <= viewport.right());
        assert!(bounds.size.width > px(0.));
    });
}

fn open_multiline(
    text: &str,
    max_lines: usize,
    max_chars: usize,
) -> (Entity<TextInput>, VisualTestContext) {
    let mut app = TestAppContext::single();
    install_theme(&mut app);
    let (input, mut cx) = app.add_window_view(|_, cx| {
        TextInput::multiline(text.into(), max_lines, cx).with_max_chars(max_chars)
    });
    cx.simulate_resize(size(px(400.), px(400.)));
    cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
    cx.run_until_parked_with_frame();
    (input, cx)
}

fn text_of(input: &Entity<TextInput>, cx: &VisualTestContext) -> String {
    input.read_with(cx, |input, _| input.text().to_owned())
}

fn caret_of(input: &Entity<TextInput>, cx: &VisualTestContext) -> usize {
    input.read_with(cx, |input, _| {
        assert!(input.selection().is_empty());
        input.selection().start
    })
}

fn paste(cx: &mut VisualTestContext, text: &str) {
    cx.platform().write_clipboard(
        ClipboardKind::Standard,
        ClipboardItem::new_string(text.to_owned()),
    );
    cx.simulate_keystrokes("ctrl-v");
}

#[test]
fn multiline_paste_keeps_lines_and_enter_splits_them() {
    let (input, ref mut cx) = open_multiline("앞뒤", 40, 200);
    cx.simulate_keystrokes("left");
    paste(cx, "1줄\r\n\r\n2줄\t끝\r3줄");
    assert_eq!(text_of(&input, cx), "앞1줄\n\n2줄 끝\n3줄뒤");
    cx.simulate_keystrokes("enter shift-enter");
    assert_eq!(text_of(&input, cx), "앞1줄\n\n2줄 끝\n3줄\n\n뒤");
    cx.simulate_keystrokes("backspace backspace");
    assert_eq!(text_of(&input, cx), "앞1줄\n\n2줄 끝\n3줄뒤");
    assert_eq!(input.read_with(cx, |input, _| input.overflow()), None);

    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let copied = cx
        .platform()
        .read_clipboard(ClipboardKind::Standard)
        .and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("앞1줄\r\n\r\n2줄 끝\r\n3줄뒤"));
}

#[test]
fn multiline_limits_report_what_was_left_out() {
    let (input, ref mut cx) = open_multiline("ab", 3, 4);
    let overflow =
        |cx: &VisualTestContext| input.read_with(cx, |input, _| input.overflow().unwrap());

    // 끝의 빈 줄은 잃은 줄로 세지 않는다.
    paste(cx, "\n1\n2\n3\n");
    assert_eq!(text_of(&input, cx), "ab\n1\n2");
    assert_eq!(
        overflow(cx),
        Overflow {
            lines: 1,
            chars: false
        }
    );

    cx.simulate_keystrokes("enter");
    assert_eq!(text_of(&input, cx), "ab\n1\n2");
    assert_eq!(overflow(cx).lines, 1);

    paste(cx, "3456");
    assert_eq!(text_of(&input, cx), "ab\n1\n2345");
    assert!(overflow(cx).chars);

    // 이은 줄이 한도를 넘으면 글자를 잃지 않게 그대로 둔다.
    cx.simulate_keystrokes("up end 2 3");
    assert_eq!(input.read_with(cx, |input, _| input.overflow()), None);
    cx.simulate_keystrokes("delete");
    assert_eq!(text_of(&input, cx), "ab\n123\n2345");
    assert_eq!(caret_of(&input, cx), 6);
    assert!(overflow(cx).chars);
}

#[test]
fn cut_checks_the_joined_line_before_writing_to_the_clipboard() {
    let text = format!("{}\n나", "가".repeat(200));
    let (input, ref mut cx) = open_multiline(&text, 40, 200);
    let writes = install_clipboard_writer(cx, false);
    cx.simulate_keystrokes("ctrl-end home shift-left ctrl-x");
    assert!(writes.lock().unwrap().is_empty());
    assert_input(&input, cx, &text, 600..601);
    assert!(input.read_with(cx, |input, _| input.overflow().unwrap().chars));

    cx.simulate_keystrokes("shift-left ctrl-x");
    assert_eq!(writes.lock().unwrap().as_slice(), ["가\r\n"]);
    assert_input(&input, cx, &text, 597..601);
    assert!(input.read_with(cx, |input, _| input.overflow().unwrap().chars));

    let writes = install_clipboard_writer(cx, true);
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(writes.lock().unwrap().as_slice(), ["가\r\n"]);
    assert_input(&input, cx, &format!("{}나", "가".repeat(199)), 597..597);
    assert_eq!(input.read_with(cx, |input, _| input.overflow()), None);
}

#[test]
fn vertical_moves_keep_the_first_column_across_short_lines() {
    let (input, ref mut cx) = open_multiline("abcdef\nab\nabcdef", 40, 200);
    cx.simulate_keystrokes("ctrl-home right right right right down");
    assert_eq!(caret_of(&input, cx), 9);
    cx.simulate_keystrokes("down");
    assert_eq!(caret_of(&input, cx), 14);
    cx.simulate_keystrokes("home");
    assert_eq!(caret_of(&input, cx), 10);
    cx.simulate_keystrokes("end shift-up");
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 9..16);
    cx.simulate_keystrokes("ctrl-end down");
    assert_eq!(caret_of(&input, cx), 16);
    cx.simulate_keystrokes("ctrl-home up");
    assert_eq!(caret_of(&input, cx), 0);
}

#[test]
fn arrow_keys_visit_every_wrapped_row_in_order() {
    let text = "가나다라마바사아자차카타파하".repeat(6);
    let (input, ref mut cx) = open_multiline(&text, 40, 200);
    cx.simulate_resize(size(px(160.), px(400.)));
    cx.run_until_parked_with_frame();
    let field = cx.debug_bounds("text-input-scrollbar").unwrap();
    let first_row = field.top() + cx.update(|window, _| window.line_height()) / 2.;
    // 글보다 오른쪽을 눌러도 커서는 누른 줄에 남는다.
    for start_x in [px(12.), px(40.), field.right() - px(1.)] {
        cx.simulate_click(point(start_x, first_row), Default::default());
        let mut tops = Vec::new();
        let mut last = usize::MAX;
        while caret_of(&input, cx) != last {
            last = caret_of(&input, cx);
            let top = input.update_in(cx, |input, window, cx| {
                let utf16 = input.selected_text_range(false, window, cx).unwrap().range;
                let bounds = Bounds::default();
                input
                    .bounds_for_range(utf16, bounds, window, cx)
                    .unwrap()
                    .top()
            });
            tops.push(top);
            cx.simulate_keystrokes("down");
        }
        let line_height = cx.update(|window, _| window.line_height());
        assert!(tops.len() > 3, "글이 접히지 않았다: {tops:?}");
        for (row, top) in tops[..tops.len() - 1].iter().enumerate() {
            assert_eq!(*top, line_height * row, "{tops:?}");
        }
    }
}

#[test]
fn long_text_scrolls_to_the_caret_and_clicks_land_on_the_shown_line() {
    let text = (0..40)
        .map(|line| format!("{line:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (input, ref mut cx) = open_multiline(&text, 40, 200);
    cx.simulate_keystrokes("ctrl-home ctrl-end");
    cx.run_until_parked_with_frame();
    let field = cx.debug_bounds("text-input-scrollbar").unwrap();
    let line_height = cx.update(|window, _| window.line_height());
    assert!(field.size.height < line_height * 13.);

    // 마지막 줄이 상자 맨 아래에 보인다.
    let x = px(12.);
    cx.simulate_click(
        point(x, field.bottom() - line_height / 2.),
        Default::default(),
    );
    assert_eq!(caret_of(&input, cx) / 3, 39);
    cx.simulate_click(point(x, field.top() + line_height / 2.), Default::default());
    assert_eq!(caret_of(&input, cx) / 3, 28);
    cx.simulate_keystrokes("ctrl-home");
    cx.simulate_click(point(x, field.top() + line_height / 2.), Default::default());
    assert_eq!(caret_of(&input, cx) / 3, 0);
}

#[test]
fn empty_deletions_preserve_undo_and_redo() {
    let (input, ref mut cx) = open_multiline("", 40, 200);
    paste(cx, "메모");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text_of(&input, cx), "");
    input.update_in(cx, |input, window, cx| {
        input.replace_text_in_range(Some(0..0), "", window, cx);
    });
    cx.simulate_keystrokes("backspace ctrl-y");
    assert_eq!(text_of(&input, cx), "메모");

    cx.simulate_keystrokes("ctrl-a backspace");
    assert_eq!(text_of(&input, cx), "");
    cx.simulate_keystrokes(&["backspace"; 100].join(" "));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text_of(&input, cx), "메모");
    cx.simulate_keystrokes("ctrl-end delete ctrl-y");
    assert_eq!(text_of(&input, cx), "");
}

#[test]
fn undo_restores_the_active_end_of_a_backward_selection() {
    let (input, ref mut cx) = open_multiline("가나다라", 40, 200);
    cx.simulate_keystrokes("ctrl-end left shift-left shift-left backspace");
    assert_input(&input, cx, "가라", 3..3);
    cx.simulate_keystrokes("ctrl-end shift-left shift-left ctrl-z shift-right");
    assert_input(&input, cx, "가나다라", 6..9);
    cx.simulate_keystrokes("ctrl-y shift-right");
    assert_input(&input, cx, "가라", 3..6);
}

#[test]
fn undo_restores_a_replaced_note_and_groups_typed_words() {
    let (input, ref mut cx) = open_multiline("보스\n장비", 40, 200);
    cx.simulate_keystrokes("ctrl-a x");
    assert_eq!(text_of(&input, cx), "x");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text_of(&input, cx), "보스\n장비");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(text_of(&input, cx), "x");

    // 붙여넣기는 한 글자라도 앞뒤로 친 글자와 따로 되돌린다.
    paste(cx, "bc");
    paste(cx, "d");
    cx.simulate_keystrokes("e");
    for expected in ["xbcd", "xbc", "x"] {
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text_of(&input, cx), expected);
    }

    // 한글은 음절마다 조합을 새로 시작해도 한 낱말로 되돌린다.
    cx.simulate_keystrokes("enter");
    for (partial, syllable) in [("ㅎ", "한"), ("ㄱ", "글")] {
        input.update_in(cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(None, partial, None, window, cx);
            input.replace_and_mark_text_in_range(None, syllable, None, window, cx);
            input.replace_text_in_range(None, syllable, window, cx);
        });
        cx.run_until_parked();
    }
    assert_eq!(text_of(&input, cx), "x\n한글");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text_of(&input, cx), "x\n");
    cx.simulate_keystrokes("ctrl-shift-z");
    assert_eq!(text_of(&input, cx), "x\n한글");
}

#[test]
fn composition_on_a_later_line_stays_there() {
    let (input, ref mut cx) = open_multiline("첫 줄\n둘", 40, 200);
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
        assert_eq!(input.marked_text_range(window, cx), Some(5..6));
    });
    cx.run_until_parked_with_frame();
    // 조합 중 Enter는 줄을 나누지 않고, 조합 창은 둘째 줄에 붙는다.
    cx.simulate_keystrokes("enter");
    input.update_in(cx, |input, window, cx| {
        assert!(input.is_composing());
        let bounds = input
            .bounds_for_range(5..6, Bounds::default(), window, cx)
            .unwrap();
        assert_eq!(bounds.top(), window.line_height());
        input.replace_text_in_range(None, "한", window, cx);
        assert_eq!(input.text(), "첫 줄\n둘한");
    });
}

/// 설정 창처럼 창 기본값과 다른 줄 높이.
const PAGE_LINE_HEIGHT: gpui::Pixels = px(19.);

struct Page {
    input: Entity<TextInput>,
    scroll: ScrollHandle,
}

impl Render for Page {
    #[expect(clippy::disallowed_methods, reason = "바깥 페이지를 흉내 낸다")]
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("page")
            .text_size(px(14.))
            .line_height(PAGE_LINE_HEIGHT)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(self.input.clone())
            .child(div().h(px(2000.)))
    }
}

fn open_page(text: &str) -> (Entity<Page>, VisualTestContext) {
    let mut app = TestAppContext::single();
    install_theme(&mut app);
    let (page, cx) = app.add_window_view(|_, cx| Page {
        input: cx.new(|cx| TextInput::multiline(text.into(), 40, cx)),
        scroll: ScrollHandle::new(),
    });
    cx.simulate_resize(size(px(400.), px(400.)));
    cx.run_until_parked_with_frame();
    (page, cx)
}

#[test]
fn wheel_scrolls_the_note_first_and_the_page_from_its_end() {
    let (page, ref mut cx) = open_page(&"줄\n".repeat(30));
    let page_offset = |cx: &mut VisualTestContext, delta: f32| {
        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        cx.run_until_parked_with_frame();
        page.read_with(cx, |page, _| page.scroll.offset().y)
    };
    assert_eq!(page_offset(cx, -5000.), px(0.));
    assert_eq!(page_offset(cx, -10.), px(-10.));
    assert_eq!(page_offset(cx, 5000.), px(-10.));
    assert_eq!(page_offset(cx, 10.), px(0.));
}

#[test]
fn note_box_fits_its_rows_between_the_minimum_and_maximum_height() {
    for (lines, shown) in [(1, 5.), (7, 7.), (30, 12.)] {
        let (_, mut cx) = open_page(&vec!["줄"; lines].join("\n"));
        let height = cx.debug_bounds("text-input-scrollbar").unwrap().size.height;
        assert!(
            (height - PAGE_LINE_HEIGHT * shown).abs() < px(1.),
            "{lines}줄: {height:?}"
        );
    }
}

#[test]
fn wheel_events_in_one_frame_do_not_run_past_the_end_of_the_note() {
    let (page, ref mut cx) = open_page(&"줄\n".repeat(30));
    let wheel = |cx: &mut VisualTestContext, deltas: &[f32]| {
        cx.update(|window, cx| {
            for &delta in deltas {
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(ScrollEvent {
                        position: point(px(50.), px(50.)),
                        delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                        ..Default::default()
                    }),
                    cx,
                );
            }
        });
        cx.run_until_parked_with_frame();
        let bounds = cx.debug_bounds("text-input-scrollbar").unwrap();
        (
            page.read_with(cx, |page, _| page.scroll.offset().y),
            bounds.top(),
        )
    };
    wheel(cx, &[-5000., 10.]);
    // 끝에서 10px 올라왔으므로 다시 10px 내려도 안쪽만 움직인다.
    assert_eq!(wheel(cx, &[-10.]).0, px(0.));
    assert_eq!(wheel(cx, &[-10.]).0, px(-10.));
}
