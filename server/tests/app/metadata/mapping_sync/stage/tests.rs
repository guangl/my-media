use super::Property;
use crate::infrastructure::db;
use serde_json::json;

#[test]
fn decodes_property_rows_without_narrowing_numbers_or_collapsing_empty_values() {
    let mut rows = Vec::new();
    db::properties(
        &mut rows,
        &[json!(42), json!(2)],
        &json!({"extra":[u64::MAX, null, [], {}, false, ""]}),
    );
    let fields: Vec<Property> = rows
        .into_iter()
        .map(|row| serde_json::from_value(row).unwrap())
        .collect();
    assert_eq!(fields.len(), 7);
    for (index, field) in fields.iter().enumerate() {
        assert_eq!(
            (field.key, field.position, field.ordinal),
            (42, 2, index as i32 + 1)
        );
    }
    assert_eq!(fields[0].path, ["extra"]);
    assert_eq!(fields[1].path, ["extra", "0"]);
    assert_eq!(
        fields[1].number_value.as_ref().unwrap().as_u64(),
        Some(u64::MAX)
    );
    assert_eq!(fields[2].kind, "null");
    assert_eq!(fields[3].kind, "array");
    assert_eq!(fields[4].kind, "object");
    assert_eq!(fields[5].boolean_value, Some(false));
    assert_eq!(fields[6].string_value.as_deref(), Some(""));
}
