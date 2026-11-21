//! 한 줄 입력 칸: IME 조합·확정·취소와 UTF-16 위치, 편집 키, 키 누름이 글자가 되지 않는 것.

use std::{cell::RefCell, rc::Rc};

use exile_app::ui::{
    text_input::{TextInput, TextInputEvent},
    theme::Theme,
};
use gpui::{
    Entity, EntityInputHandler as _, Focusable as _, KeyDownEvent, Keystroke, TestAppContext,
    VisualTestContext,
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
