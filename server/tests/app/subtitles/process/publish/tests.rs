use super::{BAD, CHANGED, digest, reserve, retire, stale_reservation, write};
use crate::{
    infrastructure::db,
    subtitles::{Request, Task, host::snapshot, queue},
};
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde_json::json;
use std::{env, fs, os::unix::fs::symlink, sync::atomic::Ordering};
use subtitle_core::discovery::Job;
use tempfile::tempdir;
use uuid::Uuid;

fn task() -> Task {
    serde_json::from_value(json!({
        "item_id":Uuid::new_v4().to_string(),"kind":"movie","file_id":"", "language":"zh-CN",
        "auto_fill":true,"review":false,"root":"/media","path":"/media/a.mkv","duration":300.0,
        "lease":Uuid::new_v4().to_string(),"version":"original","digest":null
    }))
    .unwrap()
}

#[tokio::test]
async fn refuses_changed_files_and_preserves_unowned_captions() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let target = root.join("current.srt");
    let content = b"subtitle";
    let t = task();
    assert_eq!(
        write(&root, &root.join("outside/sub.srt"), content, &t).await,
        Err(BAD)
    );
    assert_eq!(write(&root, &target, content, &t).await, Err(CHANGED));
    assert!(!retire(&target, &digest(content)).await);
    fs::write(&target, content).unwrap();
    let link = root.join("link.srt");
    symlink(&target, &link).unwrap();
    assert!(!retire(&link, &digest(content)).await);
    assert!(!retire(&target, &digest(b"old")).await);
    assert_eq!(fs::read(&target).unwrap(), content);
    assert!(!t.defer_translation());
    t.translating.store(true, Ordering::Relaxed);
    assert!(t.defer_translation());
    assert!(t.yield_translation.load(Ordering::Relaxed));
}

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database"]
async fn archive_reservation_requires_a_current_public_identity_and_lease() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    let pool = db::pool(url);
    let mut conn = db::connection(&pool).await.unwrap();
    let t = task();
    let lib = Uuid::new_v4().to_string();
    sql_query(
        "INSERT INTO mymedia.library(id,name,kind,language,roots)
        VALUES ($1::uuid,$1::text,'movie','zh-CN',ARRAY['/media'])",
    )
    .bind::<Text, _>(&lib)
    .execute(&mut conn)
    .await
    .unwrap();
    for all in [false, true] {
        let request = Request {
            all,
            review: false,
            items: vec![],
        };
        assert!(queue(&mut conn, &lib, request, "", "").await.is_err());
    }
    sql_query("INSERT INTO mymedia.catalog_item(id,library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,
        external_id,meta_title,meta_verified_title,meta_date,note,refreshed_at)
        VALUES ($1::uuid,$2::uuid,'/media','/media/a.mkv','original','','','','2025','','','tmdb',
        '12','Public Film',true,'2025-01-02','已采集',now())")
        .bind::<Text,_>(&t.item_id).bind::<Text,_>(&lib).execute(&mut conn).await.unwrap();
    let hash = digest(b"reserved");
    let guard = digest(b"obsolete identity");
    sql_query("INSERT INTO mymedia.subtitle_job(item_id,lease,status,version,language,archive_identity,digest)
        VALUES ($1::uuid,$2::uuid,'running','original','zh-CN',$3,$4)")
        .bind::<Text,_>(&t.item_id).bind::<Text,_>(&t.lease).bind::<Text,_>(&guard).bind::<Text,_>(&hash)
        .execute(&mut conn).await.unwrap();
    assert!(
        snapshot::identity(&pool, &t, false)
            .await
            .unwrap()
            .is_some()
    );
    assert!(!stale_reservation(&pool, &t, &hash).await.unwrap());
    t.select(guard);
    t.select("different".into());
    assert!(stale_reservation(&pool, &t, &hash).await.unwrap());
    assert!(!stale_reservation(&pool, &t, "not ours").await.unwrap());
    assert!(
        reserve(&pool, &t, &hash, &Default::default())
            .await
            .is_err()
    );
    sql_query("UPDATE mymedia.catalog_item SET locked=ARRAY['title'] WHERE id=$1::uuid")
        .bind::<Text, _>(&t.item_id)
        .execute(&mut conn)
        .await
        .unwrap();
    assert!(
        snapshot::identity(&pool, &t, false)
            .await
            .unwrap()
            .is_none()
    );
    sql_query("UPDATE mymedia.subtitle_job SET lease=gen_random_uuid() WHERE item_id=$1::uuid")
        .bind::<Text, _>(&t.item_id)
        .execute(&mut conn)
        .await
        .unwrap();
    assert!(snapshot::identity(&pool, &t, true).await.unwrap().is_none());
    assert!(!stale_reservation(&pool, &t, &hash).await.unwrap());
}
