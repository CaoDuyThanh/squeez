use squeez::strategies::truncation::{apply, Keep};

#[test]
fn truncates_head() {
    let lines: Vec<String> = (0..100).map(|i| i.to_string()).collect();
    let r = apply(lines, 20, Keep::Head);
    // The kept lines only: no notice line. The header key marks cut output.
    assert_eq!(r.len(), 20);
    assert_eq!(r[0], "0");
    assert_eq!(r[19], "19");
    assert!(!r.iter().any(|l| l.contains("lines truncated")), "notice must be gone: {r:?}");
}

#[test]
fn truncates_tail() {
    let lines: Vec<String> = (0..100).map(|i| i.to_string()).collect();
    let r = apply(lines, 20, Keep::Tail);
    assert_eq!(r.len(), 20);
    assert_eq!(r[0], "80"); // first kept line
    assert_eq!(r[19], "99");
    assert!(!r.iter().any(|l| l.contains("lines truncated")), "notice must be gone: {r:?}");
}

#[test]
fn no_truncation_under_limit() {
    let lines: Vec<String> = (0..10).map(|i| i.to_string()).collect();
    assert_eq!(apply(lines, 20, Keep::Head).len(), 10);
}
