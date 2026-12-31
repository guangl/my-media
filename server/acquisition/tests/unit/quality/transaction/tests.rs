use super::{STALE, Work, execute};
use crate::{
    downloads::{DUPLICATE, tests::HASH},
    remove,
    tests::service,
};
use serde_json::json;
use tempfile::tempdir;

#[test]
fn transfer_install_rechecks_pause_and_shutdown_after_staging() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let mut st = app.read();
    st["live"] = json!(false);
    app.commit(&st).unwrap();
    let verify = || Ok(());
    // Manual installs are allowed when the scheduler was already paused.
    Work::new(&app, "m").install(&mut st, verify).unwrap();
    st["live"] = json!(true);
    app.commit(&st).unwrap();
    Work::new(&app, "m").install(&mut st, verify).unwrap();
    let mut paused = Work::new(&app, "m");
    let mut latest = st.clone();
    latest["live"] = json!(false);
    app.commit(&latest).unwrap();
    assert_eq!(paused.install(&mut st, verify), Err(STALE));
    drop(paused);
    app.shutdown();
    assert_eq!(Work::new(&app, "m").install(&mut st, verify), Err(STALE));
}

#[test]
fn transfer_reservation_rejects_changed_jobs_revisions_and_queued_decisions() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let mut initial = app.read();
    initial["live"] = json!(true);
    for path in [
        "/_upgrades/m",
        "/_revisions/m",
        "/_quality/retry/m",
        "/_quality/switch/m",
        "/_quality/rejected/m",
        "/_quality/later/m",
    ] {
        app.commit(&initial).unwrap();
        let mut work = Work::new(&app, "m");
        let mut current = initial.clone();
        let mut field = &mut current;
        for name in path.split('/').skip(1) {
            field = &mut field[name];
        }
        *field = json!({"tag":"changed"});
        app.commit(&current).unwrap();
        let mut local = initial.clone();
        local["_upgrades"]["m"] = json!({"tag":"new"});
        assert_eq!(work.checkpoint(&mut local), Err(STALE), "{path}");
        assert_eq!(app.read(), current);
    }
}

#[test]
fn transfer_reservation_refuses_paused_stopping_or_duplicate_downloads() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let mut st = app.read();
    st["live"] = json!(false);
    app.commit(&st).unwrap();
    let mut local = st.clone();
    local["_upgrades"]["m"] = json!({"tag":"new","_expected":HASH});
    assert_eq!(Work::new(&app, "m").seal(&mut local), Err(STALE));
    st["live"] = json!(true);
    app.commit(&st).unwrap();
    let mut work = Work::new(&app, "m");
    st["jobs"]["subscription"] = json!({"_expected":HASH});
    app.commit(&st).unwrap();
    assert_eq!(work.seal(&mut local), Err(DUPLICATE));
    app.shutdown();
    assert_eq!(work.seal(&mut local), Err(STALE));
    assert!(app.read()["_upgrades"]["m"].is_null());
}

#[test]
fn transfer_checkpoint_preserves_concurrent_edits_and_rebases_removals() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let mut st = app.read();
    st["_upgrades"]["m"] = json!({"tag":"old"});
    st["_quality"]["titles"]["m"] = json!("Old");
    st["_quality"]["cleanup"]["other"] = json!({"confirmed":false});
    app.commit(&st).unwrap();
    let mut work = Work::new(&app, "m");
    let mut latest = st.clone();
    latest["_quality"]["cleanup"]["other"]["confirmed"] = json!(true);
    latest["_quality"]["titles"]["other"] = json!("New");
    latest["_quality"]["release"] = json!("updated");
    app.commit(&latest).unwrap();
    remove(&mut st["_upgrades"], "m");
    remove(&mut st["_quality"]["titles"], "m");
    st["_quality"]["later"]["m"] = json!(11);
    st["_quality"]["owner"] = json!("m");
    st["_quality"]["cleanup"]["old"] = json!({"partial":true});
    work.checkpoint(&mut st).unwrap();
    assert_eq!(app.read(), st);
    assert!(st["_upgrades"].get("m").is_none());
    let q = &st["_quality"];
    assert_eq!(q["titles"], json!({"other":"New"}));
    assert_eq!(q["later"]["m"], 11);
    assert_eq!(q["owner"], "m");
    assert_eq!(q["release"], "updated");
    assert_eq!(
        q["cleanup"],
        json!({"other":{"confirmed":true},"old":{"partial":true}})
    );
    let mut latest = st.clone();
    latest["_quality"]["titles"]["other"] = json!("Revised");
    app.commit(&latest).unwrap();
    work.checkpoint(&mut st).unwrap();
    assert_eq!(st, latest);
}

#[test]
fn transfer_cancel_requires_current_tag_and_resolved_submission() {
    let temp = tempdir().unwrap();
    let app = service(&temp, false, false);
    let _busy = app.transfers.lock().unwrap();
    let tag = "upgrade-0123456789abcdef0123456789abcdef";
    let mut st = app.read();
    st["_upgrades"]["m"] = json!({"tag":tag,"_expected":HASH,"state":"下载中"});
    app.commit(&st).unwrap();
    let request = json!({"op":"cancel","tag":tag,"_movie":{"itemId":"m"}});
    for invalid in [
        json!({"op":"cancel","tag":tag}),
        json!({"op":"cancel","_movie":{"itemId":"m"}}),
        json!({"op":"cancel","_movie":{"itemId":"m"},"tag":"outdated"}),
    ] {
        assert_eq!(execute(&app, &invalid), Err(STALE));
        assert_eq!(app.read(), st);
    }
    for state in ["提交中", "等待迅雷确认"] {
        st["_upgrades"]["m"]["state"] = json!(state);
        app.commit(&st).unwrap();
        assert_eq!(execute(&app, &request), Err(STALE));
        assert_eq!(app.read(), st);
    }
    st["_upgrades"]["m"]["state"] = json!("下载中");
    app.commit(&st).unwrap();
    assert_eq!(execute(&app, &request), Ok(json!({"cancelled":true})));
    let saved = app.read();
    assert!(saved["_upgrades"].get("m").is_none());
    assert_eq!(saved["_quality"]["cleanup"][tag]["partial"], true);
}
