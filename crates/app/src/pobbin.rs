use std::{pin::pin, sync::Arc, time::Duration};

use exile_core::{
    datapack::DataPack,
    pob::{self, NetworkFailure, PobError, PobbinRef, link},
};
use futures::{
    AsyncReadExt as _,
    future::{Either, select},
};
use gpui::BackgroundExecutor;
use http_client::{AsyncBody, HttpClient, StatusCode};

use crate::slots::ImportedPob;

const RAW_LIMIT: usize = 2 * 1024 * 1024;

/// Fetch only the raw response, bounding both its lifetime and bytes consumed.
///
/// The deadline covers sending the request and reading its entire body. Neither
/// operation is detached, so timeout or caller cancellation drops pending I/O.
pub async fn fetch_raw(
    client: Arc<dyn HttpClient>,
    reference: &PobbinRef,
    executor: &BackgroundExecutor,
) -> Result<String, PobError> {
    fetch_raw_url(client, &link::raw_url(reference), executor).await
}

pub(crate) async fn fetch_raw_url(
    client: Arc<dyn HttpClient>,
    url: &str,
    executor: &BackgroundExecutor,
) -> Result<String, PobError> {
    let request = pin!(async {
        let response = client
            .get(url, AsyncBody::empty(), false)
            .await
            .map_err(|_| PobError::Network(NetworkFailure::Transport))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(PobError::NotFound);
        }
        if !status.is_success() {
            return Err(PobError::Network(NetworkFailure::Http(status.as_u16())));
        }
        let mut bytes = Vec::new();
        response
            .into_body()
            .take((RAW_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| PobError::Network(NetworkFailure::Transport))?;
        if bytes.len() > RAW_LIMIT {
            return Err(PobError::TooLarge { limit: RAW_LIMIT });
        }
        String::from_utf8(bytes).map_err(|_| PobError::Network(NetworkFailure::Transport))
    });
    let deadline = executor.timer(Duration::from_secs(10));
    match select(request, deadline).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => Err(PobError::Network(NetworkFailure::Timeout)),
    }
}

/// Acquire links through the registered client and parse all exports off-thread.
///
/// The caller retains this future's Task and applies the result only through its
/// Session ImportToken. Saved raw restoration does not use this network path.
pub async fn import_text(
    text: String,
    pack: Arc<DataPack>,
    client: Arc<dyn HttpClient>,
    executor: BackgroundExecutor,
) -> Result<ImportedPob, PobError> {
    let input = text.trim();
    let raw = if let Some(reference) = parse_pasted_link(input) {
        fetch_raw(client, &reference, &executor).await?
    } else if looks_like_url(input) {
        return Err(PobError::InvalidLink);
    } else {
        text
    };
    executor
        .spawn(async move {
            let pob = pob::parse(&raw, &pack)?;
            Ok(ImportedPob { raw, pob })
        })
        .await
}

fn parse_pasted_link(input: &str) -> Option<PobbinRef> {
    let (path, fragment) = input.split_once('#').unwrap_or((input, ""));
    if fragment.contains(char::is_whitespace) {
        return None;
    }
    match bare_pobbin_path(path) {
        Some(path) if path.contains(char::is_whitespace) => None,
        Some(path) => link::parse_pobbin_url(&format!("https://pobb.in/{path}")),
        None => link::parse_pobbin_url(path),
    }
}

fn bare_pobbin_path(input: &str) -> Option<&str> {
    const PREFIX: &str = "pobb.in/";
    let (prefix, path) = input.split_at_checked(PREFIX.len())?;
    prefix.eq_ignore_ascii_case(PREFIX).then_some(path)
}

fn looks_like_url(input: &str) -> bool {
    input.starts_with("//")
        || input.starts_with("www.")
        || bare_pobbin_path(input).is_some()
        || input.split_once(':').is_some_and(|(scheme, _)| {
            scheme
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
                && scheme
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        })
}
