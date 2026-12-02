mod acquire;
mod chat_macros;
mod cheatsheets;
mod datapack_load;
mod detect;
mod diagnostic;
mod gem_links;
mod geometry;
mod guide_check;
mod guide_parse;
mod guide_sources;
mod guide_view;
mod http_identity;
mod ids;
mod input_bindings;
mod input_machine;
mod item_menu;
mod item_text;
mod lab;
mod layouts;
mod log_parse;
mod log_replay;
mod log_tail;
mod map_info;
mod map_tracker;
mod particle;
mod patch;
mod paths;
mod pob_import;
mod progress;
mod regex_gen;
mod search_strings;
mod settings;
mod slot_choices;
mod state_store;
mod timer;
mod tree_data;
mod tree_layout;
mod tree_sets;
mod tree_stage;
mod tree_version;

fn xorshift64(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}
