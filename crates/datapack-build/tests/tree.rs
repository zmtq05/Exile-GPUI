use datapack_build::config;
#[path = "../src/staging.rs"]
mod staging;

// HTTP 주입 지점을 시험에서만 사용한다.
#[allow(dead_code)]
mod offline {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/tree.rs"));

    use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;

    const TREE: &str = "{\n  \"nodes\": {\"10\": {}}, \"groups\": {},\n  \"constants\": {\"orbitRadii\": [0], \"skillsPerOrbit\": [1]}\n}\n";
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Staging(PathBuf);

    impl Staging {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "exile-tree-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Staging {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn with_server<T>(
        responses: &[(u16, &str)],
        client: impl FnOnce(&str) -> anyhow::Result<T>,
    ) -> (anyhow::Result<T>, Vec<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (finished, done) = mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                let mut requests = Vec::new();
                loop {
                    let mut stream = match listener.accept() {
                        Ok((stream, _)) => stream,
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            match done.recv_timeout(Duration::from_millis(1)) {
                                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                                _ => return requests,
                            }
                        }
                        Err(error) => panic!("{error}"),
                    };
                    let timeout = Some(Duration::from_secs(5));
                    // Windows에서는 accept한 소켓이 리스너의 논블로킹 모드를 상속한다.
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(timeout).unwrap();
                    stream.set_write_timeout(timeout).unwrap();
                    let mut reader = BufReader::new(&mut stream);
                    let mut request = String::new();
                    loop {
                        let start = request.len();
                        assert_ne!(reader.read_line(&mut request).unwrap(), 0);
                        if &request[start..] == "\r\n" {
                            break;
                        }
                    }
                    let (code, body) = responses.get(requests.len()).copied().unwrap_or((500, ""));
                    requests.push(request);
                    let response = format!(
                        "HTTP/1.1 {code} Fixture\r\nConnection: close\r\nContent-Length: {}\r\nLocation: /redirected\r\n\r\n{body}",
                        body.len()
                    );
                    let stream = reader.get_mut();
                    stream.write_all(response.as_bytes()).unwrap();
                    stream.shutdown(Shutdown::Write).unwrap();
                    // Windows에서 응답 직후 닫으면 연결이 재설정될 수 있다.
                    // 읽기 시간 제한 안에서 상대 EOF까지 비운 뒤 소켓을 닫는다.
                    io::copy(&mut reader, &mut io::sink()).expect("트리 시험 서버에서 상대 EOF 읽기");
                }
            });
            let result = client(&url);
            drop(finished);
            (result, worker.join().unwrap())
        })
    }

    #[test]
    fn fixture_drains_peer_after_sending_response() {
        let (result, requests) = with_server(&[(200, "ok")], |url| {
            let mut peer = TcpStream::connect(url.strip_prefix("http://").unwrap())?;
            let timeout = Some(Duration::from_secs(5));
            peer.set_read_timeout(timeout)?;
            peer.set_write_timeout(timeout)?;
            let body_bytes = 4 * 1024 * 1024;
            write!(
                peer,
                "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: {body_bytes}\r\n\r\n"
            )?;
            let mut response = Vec::new();
            peer.read_to_end(&mut response)?;
            assert!(response.ends_with(b"\r\n\r\nok"));

            // 응답 EOF 뒤에 송신 버퍼보다 큰 본문을 보내 실제로 상대가 읽는지 확인한다.
            let chunk = [0; 4096];
            for _ in 0..body_bytes / chunk.len() {
                peer.write_all(&chunk)
                    .context("응답 EOF 이후 요청 본문 전송")?;
            }
            peer.shutdown(Shutdown::Write)?;
            Ok(())
        });
        result.unwrap();
        assert_eq!(request_paths(&requests), ["/"]);
    }

    fn request_paths(requests: &[String]) -> Vec<&str> {
        requests
            .iter()
            .map(|req| req.split_whitespace().nth(1).unwrap())
            .collect()
    }

    #[test]
    fn writes_bytes_index_and_orbits() {
        let staging = Staging::new();
        let tree = staging.0.join("tree");
        fs::create_dir(&tree).unwrap();
        fs::write(tree.join("old.json"), b"old generation").unwrap();
        let tags = ["3.30.0".into(), "3.29.1".into()];
        let previous = TREE.replace("10", "200");
        let (report, requests) = with_server(&[(200, TREE), (200, &previous)], |url| {
            run_with(url, &staging.0, &tags)
        });
        let report = report.unwrap();
        assert_eq!(report.tags, tags);
        assert_eq!(report.bytes, [TREE.len() as u64, previous.len() as u64]);
        assert_eq!(
            request_paths(&requests),
            ["/3.30.0/data.json", "/3.29.1/data.json"]
        );
        assert!(!tree.join("old.json").exists());
        assert_eq!(
            fs::read(tree.join("3.30.0/data.json")).unwrap(),
            TREE.as_bytes()
        );
        assert_eq!(
            fs::read(tree.join("3.29.1/data.json")).unwrap(),
            previous.as_bytes()
        );
        let index: serde_json::Value =
            serde_json::from_slice(&fs::read(tree.join("index.json")).unwrap()).unwrap();
        assert_eq!(
            index,
            serde_json::json!({
                "3_30": {"tag": "3.30.0", "file": "3.30.0/data.json"},
                "3_29": {"tag": "3.29.1", "file": "3.29.1/data.json"}
            })
        );
        let orbits: exile_core::datapack::Orbits =
            serde_json::from_slice(&fs::read(tree.join("orbits.json")).unwrap()).unwrap();
        assert_eq!(
            orbits.o16,
            [
                0., 30., 45., 60., 90., 120., 135., 150., 180., 210., 225., 240., 270., 300., 315.,
                330.
            ]
        );
        assert_eq!(
            orbits.o40,
            [
                0., 10., 20., 30., 40., 45., 50., 60., 70., 80., 90., 100., 110., 120., 130., 135.,
                140., 150., 160., 170., 180., 190., 200., 210., 220., 225., 230., 240., 250., 260.,
                270., 280., 290., 300., 310., 315., 320., 330., 340., 350.
            ]
        );
    }

    #[test]
    fn sends_app_user_agent() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(200, TREE)], |url| {
            run_with(url, &staging.0, &["3.30.0".into()])
        });
        result.unwrap();
        let value = requests[0].lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("user-agent")
                .then(|| value.trim())
        });
        assert_eq!(
            value,
            Some(concat!("Exile-GPUI/", env!("CARGO_PKG_VERSION")))
        );
    }

    #[test]
    fn http_error_is_not_retried_and_leaves_no_index() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(404, "not found")], |url| {
            run_with(url, &staging.0, &["3.30.0".into()])
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("404"), "{error}");
        assert_eq!(request_paths(&requests), ["/3.30.0/data.json"]);
        assert!(!staging.0.join("tree/index.json").exists());
    }

    #[test]
    fn redirects_are_not_followed() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(302, ""), (200, TREE)], |url| {
            run_with(url, &staging.0, &["3.30.0".into()])
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("302"), "{error}");
        assert_eq!(request_paths(&requests), ["/3.30.0/data.json"]);
        assert!(!staging.0.join("tree").exists());
    }

    #[test]
    fn invalid_json_fails_before_writing_index() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[(200, TREE), (200, "{}")], |url| {
            run_with(url, &staging.0, &["3.30.0".into(), "3.29.1".into()])
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("트리 JSON이 올바르지 않습니다"), "{error}");
        assert_eq!(
            request_paths(&requests),
            ["/3.30.0/data.json", "/3.29.1/data.json"]
        );
        assert!(!staging.0.join("tree").exists());
        assert_eq!(fs::read_dir(&staging.0).unwrap().count(), 0);
    }

    #[test]
    fn invalid_second_tree_preserves_previous_generation() {
        let staging = Staging::new();
        let tree = staging.0.join("tree");
        fs::create_dir_all(tree.join("3.30.0")).unwrap();
        fs::write(tree.join("index.json"), b"previous index").unwrap();
        fs::write(tree.join("3.30.0/data.json"), b"previous data").unwrap();
        let (result, _) = with_server(&[(200, TREE), (200, "{")], |url| {
            run_with(url, &staging.0, &["3.30.0".into(), "3.29.1".into()])
        });
        assert!(result.is_err());
        assert_eq!(
            fs::read(tree.join("index.json")).unwrap(),
            b"previous index"
        );
        assert_eq!(
            fs::read(tree.join("3.30.0/data.json")).unwrap(),
            b"previous data"
        );
        assert_eq!(fs::read_dir(&staging.0).unwrap().count(), 1);
    }

    #[test]
    fn tag_must_be_x_y_z() {
        let staging = Staging::new();
        let (result, requests) =
            with_server(&[], |url| run_with(url, &staging.0, &["3.30".into()]));
        let error = result.unwrap_err().to_string();
        assert!(error.contains("x.y.z"), "{error}");
        assert!(requests.is_empty());
    }

    #[test]
    fn duplicate_league_version_is_rejected() {
        let staging = Staging::new();
        let (result, requests) = with_server(&[], |url| {
            run_with(url, &staging.0, &["3.30.0".into(), "3.30.1".into()])
        });
        let error = result.unwrap_err().to_string();
        assert!(error.contains("3_30"), "{error}");
        assert!(requests.is_empty());
    }
}
