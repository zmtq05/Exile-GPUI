//! 복사를 맡기고 그 결과를 버튼 옆에 보이는 상태.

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

    /// 결과를 지우고 기다리던 복사 결과도 버린다.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// `text`를 복사한다. 결과가 올 때 `slot`이 `None`이면 버린다.
    /// 앞선 실패 문구는 새 결과가 올 때까지 남긴다.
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
