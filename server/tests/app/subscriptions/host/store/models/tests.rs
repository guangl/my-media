use super::{MODELS, model};
use std::collections::HashSet;

#[test]
fn resolves_each_record_and_its_columns_unambiguously() {
    let mut records = HashSet::new();
    for record in MODELS {
        assert!(records.insert(record.name), "duplicate {}", record.name);
        let schema = model(record.name).unwrap();
        assert_eq!(schema.columns, record.columns);
        let mut keys = HashSet::new();
        let mut columns = HashSet::new();
        for &(key, column, _) in schema.columns {
            assert!(keys.insert(key), "duplicate {}.{key}", record.name);
            assert!(columns.insert(column), "duplicate {}.{column}", record.name);
        }
    }
    assert!(model("unknown-provider-record").is_none());
}
