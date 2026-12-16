use gpui::{Context, Task};

use super::super::text_input::TextInputClipboard;

#[derive(Default)]
pub(crate) struct CopyFeedback {
    result: Option<bool>,
    task: Option<Task<()>>,
}

impl CopyFeedback {
    pub(crate) fn copied(&self) -> bool {
        self.result == Some(true)
    }

    pub(crate) fn failed(&self) -> bool {
        self.result == Some(false)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn copy<V: 'static>(
        &mut self,
        text: String,
        cx: &mut Context<V>,
        slot: impl Fn(&mut V) -> Option<&mut Self> + 'static,
    ) {
        if self.copied() {
            self.clear();
            cx.notify();
        }
        let written = TextInputClipboard::copy_text(text, cx);
        self.task = Some(cx.spawn(async move |view, cx| {
            let copied = written.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(feedback) = slot(view) {
                    feedback.task = None;
                    feedback.result = Some(copied);
                    cx.notify();
                }
            });
        }));
    }
}
