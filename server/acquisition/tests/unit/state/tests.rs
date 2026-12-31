//! Legacy file adapters are only used by command and migration fixtures.
use super::Acquisition;
use crate::{Result, migration};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path as FilePath, PathBuf},
    sync::{Arc, mpsc},
};
use tempfile::{NamedTempFile, tempdir};

fn write_json(path: &FilePath, v: &Value) -> Result<()> {
    let write = || -> std::io::Result<()> {
        let mut tmp = NamedTempFile::new_in(path.parent().unwrap())?;
        serde_json::to_writer(&mut tmp, v)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    };
    write().map_err(|_| "无法保存订阅状态")
}

impl Acquisition {
    pub fn hosted(
        path: PathBuf,
        relocated: impl Fn(&Value) -> Result<bool> + Send + Sync + 'static,
    ) -> Result<(Arc<Self>, mpsc::Receiver<()>)> {
        #[cfg(feature = "fixtures")]
        let preview = crate::var("MYMEDIA_TEST_GATEWAY") == "1";
        #[cfg(not(feature = "fixtures"))]
        let preview = false;
        let (mut service, rx) = Self::open(path, String::new(), preview, false)?;
        let engine = Arc::get_mut(&mut service).unwrap();
        engine.relocated = Box::new(relocated);
        let mut state = engine.read();
        if migration::restore(&mut state) {
            engine.commit(&state)?;
        }
        Ok((service, rx))
    }

    /// Never reconcile or rewrite an existing library during a dry run.
    pub fn for_cutover(path: PathBuf) -> Result<Arc<Self>> {
        if !path.is_absolute() {
            return Err("需要主服务订阅状态文件的绝对路径");
        }
        Ok(Self::open(path, String::new(), false, false)?.0)
    }

    pub(crate) fn open(
        path: PathBuf,
        _token: String,
        preview: bool,
        private: bool,
    ) -> Result<(Arc<Self>, mpsc::Receiver<()>)> {
        let target = path.clone();
        Self::initialize(
            path,
            None,
            Box::new(move |_, v| write_json(&target, v)),
            _token,
            preview,
            private,
            false,
        )
    }
}

#[test]
fn durable_owner_ignores_files_and_stops_on_unconfirmed_writes() {
    let state = json!({"shows":{},"live":false});
    let (service, _) = Acquisition::persistent(
        "".into(),
        Some(state),
        Box::new(|before, after| {
            assert_eq!(before.unwrap()["interval"], 15);
            assert_eq!(after["interval"], 25);
            Err("not committed")
        }),
        |_| Ok(false),
        true,
    )
    .unwrap();
    assert_eq!(
        service.command("interval", &json!({"minutes":25})),
        Err("not committed")
    );
    assert!(service.stopping());
    assert_eq!(service.read()["interval"], 15);
}

#[test]
fn validates_credentials_even_on_an_existing_database() {
    let state = json!({"shows":{},"live":false,"_personalFeed":{"key":"token","limit":0}});
    assert!(matches!(
        Acquisition::persistent(
            "".into(),
            Some(state),
            Box::new(|_, _| panic!()),
            |_| Ok(false),
            false
        ),
        Err("个人 RSS 无效")
    ));
}

#[test]
fn imports_feed_once_and_publishes_receipt_removal() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.json");
    let feed = path.with_extension("anibt");
    fs::write(&feed, br#"{"key":"fixture","limit":50}"#).unwrap();
    let (tx, rx) = mpsc::channel();
    let (owner, _) = Acquisition::persistent(
        path.clone(),
        None,
        Box::new(move |before, after| {
            tx.send((before.cloned(), after.clone())).unwrap();
            Ok(())
        }),
        |_| Ok(false),
        false,
    )
    .unwrap();
    let mut st = owner.read();
    assert_eq!(st["_personalFeed"], json!({"key":"fixture","limit":50}));
    assert_eq!(rx.try_recv().unwrap(), (None, st.clone()));
    owner.save_receipt(&st, Some("tag")).unwrap();
    assert!(rx.try_recv().is_err());
    let before = st.clone();
    st["_quality"]["cleanup"]["tag"] = json!({"delivery":true});
    owner.save_receipt(&st, Some("tag")).unwrap();
    assert_eq!(rx.try_recv().unwrap(), (Some(before), st.clone()));
    let before = st.clone();
    st["_quality"]["cleanup"] = json!({});
    owner.save_receipt(&st, Some("tag")).unwrap();
    assert_eq!(rx.try_recv().unwrap(), (Some(before), st.clone()));
    drop(owner);
    fs::write(feed, b"invalid").unwrap();
    let (restored, _) = Acquisition::persistent(
        path,
        Some(st.clone()),
        Box::new(|_, _| panic!("unexpected rewrite")),
        |_| Ok(false),
        false,
    )
    .unwrap();
    assert_eq!(restored.read(), st);
}

#[test]
fn rejects_unreadable_or_invalid_feed_before_import() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.json");
    let feed = path.with_extension("anibt");
    let open = || {
        Acquisition::persistent(
            path.clone(),
            None,
            Box::new(|_, _| panic!("unexpected write")),
            |_| Ok(false),
            false,
        )
        .err()
    };
    for invalid in [
        json!({}),
        json!({"key":"","limit":1}),
        json!({"key":"a b","limit":1}),
        json!({"key":"ok"}),
        json!({"key":"ok","limit":201}),
    ] {
        fs::write(&feed, invalid.to_string()).unwrap();
        assert_eq!(open(), Some("个人 RSS 无效"));
    }
    fs::remove_file(&feed).unwrap();
    fs::create_dir(&feed).unwrap();
    assert_eq!(open(), Some("无法读取个人 RSS"));
}

#[test]
fn stale_progress_is_a_definite_rollback_and_does_not_stop_the_writer() {
    let (app, _) = Acquisition::persistent(
        "".into(),
        Some(json!({"shows":{},"live":false})),
        Box::new(|_, after| {
            if after["interval"] == 25 {
                Err(super::PROGRESS_CHANGED)
            } else {
                Ok(())
            }
        }),
        |_| Ok(false),
        true,
    )
    .unwrap();
    assert_eq!(
        app.command("interval", &json!({"minutes":25})),
        Err(super::PROGRESS_CHANGED)
    );
    assert!(!app.stopping());
    assert_eq!(app.read()["interval"], 15);
    app.command("interval", &json!({"minutes":30})).unwrap();
    assert_eq!(app.read()["interval"], 30);
}
