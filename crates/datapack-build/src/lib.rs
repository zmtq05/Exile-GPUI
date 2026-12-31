pub mod anonymize;
pub mod assets;
pub mod check;
pub mod config;
pub mod content;
pub mod convert_route;
pub mod exceptions;
pub mod hints;
pub mod layouts;
pub mod pack;
pub mod patch_server;
pub mod replay;
pub mod replay_log;
mod staging;
pub mod tables;
pub mod tree;
pub mod wiki;

fn download_agent() -> anyhow::Result<ureq::Agent> {
    Ok(ureq::Agent::config_builder()
        .user_agent(exile_core::http_identity::user_agent(env!(
            "CARGO_PKG_VERSION"
        ))?)
        .max_redirects(0)
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .build()
        .into())
}
