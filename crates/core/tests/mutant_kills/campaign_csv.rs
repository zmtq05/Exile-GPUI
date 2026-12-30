use super::campaign_times;

#[test]
fn a_broken_timestamp_preserves_the_next_multiline_record_and_the_final_row() {
    let mut rows = concat!(
        "\"unfinished\n",
        "\"two,\nlines\",0:01,0:02,0:03\n",
        "last,0:04,0:05,0:09",
    );
    assert_eq!(campaign_times(&mut rows), None);
    assert_eq!(campaign_times(&mut rows), Some("0:01,0:02,0:03"));
    assert_eq!(campaign_times(&mut rows), Some("0:04,0:05,0:09"));
    assert!(rows.is_empty());
}
