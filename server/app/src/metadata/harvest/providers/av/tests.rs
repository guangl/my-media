use super::r18::identifies;
use crate::metadata::harvest::collect::Identifier;
use serde_json::json;

#[test]
fn rejects_truncated_dvd_numbers_even_when_the_provider_returns_a_content_id() {
    let dvd = Identifier::parse("ABC-120").unwrap();
    assert!(!identifies(&dvd, &json!({"content_id":"abc00012"})));
    assert!(!identifies(
        &dvd,
        &json!({"content_id":"abc00120","dvd_id":"ABC-012"})
    ));
    assert!(identifies(&dvd, &json!({"content_id":"abc00120"})));
    assert!(identifies(&dvd, &json!({"content_id":"1abc00120"})));
    assert!(identifies(
        &dvd,
        &json!({"content_id":"other12","dvd_id":"ABC-120"})
    ));
    let product = Identifier::parse("other12").unwrap();
    assert!(identifies(
        &product,
        &json!({"content_id":"other12","dvd_id":"ABC-120"})
    ));
}
