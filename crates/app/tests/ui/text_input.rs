//! 한 줄 입력 칸: IME 조합·확정·취소, UTF-16 위치, 편집 키·클립보드, 가로 스크롤.

use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    text_input::{TextInput, TextInputEvent},
    theme::{self, Theme},
};
use gpui::{
    Bounds, ClipboardItem, Entity, EntityInputHandler as _, Focusable as _, KeyDownEvent,
    Keystroke, MouseButton, TestAppContext, VisualTestContext, point, px, size,
};

fn open(text: &str) -> (Entity<TextInput>, &'static mut VisualTestContext) {
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
        })
    });
    let text = text.to_owned();
    let handle = app.add_window(|_, cx| TextInput::new(text, cx));
    let input = handle.root(&mut app).unwrap();
    let cx = VisualTestContext::from_window(*handle, &app).into_mut();
    cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
    cx.run_until_parked();
    (input, cx)
}

fn narrow_viewport(cx: &mut VisualTestContext) -> Bounds<gpui::Pixels> {
    cx.simulate_resize(size(px(128.), px(64.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        let border = theme::px(theme::BORDER_WIDTH, scale);
        let inset = border + cx.global::<Theme>().px(6., scale);
        Bounds::new(
            point(inset, border),
            size(
                window.viewport_size().width - inset * 2.,
                window.line_height(),
            ),
        )
    })
}

#[test]
fn utf16_composition_roundtrips_with_korean_and_surrogates() {
    let (input, cx) = open("가😀");
    input.update_in(cx, |input, window, cx| {
        // 가(1) + 😀(서로게이트 쌍 2) = UTF-16 3단위.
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

        // 조합 시작과 갱신: 표시 글자만 바뀌고 확정되지 않는다.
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

        // 확정.
        input.replace_text_in_range(None, "한", window, cx);
        assert_eq!(input.text(), "가😀한");
        assert_eq!(input.marked_text_range(window, cx), None);
        assert_eq!(
            input.selected_text_range(false, window, cx).unwrap().range,
            4..4
        );

        // 조합 취소(빈 조합 문자열)는 조합 중인 글자만 지운다.
        input.replace_and_mark_text_in_range(None, "ㄱ", None, window, cx);
        assert_eq!(input.text(), "가😀한ㄱ");
        input.replace_and_mark_text_in_range(None, "", None, window, cx);
        assert_eq!(input.text(), "가😀한");
        assert!(!input.is_composing());

        // 서로게이트 쌍 범위를 UTF-16으로 바꾼다.
        input.replace_text_in_range(Some(1..3), "a", window, cx);
        assert_eq!(input.text(), "가a한");
        assert_eq!(
            input.selected_text_range(false, window, cx).unwrap().range,
            2..2
        );
    });
}

#[test]
fn ime_geometry_is_unavailable_between_text_change_and_paint() {
    let (input, cx) = open("abcd");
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
    let (input, cx) = open("a😀가");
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
    let (input, cx) = open("");
    cx.simulate_input("Gulim");
    assert_eq!(
        input.read_with(cx, |input, _| input.text().to_owned()),
        "Gulim"
    );
    // The platform key-down alone is not text: on Windows the character arrives
    // separately (WM_CHAR or the IME), so a key press must not append its key name.
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Default::default(),
            key: "x".into(),
            key_char: Some("x".into()),
        },
        is_held: false,
        prefer_character_input: false,
    });
    // Control characters (Enter/Tab text from a simulated IME, pasted newlines) stay out.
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
    let (input, cx) = open("굴림");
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
    let (input, cx) = open("가😀나");
    cx.simulate_keystrokes("home right shift-right ctrl-c");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("😀")
    );
    input.read_with(cx, |input, _| {
        assert_eq!(input.text(), "가😀나");
        assert_eq!(input.selection(), 3..7);
    });

    cx.write_to_clipboard(ClipboardItem::new_string("기존".into()));
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(
        cx.read_from_clipboard()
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
    let (input, cx) = open("원본");
    cx.write_to_clipboard(ClipboardItem::new_string("나\r\n\t😀\u{7f}\u{85}".into()));
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    input.read_with(cx, |input, _| {
        assert_eq!(input.text(), "나😀");
        assert_eq!(input.selection(), 7..7);
    });
}

#[test]
fn clipboard_shortcuts_are_ignored_during_composition() {
    let (input, cx) = open("가");
    cx.write_to_clipboard(ClipboardItem::new_string("기존".into()));
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "한글", Some(0..1), window, cx);
    });
    cx.simulate_keystrokes("ctrl-c ctrl-x ctrl-v");
    assert_eq!(
        cx.read_from_clipboard()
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

#[test]
fn horizontal_scroll_keeps_ime_bounds_and_mouse_indices_aligned() {
    let text = format!("{}😀ab", "w".repeat(64));
    let (input, cx) = open(&text);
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
    cx.run_until_parked();
    assert!(first_glyph_bounds(cx).size.width > px(0.));
}

#[test]
fn losing_focus_shows_the_start_of_a_long_value() {
    let (input, cx) = open(&"w".repeat(64));
    let viewport = narrow_viewport(cx);
    let first_glyph = |cx: &mut VisualTestContext| {
        input.update_in(cx, |input, window, cx| {
            input.bounds_for_range(0..1, viewport, window, cx).unwrap()
        })
    };
    assert_eq!(first_glyph(cx).size.width, px(0.));

    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    let first = first_glyph(cx);
    assert_eq!(first.left(), viewport.left());
    assert!(first.size.width > px(0.));
    let click = point(first.left() + first.size.width / 4., first.center().y);
    cx.simulate_click(click, Default::default());
    assert_eq!(input.read_with(cx, |input, _| input.selection()), 0..0);
}

#[test]
fn drag_selects_outside_the_input_and_stops_when_the_button_is_up() {
    let (input, cx) = open("abcdef");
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
    let (input, cx) = open("abcdef");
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
    let (input, cx) = open("abcdef");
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
    let (input, cx) = open(&"a".repeat(64));
    let viewport = narrow_viewport(cx);
    cx.simulate_keystrokes("ctrl-a");
    let composition = "한".repeat(64);
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, &composition, None, window, cx);
    });
    cx.run_until_parked();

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
