use super::{UNSAFE, clear_xunlei, enqueue, relative};
use crate::{
    delivery::identity,
    downloads::tests::mounted,
    support::{reply, with_env, with_http},
};
use serde_json::json;
use std::{fs, os::unix::fs::symlink};

#[test]
fn rejects_unverified_or_misdirected_xunlei_cleanup() {
    mounted(|app, root| {
        let tag = "upgrade-11111111111111111111111111111111";
        let hash = "a".repeat(40);
        let url = format!("magnet:?xt=urn:btih:{hash}");
        let base = root.join(tag);
        let receipt = json!({"tag":tag,"_expected":hash,"partial":true,"transfer":{
            "tag":tag,"_expected":hash,"movieId":"k","kind":"movie",
            "url":url,"_selectFeature":{"kind":"movie"},
            "_xl":{"digest":hash,"dest":"dir","id":"t"}
        }});
        assert_eq!(relative(&base, root), Err(UNSAFE));
        for (field, bad) in [
            ("tag", json!("other")),
            ("_expected", json!("wrong")),
            ("_xl", json!({})),
        ] {
            let mut st = app.read();
            st["_quality"]["cleanup"][tag] = receipt.clone();
            st["_quality"]["cleanup"][tag]["transfer"][field] = bad;
            assert_eq!(
                clear_xunlei(&app, &mut st, tag, &base, &mut json!({})),
                Err(UNSAFE)
            );
        }
        symlink(root.join("absent"), &base).unwrap();
        let mut st = app.read();
        st["_quality"]["cleanup"][tag] = receipt.clone();
        assert_eq!(
            clear_xunlei(&app, &mut st, tag, &base, &mut json!({})),
            Err(UNSAFE)
        );
        fs::remove_file(&base).unwrap();
        fs::write(&base, "not a directory").unwrap();
        assert_eq!(
            clear_xunlei(&app, &mut st, tag, &base.join("nested"), &mut json!({})),
            Err(UNSAFE)
        );
        fs::remove_file(&base).unwrap();
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            with_http(
                move |req| match (req.method().as_str(), req.url().path()) {
                    ("GET", "/v1/tasks/t") => {
                        reply(json!({"id":"t","destination_id":"dir","url":url,"status":"paused"}))
                    }
                    ("DELETE", "/v1/tasks/t") => reply(json!({"operation":{"status":"confirmed"}})),
                    p => panic!("{p:?}"),
                },
                || {
                    st["_quality"]["cleanup"][tag]["requested"] = json!(true);
                    assert_eq!(
                        clear_xunlei(&app, &mut st, tag, &base, &mut json!({})),
                        Ok(false)
                    );
                    assert_eq!(st["_quality"]["cleanup"][tag]["confirmed"], true);
                    for (name, manifest, published, permitted) in [
                        ("a.mkv.xltd", json!({"a.mkv":10}), false, true),
                        ("a.mkv", json!({"a.mkv":2}), false, false),
                        ("a\\b", json!({"a\\b":3}), false, false),
                        ("unrelated", json!({"a.mkv":3}), false, false),
                        ("unrelated", json!({"a.mkv":3}), true, false),
                        ("other/a.mkv", json!({"a.mkv":3}), true, false),
                    ] {
                        let path = base.join(name);
                        fs::create_dir_all(path.parent().unwrap()).unwrap();
                        fs::write(&path, "abc").unwrap();
                        let mut st = app.read();
                        let entry = &mut st["_quality"]["cleanup"][tag];
                        *entry = receipt.clone();
                        entry["transfer"]["_xl"]["files"] = manifest;
                        let mut required = json!({});
                        if published {
                            entry["copy"] = json!([]);
                            required[name] = identity(&path).unwrap();
                        }
                        let outcome = clear_xunlei(&app, &mut st, tag, &base, &mut required);
                        if permitted {
                            assert_eq!(outcome, Ok(false));
                            assert_eq!(st["_quality"]["cleanup"][tag]["confirmed"], true);
                            assert_eq!(required[name], identity(&path).unwrap());
                        } else {
                            assert_eq!(outcome, Err(UNSAFE), "{name}");
                            assert!(st["_quality"]["cleanup"][tag]["requested"].is_null());
                        }
                        assert_eq!(fs::read(&path).unwrap(), b"abc");
                        fs::remove_file(path).unwrap();
                    }
                },
            );
        });
    });
}

#[test]
fn cleans_only_exact_completed_single_file_wrappers_after_rejection() {
    mounted(|app, root| {
        let tag = "upgrade-22222222222222222222222222222222";
        let hash = "b".repeat(40);
        let url = format!("magnet:?xt=urn:btih:{hash}");
        let base = root.join(tag);
        let job = json!({
            "tag":tag,"_expected":hash,"movieId":"k","kind":"anime",
            "url":url,"_selectFeature":{"kind":"anime"},
            "_xl":{"digest":hash,"dest":"dir","id":"t"}
        });
        with_env(&[("XUNLEI_API_KEY", "test")], || {
            with_http(
                move |req| match (req.method().as_str(), req.url().path()) {
                    ("GET", "/v1/tasks/t") => reply(json!({
                        "id":"t","destination_id":"dir","url":url,"status":"complete"
                    })),
                    ("GET", "/v1/tasks/paused") => reply(json!({
                        "id":"paused","destination_id":"dir","url":url,"status":"paused"
                    })),
                    ("DELETE", "/v1/tasks/t") => {
                        assert_eq!(req.url().query(), Some("delete_files=true"));
                        reply(json!({"operation":{"status":"accepted"}}))
                    }
                    p => panic!("{p:?}"),
                },
                || {
                    for case in [
                        "smaller",
                        "larger",
                        "partial",
                        "empty",
                        "extra",
                        "multiple",
                        "unbound",
                        "invalid_copy",
                        "paused",
                        "temporary",
                        "zero_bytes",
                        "exact",
                    ] {
                        let name = if case == "temporary" {
                            "第 07 集.mkv.xltd"
                        } else {
                            "第 07 集.mkv"
                        };
                        let file = base.join(name).join(name);
                        let content = if case == "zero_bytes" { "" } else { "abc" };
                        fs::create_dir_all(file.parent().unwrap()).unwrap();
                        fs::write(&file, content).unwrap();
                        let mut st = app.read();
                        st["_upgrades"]["k"] = job.clone();
                        st["_upgrades"]["k"]["_xl"]["files"] = json!({(name):content.len()});
                        enqueue(&mut st, "k", case == "empty");
                        let entry = &mut st["_quality"]["cleanup"][tag];
                        let extra = base.join("other");
                        match case {
                            "smaller" => entry["transfer"]["_xl"]["files"][name] = json!(2),
                            "larger" => entry["transfer"]["_xl"]["files"][name] = json!(4),
                            "partial" => entry["partial"] = json!(true),
                            "extra" => fs::write(&extra, "xyz").unwrap(),
                            "multiple" => entry["transfer"]["_xl"]["files"]["b"] = json!(5),
                            "unbound" => entry["copy"] = json!([]),
                            "invalid_copy" => entry["copy"] = json!({}),
                            "paused" => entry["transfer"]["_xl"]["id"] = json!("paused"),
                            _ => {}
                        }
                        let result = clear_xunlei(&app, &mut st, tag, &base, &mut json!({}));
                        if case == "exact" {
                            assert_eq!(result, Ok(false));
                            assert_eq!(st["_quality"]["cleanup"][tag]["confirmed"], true);
                            fs::remove_file(&file).unwrap();
                            assert_eq!(
                                clear_xunlei(&app, &mut st, tag, &base, &mut json!({})),
                                Ok(true)
                            );
                        } else {
                            let error = if case == "zero_bytes" {
                                "文件已变动或路径无效"
                            } else {
                                UNSAFE
                            };
                            assert_eq!(result, Err(error), "{case}");
                            assert!(st["_quality"]["cleanup"][tag]["requested"].is_null());
                            assert_eq!(fs::read(&file).unwrap(), content.as_bytes());
                            fs::remove_file(&file).unwrap();
                        }
                        if case == "extra" {
                            fs::remove_file(extra).unwrap();
                        }
                    }
                },
            );
        });
    });
}
