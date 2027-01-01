use std::io::{self, Read};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum EntryError {
    Read,
    Size,
    Write,
}

fn read_chunk(reader: &mut impl Read, buffer: &mut [u8]) -> Result<usize, EntryError> {
    loop {
        match reader.read(buffer) {
            Ok(count) => return Ok(count),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(EntryError::Read),
        }
    }
}

pub(crate) fn copy_entry(
    entry: &mut impl Read,
    size: u64,
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<(), EntryError> {
    let mut limited = entry.take(size);
    let mut buffer = [0; 8192];
    while limited.limit() != 0 {
        let count = read_chunk(&mut limited, &mut buffer)?;
        if count == 0 {
            return Err(EntryError::Size);
        }
        write(&buffer[..count]).map_err(|_| EntryError::Write)?;
    }
    if read_chunk(entry, &mut [0])? != 0 {
        return Err(EntryError::Size);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{ErrorKind, Write as _};

    struct FailOnce(Option<ErrorKind>);

    impl Read for FailOnce {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            match self.0.take() {
                Some(kind) => Err(kind.into()),
                None => Ok(0),
            }
        }
    }

    #[test]
    fn copy_retries_interrupted_reads() {
        let mut entry = FailOnce(Some(ErrorKind::Interrupted)).chain(&b"x"[..]);
        let mut output = Vec::new();
        assert_eq!(
            copy_entry(&mut entry, 1, |bytes| output.write_all(bytes)),
            Ok(())
        );
        assert_eq!(output, b"x");
    }

    #[test]
    fn copy_retries_interrupted_eof_check_without_writing_extra_bytes() {
        for (tail, expected) in [(&b""[..], Ok(())), (&b"y"[..], Err(EntryError::Size))] {
            let mut entry = (&b"x"[..])
                .chain(FailOnce(Some(ErrorKind::Interrupted)))
                .chain(tail);
            let mut output = Vec::new();
            assert_eq!(
                copy_entry(&mut entry, 1, |bytes| output.write_all(bytes)),
                expected
            );
            assert_eq!(output, b"x");
        }
    }

    #[test]
    fn copy_propagates_invalid_data_during_read_and_eof_check() {
        for size in [0, 1] {
            let mut entry = FailOnce(Some(ErrorKind::InvalidData));
            assert_eq!(
                copy_entry(&mut entry, size, |_| Ok(())),
                Err(EntryError::Read)
            );
        }
    }

    #[test]
    fn copy_checks_the_declared_size_without_writing_past_it() {
        for (length, size) in [(0, 0), (1, 0), (8193, 8192), (8192, 8193), (8193, 8193)] {
            let input = vec![42; length];
            let mut output = Vec::new();
            let result = copy_entry(&mut input.as_slice(), size as u64, |bytes| {
                output.write_all(bytes)
            });
            assert_eq!(
                result,
                if length == size {
                    Ok(())
                } else {
                    Err(EntryError::Size)
                }
            );
            assert_eq!(output, input[..length.min(size)]);
        }
    }

    #[test]
    fn write_failure_is_distinct_from_a_read_or_size_error() {
        assert_eq!(
            copy_entry(&mut &b"x"[..], 1, |_| Err(io::ErrorKind::WriteZero.into())),
            Err(EntryError::Write)
        );
    }
}
