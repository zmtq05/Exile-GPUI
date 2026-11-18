use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use exile_core::pob::{NetworkFailure, PobError, PobbinRef, decode, link};
use flate2::Compression;
use flate2::write::ZlibEncoder;

const INPUT_LIMIT: usize = 2 * 1024 * 1024;
const XML_LIMIT: usize = 64 * 1024 * 1024;

fn fixture(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pob")
            .join(name),
    )
    .unwrap()
}

fn encoded(bytes: &[u8]) -> String {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(bytes).unwrap();
    STANDARD.encode(encoder.finish().unwrap())
}

fn encoded_repeated(length: usize) -> String {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    io::copy(&mut io::repeat(b'x').take(length as u64), &mut encoder).unwrap();
    STANDARD.encode(encoder.finish().unwrap())
}

#[test]
fn urlsafe_and_standard_padding_variants_decode_identically() {
    let expected = fixture("fixed_build.xml");
    assert_eq!(expected.len(), 268_702);
    for name in [
        "urlsafe_padded.txt",
        "urlsafe_unpadded.txt",
        "standard_padded.txt",
        "standard_unpadded.txt",
    ] {
        let input = String::from_utf8(fixture(name)).unwrap();
        assert!(decode::decode(&input).unwrap() == expected, "{name}");
    }
}

#[test]
fn outer_ascii_whitespace_is_accepted() {
    let input = String::from_utf8(fixture("with_whitespace.txt")).unwrap();
    assert!(decode::decode(&input).unwrap() == fixture("fixed_build.xml"));
}

#[test]
fn raw_xml_is_accepted() {
    let xml = fixture("fixed_build.xml");
    let text = std::str::from_utf8(&xml).unwrap();
    assert_eq!(decode::decode(text).unwrap(), text.trim_ascii().as_bytes());
    assert_eq!(
        decode::decode(" \t\r\n\x0c<Build title=\"합성 예제\"/>\r\n ").unwrap(),
        "<Build title=\"합성 예제\"/>".as_bytes(),
    );
    assert_eq!(
        decode::decode(" \t<Build>\r\n\t<Skills/>\n</Build>\r\n ").unwrap(),
        b"<Build>\r\n\t<Skills/>\n</Build>",
    );
}

#[test]
fn empty_input_is_explicit() {
    for input in ["", " \t\r\n\x0c"] {
        assert_eq!(decode::decode(input), Err(PobError::Empty));
    }
}

#[test]
fn corrupt_base64_reports_original_offset() {
    let corrupt = String::from_utf8(fixture("corrupt_base64.txt")).unwrap();
    assert_eq!(
        decode::decode(&corrupt),
        Err(PobError::Base64 { offset: 8 })
    );
    assert_eq!(
        decode::decode(&format!(" \r\n\t{corrupt}\r\n")),
        Err(PobError::Base64 { offset: 12 }),
    );
    for (input, offset) in [(" \tAA!A\r", 4), (" \tAB\r", 3), (" \tA\r", 3)] {
        assert_eq!(decode::decode(input), Err(PobError::Base64 { offset }));
    }
}

#[test]
fn corrupt_zlib_is_explicit() {
    let corrupt = String::from_utf8(fixture("corrupt_zlib.txt")).unwrap();
    assert_eq!(decode::decode(&corrupt), Err(PobError::Zlib));
    assert_eq!(decode::decode("AAAA"), Err(PobError::Zlib));
}

#[test]
fn truncated_zlib_is_rejected() {
    let compressed = STANDARD.decode(encoded(b"<Build/>")).unwrap();
    for length in [0, 1, compressed.len() - 1, compressed.len() - 4] {
        let input = STANDARD.encode(&compressed[..length]);
        let expected = if length == 0 {
            PobError::Empty
        } else {
            PobError::Zlib
        };
        assert_eq!(decode::decode(&input), Err(expected));
    }
}

#[test]
fn only_outer_ascii_whitespace_is_removed() {
    assert_eq!(
        decode::decode("\u{a0}<Build/>"),
        Err(PobError::Base64 { offset: 0 })
    );
    assert_eq!(
        decode::decode(" \tAA A"),
        Err(PobError::Base64 { offset: 4 })
    );
    assert_eq!(
        decode::decode(" \tAA\u{a0}A"),
        Err(PobError::Base64 { offset: 4 })
    );
}

#[test]
fn input_at_two_mib_is_accepted() {
    let mut xml = String::with_capacity(INPUT_LIMIT);
    xml.push('<');
    xml.extend(std::iter::repeat_n('x', INPUT_LIMIT - 1));
    assert_eq!(decode::decode(&xml).unwrap(), xml.as_bytes());
    let mut padded = String::from("<Build/>");
    padded.extend(std::iter::repeat_n(' ', INPUT_LIMIT - padded.len()));
    assert_eq!(decode::decode(&padded).unwrap(), b"<Build/>");
}

#[test]
fn input_above_two_mib_is_rejected_before_decode() {
    for input in [" ".repeat(INPUT_LIMIT + 1), "!".repeat(INPUT_LIMIT + 1)] {
        assert_eq!(
            decode::decode(&input),
            Err(PobError::TooLarge { limit: INPUT_LIMIT })
        );
    }
    let xml = format!("<{}", "x".repeat(INPUT_LIMIT));
    assert_eq!(
        decode::decode(&xml),
        Err(PobError::TooLarge { limit: INPUT_LIMIT })
    );
    let multibyte = "합".repeat(INPUT_LIMIT / 3 + 1);
    assert_eq!(
        decode::decode(&multibyte),
        Err(PobError::TooLarge { limit: INPUT_LIMIT })
    );
}

#[test]
fn inflate_at_sixty_four_mib_is_accepted() {
    let input = encoded_repeated(XML_LIMIT);
    assert!(input.len() < INPUT_LIMIT);
    let output = decode::decode(&input).unwrap();
    assert_eq!(output.len(), XML_LIMIT);
    assert!(output.iter().all(|&byte| byte == b'x'));
}

#[test]
fn inflate_above_sixty_four_mib_is_stopped() {
    let input = encoded_repeated(XML_LIMIT + 1);
    assert!(input.len() < INPUT_LIMIT);
    assert_eq!(
        decode::decode(&input),
        Err(PobError::TooLarge { limit: XML_LIMIT })
    );
}

#[test]
fn decoded_bytes_are_not_reinterpreted_as_utf8_or_xml() {
    assert_eq!(
        decode::decode(&encoded(&[0xff, 0x00, 0xfe])).unwrap(),
        [0xff, 0x00, 0xfe]
    );
}

#[test]
fn pobbin_general_and_user_links() {
    for (input, user, id, raw) in [
        (
            "https://pobb.in/Ab_12-",
            None,
            "Ab_12-",
            "https://pobb.in/Ab_12-/raw",
        ),
        (
            "http://pobb.in/Ab_12-/",
            None,
            "Ab_12-",
            "https://pobb.in/Ab_12-/raw",
        ),
        (
            "https://pobb.in/u/synthetic/Ab_12-",
            Some("synthetic"),
            "Ab_12-",
            "https://pobb.in/u/synthetic/Ab_12-/raw",
        ),
        (
            "http://pobb.in/u/synthetic/Ab_12-/",
            Some("synthetic"),
            "Ab_12-",
            "https://pobb.in/u/synthetic/Ab_12-/raw",
        ),
    ] {
        let reference = link::parse_pobbin(input).unwrap();
        assert_eq!(
            reference,
            PobbinRef {
                user: user.map(str::to_owned),
                id: id.to_owned()
            }
        );
        assert_eq!(link::raw_url(&reference), raw);
    }
    let links = String::from_utf8(fixture("pobbin_links.txt")).unwrap();
    for input in links.lines() {
        assert!(link::parse_pobbin(input).is_some());
    }
}

#[test]
fn non_pobbin_host_or_query_is_rejected() {
    for input in [
        "",
        "https://example.invalid/id",
        "https://pobb.in.evil.invalid/id",
        "https://evil.invalid/pobb.in/id",
        "https://pobb.in@evil.invalid/id",
        "https://pobb.in:443/id",
        "https://POBB.IN/id",
        "HTTPS://pobb.in/id",
        "ftp://pobb.in/id",
        "pobb.in/id",
        "https://pobb.in/",
        "https://pobb.in/id?x=1",
        "https://pobb.in/id#fragment",
        "https://pobb.in/u/synthetic/id?x=1",
        "https://pobb.in/u/synthetic/id#fragment",
        "https://pobb.in/id/raw",
        "https://pobb.in/id//",
        "https://pobb.in/u//id",
        "https://pobb.in/u/a/b/id",
        "https://pobb.in/id.with.dot",
        "https://pobb.in/한글",
        " https://pobb.in/id",
        "https://pobb.in/id\n",
        "https://pobb.in/id\\raw",
    ] {
        assert!(
            link::parse_pobbin(input).is_none(),
            "accepted synthetic input: {input:?}"
        );
    }
}

#[test]
fn username_is_encoded_as_one_path_segment() {
    for (username, expected) in [
        ("합성 예제", "%ED%95%A9%EC%84%B1%20%EC%98%88%EC%A0%9C"),
        ("test?x=1#fragment", "test%3Fx%3D1%23fragment"),
        ("a%2Fb", "a%252Fb"),
        ("a@b:c", "a%40b%3Ac"),
    ] {
        let reference =
            link::parse_pobbin(&format!("https://pobb.in/u/{username}/Ab_12-")).unwrap();
        assert_eq!(reference.user.as_deref(), Some(username));
        assert_eq!(
            link::raw_url(&reference),
            format!("https://pobb.in/u/{expected}/Ab_12-/raw")
        );
    }
    let reference = PobbinRef {
        user: Some("a/b\\c".into()),
        id: "Ab_12-".into(),
    };
    assert_eq!(
        link::raw_url(&reference),
        "https://pobb.in/u/a%2Fb%5Cc/Ab_12-/raw"
    );
}

#[test]
fn errors_do_not_display_input_or_xml_fragments() {
    let private = "<private synthetic='https://example.invalid/private'/>";
    for error in [
        PobError::Empty,
        PobError::InvalidLink,
        PobError::NotFound,
        PobError::TooLarge { limit: INPUT_LIMIT },
        PobError::Base64 { offset: 7 },
        PobError::Zlib,
        PobError::NoSkillSet,
        PobError::Xml {
            line: 3,
            column: 4,
            message: private.to_owned(),
        },
        PobError::Network(NetworkFailure::Timeout),
        PobError::Network(NetworkFailure::Transport),
        PobError::Network(NetworkFailure::Http(503)),
    ] {
        let display = error.to_string();
        assert!(!display.is_empty());
        assert!(!display.contains(private));
        assert!(!display.contains("example.invalid"));
        assert!(!display.contains("<private"));
    }
    assert_eq!(
        PobError::NoSkillSet.to_string(),
        "옛 PoB 형식은 지원하지 않습니다. 현재 PoB Community에서 다시 내보내 주세요",
    );
    assert!(PobError::Network(NetworkFailure::Timeout).to_string().contains(
        "링크에서 코드를 받지 못함, 코드를 직접 붙여넣어 주세요",
    ));
}
