use super::{
    BASELINE, CURRENT, INITIAL, batch, display_server_name, limits::capacity, migration_steps,
    properties, records::decode, restore, values,
};
use serde_json::json;

#[test]
fn rebrands_only_the_legacy_default_server_name() {
    assert_eq!(display_server_name("MyMedia"), "片屿");
    assert_eq!(display_server_name("家庭媒体库"), "家庭媒体库");
    assert_eq!(display_server_name("MyMedia NAS"), "MyMedia NAS");
}

#[test]
fn automatic_limits_reserve_cpu_for_playback() {
    assert_eq!(capacity("deep", 2), 1);
    assert_eq!(capacity("subtitle", 8), 2);
    assert_eq!(capacity("metadata", 16), 4);
    assert_eq!(capacity("scan", 4), 2);
    assert_eq!(capacity("file", 8), 1);
}

#[test]
fn installs_once_and_preserves_every_upgrade_path() {
    let fresh = migration_steps(0).unwrap();
    assert_eq!(fresh[0], (BASELINE, INITIAL));
    assert_eq!(fresh.len(), (CURRENT - BASELINE + 1) as usize);
    for version in 1..=CURRENT {
        let targets: Vec<_> = migration_steps(version)
            .unwrap()
            .into_iter()
            .map(|(target, _)| target)
            .collect();
        assert_eq!(targets, (version + 1..=CURRENT).collect::<Vec<_>>());
    }
}

#[test]
fn rejects_composite_results() {
    assert!(decode(2249, &[]).is_err());
}

#[test]
fn preserves_order_and_duplicates_in_database_arrays() {
    let mut array = Vec::new();
    for n in [1_i32, 1, 23, 4, 1, 4, 3, -1, 4, -2, 4, 3] {
        array.extend(n.to_be_bytes());
    }
    assert_eq!(decode(1007, &array).unwrap(), json!([3, null, -2, 3]));
    assert!(decode(1007, &array[..array.len() - 1]).is_err());
    let fraction = [2_i16, 0, 16384, 2, 13, 2500]
        .into_iter()
        .flat_map(i16::to_be_bytes)
        .collect::<Vec<_>>();
    assert_eq!(decode(1700, &fraction).unwrap(), json!(-13.25));
}

#[test]
fn restores_nested_optional_properties_from_ordinary_columns() {
    let obj =
        json!({"empty":[],"nullable":null,"names":["a","a",null],"nested":{"key":true,"n":-3.25}});
    let mut rows = vec![];
    properties(&mut rows, &[], &obj);
    let values=rows.iter().map(|r|json!({"path":r[1],"kind":r[2],"string_value":r[3],"number_value":r[4],"boolean_value":r[5]})).collect();
    let mut restored = json!({"title":"kept"});
    restore(&mut restored, values).unwrap();
    assert_eq!(
        restored.as_object_mut().unwrap().remove("title"),
        Some(json!("kept"))
    );
    assert_eq!(restored, obj);
}

#[test]
fn binds_each_batch_column_without_changing_the_rest_of_the_query() {
    let sql =
        "WITH requested(id,revision) AS (VALUES ($4::uuid, $5::bigint)) SELECT * FROM requested";
    let types = &["uuid", "bigint"];
    assert_eq!(values(sql, 3, types, 1), sql);
    assert_eq!(
        values(sql, 3, types, 2),
        "WITH requested(id,revision) AS (VALUES ($4::uuid, $5::bigint), ($6::uuid, $7::bigint)) SELECT * FROM requested"
    );
    assert_eq!(
        values(sql, 3, types, 0),
        "WITH requested(id,revision) AS (SELECT NULL::uuid, NULL::bigint WHERE false) SELECT * FROM requested"
    );
}

#[test]
fn batch_writes_bind_flat_rows_and_reject_nested_records() {
    let sql = "INSERT INTO sample(id, name) VALUES ($1::uuid, $2::text)";
    let types = &["uuid", "text"];
    let id = "00000000-0000-0000-0000-000000000001";
    let rows = [json!([id, "O'Brien"]), json!([id, null])];
    assert!(batch(sql, &[], types, &rows).is_ok());
    assert!(batch(sql, &[], types, &[json!([id])]).is_err());
    assert!(batch(sql, &[], types, &[json!([id, {"name":"nested"}])]).is_err());
}
