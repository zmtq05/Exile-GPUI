const fn ends_with(text: &str, suffix: &str) -> bool {
    let (text, suffix) = (text.as_bytes(), suffix.as_bytes());
    if text.len() < suffix.len() {
        return false;
    }
    let start = text.len() - suffix.len();
    let mut i = 0;
    while i < suffix.len() {
        if text[start + i] != suffix[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[derive(Clone, Copy)]
pub(crate) struct EmptyLabel(&'static str);

impl EmptyLabel {
    pub(crate) const fn new(text: &'static str) -> Self {
        assert!(
            ends_with(text, "없음"),
            "빈 목록 이름은 `없음`으로 끝냅니다"
        );
        Self(text)
    }

    pub(crate) const fn text(self) -> &'static str {
        self.0
    }
}

#[derive(Clone, Copy)]
pub(crate) struct OverlayLine(&'static str);

impl OverlayLine {
    pub(crate) const fn new(text: &'static str) -> Self {
        assert!(
            !ends_with(text, "."),
            "오버레이 안내는 마침표로 끝내지 않습니다"
        );
        Self(text)
    }

    pub(crate) const fn text(self) -> &'static str {
        self.0
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HelpText(&'static str);

impl HelpText {
    pub(crate) const fn new(text: &'static str) -> Self {
        assert!(
            !ends_with(text, "니다") && !ends_with(text, "세요"),
            "설정의 도움말 문장은 마침표로 끝냅니다"
        );
        Self(text)
    }

    pub(crate) const fn text(self) -> &'static str {
        self.0
    }
}

// 이름 있는 상수는 `cargo check`도 계산하지만 `const { }` 블록은 코드를 만들 때에야 계산한다.
macro_rules! empty_label {
    ($text:expr) => {{
        const LABEL: $crate::ui::widgets::EmptyLabel = $crate::ui::widgets::EmptyLabel::new($text);
        LABEL
    }};
}

macro_rules! overlay_line {
    ($text:expr) => {{
        const LINE: $crate::ui::widgets::OverlayLine = $crate::ui::widgets::OverlayLine::new($text);
        LINE
    }};
}

macro_rules! help_text {
    ($text:expr) => {{
        const HELP: $crate::ui::widgets::HelpText = $crate::ui::widgets::HelpText::new($text);
        HELP
    }};
}

pub(crate) use {empty_label, help_text, overlay_line};
