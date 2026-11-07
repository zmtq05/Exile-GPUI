use exile_core::*;

#[test]
fn line_col_counts_chars_not_bytes() {
    let t = "a = 1\n한글 = \"x\"\n";
    assert_eq!(line_col(t, 0), (1, 1));
    let off = t.find('=').unwrap(); // 첫 줄
    assert_eq!(line_col(t, off), (1, 3));
    let off2 = t.rfind('=').unwrap(); // 둘째 줄, "한글 " 뒤
    assert_eq!(line_col(t, off2), (2, 4));
}

#[test]
fn severity_of_kinds() {
    use DiagnosticKind::*;
    for k in [MissingTranslation, StaleTranslation, UnusedTranslation] {
        assert_eq!(k.severity(), Severity::Warning);
    }
    for k in [Parse, EmptySection, UnknownId, DuplicateId] {
        assert_eq!(k.severity(), Severity::Error);
    }
}
