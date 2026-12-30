use super::{preserve, reconcile, run, saved};
use crate::infrastructure::db::{self, ValueRow};
use crate::library::actresses;
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use metadata_providers::av::credits::{CreditNames, Evidence};
use std::env;
use tokio::fs;
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database and a temporary MYMEDIA_DATA_DIR"]
async fn promotion_is_atomic_across_movies_and_replays_saved_evidence_after_interruption() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    assert!(env::var_os("MYMEDIA_DATA_DIR").is_some());
    let pool = db::pool(url);
    let mut conn = db::connection(&pool).await.unwrap();
    let library = Uuid::new_v4().to_string();
    sql_query(
        "INSERT INTO mymedia.library(id,name,kind,language,roots)
        VALUES ($1::uuid,$1::text,'movie','zh-CN',ARRAY['/test'])",
    )
    .bind::<Text, _>(&library)
    .execute(&mut conn)
    .await
    .unwrap();
    sql_query("INSERT INTO mymedia.catalog_item(id,library_id,root,path,fingerprint,series,season,episode,year,technical,problem,
        provider,meta_actors,meta_actresses,meta_title,meta_original,meta_directors,locked,claim,claimed_until)
        SELECT (left($1::text,35)||i)::uuid,$1::uuid,'/test','/test/'||$1::text||i,'a','','','','','','',
            $2,'林叶、其他','林叶','林叶主演','林はる','林叶',
            CASE WHEN i=2 THEN ARRAY['title'] ELSE '{}'::text[] END,
            CASE WHEN i=2 THEN gen_random_uuid() END, CASE WHEN i=2 THEN now()+interval '1 minute' END
        FROM generate_series(1,2) i")
        .bind::<Text,_>(&library).bind::<Text,_>(CreditNames::PROVIDER).execute(&mut conn).await.unwrap();
    let config = "cast\t林叶\t林はる|Lin Haru\thttps://example.org/ja\tpending";
    let evidence = "cast\t林晴叶\t林はる\thttps://example.org/verified\n";
    let directory = db::data().join("config/credit-names");
    fs::create_dir_all(&directory).await.unwrap();
    fs::write(directory.join(format!("{library}.tsv")), config)
        .await
        .unwrap();
    actresses::backfill(&pool, &library).await.unwrap();
    let identity =
        sql_query("SELECT id::text AS data FROM mymedia.av_actress WHERE library_id=$1::uuid")
            .bind::<Text, _>(&library)
            .get_result::<db::TextRow>(&mut conn)
            .await
            .unwrap()
            .data;
    preserve(&library, evidence.into()).await.unwrap();
    let roster = Evidence::default();
    assert!(
        reconcile(&pool, &library, "zh-CN", config, &roster)
            .await
            .is_err()
    );
    let rows = sql_query(
        "SELECT revision,meta_actors FROM mymedia.catalog_item WHERE library_id=$1::uuid",
    )
    .bind::<Text, _>(&library)
    .load::<ValueRow>(&mut conn)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| r.data["revision"] == 1 && r.data["meta_actors"] == "林叶、其他")
    );
    sql_query(
        "UPDATE mymedia.catalog_item SET claim=NULL,claimed_until=NULL WHERE library_id=$1::uuid",
    )
    .bind::<Text, _>(&library)
    .execute(&mut conn)
    .await
    .unwrap();
    for _ in 0..2 {
        reconcile(&pool, &library, "zh-CN", config, &roster)
            .await
            .unwrap();
    }
    assert_eq!(saved(&library).await.unwrap(), evidence);
    let people = sql_query(
        "SELECT p.id,p.display_name,count(i.item_id) AS works
        FROM mymedia.av_actress p LEFT JOIN mymedia.av_actress_item i ON i.actress_id=p.id
        WHERE p.library_id=$1::uuid GROUP BY p.id",
    )
    .bind::<Text, _>(&library)
    .load::<ValueRow>(&mut conn)
    .await
    .unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].data["id"], identity);
    assert_eq!(people[0].data["display_name"], "林晴叶");
    assert_eq!(people[0].data["works"], 2);
    let rows=sql_query("SELECT revision,meta_actors,meta_actresses,meta_directors,meta_title,meta_original,t.source_text,t.translated
        FROM mymedia.catalog_item c JOIN mymedia.catalog_translation t ON t.item_id=c.id
        WHERE c.library_id=$1::uuid AND t.field='actors' ORDER BY c.id")
        .bind::<Text,_>(&library).load::<ValueRow>(&mut conn).await.unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row.data["revision"], 2);
        assert_eq!(row.data["meta_actors"], "林晴叶、其他");
        assert_eq!(row.data["meta_actresses"], "林晴叶");
        assert_eq!(row.data["meta_directors"], "林叶");
        assert_eq!(row.data["meta_original"], "林はる");
        assert_eq!(row.data["source_text"], "林叶、其他");
        assert_eq!(row.data["translated"], row.data["meta_actors"]);
    }
    assert_eq!(rows[0].data["meta_title"], "林晴叶主演");
    assert_eq!(rows[1].data["meta_title"], "林叶主演");
}

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database and a temporary MYMEDIA_DATA_DIR"]
async fn credit_review_requires_opt_in_and_preserves_configuration_on_peer_failure() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    assert!(env::var_os("MYMEDIA_DATA_DIR").is_some());
    assert!(env::var_os("MYMEDIA_METADATA_URL").is_none());
    let pool = db::pool(url);
    let mut conn = db::connection(&pool).await.unwrap();
    let library = Uuid::new_v4().to_string();
    sql_query(
        "INSERT INTO mymedia.library(id,name,kind,language,roots)
        VALUES ($1::uuid,$1::text,'movie','zh-CN',ARRAY['/test'])",
    )
    .bind::<Text, _>(&library)
    .execute(&mut conn)
    .await
    .unwrap();
    sql_query("INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider)
        VALUES ($1::uuid,'/test','/test/cover.mp4','a','','','','','','',$2)")
        .bind::<Text,_>(&library).bind::<Text,_>(CreditNames::PROVIDER).execute(&mut conn).await.unwrap();
    let file = db::data()
        .join("config/credit-names")
        .join(format!("{library}.tsv"));
    fs::create_dir_all(file.parent().unwrap()).await.unwrap();
    assert!(run(&pool).await.unwrap());
    fs::write(&file, "# private").await.unwrap();
    assert!(run(&pool).await.unwrap());
    fs::write(&file, "# review").await.unwrap();
    assert!(run(&pool).await.is_err());
    assert_eq!(fs::read_to_string(&file).await.unwrap(), "# review");
    fs::remove_file(&file).await.unwrap();
    fs::create_dir(&file).await.unwrap();
    assert!(run(&pool).await.is_err());
    fs::remove_dir(&file).await.unwrap();
}
