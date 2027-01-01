use futures::AsyncReadExt as _;
use http_client::AsyncBody;
use std::io;

pub(crate) async fn read_limited(body: AsyncBody, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    body.take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .await?;
    Ok((bytes.len() <= limit).then_some(bytes))
}

pub(crate) async fn read_text_limited(body: AsyncBody, limit: usize) -> io::Result<Option<String>> {
    let Some(bytes) = read_limited(body, limit).await? else {
        return Ok(None);
    };
    String::from_utf8(bytes).map(Some).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    #[test]
    fn text_limit_counts_bytes_before_decoding() {
        let read = |bytes: &[u8], limit| block_on(read_text_limited(bytes.to_vec().into(), limit));
        assert_eq!(read("룬".as_bytes(), 3).unwrap().as_deref(), Some("룬"));
        assert_eq!(read("룬".as_bytes(), 1).unwrap(), None);
        assert_eq!(read(&[0xff], 0).unwrap(), None);
        assert_eq!(
            read(&[0xff], 1).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
