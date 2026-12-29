use super::{backfill, history, link};
use crate::infrastructure::db::{self, ValueRow};
use crate::library::{catalog, search::Search};
use crate::metadata::actresses::portrait;
use crate::mymedia::v1::{CatalogRequest, FieldValue};
use base64::{Engine, engine::general_purpose::STANDARD};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl};
use metadata_providers::av::credits::CreditNames;
use serde_json::json;
use std::{env, fs};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database and a temporary MYMEDIA_DATA_DIR"]
async fn actress_identity_preserves_history_and_separates_homonyms() {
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
    let items=sql_query("INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,meta_actors,meta_actresses,meta_directors)
        SELECT $1::uuid,'/test','/test/'||$1::text||i,'a','','','','','','',
        CASE WHEN i=5 THEN 'other' ELSE $2 END,'其他',CASE WHEN i=4 THEN '' ELSE '林はる' END,'导演'
        FROM generate_series(1,5) i RETURNING id::text AS data")
        .bind::<Text,_>(&library).bind::<Text,_>(CreditNames::PROVIDER).load::<db::TextRow>(&mut conn).await.unwrap();
    for (i, (source, translation)) in [(123, "林叶"), (123, "林花"), (456, "林春")]
        .into_iter()
        .enumerate()
    {
        let mut fields = json!({"actresses":translation,"_machine":{"actresses":translation},"_machineSource":{"actresses":"林はる"}});
        let sources = json!({"林はる":source});
        conn.transaction::<_, diesel::result::Error, _>(async |conn| {
            link(
                conn,
                &library,
                &items[i].data,
                &mut fields,
                &sources,
                &[],
                "zh-CN",
            )
            .await
        })
        .await
        .unwrap();
        assert_eq!(
            fields["actresses"],
            if i == 1 { "林叶" } else { translation }
        );
    }
    for _ in 0..2 {
        backfill(&pool, &library).await.unwrap();
    }
    let mut fields = json!({"actresses":"林はる","_actressSources":{"林はる":123}});
    let mut names = CreditNames::default();
    history(&pool, &library, &fields, &mut names).await;
    names.apply(&mut fields, &[], "zh-CN");
    assert_eq!(fields["actresses"], "林叶");
    let rows=sql_query("SELECT p.display_name,count(i.item_id) AS works,
        EXISTS(SELECT FROM mymedia.av_actress_alias a WHERE a.actress_id=p.id AND a.name='林花' AND NOT identity_name) AS previous
        FROM mymedia.av_actress p JOIN mymedia.av_actress_item i ON i.actress_id=p.id
        WHERE p.library_id=$1::uuid GROUP BY p.id ORDER BY p.r18_id")
        .bind::<Text,_>(&library).load::<ValueRow>(&mut conn).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].data,
        json!({"display_name":"林叶","works":2,"previous":true})
    );
    assert_eq!(
        rows[1].data,
        json!({"display_name":"林春","works":1,"previous":false})
    );

    let search = Search::default();
    let matching = catalog::list(
        &pool,
        &search,
        CatalogRequest {
            library_id: library.clone(),
            query: "林花".into(),
            search_group: "person".into(),
            skip_stats: true,
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .items;
    assert_eq!(matching.len(), 2);
    let credits = matching[0]
        .fields
        .iter()
        .find(|f| f.key == "_actressCredits")
        .unwrap();
    let info: serde_json::Value = serde_json::from_str(&credits.value).unwrap();
    assert_eq!(info[0]["name"], "林叶");
    let by_id = catalog::list(
        &pool,
        &search,
        CatalogRequest {
            library_id: library,
            criteria: vec![FieldValue {
                key: "actressId".into(),
                value: info[0]["id"].as_str().unwrap().into(),
                ..Default::default()
            }],
            skip_stats: true,
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .items;
    assert_eq!(by_id.len(), 2);
    assert!(
        by_id
            .iter()
            .all(|item| matching.iter().any(|other| other.id == item.id))
    );
}

#[tokio::test]
#[ignore = "requires a disposable mymedia_test database and a temporary MYMEDIA_DATA_DIR"]
async fn portraits_use_the_linked_id_and_reject_ambiguous_or_broken_favorites() {
    let url = env::var("MYMEDIA_TEST_DATABASE_URL").unwrap();
    assert!(url.rsplit('/').next().unwrap().starts_with("mymedia_test"));
    assert!(env::var_os("MYMEDIA_DATA_DIR").is_some());
    let pool = db::pool(url);
    let mut conn = db::connection(&pool).await.unwrap();
    let name = Uuid::new_v4().to_string();
    let rows = sql_query("WITH library AS (
        INSERT INTO mymedia.library(id,name,kind,language,roots)
        VALUES ($1::uuid,$1::text,'movie','zh-CN',ARRAY['/test']) RETURNING id
    ),film AS (
        INSERT INTO mymedia.catalog_item(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider)
        SELECT id,'/test','/test/'||$1::text,'a','','','','','','',$2 FROM library RETURNING id
    ),people AS (
        INSERT INTO mymedia.av_actress(library_id,display_name,name_rank,r18_id)
        SELECT id,$1,1,i FROM library CROSS JOIN generate_series(11,12) i RETURNING id,r18_id
    )
    INSERT INTO mymedia.av_actress_item(item_id,position,actress_id,original_name)
    SELECT film.id,people.r18_id::int,people.id,$1 FROM film CROSS JOIN people
    RETURNING actress_id AS id, position")
        .bind::<Text,_>(&name).bind::<Text,_>(CreditNames::PROVIDER)
        .load::<ValueRow>(&mut conn).await.unwrap();
    drop(conn);
    let id = rows
        .iter()
        .find(|row| row.data["position"] == 11)
        .unwrap()
        .data["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let root = db::data().join("shared/metadata");
    let digest = "a".repeat(64);
    let path = format!("/images/posters/{digest}-480-q82-v1.webp");
    fs::create_dir_all(root.join("actresses")).unwrap();
    fs::create_dir_all(root.join("posters")).unwrap();
    fs::write(root.join("actresses/11"), &path).unwrap();
    assert_eq!(portrait(&pool, Some(id.clone()), None).await.unwrap(), None);
    let bytes = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=").unwrap();
    fs::write(root.join("posters").join(digest), bytes).unwrap();
    assert_eq!(portrait(&pool, Some(id), None).await.unwrap(), Some(path));
    assert_eq!(portrait(&pool, None, Some(name)).await.unwrap(), None);
}
