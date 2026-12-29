#[test]
fn the_two_games_use_their_own_patch_endpoints() {
    assert_eq!(
        Server::from(Game::Poe1),
        Server {
            host: "patch.pathofexile.com",
            port: 12995
        }
    );
    assert_eq!(
        Server::from(Game::Poe2),
        Server {
            host: "patch.pathofexile2.com",
            port: 13060
        }
    );
}

#[test]
fn latest_patch_uses_the_first_address_from_the_requested_server() {
    let reply = response(&[
        "https://example.test/patch/3.30.1.9/",
        "https://example.test/1.0.0.3/",
    ]);
    let (addr, server) = serve(vec![reply], || {});
    let patch = latest_patch(Server {
        host: "127.0.0.1",
        port: addr.port(),
    })
    .unwrap();
    assert_eq!(patch, "3.30.1.9");
    server.join().unwrap();
}

#[test]
fn only_a_timeout_after_receiving_data_is_treated_as_a_truncated_reply() {
    use std::io::{self, ErrorKind};

    struct Failure(ErrorKind);
    impl Read for Failure {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
    }

    let prefix = [0x02, 0, 0];
    for timeout in [ErrorKind::TimedOut, ErrorKind::WouldBlock] {
        let empty = read_response(Failure(timeout), "fixture").unwrap_err();
        assert_eq!(
            empty.downcast_ref::<io::Error>().map(io::Error::kind),
            Some(timeout)
        );

        let truncated =
            read_response(prefix.as_slice().chain(Failure(timeout)), "fixture").unwrap_err();
        assert!(!truncated.is::<io::Error>(), "{truncated:#}");
    }
    let reset = read_response(
        prefix.as_slice().chain(Failure(ErrorKind::ConnectionReset)),
        "fixture",
    )
    .unwrap_err();
    assert_eq!(
        reset.downcast_ref::<io::Error>().map(io::Error::kind),
        Some(ErrorKind::ConnectionReset)
    );
}

#[test]
fn fragmented_complete_reply_needs_no_more_data() {
    let reply = response(&[
        "https://example.test/patch/3.30.1.9/",
        "https://example.test/1.0.0.3/",
    ]);
    let (header, urls) = reply.split_at(33);
    let mut stream = header.chain(urls).chain(b"next reply".as_slice());
    assert_eq!(read_response(&mut stream, "fixture").unwrap(), "3.30.1.9");
    let mut tail = String::new();
    stream.read_to_string(&mut tail).unwrap();
    assert_eq!(tail, "next reply");
}
