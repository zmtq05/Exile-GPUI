use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use anyhow::Context;

use super::load_npc_shops;

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Instant;

static NEXT: AtomicU64 = AtomicU64::new(0);
pub(super) struct Temp(pub(super) std::path::PathBuf);
impl Temp {
    pub(super) fn new() -> Self {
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
pub(super) fn write_shop_table(build: &Path) {
    let path = build.join("raw/fixture/tables/English/NPCs.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, include_str!("../../tests/fixtures/npc_shops.json")).unwrap();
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
    truncate_body: bool,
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
                    self.serve_request(&mut stream, sequence, status, &body, requests_and_waits);
                    drop(stream);
                    self.stage(sequence, "close");
                    sequence += 1;
                    continue;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => Duration::from_millis(2),
                Err(error) => {
                    self.io_error(sequence, "accept failed", &error);
                    self.failed = true;
                    deadline.saturating_duration_since(Instant::now())
                }
            };
            if client_done {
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
            let len = response.len() - usize::from(self.truncate_body && !body.is_empty());
            stream.write_all(&response.as_bytes()[..len])?;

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
        match drain_peer_eof(stream) {
            Ok(true) => self.stage(sequence, "peer EOF confirmed"),
            Ok(false) => self.stage(sequence, "peer EOF drain deadline elapsed (not confirmed)"),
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

pub(super) fn with_server<T>(
    responses: Vec<(u16, String)>,
    events: &Mutex<Vec<String>>,
    client: impl FnOnce(&str) -> anyhow::Result<T>,
) -> (anyhow::Result<T>, Vec<String>, usize, String) {
    with_server_options(responses, events, false, client)
}

pub(super) fn with_server_options<T>(
    responses: Vec<(u16, String)>,
    events: &Mutex<Vec<String>>,
    truncate_body: bool,
    client: impl FnOnce(&str) -> anyhow::Result<T>,
) -> (anyhow::Result<T>, Vec<String>, usize, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("binding fixture listener");
    listener
        .set_nonblocking(true)
        .expect("configuring fixture listener");
    let endpoint = format!("http://{}/api.php", listener.local_addr().unwrap());
    let (finish, done) = mpsc::channel();
    let mut server = ServerTrace {
        truncate_body,
        ..Default::default()
    };
    let (result, joined) = std::thread::scope(|scope| {
        let trace = &mut server;
        let worker = scope.spawn(move || trace.serve(listener, responses, events, done));
        let result = panic::catch_unwind(AssertUnwindSafe(|| client(&endpoint)));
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
    let os_error = |code: Option<i32>| code.map_or_else(|| "none".into(), |code| code.to_string());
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

pub(super) fn expect_fixture_ok<T, E: std::fmt::Display>(
    result: Result<T, E>,
    diagnostics: &str,
) -> T {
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
            stream.write_all(b"GET /api.php HTTP/1.1\r\nContent-Length: 12\r\n\r\nprivate-body")?;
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
