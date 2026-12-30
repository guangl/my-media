use super::warm_missing;
use crate::{
    infrastructure::db::{self, Database},
    media::{
        probe::{cached_tracks, probe_file},
        version,
    },
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use std::{env, fs, process::Command};
use tempfile::tempdir_in;
use uuid::Uuid;

#[tokio::test]
async fn waits_for_database_configuration_before_warming_tracks() {
    assert!(!warm_missing(&Database::default()).await);
}

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database and temporary media and data directories"]
async fn track_warmup_uses_current_media_versions_and_skips_existing_entries() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    assert!(
        env::var_os("MYMEDIA_DATA_DIR").is_some() && env::var_os("MYMEDIA_MEDIA_ROOT").is_some()
    );
    let database = Database::new(Some(url));
    let mut conn = db::connection(database.configured().unwrap())
        .await
        .unwrap();
    let dir = tempdir_in(db::media()).unwrap();
    let root = dir.path().canonicalize().unwrap();
    let video = root.join("demo.mp4");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=64x64:d=1",
                "-c:v",
                "mpeg4"
            ])
            .arg(&video)
            .status()
            .unwrap()
            .success()
    );
    let id = Uuid::new_v4().to_string();
    let key = version(&fs::metadata(&video).unwrap());
    let path = video.to_str().unwrap();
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
        .bind::<Text,_>(&id).bind::<Text,_>(root.to_str().unwrap()).bind::<Text,_>(path)
        .bind::<Text,_>(format!("{key}:fixture")).execute(&mut conn).await.unwrap();
    assert!(warm_missing(&database).await);
    let (tracks, _) = cached_tracks(path, &key).await.unwrap();
    assert_eq!(tracks["streams"][0]["codec_type"], "video");
    let probe = probe_file(path, &key);
    let before = version(&fs::metadata(&probe).unwrap());
    assert!(warm_missing(&database).await);
    assert_eq!(before, version(&fs::metadata(&probe).unwrap()));
    fs::remove_file(&probe).unwrap();
    fs::write(&video, b"replacement").unwrap();
    assert!(warm_missing(&database).await);
    assert!(!probe.exists());
}
