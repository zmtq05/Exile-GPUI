use datapack_build::exceptions::Exceptions;
use datapack_build::wiki::{CargoRow, WikiReport, map_rows, parse_page};
use datapack_build::{config, exceptions};
use exile_core::datapack::{Classes, Gems, Names, QuestRewards};

// Compile the module here so module-private HTTP/clock tests run under this focused target,
// without exposing a product transport interface merely for tests.
#[allow(dead_code)]
mod offline {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/wiki.rs"));

    use std::io::{self, Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, mpsc};
    use std::time::Instant;

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Temp(std::path::PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "exile-wiki-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn write_shop_table(build: &Path) {
        let path = build.join("raw/fixture/tables/English/NPCs.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, include_str!("fixtures/npc_shops.json")).unwrap();
    }

    pub(super) fn shops() -> BTreeMap<String, u8> {
        load_npc_shops(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/npc_shops.json"))
            .unwrap()
    }

    #[test]
    fn npc_shop_source_is_required_and_requires_the_column() {
        let temp = Temp::new();
        let path = temp.0.join("NPCs.json");
        assert!(load_npc_shops(&path).is_err());
        std::fs::write(&path, r#"[{"Id":"Metadata/NPC/Act3/ClarissaTown"}]"#).unwrap();
        assert!(load_npc_shops(&path).is_err());
        std::fs::write(
            &path,
            r#"[{"Id":"Metadata/NPC/Act3/ClarissaTown","ShopSet":null}]"#,
        )
        .unwrap();
        assert!(load_npc_shops(&path).unwrap().is_empty());
        assert_eq!(shops()["Metadata/NPC/Act3/ClarissaTown"], 3);
        assert!(!shops().contains_key("Metadata/NPC/Act3/ClarissaSlums"));
        assert!(!shops().contains_key("Metadata/NPC/Epilogue/Lilly"));
    }

    const SOCKET_TIMEOUT: Duration = Duration::from_secs(2);

    #[derive(Default)]
    struct ServerTrace {
        requests: Vec<String>,
        extra: usize,
        events: Vec<String>,
        first_os_error: Option<i32>,
        failed: bool,
    }

    impl ServerTrace {
        fn stage(&mut self, sequence: usize, stage: &str) {
            self.events.push(format!("request{sequence} {stage}"));
        }

        fn io_error(&mut self, sequence: usize, stage: &str, error: &io::Error) {
            self.first_os_error = self.first_os_error.or(error.raw_os_error());
            self.stage(sequence, &format!("{stage}: {error} ({:?})", error.kind()));
        }

        fn serve(
            &mut self,
            listener: TcpListener,
            responses: Vec<(u16, String)>,
            requests_and_waits: &Mutex<Vec<String>>,
            done: mpsc::Receiver<()>,
        ) {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut responses = responses.into_iter();
            let mut client_done = false;
            let mut sequence = 0;
            loop {
                let poll_in = match listener.accept() {
                    Ok((mut stream, _)) => {
                        self.stage(sequence, "accept");
                        let (status, body) = responses.next().unwrap_or_else(|| {
                            self.extra += 1;
                            (500, "unexpected request".into())
                        });
                        self.serve_request(
                            &mut stream,
                            sequence,
                            status,
                            &body,
                            requests_and_waits,
                        );
                        drop(stream);
                        self.stage(sequence, "close");
                        sequence += 1;
                        // Keep listening even after a failed exchange. Closing this stream
                        // lets the client finish while the listener awaits its done signal.
                        continue;
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        Duration::from_millis(2)
                    }
                    Err(error) => {
                        self.io_error(sequence, "accept failed", &error);
                        self.failed = true;
                        deadline.saturating_duration_since(Instant::now())
                    }
                };
                if client_done {
                    // Accept once more after the signal so pending requests still count.
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                match done.recv_timeout(poll_in.min(remaining)) {
                    Ok(()) => client_done = true,
                    Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        self.stage(sequence, "accept deadline elapsed before client completion");
                        self.failed = true;
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        self.stage(sequence, "client completion channel disconnected");
                        self.failed = true;
                        break;
                    }
                }
            }
            drop(listener);
            let closure = if client_done {
                "client complete; listener closed"
            } else {
                "listener closed without client completion"
            };
            self.events.push(closure.into());
        }

        fn serve_request(
            &mut self,
            stream: &mut TcpStream,
            sequence: usize,
            status: u16,
            body: &str,
            requests_and_waits: &Mutex<Vec<String>>,
        ) {
            let mut stage = "configure socket";
            let response = (|| -> io::Result<()> {
                // Windows inherits the listener's nonblocking mode on accept.
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
                stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;

                stage = "read headers";
                self.stage(sequence, stage);
                let mut headers = Vec::new();
                let mut byte = [0];
                while !headers.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte)?;
                    headers.push(byte[0]);
                }
                self.requests.push(String::from_utf8(headers).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "non-UTF-8 request headers")
                })?);
                stage = "record request";
                requests_and_waits
                    .lock()
                    .map_err(|_| io::Error::other("request order mutex poisoned"))?
                    .push(format!("request{sequence}"));

                stage = "write response";
                self.stage(sequence, stage);
                let response = format!(
                    "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes())?;

                stage = "shutdown(Write)";
                self.stage(sequence, stage);
                stream.shutdown(Shutdown::Write)
            })();
            if let Err(error) = response {
                self.io_error(sequence, stage, &error);
                self.failed = true;
                return;
            }

            self.stage(sequence, "drain peer EOF");
            // The response has been sent. Record what teardown did without
            // treating a missing FIN or a late socket error as the client failure.
            match drain_peer_eof(stream) {
                Ok(true) => self.stage(sequence, "peer EOF confirmed"),
                Ok(false) => {
                    self.stage(sequence, "peer EOF drain deadline elapsed (not confirmed)")
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    self.io_error(sequence, "peer EOF read timed out (not confirmed)", &error);
                }
                Err(error) => self.io_error(sequence, "peer EOF drain error", &error),
            }
        }
    }

    fn drain_peer_eof(stream: &mut TcpStream) -> io::Result<bool> {
        let deadline = Instant::now() + SOCKET_TIMEOUT;
        let mut discard = [0; 1024];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            stream.set_read_timeout(Some(remaining))?;
            match stream.read(&mut discard) {
                Ok(0) => return Ok(true),
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn first_client_os_error(error: &anyhow::Error) -> Option<i32> {
        // ureq::Error does not expose its inner I/O error via Error::source.
        error.chain().find_map(|mut cause| {
            loop {
                if let Some(ureq::Error::Io(inner)) = cause.downcast_ref::<ureq::Error>() {
                    cause = inner;
                } else {
                    let io = cause.downcast_ref::<io::Error>()?;
                    if let Some(code) = io.raw_os_error() {
                        return Some(code);
                    }
                    cause = io.get_ref()?;
                }
            }
        })
    }

    fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
        if let Some(message) = payload.downcast_ref::<String>() {
            message
        } else {
            payload
                .downcast_ref::<&str>()
                .copied()
                .unwrap_or("unknown panic")
        }
    }

    fn with_server<T>(
        responses: Vec<(u16, String)>,
        events: &Mutex<Vec<String>>,
        client: impl FnOnce(&str) -> anyhow::Result<T>,
    ) -> (anyhow::Result<T>, Vec<String>, usize, String) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binding fixture listener");
        listener
            .set_nonblocking(true)
            .expect("configuring fixture listener");
        let endpoint = format!("http://{}/api.php", listener.local_addr().unwrap());
        let (finish, done) = mpsc::channel();
        let mut server = ServerTrace::default();
        let (result, joined) = std::thread::scope(|scope| {
            let trace = &mut server;
            let worker = scope.spawn(move || trace.serve(listener, responses, events, done));
            let result = panic::catch_unwind(AssertUnwindSafe(|| client(&endpoint)));
            // The safety deadline may have elapsed before the client returned.
            let _ = finish.send(());
            (result, worker.join())
        });

        if let Err(payload) = joined {
            server
                .events
                .push(format!("server panicked: {}", panic_message(&*payload)));
            server.failed = true;
        }
        let (client_status, client_os_error) = match &result {
            Ok(Ok(_)) => ("client succeeded".into(), None),
            Ok(Err(error)) => (
                format!("client failed: {error:#}"),
                first_client_os_error(error),
            ),
            Err(payload) => (
                format!("client panicked: {}", panic_message(&**payload)),
                None,
            ),
        };
        let os_error =
            |code: Option<i32>| code.map_or_else(|| "none".into(), |code| code.to_string());
        let diagnostics = format!(
            "{client_status}; first client OS error: {}; first server OS error: {}; server trace: {}",
            os_error(client_os_error),
            os_error(server.first_os_error),
            server.events.join(" -> ")
        );
        assert!(!server.failed, "{diagnostics}");
        let result = result.unwrap_or_else(|_| panic!("{diagnostics}"));
        (result, server.requests, server.extra, diagnostics)
    }

    fn expect_fixture_ok<T, E: std::fmt::Display>(result: Result<T, E>, diagnostics: &str) -> T {
        result.unwrap_or_else(|error| panic!("{error}; {diagnostics}"))
    }

    fn connect_fixture(url: &str) -> io::Result<TcpStream> {
        let address = url
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        let stream = TcpStream::connect(address)?;
        stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
        Ok(stream)
    }

    #[test]
    fn local_fixture_half_closes_and_joins_after_client_error() {
        let (result, requests, extra, diagnostics) = with_server(
            vec![(200, "response fixture".into()), (500, "unused".into())],
            &Mutex::new(Vec::new()),
            |url| -> anyhow::Result<()> {
                let mut stream = connect_fixture(url)?;
                stream.write_all(
                    b"GET /api.php HTTP/1.1\r\nContent-Length: 12\r\n\r\nprivate-body",
                )?;
                let mut response = String::new();
                stream.read_to_string(&mut response)?;
                assert!(response.ends_with("\r\n\r\nresponse fixture"));
                Err(ureq::Error::Io(io::Error::from_raw_os_error(10054)))
                    .context("synthetic client error")
            },
        );
        assert!(result.is_err(), "{diagnostics}");
        assert_eq!(requests.len(), 1, "{diagnostics}");
        assert_eq!(extra, 0, "{diagnostics}");
        for expected in [
            "first client OS error: 10054",
            "first server OS error: none",
            "request0 peer EOF confirmed",
            "request0 close",
            "client complete; listener closed",
        ] {
            assert!(diagnostics.contains(expected), "{diagnostics}");
        }
        assert!(!diagnostics.contains("private-body"));
    }

    #[test]
    fn local_fixture_keeps_listening_after_server_failure_until_client_completion() {
        let panic = std::panic::catch_unwind(|| {
            let _ = with_server(
                vec![(200, "unused".into()), (200, "second response".into())],
                &Mutex::new(Vec::new()),
                |url| -> anyhow::Result<()> {
                    let mut incomplete = connect_fixture(url)?;
                    incomplete.write_all(b"GET /api.php HTTP/1.1\r\n")?;
                    incomplete.shutdown(Shutdown::Write)?;
                    assert_eq!(incomplete.read(&mut [0])?, 0, "failed stream stayed open");

                    // The failed stream is closed, but the listener must still be usable
                    // while the client is inside this closure and has not signaled done.
                    let mut next = connect_fixture(url)?;
                    next.write_all(b"GET /api.php HTTP/1.1\r\n\r\n")?;
                    next.shutdown(Shutdown::Write)?;
                    let mut response = String::new();
                    next.read_to_string(&mut response)?;
                    assert!(response.ends_with("\r\n\r\nsecond response"));
                    Ok(())
                },
            );
        })
        .unwrap_err();
        let message = panic.downcast_ref::<String>().unwrap();
        for expected in [
            "client succeeded",
            "request0 read headers:",
            "request0 close -> request1 accept",
            "request1 close -> client complete; listener closed",
        ] {
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn local_fixture_joins_after_client_panic() {
        let panic = std::panic::catch_unwind(|| {
            let _ = with_server(
                vec![(200, "unused".into())],
                &Mutex::new(Vec::new()),
                |_| -> anyhow::Result<()> { panic!("synthetic client panic") },
            );
        })
        .unwrap_err();
        let message = panic.downcast_ref::<String>().unwrap();
        assert!(
            message.contains("client panicked: synthetic client panic"),
            "{message}"
        );
        assert!(
            message.contains("client complete; listener closed"),
            "{message}"
        );
    }

    #[test]
    fn fetched_at_formats_fixed_epochs_as_utc_rfc3339() {
        for (epoch, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (86_399, "1970-01-01T23:59:59Z"),
            (86_400, "1970-01-02T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_709_164_800, "2024-02-29T00:00:00Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
            (253_402_300_799, "9999-12-31T23:59:59Z"),
        ] {
            assert_eq!(utc_rfc3339(epoch).unwrap(), expected);
        }
        assert!(utc_rfc3339(253_402_300_800).is_err());
    }
    #[test]
    fn pagination_waits_one_second_and_stops_on_empty() {
        let events = Mutex::new(Vec::new());
        let second = include_str!("fixtures/cargo_page.json")
            .replace("\"row_id\": \"1\"", "\"row_id\": \"2\"");
        let (result, requests, extra, diagnostics) = with_server(
            vec![
                (200, r#"{"cargoquery":[{"title":{"n":"2"}}]}"#.into()),
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, second),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            &events,
            |url| {
                fetch(url, "fixture-agent", &mut |duration| {
                    assert_eq!(duration, Duration::from_secs(1));
                    events.lock().unwrap().push("wait1s".into());
                })
            },
        );
        let fetched = expect_fixture_ok(result, &diagnostics);
        assert_eq!(
            (
                fetched.server_count,
                fetched.rows.len(),
                fetched.duplicate_rows,
                fetched.requests
            ),
            (2, 2, 0, 4),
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
                (200, include_str!("fixtures/cargo_page.json").into()),
            ];
            if duplicate {
                responses.push((200, include_str!("fixtures/cargo_page.json").into()));
            }
            responses.push((200, r#"{"cargoquery":[]}"#.into()));
            let (result, requests, extra, diagnostics) =
                with_server(responses, &Mutex::new(Vec::new()), |url| {
                    fetch(url, "fixture-agent", &mut |_| {})
                });
            let Err(error) = result else {
                panic!("expected {expected}; {diagnostics}");
            };
            assert!(error.to_string().contains(expected), "{diagnostics}");
            assert_eq!(
                requests.len(),
                if duplicate { 4 } else { 3 },
                "{diagnostics}"
            );
            assert_eq!(extra, 0, "{diagnostics}");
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
                    fetch(url, "fixture-agent", &mut |_| {
                        panic!("must not wait after failure");
                    })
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
    #[test]
    fn incomplete_fetch_keeps_previous_vendor() {
        let temp = Temp::new();
        let build = temp.0.join("build");
        let game = build.join("pack-staging/fixture/game");
        let vendor = build.join("pack-staging/fixture/vendor");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&vendor).unwrap();
        let (names, gems, rewards) = super::data();
        for (file, value) in [
            ("names.json", serde_json::to_vec(&names).unwrap()),
            ("gems.json", serde_json::to_vec(&gems).unwrap()),
            ("quest_rewards.json", serde_json::to_vec(&rewards).unwrap()),
        ] {
            std::fs::write(game.join(file), value).unwrap();
        }
        write_shop_table(&build);
        std::fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
        std::fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
        std::fs::write(vendor.join("vendor_rewards.ko.json"), "previous rewards").unwrap();
        std::fs::write(vendor.join("LICENSE-vendor-data"), "previous license").unwrap();
        let cfg = crate::config::BuildConfig {
            patch: "fixture".into(),
            tree_tags: vec![],
            exile_leveling_commit: "fixture".into(),
            client_strings: vec![],
        };
        let (result, requests, extra, diagnostics) = with_server(
            vec![
                (200, r#"{"cargoquery":[{"title":{"n":"1"}}]}"#.into()),
                (200, include_str!("fixtures/cargo_page.json").into()),
                (500, "failure".into()),
            ],
            &Mutex::new(Vec::new()),
            |url| run_with(&build, &temp.0, &cfg, url, "fixture-time", &mut |_| {}),
        );
        let Err(error) = result else {
            panic!("expected the fixture's HTTP 500; {diagnostics}");
        };
        assert!(
            matches!(
                error.downcast_ref::<ureq::Error>(),
                Some(ureq::Error::StatusCode(500))
            ),
            "{diagnostics}"
        );
        assert_eq!(requests.len(), 3, "{diagnostics}");
        assert_eq!(extra, 0, "{diagnostics}");
        assert_eq!(
            expect_fixture_ok(
                std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")),
                &diagnostics
            ),
            "previous rewards",
            "{diagnostics}"
        );
        assert_eq!(
            expect_fixture_ok(
                std::fs::read_to_string(vendor.join("LICENSE-vendor-data")),
                &diagnostics
            ),
            "previous license",
            "{diagnostics}"
        );
        assert!(
            !build.join("wiki/fixture/report.json").exists(),
            "{diagnostics}"
        );

        // A later complete fetch replaces both vendor files together and emits provenance.
        let (result, requests, extra, diagnostics) = with_server(
            vec![
                (200, r#"{"cargoquery":[{"title":{"n":"1"}}]}"#.into()),
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            &Mutex::new(Vec::new()),
            |url| run_with(&build, &temp.0, &cfg, url, "fixture-time", &mut |_| {}),
        );
        let report = expect_fixture_ok(result, &diagnostics);
        assert_eq!(requests.len(), 3, "{diagnostics}");
        for request in requests {
            assert!(
                request
                    .lines()
                    .any(|line| line.eq_ignore_ascii_case("User-Agent: Exile-GPUI/0.1.0")),
                "{diagnostics}"
            );
        }
        assert_eq!(extra, 0, "{diagnostics}");
        assert_eq!(
            (report.rows, report.wiki_gems, report.matched_gems),
            (1, 1, 1),
            "{diagnostics}"
        );
        let bytes = expect_fixture_ok(
            std::fs::read(vendor.join("vendor_rewards.ko.json")),
            &diagnostics,
        );
        let saved: exile_core::datapack::VendorRewards =
            expect_fixture_ok(serde_json::from_slice(&bytes), &diagnostics);
        assert_eq!(saved.rewards.len(), 1, "{diagnostics}");
        assert_eq!(saved.fetched_at, "fixture-time", "{diagnostics}");
        assert_eq!(saved.license, "CC BY-NC-SA 3.0", "{diagnostics}");
        assert_eq!(
            saved.source, "https://www.poewiki.net/w/api.php",
            "{diagnostics}"
        );
        assert!(saved.unresolved.is_empty(), "{diagnostics}");
        let notice = expect_fixture_ok(
            std::fs::read_to_string(vendor.join("LICENSE-vendor-data")),
            &diagnostics,
        );
        for expected in [
            "CC BY-NC-SA 3.0",
            "https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode",
            "https://www.poewiki.net/wiki/Project:Copyrights",
            "fixture-time",
            "Transformation:",
        ] {
            assert!(
                notice.contains(expected),
                "missing {expected}; {diagnostics}"
            );
        }
        let bytes = expect_fixture_ok(
            std::fs::read(build.join("wiki/fixture/report.json")),
            &diagnostics,
        );
        let report: serde_json::Value =
            expect_fixture_ok(serde_json::from_slice(&bytes), &diagnostics);
        assert_eq!(report["rows"], 1, "{diagnostics}");
        assert_eq!(
            report["vendor"]["rewards"][0]["gem"], "Metadata/Items/Gems/FixtureA",
            "{diagnostics}"
        );
        assert_eq!(
            expect_fixture_ok(std::fs::read_dir(vendor.parent().unwrap()), &diagnostics).count(),
            2,
            "{diagnostics}"
        );
    }
    #[cfg(windows)]
    #[test]
    fn vendor_replacement_failure_preserves_existing_report() {
        use std::os::windows::fs::OpenOptionsExt;

        let temp = Temp::new();
        let build = temp.0.join("build");
        let game = build.join("pack-staging/fixture/game");
        let vendor = build.join("pack-staging/fixture/vendor");
        let report = build.join("wiki/fixture/report.json");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::create_dir_all(report.parent().unwrap()).unwrap();
        let (names, gems, rewards) = super::data();
        for (file, value) in [
            ("names.json", serde_json::to_vec(&names).unwrap()),
            ("gems.json", serde_json::to_vec(&gems).unwrap()),
            ("quest_rewards.json", serde_json::to_vec(&rewards).unwrap()),
        ] {
            std::fs::write(game.join(file), value).unwrap();
        }
        write_shop_table(&build);
        std::fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
        std::fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
        std::fs::write(vendor.join("vendor_rewards.ko.json"), "previous rewards").unwrap();
        std::fs::write(vendor.join("LICENSE-vendor-data"), "previous license").unwrap();
        std::fs::write(&report, "previous report").unwrap();
        // FILE_FLAG_BACKUP_SEMANTICS permits opening a directory; withholding sharing
        // makes the real vendor rename fail on Windows without a product filesystem hook.
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .custom_flags(0x02000000)
            .open(&vendor)
            .unwrap();
        let cfg = crate::config::BuildConfig {
            patch: "fixture".into(),
            tree_tags: vec![],
            exile_leveling_commit: "fixture".into(),
            client_strings: vec![],
        };
        let (result, requests, extra, diagnostics) = with_server(
            vec![
                (200, r#"{"cargoquery":[{"title":{"n":"1"}}]}"#.into()),
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            &Mutex::new(Vec::new()),
            |url| {
                run_with(
                    &build,
                    &temp.0,
                    &cfg,
                    url,
                    "2026-11-17T00:00:00Z",
                    &mut |_| {},
                )
            },
        );
        drop(lock);
        let Err(error) = result else {
            panic!("expected the directory lock to prevent replacement; {diagnostics}");
        };
        assert!(error.downcast_ref::<io::Error>().is_some(), "{diagnostics}");
        assert_eq!(requests.len(), 3, "{diagnostics}");
        assert_eq!(extra, 0, "{diagnostics}");
        assert_eq!(
            expect_fixture_ok(std::fs::read_to_string(&report), &diagnostics),
            "previous report",
            "{diagnostics}"
        );
        assert_eq!(
            expect_fixture_ok(
                std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")),
                &diagnostics
            ),
            "previous rewards",
            "{diagnostics}"
        );
        assert_eq!(
            expect_fixture_ok(
                std::fs::read_to_string(vendor.join("LICENSE-vendor-data")),
                &diagnostics
            ),
            "previous license",
            "{diagnostics}"
        );
        assert_eq!(
            expect_fixture_ok(std::fs::read_dir(vendor.parent().unwrap()), &diagnostics).count(),
            2,
            "{diagnostics}"
        );
        assert_eq!(
            expect_fixture_ok(std::fs::read_dir(report.parent().unwrap()), &diagnostics).count(),
            1,
            "{diagnostics}"
        );
    }

    #[test]
    fn p05_match_rate_below_threshold_preserves_existing_vendor_and_report() {
        let temp = Temp::new();
        let build = temp.0.join("build");
        let game = build.join("pack-staging/fixture/game");
        let vendor = build.join("pack-staging/fixture/vendor");
        let report_path = build.join("wiki/fixture/report.json");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::create_dir_all(report_path.parent().unwrap()).unwrap();
        let (names, gems, rewards) = super::data();
        for (file, value) in [
            ("names.json", serde_json::to_vec(&names).unwrap()),
            ("gems.json", serde_json::to_vec(&gems).unwrap()),
            ("quest_rewards.json", serde_json::to_vec(&rewards).unwrap()),
        ] {
            std::fs::write(game.join(file), value).unwrap();
        }
        write_shop_table(&build);
        std::fs::create_dir_all(temp.0.join("tools/datapack")).unwrap();
        std::fs::write(temp.0.join("tools/datapack/exceptions.toml"), "").unwrap();
        std::fs::write(vendor.join("vendor_rewards.ko.json"), "previous rewards").unwrap();
        std::fs::write(vendor.join("LICENSE-vendor-data"), "previous license").unwrap();
        std::fs::write(&report_path, "previous report").unwrap();
        let cfg = crate::config::BuildConfig {
            patch: "fixture".into(),
            tree_tags: vec![],
            exile_leveling_commit: "fixture".into(),
            client_strings: vec![],
        };
        let unmatched = include_str!("fixtures/cargo_page.json")
            .replace("\"row_id\": \"1\"", "\"row_id\": \"2\"")
            .replace(
                "Metadata/Items/Gems/FixtureA",
                "Metadata/Items/Gems/UnknownGem",
            );
        let (result, requests, extra, diagnostics) = with_server(
            vec![
                (200, r#"{"cargoquery":[{"title":{"n":"2"}}]}"#.into()),
                (200, include_str!("fixtures/cargo_page.json").into()),
                (200, unmatched),
                (200, r#"{"cargoquery":[]}"#.into()),
            ],
            &Mutex::new(Vec::new()),
            |url| run_with(&build, &temp.0, &cfg, url, "fixture-time", &mut |_| {}),
        );
        let Err(error) = result else {
            panic!("expected P0-5 failure for 50% match rate; {diagnostics}");
        };
        let message = error.to_string();
        assert!(message.contains("matched_gems=1/2"), "{message}");
        assert!(message.contains("50.00%"), "{message}");
        assert_eq!(requests.len(), 4, "{diagnostics}");
        assert_eq!(extra, 0, "{diagnostics}");
        assert_eq!(
            std::fs::read_to_string(vendor.join("vendor_rewards.ko.json")).unwrap(),
            "previous rewards"
        );
        assert_eq!(
            std::fs::read_to_string(vendor.join("LICENSE-vendor-data")).unwrap(),
            "previous license"
        );
        assert_eq!(
            std::fs::read_to_string(&report_path).unwrap(),
            "previous report"
        );
    }
}
fn data() -> (Names, Gems, QuestRewards) {
    let mut names: Names = serde_json::from_value(serde_json::json!({
        "WorldAreas": {}, "Quest": {"q1":{"en":"Fixture quest","ko":"시험","act":1}, "q2":{"en":"Split quest","ko":"분할","act":1}},
        "NPCs": {"npc1":{"en":"Fixture vendor","ko":"상인"},"npc2":{"en":"Split fixture vendor","ko":"상인"}},
        "BaseItemTypes": {"Metadata/Items/Gems/FixtureA":{"en":"Fixture A","ko":"시험 A"},"Metadata/Items/Gems/FixtureB":{"en":"Fixture B","ko":"시험 B"}},
        "ItemClasses": {}, "Characters": {}, "Ascendancy": {}, "MonsterVarieties": {}, "ClientStrings": {}
    })).unwrap();
    for (code, name) in [
        ("Str", "Marauder"),
        ("Dex", "Ranger"),
        ("Int", "Witch"),
        ("StrDex", "Duelist"),
        ("StrInt", "Templar"),
        ("DexInt", "Shadow"),
        ("StrDexInt", "Scion"),
    ] {
        names.characters.insert(
            format!("Metadata/Characters/{code}/{code}").as_str().into(),
            exile_core::datapack::NameEntry {
                en: name.into(),
                ko: "시험".into(),
            },
        );
    }
    let gems = serde_json::from_value(serde_json::json!({
        "Metadata/Items/Gems/FixtureA":{"support":false,"vaal":false,"required_level":1},
        "Metadata/Items/Gems/FixtureB":{"support":true,"vaal":false,"required_level":1}
    }))
    .unwrap();
    let rewards = serde_json::from_value(serde_json::json!({"offers":{
        "offer1":{"quest":"q1","npcs":["npc1"],"choices":[]},
        "split-offer":{"quest":"q2","npcs":["npc2"],"choices":[]}
    }}))
    .unwrap();
    (names, gems, rewards)
}
fn row() -> CargoRow {
    parse_page(include_str!("fixtures/cargo_page.json"))
        .unwrap()
        .remove(0)
}
fn map(rows: &[CargoRow], exceptions: &Exceptions) -> WikiReport {
    let (names, gems, rewards) = data();
    map_rows(
        rows,
        &names,
        &gems,
        &rewards,
        &offline::shops(),
        exceptions,
        "2026-11-17T00:00:00Z",
    )
}
#[test]
fn class_codes_map_to_character_ids() {
    for (code, name, want) in [
        ("Str", "Marauder", "Metadata/Characters/Str/Str"),
        ("Dex", "Ranger", "Metadata/Characters/Dex/Dex"),
        ("Int", "Witch", "Metadata/Characters/Int/Int"),
        ("StrDex", "Duelist", "Metadata/Characters/StrDex/StrDex"),
        ("StrInt", "Templar", "Metadata/Characters/StrInt/StrInt"),
        ("DexInt", "Shadow", "Metadata/Characters/DexInt/DexInt"),
        (
            "StrDexInt",
            "Scion",
            "Metadata/Characters/StrDexInt/StrDexInt",
        ),
    ] {
        let mut r = row();
        r.class_ids = code.into();
        r.classes = name.into();
        let report = map(&[r], &Exceptions::default());
        assert_eq!(
            report.vendor.rewards[0].classes,
            Classes::List(vec![want.into()])
        );
    }
    let mut r = row();
    r.class_ids = "Int,Str,Int".into();
    r.classes = "Marauder,Witch".into();
    assert_eq!(
        map(&[r], &Exceptions::default()).vendor.rewards[0].classes,
        Classes::List(vec![
            "Metadata/Characters/Int/Int".into(),
            "Metadata/Characters/Str/Str".into()
        ])
    );
}
#[test]
fn empty_class_ids_means_all() {
    let mut r = row();
    r.class_ids.clear();
    r.classes.clear();
    assert_eq!(
        map(&[r], &Exceptions::default()).vendor.rewards[0].classes,
        Classes::All
    );
}

#[test]
fn observed_paired_null_classes_mean_all() {
    // One game-data row from the owner-approved 2026-11-17 Cargo page capture.
    let rows = parse_page(include_str!("fixtures/cargo_null_classes.json")).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].wiki_page, "Clarity");
    assert!(rows[0].class_ids.is_empty());
    assert!(rows[0].classes.is_empty());
    let mut fixture = row();
    fixture.class_ids.clone_from(&rows[0].class_ids);
    fixture.classes.clone_from(&rows[0].classes);
    let report = map(&[fixture], &Exceptions::default());
    assert!(report.vendor.unresolved.is_empty());
    assert_eq!(report.vendor.rewards[0].classes, Classes::All);
}

#[test]
fn one_sided_null_class_restrictions_remain_unresolved() {
    for field in ["class ids", "classes"] {
        let mut page: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/cargo_page.json")).unwrap();
        page["cargoquery"][0]["title"]["class ids"] = "Int".into();
        page["cargoquery"][0]["title"]["classes"] = "Witch".into();
        page["cargoquery"][0]["title"][field] = serde_json::Value::Null;
        let rows = parse_page(&page.to_string()).unwrap();
        let report = map(&rows, &Exceptions::default());
        assert!(report.vendor.rewards.is_empty(), "{field}");
        assert_eq!(report.vendor.unresolved.len(), 1, "{field}");
        assert!(report.vendor.unresolved[0].reason.contains("class"));
    }
}

#[test]
fn null_required_fields_are_unresolved_not_dropped() {
    for (field, reason) in [
        ("quest id", "missing required quest_id"),
        ("npc", "missing required npc"),
        ("act", "missing required act"),
    ] {
        let mut page: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/cargo_page.json")).unwrap();
        page["cargoquery"][0]["title"][field] = serde_json::Value::Null;
        let rows = parse_page(&page.to_string()).unwrap();
        let report = map(&rows, &Exceptions::default());
        assert_eq!(report.rows, 1);
        assert!(report.vendor.rewards.is_empty(), "{field}");
        assert_eq!(report.vendor.unresolved.len(), 1, "{field}");
        assert!(
            report.vendor.unresolved[0].reason.contains(reason),
            "{field}"
        );
    }
}

#[test]
fn null_metadata_uses_title_fallback() {
    let mut page: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/cargo_page.json")).unwrap();
    page["cargoquery"][0]["title"]["metadata id"] = serde_json::Value::Null;
    page["cargoquery"][0]["title"]["wiki_page"] = "Fixture B".into();
    let rows = parse_page(&page.to_string()).unwrap();
    let report = map(&rows, &Exceptions::default());
    assert!(report.vendor.unresolved.is_empty());
    assert_eq!(
        report.vendor.rewards[0].gem.as_str(),
        "Metadata/Items/Gems/FixtureB"
    );
}
#[test]
fn class_name_mismatch_is_unresolved() {
    let mut r = row();
    r.classes = "Witch".into();
    let report = map(&[r], &Exceptions::default());
    assert!(report.vendor.rewards.is_empty());
    assert_eq!(report.vendor.unresolved.len(), 1);
    assert!(report.vendor.unresolved[0].reason.contains("class"));
}
#[test]
fn metadata_id_wins_over_page_name() {
    let mut r = row();
    r.wiki_page = "Fixture B".into();
    assert_eq!(
        map(&[r.clone()], &Exceptions::default()).vendor.rewards[0]
            .gem
            .as_str(),
        "Metadata/Items/Gems/FixtureA"
    );
    r.metadata_id = Some("missing".into());
    assert!(map(&[r], &Exceptions::default()).vendor.rewards.is_empty());
}
#[test]
fn missing_metadata_uses_title() {
    let mut r = row();
    r.metadata_id = None;
    r.wiki_page = "Fixture B".into();
    assert_eq!(
        map(&[r], &Exceptions::default()).vendor.rewards[0]
            .gem
            .as_str(),
        "Metadata/Items/Gems/FixtureB"
    );
}
fn npc_cases() -> (Names, Gems, QuestRewards) {
    let (mut names, gems, rewards) = data();
    names.npcs.clear();
    let raw: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/npc_shops.json")).unwrap();
    for npc in raw.as_array().unwrap() {
        names.npcs.insert(
            npc["Id"].as_str().unwrap().into(),
            exile_core::datapack::NameEntry {
                en: npc["Name"].as_str().unwrap().into(),
                ko: "시험".into(),
            },
        );
    }
    (names, gems, rewards)
}

#[test]
fn npc_tie_uses_act_and_non_null_shop_set() {
    for (name, act, expected) in [
        ("Clarissa", 3, "Metadata/NPC/Act3/ClarissaTown"),
        ("Nessa", 1, "Metadata/NPC/Act1/Nessa"),
        ("Lilly Roth", 6, "Metadata/NPC/Act6/Lilly"),
        ("Lilly Roth", 10, "Metadata/NPC/Act10/Lilly"),
    ] {
        let (mut names, gems, rewards) = npc_cases();
        names.quests.get_mut(&"q1".into()).unwrap().act = act;
        let mut r = row();
        r.npc = Some(name.into());
        r.act = Some(act);
        let report = map_rows(
            &[r],
            &names,
            &gems,
            &rewards,
            &offline::shops(),
            &Exceptions::default(),
            "time",
        );
        assert!(report.vendor.unresolved.is_empty());
        assert_eq!(report.vendor.rewards[0].npc.as_str(), expected);
    }
}

#[test]
fn npc_tie_zero_or_multiple_shops_stays_unresolved() {
    let (mut names, gems, rewards) = npc_cases();
    names.quests.get_mut(&"q1".into()).unwrap().act = 3;
    let mut r = row();
    r.npc = Some("Clarissa".into());
    r.act = Some(3);
    for (shops, expected) in [
        (
            std::collections::BTreeMap::new(),
            "no NPC matches act and ShopSet",
        ),
        (
            std::collections::BTreeMap::from([
                ("Metadata/NPC/Act3/ClarissaTown".into(), 3),
                ("Metadata/NPC/Act3/ClarissaSlums".into(), 3),
            ]),
            "ambiguous NPC after act and ShopSet",
        ),
    ] {
        let report = map_rows(
            &[r.clone()],
            &names,
            &gems,
            &rewards,
            &shops,
            &Exceptions::default(),
            "time",
        );
        assert!(report.vendor.rewards.is_empty());
        assert_eq!(report.vendor.unresolved.len(), 1);
        assert!(report.vendor.unresolved[0].reason.contains(expected));
    }
}

#[test]
fn single_npc_and_explicit_alias_do_not_require_shop_filtering() {
    let (names, gems, rewards) = data();
    let report = map_rows(
        &[row()],
        &names,
        &gems,
        &rewards,
        &std::collections::BTreeMap::new(),
        &Exceptions::default(),
        "time",
    );
    assert_eq!(report.vendor.rewards[0].npc.as_str(), "npc1");
    let (mut names, gems, rewards) = npc_cases();
    names.quests.get_mut(&"q1".into()).unwrap().act = 3;
    let mut r = row();
    r.npc = Some("Clarissa".into());
    r.act = Some(3);
    let aliases: Exceptions = toml::from_str("[[npc_alias]]\nname='Clarissa'\nnpc='Metadata/NPC/Act3/ClarissaSlums'\nreason='fixture alias'\nchecked_on='2026-11-18'\n").unwrap();
    let report = map_rows(
        &[r],
        &names,
        &gems,
        &rewards,
        &offline::shops(),
        &aliases,
        "time",
    );
    assert_eq!(
        report.vendor.rewards[0].npc.as_str(),
        "Metadata/NPC/Act3/ClarissaSlums"
    );
}
#[test]
fn quest_split_and_skip_rules_apply() {
    let ex: Exceptions = toml::from_str("[[quest_rule]]\nquest='q1'\ntarget_offer='split-offer'\nreason='fixture split'\nchecked_on='2026-11-17'\n").unwrap();
    let report = map(&[row()], &ex);
    assert_eq!(report.vendor.rewards[0].quest.as_str(), "q2");
    assert_eq!(report.vendor.rewards[0].npc.as_str(), "npc1");
    let skip: Exceptions = toml::from_str("[[quest_rule]]\nquest='q1'\nskip=true\nreason='fixture obsolete'\nchecked_on='2026-11-17'\n").unwrap();
    let report = map(&[row(), row()], &skip);
    assert!(report.vendor.rewards.is_empty());
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["skipped"][0]["rows"], 2);
    assert_eq!(json["skipped"][0]["reason"], "fixture obsolete");
}
#[test]
fn normalized_cargo_keys_are_read() {
    let r = row();
    assert_eq!(r.quest_id.as_deref(), Some("q1"));
    assert_eq!(
        r.metadata_id.as_deref(),
        Some("Metadata/Items/Gems/FixtureA")
    );
    assert_eq!(
        r.class_ids,
        "Str, Dex, Int, StrDex, StrInt, DexInt, StrDexInt"
    );
    let text = include_str!("fixtures/cargo_page.json")
        .replace("quest id", "quest_id")
        .replace("metadata id", "metadata_id")
        .replace("class ids", "class_ids");
    assert_eq!(
        parse_page(&text).unwrap()[0].quest_id.as_deref(),
        Some("q1")
    );
}
#[test]
fn html_200_is_not_cargo_success() {
    for text in [
        "<html>bot check</html>",
        r#"{"error":{"code":"badquery"}}"#,
        r#"{}"#,
        r#"{"cargoquery":[{"title":{"wiki_page":"missing fields"}}]}"#,
    ] {
        assert!(parse_page(text).is_err(), "{text}");
    }
    assert!(parse_page(r#"{"cargoquery":[]}"#).unwrap().is_empty());
}
#[test]
fn p05_uses_server_count_and_unique_gems_not_reward_rows() {
    let mut report = map(&vec![row(); 1308], &Exceptions::default());
    report.server_count = Some(1308);
    assert_eq!(
        (report.rows, report.wiki_gems, report.matched_gems),
        (1308, 1, 1)
    );
    assert!(report.passes_p05());
    report.server_count = Some(1306);
    assert!(!report.passes_p05());
    report.server_count = Some(1308);
    report.duplicate_rows = 1;
    assert!(!report.passes_p05());
    let mut rows = vec![row(); 1308];
    rows[0].metadata_id = Some("unknown".into());
    let mut report = map(&rows, &Exceptions::default());
    report.server_count = Some(1308);
    assert_eq!((report.wiki_gems, report.matched_gems), (2, 1));
    assert!(!report.passes_p05());
    assert!(!map(&[], &Exceptions::default()).passes_p05());
    assert!(!map(&[row()], &Exceptions::default()).passes_p05());
}
