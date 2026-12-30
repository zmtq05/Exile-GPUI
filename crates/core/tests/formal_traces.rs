use std::{collections::BTreeMap, env, fs::File, path::PathBuf};

use serde::Serialize;

#[path = "formal_traces/log_campaign_map.rs"]
mod log_campaign_map;

#[path = "formal_traces/wheel_paste_acquire.rs"]
mod wheel_paste_acquire;

#[path = "formal_traces/slot_persistence.rs"]
mod slot_persistence;

#[path = "formal_traces/startup_datapack.rs"]
mod startup_datapack;

#[path = "formal_traces/lab_and_notices.rs"]
mod lab_and_notices;

#[path = "formal_traces/verify_settings_persistence.rs"]
mod verify_settings_persistence;

#[path = "formal_traces/verify_win32_hook_capture.rs"]
mod verify_win32_hook_capture;

#[path = "formal_traces/verify_omni_menu_paste.rs"]
mod verify_omni_menu_paste;

struct Trace {
    name: String,
    events: Vec<Event>,
}

#[derive(Serialize)]
struct Event {
    op: &'static str,
    arg: serde_json::Value,
    after: serde_json::Value,
}

impl Trace {
    fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            events: Vec::new(),
        }
    }

    fn step(&mut self, op: &'static str, arg: impl Serialize, after: impl Serialize) {
        self.events.push(Event {
            op,
            arg: serde_json::to_value(arg).unwrap(),
            after: serde_json::to_value(after).unwrap(),
        });
    }
}

fn export(skill: &str, cases: impl IntoIterator<Item = Trace>) {
    let mut traces = BTreeMap::new();
    for trace in cases {
        assert!(!trace.events.is_empty(), "empty trace {}", trace.name);
        assert!(
            traces.insert(trace.name.clone(), trace.events).is_none(),
            "duplicate trace {}",
            trace.name
        );
    }
    assert!(traces.len() >= 5, "too few {skill} traces");
    if let Some(dir) = env::var_os("EXILE_TRACE_DIR") {
        let file = File::create_new(PathBuf::from(dir).join(format!("{skill}.json"))).unwrap();
        serde_json::to_writer_pretty(file, &traces).unwrap();
    }
}
