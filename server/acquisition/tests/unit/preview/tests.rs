use super::{build, files};
use crate::{
    compat::start,
    support::{with_env, with_http},
};
use axum::http::Response;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::symlink};
use tempfile::tempdir;

#[test]
fn imports_legacy_inventory_and_refuses_to_overwrite_private_state() {
    let tmp = tempdir().unwrap();
    let input = tmp.path().join("input.json");
    let output = tmp.path().join("demo/preview.json");
    let row = json!({"title":"Show","season":1,"url":"https://example.org/rss","enable":true});
    let args = ["preview".into(), input.clone().into_os_string()];
    with_env(&[("STATE", output.to_str().unwrap())], || {
        assert!(start(&["preview".into(), "a".into(), "b".into(), "c".into()]).is_err());
        assert!(build(&[], &mut &b"[[],null]"[..]).is_err());
        fs::write(&input, "[[],null]").unwrap();
        assert!(start(&args).is_err());
        fs::write(
            &input,
            r#"[[{"kind":"movie","title":"Movie","ref":"tmdb:7"}],{}]"#,
        )
        .unwrap();
        assert!(start(&args).is_err());
        assert!(!output.exists());
        fs::write(
            &input,
            json!([[row],{"Show/1":["Show S01E02.mkv"]}]).to_string(),
        )
        .unwrap();
        with_http(
            |r| {
                assert_eq!(r.url().as_str(), "https://example.org/rss");
                Ok(Response::new("<rss><channel/></rss>".to_owned()).into())
            },
            || start(&args).unwrap(),
        );
        let bytes = fs::read(&output).unwrap();
        let state: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state["live"], false);
        assert_eq!(state["jobs"], json!({}));
        assert_eq!(
            state["status"]
                .as_object()
                .unwrap()
                .values()
                .next()
                .unwrap()["have"],
            json!([2])
        );
        assert!(start(&args).is_err());
        assert_eq!(fs::read(&output).unwrap(), bytes);
    });
}

#[test]
fn inventory_reads_only_regular_nonempty_files_from_enabled_seasons() {
    let tmp = tempdir().unwrap();
    let library = tmp.path().canonicalize().unwrap();
    let dir = library.join("Show/Season 1");
    let input = library.join("ani.json");
    let output = library.join("demo.json");
    let mut show = json!({"title":"Show","season":1,"url":"https://example.org/rss","enable":true});
    assert!(files(&library, &show).unwrap().is_empty());
    fs::create_dir_all(dir.join("folder")).unwrap();
    fs::write(dir.join("empty"), []).unwrap();
    fs::write(dir.join("Show S01E01.mkv"), [1]).unwrap();
    symlink(dir.join("Show S01E01.mkv"), dir.join("alias")).unwrap();
    let mut disabled = show.clone();
    disabled["season"] = json!(2);
    disabled["enable"] = json!(false);
    fs::write(&input, json!([show, disabled]).to_string()).unwrap();
    with_env(&[("STATE", output.to_str().unwrap())], || {
        start(&[
            "preview".into(),
            input.into_os_string(),
            library.clone().into_os_string(),
        ])
        .unwrap();
    });
    let state: Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
    assert_eq!(state["inventory"], json!({"Show/1":["Show S01E01.mkv"]}));
    symlink(&library, library.join("mirror")).unwrap();
    assert!(files(&library.join("mirror"), &show).is_err());
    symlink(dir, library.join("Show/Season 2")).unwrap();
    show["season"] = json!(2);
    assert!(files(&library, &show).is_err());
}

#[test]
fn empty_arguments_start_the_server_and_report_bind_errors() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("state.json");
    with_env(
        &[
            ("STATE", path.to_str().unwrap()),
            ("MYMEDIA_BIND", "invalid-bind-address"),
        ],
        || {
            assert!(start(&[]).unwrap_err().is::<std::io::Error>());
        },
    );
    assert!(path.with_extension("lock").is_file());
    assert!(!path.exists());
}
