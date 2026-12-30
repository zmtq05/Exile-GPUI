use std::io::Read;

use base64::engine::general_purpose::{STANDARD_PAD_INDIFFERENT, URL_SAFE_PAD_INDIFFERENT};
use base64::{DecodeError, Engine as _};
use flate2::bufread::ZlibDecoder;

use super::PobError;

const INPUT_LIMIT: usize = 2 * 1024 * 1024;
const XML_LIMIT: usize = 64 * 1024 * 1024;

/// Decodes raw XML or a single base64-encoded zlib stream without parsing XML.
///
/// Limits apply to the original input bytes and inflated bytes, respectively.
/// Raw XML retains its internal UTF-8 bytes after outer ASCII whitespace trim.
/// Base64 error offsets refer to the original input, including leading space;
/// invalid lengths point just past the last non-whitespace input byte.
pub fn decode(input: &str) -> Result<Vec<u8>, PobError> {
    if input.len() > INPUT_LIMIT {
        return Err(PobError::TooLarge { limit: INPUT_LIMIT });
    }

    let without_leading = input.trim_ascii_start();
    let start = input.len() - without_leading.len();
    let text = without_leading.trim_ascii_end();
    if text.is_empty() {
        return Err(PobError::Empty);
    }
    let xml_start = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if xml_start
        .trim_start_matches([' ', '\t', '\r', '\n'])
        .starts_with('<')
    {
        return Ok(text.as_bytes().to_vec());
    }

    let engine = if text.bytes().any(|byte| matches!(byte, b'-' | b'_')) {
        &URL_SAFE_PAD_INDIFFERENT
    } else {
        &STANDARD_PAD_INDIFFERENT
    };
    let compressed = engine.decode(text).map_err(|error| {
        let offset = match error {
            DecodeError::InvalidByte(offset, _) | DecodeError::InvalidLastSymbol { offset, .. } => {
                offset
            }
            DecodeError::InvalidLength(length) => length,
            DecodeError::InvalidPadding => text.len(),
        };
        PobError::Base64 {
            offset: start + offset,
        }
    })?;

    let mut decoder = ZlibDecoder::new(compressed.as_slice());
    let mut xml = Vec::new();
    decoder
        .by_ref()
        .take(XML_LIMIT as u64)
        .read_to_end(&mut xml)
        .map_err(|_| PobError::Zlib)?;

    let mut overflow = [0; 1];
    if xml.len() == XML_LIMIT && decoder.read(&mut overflow).map_err(|_| PobError::Zlib)? != 0 {
        return Err(PobError::TooLarge { limit: XML_LIMIT });
    }
    if !decoder.into_inner().is_empty() {
        return Err(PobError::Zlib);
    }
    Ok(xml)
}
