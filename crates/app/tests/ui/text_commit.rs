use gpui::{Keystroke, Modifiers, VisualTestContext};

/// 완성된 값만 검사할 때 글자마다 화면을 다시 그리지 않고 한 번에 입력한다.
pub(crate) fn commit_text(cx: &mut VisualTestContext, text: &str) {
    let keystroke = Keystroke {
        modifiers: Modifiers::default(),
        key: "unidentified".into(),
        key_char: Some(text.into()),
    };
    cx.update(|window, cx| {
        assert!(window.dispatch_keystroke(keystroke, cx));
    });
    cx.run_until_parked_with_frame();
}
