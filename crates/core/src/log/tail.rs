//! 파일 I/O 없는 로그 꼬리 상태. 파일 식별자와 읽은 바이트는 호출자가 넘긴다.

use std::io;

use super::parse::parse_web_root_bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    pub volume: u64,
    pub index: u64,
}

/// 호출자가 한 번에 읽는 바이트 수의 상한.
pub const MAX_READ: usize = 1 << 20;
pub const MAX_PARTIAL: usize = 64 * 1024;
pub const WEB_ROOT_SEARCH_LIMIT: u64 = 16 * 1024 * 1024;

pub struct TailState {
    identity: Option<FileIdentity>,
    offset: u64,
    partial: Vec<u8>,
    discarding: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TailChunk {
    pub lines: Vec<String>,
    pub oversized: u32,
}

impl TailState {
    pub fn at_end(identity: FileIdentity, len: u64) -> TailState {
        Self {
            identity: Some(identity),
            offset: len,
            partial: Vec::new(),
            discarding: false,
        }
    }

    /// 회전·잘림이면 반 줄도 버리고 새 파일 처음부터 읽는다.
    pub fn next_offset(&mut self, identity: FileIdentity, len: u64) -> u64 {
        if self.identity != Some(identity) || len < self.offset {
            self.identity = Some(identity);
            self.offset = 0;
            self.partial.clear();
            self.discarding = false;
        }
        self.offset
    }

    /// 줄바꿈을 기다리고 CRLF를 정리한다. 너무 긴 줄은 한 번만 세고 버린다.
    pub fn on_bytes(&mut self, bytes: &[u8]) -> TailChunk {
        self.offset += bytes.len() as u64;
        let mut out = TailChunk::default();
        for segment in bytes.split_inclusive(|&b| b == b'\n') {
            let complete = segment.ends_with(b"\n");
            let content = if complete {
                &segment[..segment.len() - 1]
            } else {
                segment
            };
            if !self.discarding {
                if self.partial.len() + content.len() > MAX_PARTIAL {
                    self.partial.clear();
                    self.discarding = true;
                    out.oversized += 1;
                } else if complete {
                    if self.partial.is_empty() {
                        push_line(&mut out.lines, content);
                    } else {
                        self.partial.extend_from_slice(content);
                        push_line(&mut out.lines, &self.partial);
                        self.partial.clear();
                    }
                } else {
                    self.partial.extend_from_slice(content);
                }
            }
            if complete {
                self.discarding = false;
            }
        }
        out
    }
}

fn push_line(lines: &mut Vec<String>, bytes: &[u8]) {
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    if !bytes.is_empty() {
        lines.push(String::from_utf8_lossy(bytes).into_owned());
    }
}

/// 끝에서 최대 [`WEB_ROOT_SEARCH_LIMIT`]까지 64 KiB씩 훑어 완성된 줄에서 패치를 찾는다.
/// 끝의 미완성 줄은 다음 읽기에서 완성할 수 있게 꼬리 상태에 남긴다.
/// `MAX_PARTIAL`을 넘는 줄은 통째로 건너뛴다. 블록 사이에 취소되면 `Interrupted`,
/// 읽는 도중 EOF에 도달하면 `UnexpectedEof`를 반환한다.
pub fn scan_startup(
    identity: FileIdentity,
    len: u64,
    mut cancelled: impl FnMut() -> bool,
    mut read_at: impl FnMut(u64, &mut [u8]) -> io::Result<usize>,
) -> io::Result<(TailState, Option<String>)> {
    let mut tail = TailState::at_end(identity, len);
    let mut buffer = vec![0; MAX_PARTIAL];
    let mut carry = Vec::new();
    let mut discarding = false;
    let mut trailing = true;
    let mut end = len;
    let limit = len.saturating_sub(WEB_ROOT_SEARCH_LIMIT);
    while end > limit {
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let size = (end - limit).min(MAX_PARTIAL as u64) as usize;
        let start = end - size as u64;
        let mut filled = 0;
        while filled < size {
            let n = read_at(start + filled as u64, &mut buffer[filled..size])?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            filled += n;
        }
        let mut block = &buffer[..size];
        if trailing {
            if let Some(newline) = block.iter().rposition(|&byte| byte == b'\n') {
                let suffix = &block[newline + 1..];
                block = &block[..newline];
                discarding |= suffix.len() + carry.len() > MAX_PARTIAL;
                if !discarding {
                    prepend(&mut carry, suffix);
                    tail.partial = std::mem::take(&mut carry);
                }
                tail.discarding = discarding;
                trailing = false;
                carry.clear();
                discarding = false;
            } else {
                if !discarding && block.len() + carry.len() <= MAX_PARTIAL {
                    prepend(&mut carry, block);
                } else {
                    carry.clear();
                    discarding = true;
                }
                end = start;
                continue;
            }
        }
        if let Some(last_nl) = block.iter().rposition(|&byte| byte == b'\n') {
            let suffix = &block[last_nl + 1..];
            discarding |= suffix.len() + carry.len() > MAX_PARTIAL;
            if !discarding {
                let line = if carry.is_empty() {
                    suffix
                } else {
                    prepend(&mut carry, suffix);
                    &carry
                };
                if let Some(patch) = parse_web_root_bytes(line) {
                    return Ok((tail, Some(patch)));
                }
            }
            carry.clear();
            discarding = false;

            let mut mid = &block[..last_nl];
            if contains_web_root_marker(mid) {
                while let Some(newline) = mid.iter().rposition(|&byte| byte == b'\n') {
                    let line = &mid[newline + 1..];
                    mid = &mid[..newline];
                    if line.len() <= MAX_PARTIAL
                        && let Some(patch) = parse_web_root_bytes(line)
                    {
                        return Ok((tail, Some(patch)));
                    }
                }
            } else if let Some(first_nl) = mid.iter().position(|&byte| byte == b'\n') {
                mid = &mid[..first_nl];
            }
            block = mid;
        }
        if start == limit && !trailing && (limit > 0 || carry.is_empty()) {
            let patch = if limit == 0 && !discarding {
                parse_web_root_bytes(block)
            } else {
                None
            };
            return Ok((tail, patch));
        }
        if !discarding && block.len() + carry.len() <= MAX_PARTIAL {
            prepend(&mut carry, block);
        } else {
            carry.clear();
            discarding = true;
        }
        end = start;
    }
    let patch = if trailing {
        tail.partial = carry;
        tail.discarding = discarding;
        None
    } else if discarding {
        None
    } else {
        parse_web_root_bytes(&carry)
    };
    Ok((tail, patch))
}

#[test]
fn web_root_search_matches_sliding_windows() {
    let n = WEB_ROOT_MARKER.len();
    let check = |haystack: &[u8]| {
        assert_eq!(
            contains_web_root_marker(haystack),
            haystack.windows(n).any(|w| w == WEB_ROOT_MARKER),
            "{haystack:?}"
        );
    };
    for byte in 0..=u8::MAX {
        let mut bytes = vec![byte; 4 * n];
        check(&bytes);
        for offset in 0..=3 * n {
            bytes.fill(byte);
            bytes[offset..offset + n].copy_from_slice(WEB_ROOT_MARKER);
            check(&bytes);
            for end in offset..offset + n {
                check(&bytes[..end]);
            }
        }
    }
}

const WEB_ROOT_MARKER: &[u8] = b"] Web root: ";

fn contains_web_root_marker(haystack: &[u8]) -> bool {
    const SKIP: [usize; 256] = {
        let n = WEB_ROOT_MARKER.len();
        let mut skip = [n; 256];
        let mut i = 0;
        while i < n - 1 {
            skip[WEB_ROOT_MARKER[i] as usize] = n - 1 - i;
            i += 1;
        }
        skip
    };

    let n = WEB_ROOT_MARKER.len();
    if haystack.len() < n {
        return false;
    }
    let mut i = n - 1;
    let last = WEB_ROOT_MARKER[n - 1];
    while i < haystack.len() {
        let b = haystack[i];
        if b == last && &haystack[i + 1 - n..=i] == WEB_ROOT_MARKER {
            return true;
        }
        i += SKIP[b as usize];
    }
    false
}

fn prepend(carry: &mut Vec<u8>, prefix: &[u8]) {
    carry.extend_from_slice(prefix);
    carry.rotate_right(prefix.len());
}
