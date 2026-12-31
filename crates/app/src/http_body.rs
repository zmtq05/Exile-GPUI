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
