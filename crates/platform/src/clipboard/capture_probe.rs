use std::cell::Cell;

use windows::Win32::System::Ole::{CF_ENHMETAFILE, CF_HDROP, CF_UNICODETEXT};

use super::Saved;

#[derive(Clone, Copy)]
struct State {
    stage: &'static str,
    format: Option<(u32, Option<&'static str>)>,
}

thread_local! {
    static STATE: Cell<Option<State>> = const { Cell::new(None) };
}

pub(super) fn stage(stage: &'static str) {
    STATE.with(|slot| {
        if let Some(state) = slot.get() {
            slot.set(Some(State { stage, ..state }));
        }
    });
}

pub(super) fn enumerating() {
    STATE.with(|slot| {
        if slot.get().is_some() {
            slot.set(Some(State {
                stage: "EnumClipboardFormats",
                format: None,
            }));
        }
    });
}

pub(super) fn format(id: u32, registered_name: &[u16]) {
    STATE.with(|slot| {
        let Some(state) = slot.get() else {
            return;
        };
        let name = match u16::try_from(id).ok() {
            Some(id) if id == CF_HDROP.0 => Some("CF_HDROP"),
            Some(id) if id == CF_UNICODETEXT.0 => Some("CF_UNICODETEXT"),
            Some(id) if id == CF_ENHMETAFILE.0 => Some("CF_ENHMETAFILE"),
            _ => [
                "DataObject",
                "FileContents",
                "FileGroupDescriptor",
                "FileGroupDescriptorW",
                "Ole Private Data",
                "Preferred DropEffect",
                "Shell IDList Array",
            ]
            .into_iter()
            .find(|name| name.encode_utf16().eq(registered_name.iter().copied())),
        };
        slot.set(Some(State {
            format: Some((id, name)),
            ..state
        }));
    });
}

#[test]
#[ignore = "reads the clipboard; isolated Windows session with dummy data only"]
fn diagnose_snapshot_failure() {
    assert!(
        matches!(
            std::env::var("EXILE_CLIPBOARD_DIAGNOSTIC").as_deref(),
            Ok("1")
        ),
        "set EXILE_CLIPBOARD_DIAGNOSTIC=1 only in an isolated Windows session with dummy data"
    );
    STATE.set(Some(State {
        stage: "OpenClipboard / message-only window",
        format: None,
    }));
    let result = Saved::capture_with_sequence();
    let state = STATE.take().unwrap();
    if result.is_err() {
        eprintln!(
            "snapshot failed; stage={}; format_id={:?}; format_name={}",
            state.stage,
            state.format.map(|(id, _)| id),
            state.format.and_then(|(_, name)| name).unwrap_or("-"),
        );
    } else {
        eprintln!("snapshot succeeded");
    }
}
