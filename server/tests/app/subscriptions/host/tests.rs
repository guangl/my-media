use super::{LOCAL, SeasonRow, anime_guide, location, mapped_season, prefix, relocated};
use crate::subscriptions::removal::{self, Metadata, Source};
use crate::{infrastructure::db, media::version};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use media_organizer_core::intake::Work;
use mymedia_acquisition::Acquisition;
use serde_json::json;
use std::path::Path;
use std::{env, fs};
use std::{process::Command, thread};
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn keeps_one_owner_and_reopens_existing_state() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("state.json");
    assert!(location(Some(path.clone()), true, true).is_err());
    assert!(location(Some("relative".into()), false, false).is_err());
    assert!(location(None, true, true).is_err());
    assert!(location(None, true, false).is_err());
    assert!(location(None, false, false).unwrap().is_none());
    assert!(location(None, false, true).unwrap().is_some());
    let path = location(Some(path), false, false).unwrap().unwrap();
    let (service, _) = crate::subscriptions::host::fixture(path.clone(), |_| Ok(false)).unwrap();
    assert!(crate::subscriptions::host::fixture(path.clone(), |_| Ok(false)).is_err());
    service.command("interval", &json!({"minutes":23})).unwrap();
    assert!(service.poll().unwrap().is_none());
    drop(service);
    let (reopened, _) = crate::subscriptions::host::fixture(path, |_| Ok(false)).unwrap();
    assert_eq!(reopened.snapshot(&json!({"compact":true}))["interval"], 23);
}

#[test]
fn sends_download_path_and_episode_to_organizer() {
    let tmp = tempfile::tempdir().unwrap();
    let show = Work {
        kind: "series",
        title: "Example",
        season: 2,
    };
    let plan = show
        .organize(
            tmp.path(),
            3,
            Path::new("/stage/job/Example.S02E03.mkv"),
            vec![],
        )
        .unwrap();
    assert!(plan.video.starts_with(tmp.path()));
    assert!(plan.video.to_string_lossy().contains("S02E03"));
}

#[test]
fn stable_receipt_ignores_ctime_changes_and_requires_all_four_fields() {
    assert_eq!(
        prefix(&json!({"device":12,"identity":[13,14,15000000016_i64]})).as_deref(),
        Some("12:13:14:15:16:")
    );
    assert!(prefix(&json!({"identity":[13,14,15]})).is_none());
}

// Loopback browser and Apple fixtures run the real main service in the test executable.
#[test]
fn preview_server() {
    if std::env::var("MYMEDIA_TEST_GATEWAY").as_deref() == Ok("1") {
        assert!(
            std::env::var("MYMEDIA_BIND")
                .unwrap()
                .starts_with("127.0.0.1:")
        );
        assert!(std::env::var("QB_URL").unwrap_or_default().is_empty());
        crate::main().unwrap();
    }
}

#[test]
fn special_requires_one_matching_subject_and_explicit_season_zero_episode() {
    let show = json!({"title":"Show [tmdbid=30983]","season":0,"total":1,"start":35,"end":35});
    let row = || SeasonRow {
        tmdb_id: 30983,
        season: 0,
        first: 35,
        total: 35,
        archive_first: 1,
        aired: true,
    };
    let guide = mapped_season(&show, &[row()]).unwrap().unwrap();
    assert_eq!((guide.first, guide.total, guide.archive_first), (35, 35, 1));
    assert!(mapped_season(&show, &[row(), row()]).is_err());
    for conflict in [
        SeasonRow {
            tmdb_id: 42,
            ..row()
        },
        SeasonRow {
            season: -1,
            ..row()
        },
        SeasonRow { season: 1, ..row() },
        SeasonRow {
            first: 1,
            total: 1,
            ..row()
        },
        SeasonRow {
            archive_first: 0,
            ..row()
        },
    ] {
        assert!(mapped_season(&show, &[conflict]).is_err());
    }
}

#[test]
fn mapped_anime_requires_one_consistent_season_and_all_air_dates() {
    let show = json!({"title":"Show [tmdbid=216467]", "season":2});
    let row = || SeasonRow {
        tmdb_id: 216467,
        season: 2,
        first: 13,
        archive_first: 40,
        total: 24,
        aired: true,
    };
    assert!(mapped_season(&show, &[]).unwrap().is_none());
    let guide = mapped_season(&show, &[row()]).unwrap().unwrap();
    assert_eq!((guide.first, guide.total, guide.aired), (13, 24, true));
    assert!(
        !mapped_season(
            &show,
            &[
                row(),
                SeasonRow {
                    aired: false,
                    ..row()
                }
            ]
        )
        .unwrap()
        .unwrap()
        .aired
    );
    assert!(mapped_season(&show, &[row(), SeasonRow { total: 23, ..row() }]).is_err());
    for invalid in [
        SeasonRow {
            tmdb_id: 0,
            ..row()
        },
        SeasonRow {
            tmdb_id: 123,
            ..row()
        },
        SeasonRow { season: 1, ..row() },
        SeasonRow { total: 0, ..row() },
        SeasonRow { first: 0, ..row() },
    ] {
        assert!(mapped_season(&show, &[invalid]).is_err());
    }
}

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database"]
async fn one_special_uses_its_air_date_without_a_contiguous_tv_specials_guide() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    let pool = db::pool(url);
    let show = json!({"title":"Show [tmdbid=30983]","bgm":618199,
        "season":0,"start":35,"end":35,"total":1});
    let mut conn = db::connection(&pool).await.unwrap();
    for sql in [
        "INSERT INTO mymedia.anime_subject(bangumi) VALUES (618199)",
        "INSERT INTO mymedia.subject_target(bangumi,position,kind,tmdb_id,season,episode)
         VALUES (618199,1,'tv',30983,0,35)",
        "INSERT INTO mymedia.anime_catalog(subject,title,original,platform,expected)
         VALUES (618199,'Show','Show','TV',1)",
        "INSERT INTO mymedia.anime_broadcast(subject,position,id,number,air)
         VALUES (618199,1,101,1,'2020-01-01')",
    ] {
        sql_query(sql).execute(&mut conn).await.unwrap();
    }
    let guide = anime_guide(&pool, &show).await.unwrap().unwrap();
    assert_eq!(
        (guide.first, guide.total, guide.archive_first, guide.aired),
        (35, 35, 1, true)
    );
    sql_query("UPDATE mymedia.subject_target SET episode=NULL WHERE bangumi=618199")
        .execute(&mut conn)
        .await
        .unwrap();
    assert!(anime_guide(&pool, &show).await.is_err());
    for sql in [
        "DELETE FROM mymedia.anime_subject WHERE bangumi=618199",
        "DELETE FROM mymedia.anime_catalog WHERE subject=618199",
    ] {
        sql_query(sql).execute(&mut conn).await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database"]
async fn checks_delivery_receipts_against_current_disk_and_mount_state() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    let pool = db::pool(url);
    assert!(anime_guide(&pool, &json!({})).await.is_err());
    assert!(
        anime_guide(&pool, &json!({"bgm":42}))
            .await
            .unwrap()
            .is_none()
    );
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("delivery.mp4");
    fs::write(&path, b"receipt").unwrap();
    let fp = format!("{}:fixture", version(&path.metadata().unwrap()));
    let prefix = fp.split(':').take(5).collect::<Vec<_>>().join(":") + ":";
    assert!(!relocated(&pool, &prefix).await.unwrap());
    let mut conn = db::connection(&pool).await.unwrap();
    let id = Uuid::new_v4().to_string();
    sql_query(
        "INSERT INTO mymedia.library(id,name,kind,language,roots)
        VALUES ($1::uuid,$1::text,'movie','zh-CN',ARRAY[$2])",
    )
    .bind::<Text, _>(&id)
    .bind::<Text, _>(root.to_str().unwrap())
    .execute(&mut conn)
    .await
    .unwrap();
    sql_query("INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider)
        VALUES ($1::uuid,$2,$3,$4,'','','','','','','auto')")
        .bind::<Text,_>(&id).bind::<Text,_>(root.to_str().unwrap()).bind::<Text,_>(path.to_str().unwrap())
        .bind::<Text,_>(&fp).execute(&mut conn).await.unwrap();
    assert!(relocated(&pool, &prefix).await.unwrap());
    fs::write(&path, b"different file").unwrap();
    assert!(relocated(&pool, &prefix).await.is_err());
    fs::remove_file(&path).unwrap();
    assert!(!relocated(&pool, &prefix).await.unwrap());
    sql_query("UPDATE mymedia.library SET unavailable=roots WHERE id=$1::uuid")
        .bind::<Text, _>(&id)
        .execute(&mut conn)
        .await
        .unwrap();
    assert!(relocated(&pool, &prefix).await.is_err());
}

#[tokio::test]
async fn linked_removal_is_bound_to_the_confirmed_season_and_rechecks_busy_jobs() {
    const CHILD: &str = "MYMEDIA_REMOVAL_TEST";
    let Ok(mode) = env::var(CHILD) else {
        for mode in ["busy", "idle"] {
            assert!(
                Command::new(env::current_exe().unwrap())
                    .args(["--exact", thread::current().name().unwrap()])
                    .env(CHILD, mode)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        return;
    };
    let root = tempdir().unwrap();
    let path = root.path().join("state.json");
    let show = |season| {
        json!({"kind":"series","ref":"tmdb:42","title":"Show","season":season,
        "year":2025,"total":3,"skip":[],"enabled":false})
    };
    let state = json!({"live":false,"shows":{"a":show(2),"b":show(3)},
        "jobs":{"j":{"key":if mode=="busy" {"a"}else{"b"},"state":"下载中","n":3}}});
    fs::write(&path, state.to_string()).unwrap();
    let (service, _wake) =
        crate::subscriptions::host::fixture(path.clone(), |_| Ok(false)).unwrap();
    assert!(LOCAL.set(service).is_ok());
    let metadata: Metadata = serde_json::from_value(json!({"kind":"series","provider":"tmdb",
        "external_id":"42","tmdb":"42","bangumi":""}))
    .unwrap();
    let sources = [Source {
        metadata: &metadata,
        path: Path::new("/root/private/episode.mkv"),
        root: Path::new("/root"),
        season: "02",
        episode: "03",
        fingerprint: "1:2:3:4:5:6:7:0",
    }];
    let result = removal::preview(&sources).await;
    if mode == "busy" {
        assert!(result.err().unwrap().to_string().contains("未结束"));
        return;
    }
    let rows = result.unwrap();
    assert_eq!(removal::labels(&rows), ["电视剧 · Show · 第 2 季"]);
    removal::execute(&rows).await.unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert!(saved["shows"].get("a").is_none());
    assert_eq!(saved["shows"]["b"]["season"], 3);
    assert!(removal::execute(&rows).await.is_err());
}

// Test-only persistence adapter for isolated command tests.
pub(crate) fn fixture(
    path: std::path::PathBuf,
    relocated: impl Fn(&serde_json::Value) -> Result<bool, &'static str> + Send + Sync + 'static,
) -> Result<(std::sync::Arc<Acquisition>, std::sync::mpsc::Receiver<()>), &'static str> {
    let target = path.clone();
    Acquisition::persistent(
        path,
        None,
        Box::new(move |_, state| {
            fs::write(&target, state.to_string()).map_err(|_| "测试状态写入失败")
        }),
        relocated,
        false,
    )
}
