use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::time::Duration;

use anyhow::{Context, ensure};
use serde::Deserialize;

use super::{CargoRow, LOG_TARGET, deserialize_u64};

const PAGE_ROWS: usize = 500;
const MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) struct FetchLimits {
    pages: usize,
    total_bytes: usize,
}

pub(super) const FETCH_LIMITS: FetchLimits = FetchLimits {
    pages: 1024,
    total_bytes: 128 * 1024 * 1024,
};

fn parse_cargo<T: serde::de::DeserializeOwned>(text: &str) -> anyhow::Result<Vec<T>> {
    #[derive(Deserialize)]
    struct Entry<T> {
        title: T,
    }
    #[derive(Deserialize)]
    struct Page<T> {
        cargoquery: Vec<Entry<T>>,
    }
    let value: serde_json::Value = serde_json::from_str(text)
        .context("Wiki response is not Cargo JSON (HTML is not success)")?;
    ensure!(
        value.get("error").is_none() && value.get("errors").is_none(),
        "Wiki API returned an error object"
    );
    let page: Page<T> = serde_json::from_value(value).context("Invalid Wiki Cargo response")?;
    Ok(page
        .cargoquery
        .into_iter()
        .map(|entry| entry.title)
        .collect())
}

pub fn parse_page(text: &str) -> anyhow::Result<Vec<CargoRow>> {
    parse_cargo(text)
}

fn parse_count(text: &str) -> anyhow::Result<usize> {
    #[derive(Deserialize)]
    struct Count {
        #[serde(deserialize_with = "deserialize_u64")]
        n: u64,
    }
    let counts: Vec<Count> = parse_cargo(text)?;
    ensure!(
        counts.len() == 1,
        "Wiki COUNT must return exactly one result"
    );
    usize::try_from(counts[0].n).context("Wiki COUNT exceeds this platform's range")
}

/// Wiki에 닿지 못했다(연결 실패·HTTP 오류 상태). 받은 자료의 검증 실패와 구분하는 오류 문맥이다.
#[derive(Debug)]
pub struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Wiki에 접속하지 못했습니다")
    }
}

fn request_cargo(
    agent: &ureq::Agent,
    endpoint: &str,
    ua: &str,
    fields: &str,
    offset: Option<usize>,
    byte_budget: usize,
) -> anyhow::Result<String> {
    let mut request = agent
        .get(endpoint)
        .header("User-Agent", ua)
        .query("action", "cargoquery")
        .query("format", "json")
        .query("tables", "vendor_rewards,items")
        .query("join_on", "items._pageName=vendor_rewards._pageName")
        .query("fields", fields);
    if let Some(offset) = offset {
        request = request
            .query("order_by", "vendor_rewards.act,vendor_rewards.quest_id,vendor_rewards._pageName,vendor_rewards._ID")
            .query("limit", PAGE_ROWS.to_string())
            .query("offset", offset.to_string());
    }
    let mut response = request.call().context(Unavailable)?;
    ensure!(
        response.status().is_success(),
        "Wiki HTTP status {}",
        response.status()
    );
    response
        .body_mut()
        .with_config()
        .limit(byte_budget as u64)
        .lossy_utf8(true)
        .read_to_string()
        .map_err(|error| {
            let unavailable = match &error {
                ureq::Error::Timeout(_) => true,
                ureq::Error::Io(io) => matches!(
                    io.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionReset
                        | ErrorKind::ConnectionAborted
                        | ErrorKind::BrokenPipe
                        | ErrorKind::NotConnected
                        | ErrorKind::TimedOut
                ),
                _ => false,
            };
            let error = anyhow::Error::new(error);
            if unavailable {
                error.context(Unavailable)
            } else {
                error
            }
        })
        .context("Reading Wiki response failed")
}

#[derive(Debug)]
pub(super) struct FetchedRows {
    pub(super) rows: Vec<CargoRow>,
    pub(super) server_count: usize,
    pub(super) requests: usize,
}

pub(super) fn fetch(
    endpoint: &str,
    ua: &str,
    sleep: &mut impl FnMut(Duration),
    limits: FetchLimits,
) -> anyhow::Result<FetchedRows> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    log::info!(target: LOG_TARGET, "Wiki Cargo request 1 (COUNT)");
    let count_text = request_cargo(
        &agent,
        endpoint,
        ua,
        "COUNT(*)=n",
        None,
        limits.total_bytes.min(MAX_RESPONSE_BYTES),
    )
    .context("Wiki COUNT request failed; not retried")?;
    let server_count = parse_count(&count_text)?;
    let mut remaining_bytes = limits.total_bytes - count_text.len();
    let mut rows = Vec::new();
    let mut ids = BTreeSet::new();
    for page_index in 0..limits.pages {
        ensure!(remaining_bytes != 0, "Wiki total byte limit exhausted");
        sleep(Duration::from_secs(1));
        let requests = page_index + 2;
        let offset = page_index * PAGE_ROWS;
        log::info!(target: LOG_TARGET, "Wiki Cargo request {requests} (page)");
        let text = request_cargo(&agent, endpoint, ua,
            "vendor_rewards._ID=row_id,vendor_rewards.quest_id,vendor_rewards.quest,items.metadata_id,vendor_rewards.act,vendor_rewards.class_ids,vendor_rewards.classes,vendor_rewards.npc,vendor_rewards._pageName=wiki_page",
            Some(offset), remaining_bytes.min(MAX_RESPONSE_BYTES)).with_context(|| format!("Wiki request failed at offset {offset}; not retried"))?;
        remaining_bytes -= text.len();
        let page = parse_page(&text)?;
        ensure!(
            page.len() <= PAGE_ROWS,
            "Wiki page row limit exceeded at offset {offset}"
        );
        ensure!(
            rows.len() + page.len() <= server_count,
            "Wiki row count exceeds COUNT at offset {offset}: server_count={server_count} rows={}",
            rows.len() + page.len()
        );
        if page.is_empty() {
            ensure!(
                rows.len() == server_count,
                "Wiki row count mismatch: server_count={server_count} rows={}",
                rows.len()
            );
            log::info!(
                target: LOG_TARGET, "Wiki collected: server_count={server_count} rows={} requests={requests}",
                rows.len()
            );
            return Ok(FetchedRows {
                rows,
                server_count,
                requests,
            });
        }
        for row in page {
            ensure!(
                ids.insert(row.row_id),
                "Wiki duplicate row IDs at offset {offset}: {}",
                row.row_id
            );
            rows.push(row);
        }
    }
    anyhow::bail!("Wiki page limit exhausted before the final empty page")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::test_fixtures::{expect_fixture_ok, with_server, with_server_options};
    use super::*;

    #[test]
    fn pagination_waits_one_second_and_stops_on_empty() {
        let events = Mutex::new(Vec::new());
        let second = include_str!("../../tests/fixtures/cargo_page.json")
            .replace("\"row_id\": \"1\"", "\"row_id\": \"2\"");
        let (result, requests, extra, diagnostics) = with_server(
            vec![
                (200, r#"{"cargoquery":[{"title":{"n":"2"}}]}"#.into()),
                (
                    200,
                    include_str!("../../tests/fixtures/cargo_page.json").into(),
                ),
                (200, second),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            &events,
            |url| {
                fetch(
                    url,
                    "fixture-agent",
                    &mut |duration| {
                        assert_eq!(duration, Duration::from_secs(1));
                        events.lock().unwrap().push("wait1s".into());
                    },
                    FETCH_LIMITS,
                )
            },
        );
        let fetched = expect_fixture_ok(result, &diagnostics);
        assert_eq!(
            (fetched.server_count, fetched.rows.len(), fetched.requests),
            (2, 2, 4),
            "{diagnostics}"
        );
        assert_eq!(requests.len(), 4, "{diagnostics}");
        assert_eq!(
            *events.lock().unwrap(),
            [
                "request0", "wait1s", "request1", "wait1s", "request2", "wait1s", "request3"
            ],
            "{diagnostics}"
        );
        assert_eq!(extra, 0, "{diagnostics}");
        let decode = |request: &str| {
            request
                .replace("%2C", ",")
                .replace("%3D", "=")
                .replace("%2E", ".")
                .replace("%5F", "_")
                .replace("%28", "(")
                .replace("%29", ")")
                .replace("%2A", "*")
        };
        assert!(
            decode(&requests[0]).contains("fields=COUNT(*)=n"),
            "{diagnostics}"
        );
        for request in &requests {
            let decoded = decode(request);
            assert!(
                decoded.contains("tables=vendor_rewards,items"),
                "{diagnostics}"
            );
            assert!(
                decoded.contains("join_on=items._pageName=vendor_rewards._pageName"),
                "{diagnostics}"
            );
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("user-agent: fixture-agent"),
                "{diagnostics}"
            );
        }
        for (request, offset) in requests[1..]
            .iter()
            .zip(["offset=0", "offset=500", "offset=1000"])
        {
            assert!(request.contains(offset), "missing {offset}; {diagnostics}");
            assert!(request.contains("limit=500"), "{diagnostics}");
            let decoded = decode(request);
            assert!(
                decoded.contains("order_by=vendor_rewards.act,vendor_rewards.quest_id,vendor_rewards._pageName,vendor_rewards._ID"),
                "{diagnostics}"
            );
            assert!(
                decoded.contains("vendor_rewards._pageName=wiki_page"),
                "{diagnostics}"
            );
            assert!(
                decoded.contains("vendor_rewards._ID=row_id"),
                "{diagnostics}"
            );
        }
    }

    #[test]
    fn truncated_body_is_unavailable() {
        let (result, _, _, diagnostics) = with_server_options(
            vec![(200, r#"{"cargoquery":[]}"#.into())],
            &Mutex::new(Vec::new()),
            true,
            |url| fetch(url, "fixture-agent", &mut |_| {}, FETCH_LIMITS),
        );
        let error = result.expect_err(&diagnostics);
        assert!(error.downcast_ref::<Unavailable>().is_some(), "{error:#}");
    }

    #[test]
    fn http_errors_are_unavailable_but_bad_data_is_not() {
        let (result, _, _, diagnostics) = with_server(
            vec![(403, "blocked".into())],
            &Mutex::new(Vec::new()),
            |url| fetch(url, "fixture-agent", &mut |_| {}, FETCH_LIMITS),
        );
        let error = result.expect_err(&diagnostics);
        assert!(error.downcast_ref::<Unavailable>().is_some(), "{error:#}");

        for body in ["{", r#"{"cargoquery":[]}"#] {
            let (result, _, _, diagnostics) =
                with_server(vec![(200, body.into())], &Mutex::new(Vec::new()), |url| {
                    fetch(url, "fixture-agent", &mut |_| {}, FETCH_LIMITS)
                });
            let error = result.expect_err(&diagnostics);
            assert!(error.downcast_ref::<Unavailable>().is_none(), "{error:#}");
        }
    }

    #[test]
    fn count_mismatch_and_duplicate_row_ids_fail() {
        for (count, duplicate, expected) in [
            (2, false, "row count mismatch"),
            (2, true, "duplicate row IDs"),
        ] {
            let mut responses = vec![
                (
                    200,
                    format!(r#"{{"cargoquery":[{{"title":{{"n":"{count}"}}}}]}}"#),
                ),
                (
                    200,
                    include_str!("../../tests/fixtures/cargo_page.json").into(),
                ),
            ];
            if duplicate {
                responses.push((
                    200,
                    include_str!("../../tests/fixtures/cargo_page.json").into(),
                ));
            }
            responses.push((200, r#"{"cargoquery":[]}"#.into()));
            let (result, requests, extra, diagnostics) =
                with_server(responses, &Mutex::new(Vec::new()), |url| {
                    fetch(url, "fixture-agent", &mut |_| {}, FETCH_LIMITS)
                });
            let Err(error) = result else {
                panic!("expected {expected}; {diagnostics}");
            };
            assert!(error.downcast_ref::<Unavailable>().is_none(), "{error:#}");
            assert!(error.to_string().contains(expected), "{diagnostics}");
            assert_eq!(requests.len(), 3, "{diagnostics}");
            assert_eq!(extra, 0, "{diagnostics}");
        }
    }

    #[test]
    fn overfull_wiki_pages_stop_before_waiting_or_requesting_again() {
        let fixture = include_str!("../../tests/fixtures/cargo_page.json");
        let raw: serde_json::Value = serde_json::from_str(fixture).unwrap();
        let oversized =
            serde_json::json!({"cargoquery": vec![raw["cargoquery"][0].clone(); PAGE_ROWS + 1]})
                .to_string();
        for (step, (count, page, expected)) in [
            (PAGE_ROWS + 1, oversized.as_str(), "page row limit exceeded"),
            (0, fixture, "row count exceeds COUNT"),
            (1, r#"{"cargoquery":[]}"#, "row count mismatch"),
        ]
        .into_iter()
        .enumerate()
        {
            let events = Mutex::new(Vec::new());
            let (result, requests, extra, diagnostics) = with_server(
                vec![
                    (
                        200,
                        format!(r#"{{"cargoquery":[{{"title":{{"n":{count}}}}}]}}"#),
                    ),
                    (200, page.into()),
                ],
                &events,
                |url| {
                    fetch(
                        url,
                        "fixture-agent",
                        &mut |_| events.lock().unwrap().push("wait".into()),
                        FETCH_LIMITS,
                    )
                },
            );
            let context = format!("step={step} {diagnostics}");
            let error = result.expect_err(&context);
            assert!(
                format!("{error:#}").contains(expected),
                "{context}: {error:#}"
            );
            assert_eq!(requests.len(), 2, "{context}");
            assert_eq!(extra, 0, "{context}");
            assert_eq!(
                *events.lock().unwrap(),
                ["request0", "wait", "request1"],
                "{context}"
            );
        }
    }

    #[test]
    fn wiki_page_and_total_byte_budgets_include_the_final_empty_page() {
        let count = r#"{"cargoquery":[{"title":{"n":1}}]}"#;
        let page = include_str!("../../tests/fixtures/cargo_page.json");
        let empty = r#"{"cargoquery":[]}"#;
        let used = count.len() + page.len();
        for (step, (limits, expected_requests, error)) in [
            (
                FetchLimits {
                    pages: 1,
                    total_bytes: used + empty.len(),
                },
                2,
                Some("page limit exhausted"),
            ),
            (
                FetchLimits {
                    pages: 2,
                    total_bytes: used,
                },
                2,
                Some("total byte limit exhausted"),
            ),
            (
                FetchLimits {
                    pages: 2,
                    total_bytes: used - 1,
                },
                2,
                Some("Reading Wiki response failed"),
            ),
            (
                FetchLimits {
                    pages: 2,
                    total_bytes: used + empty.len(),
                },
                3,
                None,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let bodies = [count, page, empty]
                .into_iter()
                .map(|body| (200, body.into()))
                .collect();
            let events = Mutex::new(Vec::new());
            let (result, requests, extra, diagnostics) = with_server(bodies, &events, |url| {
                fetch(
                    url,
                    "fixture-agent",
                    &mut |_| events.lock().unwrap().push("wait".into()),
                    limits,
                )
            });
            let context = format!("step={step} {diagnostics}");
            if let Some(expected) = error {
                let error = result.expect_err(&context);
                assert!(error.downcast_ref::<Unavailable>().is_none(), "{error:#}");
                assert!(
                    format!("{error:#}").contains(expected),
                    "{context}: {error:#}"
                );
            } else {
                assert_eq!(
                    result.expect(&context).requests,
                    expected_requests,
                    "{context}"
                );
            }
            assert_eq!(requests.len(), expected_requests, "{context}");
            assert_eq!(extra, 0, "{context}");
            assert_eq!(
                events
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|event| event.as_str() == "wait")
                    .count(),
                expected_requests - 1,
                "{context}"
            );
        }
    }

    #[test]
    fn request_failure_is_not_retried() {
        for (status, body, expected) in [
            (503, "unavailable", "http status: 503"),
            (
                200,
                "<html>bot challenge</html>",
                "Wiki response is not Cargo JSON",
            ),
            (
                200,
                r#"{"error":{"code":"blocked"}}"#,
                "Wiki API returned an error object",
            ),
        ] {
            let events = Mutex::new(Vec::new());
            let (result, requests, extra, diagnostics) =
                with_server(vec![(status, body.into())], &events, |url| {
                    fetch(
                        url,
                        "fixture-agent",
                        &mut |_| {
                            panic!("must not wait after failure");
                        },
                        FETCH_LIMITS,
                    )
                });
            let Err(error) = result else {
                panic!("expected {expected}; {diagnostics}");
            };
            assert!(format!("{error:#}").contains(expected), "{diagnostics}");
            assert_eq!(requests.len(), 1, "{diagnostics}");
            assert_eq!(extra, 0, "{diagnostics}");
            assert_eq!(*events.lock().unwrap(), ["request0"], "{diagnostics}");
        }
    }
}
