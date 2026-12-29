use gpui::{App, LeakDetectorSnapshot, TestAppContext};

/// 핸들이 먼저 해제되도록 지역 변수로는 가장 먼저, 구조체 필드로는 마지막에 둔다.
#[must_use]
pub(crate) struct LeakCheck {
    app: TestAppContext,
    snapshot: LeakDetectorSnapshot,
}

impl LeakCheck {
    pub(crate) fn new(app: &TestAppContext) -> Self {
        assert!(app.windows().is_empty());
        Self {
            app: app.clone(),
            snapshot: app.read(App::leak_detector_snapshot),
        }
    }
}

impl Drop for LeakCheck {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        for window in self.app.windows() {
            window
                .update(&mut self.app, |_, window, _| window.remove_window())
                .unwrap();
        }
        // 테스트가 창을 이미 닫았다면 마지막 핸들 해제를 처리할 업데이트가 필요하다.
        self.app.update(|_| {});
        self.app.run_until_parked();
        self.app.read(|cx| cx.assert_no_new_leaks(&self.snapshot));
    }
}
