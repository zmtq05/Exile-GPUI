use std::io::{Cursor, Read};

use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter, write::SimpleFileOptions};

fn archive(input: impl Read) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .last_modified_time(DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap())
        .compression_method(CompressionMethod::Deflated);
    zip.start_file("datapack/notice.txt", options).unwrap();
    super::write_zip_data(input, &mut zip).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn short_reads_do_not_change_the_published_zip() {
    let notice = (0..18_000)
        .map(|i| format!("Fixture {i:08} 표본\n"))
        .collect::<String>();
    let bytes = notice.as_bytes();
    let (first, rest) = bytes.split_at(4096);
    let whole = archive(bytes);
    let split = archive(first.chain(rest));

    let mut unpacked = Vec::new();
    ZipArchive::new(Cursor::new(&split))
        .unwrap()
        .by_name("datapack/notice.txt")
        .unwrap()
        .read_to_end(&mut unpacked)
        .unwrap();
    assert!(unpacked == bytes, "ZIP에서 복원한 내용이 다릅니다");
    assert!(whole == split, "입력을 나눠 읽으면 ZIP이 달라집니다");
}
