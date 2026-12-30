use super::{
    BASELINE, CURRENT, Database, INITIAL, ValueRow, batch, display_server_name, document,
    limits::capacity, migration_steps, projection, properties, records::decode, restore,
    subtitle_filters, transport, url, values,
};
use crate::mymedia::v1::ConfigureRequest;
use serde_json::json;
use std::net::IpAddr;

#[tokio::test]
async fn pins_every_postgres_destination_before_opening_a_socket() {
    for raw in [
        "user=local dbname=missing_host",
        "postgresql://app:secret@8.8.8.8/db",
        "host=127.0.0.1 hostaddr=1.1.1.1",
        "hostaddr=10.0.0.2,8.8.8.8",
        "host=127.0.0.1,8.8.8.8",
        "postgresql://127.0.0.1/db?host=169.254.169.254",
        "postgresql://[::ffff:8.8.8.8]/db",
        "host=localhost,localhost hostaddr=127.0.0.1",
        "host=provider.invalid",
    ] {
        assert!(transport::pinned(raw).await.is_err(), "{raw}");
    }
    let config =
        transport::pinned("host=localhost,192.168.1.7 port=5432,5433 user=app dbname=media")
            .await
            .unwrap();
    assert_eq!(
        config.get_hostaddrs(),
        &[
            "127.0.0.1".parse::<IpAddr>().unwrap(),
            "192.168.1.7".parse().unwrap()
        ]
    );
    assert_eq!(config.get_ports(), &[5432, 5433]);
    assert_eq!(config.get_dbname(), Some("media"));
    assert!(transport::pinned("hostaddr=fd00::1").await.is_ok());
    assert!(
        transport::pinned("host=/tmp dbname=media")
            .await
            .unwrap()
            .get_hostaddrs()
            .is_empty()
    );
    assert!(transport::pinned("host=/tmp,localhost").await.is_err());
    let error = transport::establish("host=127.0.0.1 port=0 user=private")
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("PostgreSQL"));
    assert!(!error.contains("private"));
}

#[tokio::test]
async fn restricts_database_setup_without_persisting_the_resolved_address() {
    let mut request = ConfigureRequest {
        host: "8.8.8.8".into(),
        user: "media".into(),
        database: "media".into(),
        password: "p' hostaddr=1.1.1.1".into(),
        port: 5432,
        ..Default::default()
    };
    assert!(url(&request).is_err());
    request.host = "localhost".into();
    let saved = url(&request).unwrap();
    assert!(saved.starts_with("host='localhost'"));
    let config = transport::pinned(&saved).await.unwrap();
    assert_eq!(
        config.get_hostaddrs(),
        &["127.0.0.1".parse::<IpAddr>().unwrap()]
    );
    assert_eq!(config.get_password(), Some(request.password.as_bytes()));
}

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

#[test]
fn decodes_scalar_formats_and_rejects_malformed_results() {
    assert_eq!(decode(700, &1.25_f32.to_be_bytes()).unwrap(), 1.25);
    assert_eq!(
        decode(1114, &0_i64.to_be_bytes()).unwrap(),
        "2000-01-01T00:00:00"
    );
    for words in [&[2, 0, 23][..], &[1, 0, 23, 3, 1, 0], &[1, 0, 23, 0, 1, 0]] {
        let input: Vec<_> = words.iter().copied().flat_map(i32::to_be_bytes).collect();
        assert!(decode(1007, &input).is_err());
    }
    for input in [vec![4], vec![0; 6], vec![0, 1, 0, 1, 0, 0, 0, 0]] {
        assert!(decode(1700, &input).is_err());
    }
    assert!(restore(&mut json!({}), json!([{"path":["x"],"kind":"invalid"}])).is_err());
    let mut row = ValueRow {
        data: json!({"id":1,"probe":{"width":720},"supplement":{"width":320,"height":480},"tracks":[]}),
    };
    assert_eq!(
        row.media_info(),
        json!({"width":720,"height":480,"tracks":[]})
    );
    assert_eq!(row.data, json!({"id":1}));
    let mut rows = vec![];
    document(&mut rows, &[], &json!(["a", null]));
    assert_eq!(rows.len(), 3);
}

#[test]
fn renders_typed_predicates_and_rejects_unknown_placeholders() {
    for key in [
        "priority_kind",
        "automatic_provider",
        "air_season",
        "ratings",
        "rating_locks",
        "rating_id",
    ] {
        let rendered = projection::render(&format!("@{{{key}}}"));
        assert!(!rendered.is_empty() && !rendered.contains("@{"));
    }
    for invalid in ["@{target:unknown}", "@{unknown}", "@{unclosed"] {
        assert!(std::panic::catch_unwind(|| projection::render(invalid)).is_err());
    }
    let sql = subtitle_filters::render("{{controllable}} AND {{original}} AND {{public_identity}}");
    for fragment in [
        "running",
        "c.meta_verified_original",
        "c.meta_verified_title",
        "c.refresh_failures",
        "c.meta_date",
    ] {
        assert!(sql.contains(fragment), "{sql}");
    }
    assert!(std::panic::catch_unwind(|| subtitle_filters::render("{{unsupported}}")).is_err());
}

#[tokio::test]
async fn copy_requires_an_explicit_database() {
    assert!(Database::default().copy_connection().await.is_err());
}
