// Integration tests for the R1 factsheet: deterministic extraction of
// precision-critical identifiers (git SHAs, UUIDs, versions, ticket codes,
// large integers) and their preservation when summarize.rs collapses a large
// output — the dropped head region must not silently lose exact ids.

use squeez::context::factsheet::{extract, MAX_FACTS};

#[test]
fn extracts_all_identifier_classes() {
    let text = "deploy v1.34.6 commit a1347daf9b2c41e0 for PROJ-1482 \
                trace 550e8400-e29b-41d4-a716-446655440000 build 20260710";
    let facts = extract(text);
    assert!(facts.contains(&"a1347daf9b2c41e0".to_string()));
    assert!(facts.contains(&"550e8400-e29b-41d4-a716-446655440000".to_string()));
    assert!(facts.contains(&"v1.34.6".to_string()));
    assert!(facts.contains(&"PROJ-1482".to_string()));
    assert!(facts.contains(&"20260710".to_string()));
}

#[test]
fn output_is_deterministic_and_tier_ordered() {
    let text = "v2.0.1 PROJ-7 abc1234def 550e8400-e29b-41d4-a716-446655440000";
    let a = extract(text);
    let b = extract(text);
    assert_eq!(a, b);
    // Tier 0 (UUID, hex) first, then ticket, then version.
    assert_eq!(
        a,
        vec![
            "550e8400-e29b-41d4-a716-446655440000".to_string(),
            "abc1234def".to_string(),
            "PROJ-7".to_string(),
            "v2.0.1".to_string(),
        ]
    );
}

#[test]
fn budgets_are_enforced() {
    // Many distinct ids → never more than MAX_FACTS, never over 256 joined chars.
    let text: String = (0..100).map(|i| format!("abcd{:05} ", i)).collect();
    let facts = extract(&text);
    assert!(facts.len() <= MAX_FACTS);
    assert!(facts.join(" ").len() <= 256);
}

