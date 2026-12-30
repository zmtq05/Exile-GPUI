use std::{path::Path, sync::Arc};

use exile_app::{
    calibration_store::Template,
    capture_worker::CaptureResult,
    omni::{
        self, Fallback, ForegroundEpoch, MenuEffect, MenuRequest, MenuState, OmniContext,
        PasteState, TemplateCache,
    },
    paste::PasteOutcome,
};
use exile_core::{
    detect::{CalibrationEntry, CaptureContext, CaptureMethod, Image},
    game::Game,
    input::OmniProfile,
    search_strings::SearchStrings,
    state::RectJson,
};
use exile_platform::hook::HookEvent;
use futures::{StreamExt as _, stream::FuturesUnordered};
use gpui::TestAppContext;

use super::delayed;
use crate::leak_check::LeakCheck;

fn vendor() -> (SearchStrings, CaptureContext, TemplateCache) {
    let search = SearchStrings::parse(
        Path::new("search_strings.toml"),
        r#"
[[list]]
id = "vendor"
name = "상인"
entry = [{name = "무기", strings = ["wand", "bow"]}, {name = "방어구", strings = ["helm"]}]
"#,
    )
    .unwrap();
    let context = CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (32, 24),
        scale: 1.,
    };
    let template = Template {
        entry: CalibrationEntry {
            id: "vendor".into(),
            context: context.clone(),
            rect: RectJson {
                x: 1,
                y: 1,
                width: 2,
                height: 1,
            },
            saved_at: String::new(),
        },
        image: Arc::new(Image::new(2, 1, vec![7; 8]).unwrap()),
    };
    let cache = TemplateCache([("vendor".into(), vec![Ok(template)])].into());
    (search, context, cache)
}

#[gpui::test]
async fn omni_focus_loss_drops_pending_wheel_copy_and_capture(app: &mut TestAppContext) {
    let _leaks = LeakCheck::new(app);
    let (search, context, templates) = vendor();
    let mut menu = MenuState::new(Game::Poe1);
    let mut paste = PasteState::default();
    let focus = ForegroundEpoch::default();
    let start = |menu: &mut MenuState| {
        let id = menu.begin_omni(
            focus.current(),
            OmniProfile::Immediate,
            0,
            Fallback::Search,
            None,
            Default::default(),
        );
        let targets = menu
            .prepare_detection(Ok(context.clone()), &search, &templates)
            .unwrap();
        assert_eq!(targets.len(), 1);
        id
    };
    let capture = || CaptureResult::Detected {
        list_id: "vendor".into(),
    };
    let effect = |menu: &mut MenuState| {
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            focus.current(),
            |_| unreachable!(),
            &search,
            || Ok(context.clone()),
            &templates,
        )
    };
    let done = |id| PasteOutcome::Done { id, restored: true };
    let pick = |paste: &mut PasteState| {
        paste
            .pick(Default::default(), &search, "vendor", 0)
            .unwrap()
            .unwrap()
    };

    let first = pick(&mut paste);
    assert_eq!(first.text, "wand");
    assert!(paste.outcome(done(first.id)).is_some());
    let wheel = paste.step(false).unwrap().unwrap();
    assert_eq!(wheel.text, "bow");
    let old_epoch = focus.current();
    let old = start(&mut menu);

    enum Event {
        Copy,
        Capture,
        Wheel,
        Blur,
    }
    let mut arrivals: FuturesUnordered<_> =
        [Event::Copy, Event::Capture, Event::Wheel, Event::Blur]
            .into_iter()
            .map(|event| delayed(app, move |_| event))
            .collect();
    let mut replies = 0;
    while let Some(event) = arrivals.next().await {
        let current = focus.current();
        let accepted = focus.accepts(old_epoch);
        let reply = matches!(event, Event::Copy | Event::Capture);
        match event {
            Event::Copy => assert_eq!(menu.omni_copy(old, current, None), accepted),
            Event::Capture => assert_eq!(menu.complete_capture(old, current, capture()), accepted),
            Event::Wheel => assert_eq!(paste.outcome(done(wheel.id)).is_some(), accepted),
            Event::Blur => {
                assert_eq!(menu.open.is_some(), replies == 2);
                focus.foreground(false);
                omni::on_hook_event(
                    &mut menu,
                    &mut paste,
                    HookEvent::Foreground(false),
                    &search,
                    false,
                );
            }
        }
        if reply {
            replies += 1;
            if accepted && replies == 2 {
                assert!(
                    matches!(effect(&mut menu), MenuEffect::Open(MenuRequest::Detected(id)) if id == "vendor")
                );
            } else {
                assert!(matches!(effect(&mut menu), MenuEffect::None));
            }
        }
    }
    assert!(menu.open.is_none());
    assert!(paste.pending_id().is_none());
    assert!(paste.step(false).is_none());
    assert!(paste.wheel.is_none());

    focus.foreground(true);
    let new = start(&mut menu);
    let current = focus.current();
    assert_ne!(new, old);
    assert!(!menu.complete_capture(old, current, capture()));
    assert!(!menu.complete_capture(new, old_epoch, capture()));
    assert!(!menu.omni_copy(old, current, Some("old".into())));
    assert!(menu.omni_copy(new, current, None));
    assert!(menu.complete_capture(new, current, capture()));
    assert!(
        matches!(effect(&mut menu), MenuEffect::Open(MenuRequest::Detected(id)) if id == "vendor")
    );
    let fresh = pick(&mut paste);
    assert!(paste.outcome(done(wheel.id)).is_none());
    assert_eq!(paste.pending_id(), Some(fresh.id));
    assert!(paste.outcome(done(fresh.id)).is_some());
    let step = paste.step(false).unwrap().unwrap();
    assert_eq!(step.text, "bow");
    assert!(paste.outcome(done(step.id)).is_some());
    assert!(paste.pending_id().is_none());
}
