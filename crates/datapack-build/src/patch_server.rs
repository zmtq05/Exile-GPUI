//! 게임 런처처럼 TCP로 `01 06`을 보내면 서버가 패치 CDN 주소를 돌려준다.
//! 응답은 `0x02`, 0 32바이트, 그 뒤로 `u16` 빅엔디언 글자 수와 UTF-16LE 주소가 두 번 이어진다.
//! 주소 끝의 `/patch/<번호>/` 또는 마지막 경로 조각이 패치 번호다.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{Context, bail, ensure};
use exile_core::game::Game;
use exile_core::patch::PatchVersion;

const TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST: [u8; 2] = [0x01, 0x06];
const RESPONSE_OPCODE: u8 = 0x02;
const RESPONSE_PADDING: usize = 32;
const MAX_RESPONSE: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Server {
    pub host: &'static str,
    pub port: u16,
}

impl From<Game> for Server {
    fn from(game: Game) -> Self {
        let (host, port) = match game {
            Game::Poe1 => ("patch.pathofexile.com", 12995),
            Game::Poe2 => ("patch.pathofexile2.com", 13060),
        };
        Self { host, port }
    }
}

/// 게임의 기본 패치 서버나 직접 지정한 서버에서 최신 패치 번호를 받는다.
pub fn latest_patch(server: impl Into<Server>) -> anyhow::Result<String> {
    let Server { host, port } = server.into();
    let address = (host, port)
        .to_socket_addrs()
        .with_context(|| format!("{host}의 주소를 찾지 못했습니다"))?
        .next()
        .with_context(|| format!("{host}의 주소가 없습니다"))?;
    query(address, &format!("{host}:{port}"))
}

fn query(address: SocketAddr, label: &str) -> anyhow::Result<String> {
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)
        .with_context(|| format!("{label}에 연결하지 못했습니다"))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(&REQUEST)?;
    read_response(stream, label)
}

fn read_response(mut stream: impl Read, label: &str) -> anyhow::Result<String> {
    let mut response = Vec::new();
    let mut buffer = [0; 512];
    // 서버는 응답 뒤에 연결을 닫지 않을 수 있으므로 주소 두 개를 읽으면 멈춘다.
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => response.extend_from_slice(&buffer[..n]),
            Err(e) if !response.is_empty() && is_timeout(&e) => break,
            Err(e) => {
                return Err(e).with_context(|| format!("{label} 응답을 읽지 못했습니다"));
            }
        }
        if parse_response(&response).is_ok() || response.len() as u64 >= MAX_RESPONSE {
            break;
        }
    }
    parse_response(&response).with_context(|| format!("{label} 응답을 해석하지 못했습니다"))
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

/// 패치 서버 응답에서 첫 주소의 패치 번호를 꺼낸다. 두 번째 주소까지 다 와야 성공한다.
pub fn parse_response(bytes: &[u8]) -> anyhow::Result<String> {
    let (&opcode, rest) = bytes.split_first().context("빈 응답")?;
    ensure!(opcode == RESPONSE_OPCODE, "응답 코드가 {opcode:#04x}입니다");
    let mut rest = rest
        .get(RESPONSE_PADDING..)
        .context("응답이 너무 짧습니다")?;
    let mut urls = Vec::with_capacity(2);
    for _ in 0..2 {
        let (url, tail) = read_string(rest)?;
        urls.push(url);
        rest = tail;
    }
    patch_from_url(&urls[0])
}

fn read_string(bytes: &[u8]) -> anyhow::Result<(String, &[u8])> {
    let [hi, lo, rest @ ..] = bytes else {
        bail!("주소 길이가 없습니다");
    };
    let len = usize::from(u16::from_be_bytes([*hi, *lo])) * 2;
    let raw = rest.get(..len).context("주소가 잘렸습니다")?;
    let units: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    Ok((String::from_utf16(&units)?, &rest[len..]))
}

fn patch_from_url(url: &str) -> anyhow::Result<String> {
    let patch = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    PatchVersion::parse(patch)
        .map_err(|e| anyhow::anyhow!("주소 {url:?}의 패치 번호를 읽지 못했습니다: {e}"))?;
    Ok(patch.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(urls: &[&str]) -> Vec<u8> {
        let mut bytes = vec![RESPONSE_OPCODE];
        bytes.extend([0; RESPONSE_PADDING]);
        for url in urls {
            let units: Vec<u16> = url.encode_utf16().collect();
            bytes.extend(u16::try_from(units.len()).unwrap().to_be_bytes());
            bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        }
        bytes
    }

    #[test]
    fn reads_patch_from_both_cdn_shapes() {
        let poe1 = "https://poe.gdn.gamecdn.net/live/patch/3.30.0.9.2/";
        assert_eq!(
            parse_response(&response(&[poe1, poe1])).unwrap(),
            "3.30.0.9.2"
        );
        let poe2 = "https://patch-poe2.poecdn.com/1.0.0.3.3/";
        assert_eq!(
            parse_response(&response(&[poe2, poe2])).unwrap(),
            "1.0.0.3.3"
        );
    }

    fn serve(
        chunks: Vec<Vec<u8>>,
        after: impl FnOnce() + Send + 'static,
    ) -> (SocketAddr, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 2];
            stream.read_exact(&mut request).unwrap();
            assert_eq!(request, REQUEST);
            for chunk in chunks {
                stream.write_all(&chunk).unwrap();
                stream.flush().unwrap();
            }
            after();
            drop(stream);
        });
        (address, server)
    }

    #[test]
    fn query_stops_once_both_urls_arrive_even_if_the_server_stays_open() {
        let url = "https://patch.poecdn.com/3.30.0.9/";
        let full = response(&[url, url]);
        let (first, second) = full.split_at(5);
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let (address, server) = serve(vec![first.to_vec(), second.to_vec()], move || {
            let _ = wait.recv();
        });
        assert_eq!(query(address, "test").unwrap(), "3.30.0.9");
        drop(done);
        server.join().unwrap();
    }

    #[test]
    fn query_reports_a_truncated_response_when_the_server_closes() {
        let url = "https://patch.poecdn.com/3.30.0.9/";
        let full = response(&[url, url]);
        let (address, server) = serve(vec![full[..full.len() - 2].to_vec()], || {});
        let error = query(address, "test").unwrap_err();
        server.join().unwrap();
        assert_eq!(
            format!("{error:#}"),
            "test 응답을 해석하지 못했습니다: 주소가 잘렸습니다"
        );
    }

    #[test]
    fn query_reports_an_empty_reply() {
        let (address, server) = serve(Vec::new(), || {});
        let error = query(address, "test").unwrap_err();
        server.join().unwrap();
        assert_eq!(
            format!("{error:#}"),
            "test 응답을 해석하지 못했습니다: 빈 응답"
        );
    }

    #[test]
    fn waits_for_second_url_and_rejects_bad_responses() {
        let url = "https://patch.poecdn.com/3.30.0.9/";
        let full = response(&[url, url]);
        assert!(parse_response(&full[..full.len() - 1]).is_err());
        assert!(parse_response(&response(&[url])).is_err());
        let mut wrong = full.clone();
        wrong[0] = 0x03;
        assert!(parse_response(&wrong).is_err());
        let odd = response(&["https://example.test/patch/latest/", url]);
        assert!(parse_response(&odd).is_err());
    }

    include!("../tests/mutant_kills/patch_server.rs");
}
