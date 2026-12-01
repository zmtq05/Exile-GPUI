use exile_core::layouts::{LayoutFile, LayoutPicture, parse_file_name, zone_pictures};

#[test]
fn file_names_follow_zone_space_variant_jpg() {
    assert_eq!(
        parse_file_name("1_1_2a 1_3.jpg"),
        Some(LayoutFile {
            zone: "1_1_2a",
            variant: "1_3"
        })
    );
    assert_eq!(
        parse_file_name("g2_4_3 x_x.jpg").map(|file| file.is_top_level()),
        Some(false)
    );
    for top in ["g1_11 1.jpg", "g1_11 9.jpg", "g1_11 x.jpg"] {
        assert!(parse_file_name(top).unwrap().is_top_level(), "{top}");
    }
    for bad in [
        "explanation.jpg",
        "g1_11 1.png",
        "g1_11  1.jpg",
        "g1_11 a.jpg",
        "g1_11 1_.jpg",
        "g1-11 1.jpg",
        " 1.jpg",
        "../x 1.jpg",
    ] {
        assert_eq!(parse_file_name(bad), None, "{bad}");
    }
}

#[test]
fn zone_pictures_are_top_level_files_of_that_zone_in_number_order_with_x_last() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "1_1_2 10.jpg",
        "1_1_2 2.jpg",
        "1_1_2 1.jpg",
        "1_1_2 x.jpg",
        "1_1_2 1_1.jpg",
        "1_1_2 x_x.jpg",
        "1_1_2a 1.jpg",
        "1_1_20 1.jpg",
        "explanation.jpg",
        "1_1_2 3.png",
    ] {
        std::fs::write(dir.path().join(name), b"").unwrap();
    }
    let found: Vec<_> = zone_pictures(dir.path(), "1_1_2")
        .into_iter()
        .map(|LayoutPicture { path, extra }| {
            (
                path.file_name().unwrap().to_str().unwrap().to_owned(),
                extra,
            )
        })
        .collect();
    // 변형이 한 자리 숫자나 x가 아닌 그림("10")은 원본도 최상위로 보지 않는다.
    assert_eq!(
        found,
        [
            ("1_1_2 1.jpg".to_owned(), false),
            ("1_1_2 2.jpg".to_owned(), false),
            ("1_1_2 x.jpg".to_owned(), true),
        ]
    );
    assert!(zone_pictures(dir.path(), "g9_9").is_empty());
    // PoE2 로그의 지역 ID는 대문자가 섞여 있다.
    std::fs::write(dir.path().join("g1_2 1.jpg"), b"").unwrap();
    assert_eq!(zone_pictures(dir.path(), "G1_2").len(), 1);
    assert!(zone_pictures(&dir.path().join("none"), "1_1_2").is_empty());
}
