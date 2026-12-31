use super::Result;
use crate::infrastructure::db::{self, Database, TextRow};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl, SimpleAsyncConnection};
use metadata_providers::{mapping::Archive, transfer::Query};
use serde_json::json;
use std::{sync::Arc, time::Duration};

async fn refresh(pool: &db::Db) -> Result<()> {
    let old = sql_query("SELECT coalesce((SELECT revision FROM mymedia.anime_archive),'') data")
        .get_result::<TextRow>(&mut *db::connection(pool).await.map_err(|_| "db")?)
        .await
        .map_err(|_| "revision")?;
    let Some(Archive { revision, shows }) = crate::metadata::endpoint()
        .map_err(|_| "元数据服务不可用")?
        .transfer(Query::Archive(old.data.clone()))
        .await?
    else {
        tracing::info!(revision = old.data, "番剧季度目录已核对，无需下载归档");
        return Ok(());
    };
    let mut c = db::connection(pool).await.map_err(|_| "db")?;
    c.transaction::<_,diesel::result::Error,_>(async |c|{
        let n=sql_query("INSERT INTO mymedia.anime_archive AS old(revision) VALUES($1)
          ON CONFLICT(singleton) DO UPDATE SET revision=excluded.revision,synced_at=now() WHERE old.revision<excluded.revision")
          .bind::<Text,_>(revision).execute(c).await?;
        if n==0{return Ok(())}
        c.batch_execute("DELETE FROM mymedia.anime_catalog").await?;
        for batch in shows.chunks(500){
            let mut parents=Vec::new();
            let mut episodes=Vec::new();
            let mut sequels=Vec::new();
            for show in batch{
                let v=json!(show);
                parents.push(json!([v["subject"],v["title"],v["original"],v["platform"],v["premiere"],v["expected"]]));
                for (i,next) in v["sequels"].as_array().unwrap().iter().enumerate(){
                    sequels.push(json!([v["subject"],i+1,next]));
                }
                for (i,e) in v["episodes"].as_array().unwrap().iter().enumerate(){
                    episodes.push(json!([v["subject"],i+1,e["id"],e["number"],e["air"]]));
                }
            }
            db::insert(c,"INSERT INTO mymedia.anime_catalog(subject,title,original,platform,premiere,expected)",
                &["integer","text","text","text","date","integer"],&parents).await?;
            db::insert(c,"INSERT INTO mymedia.anime_sequel(subject,position,sequel)", &["integer","integer","integer"],&sequels).await?;
            db::insert(c,"INSERT INTO mymedia.anime_broadcast(subject,position,id,number,air)",
                &["integer","integer","integer","integer","date"], &episodes).await?;
        }
        // The guide may already exist when the first archive arrives. Revisit unresolved episodes
        // with a matching premiere, without disturbing held jobs, manual links or retry budgets.
        c.batch_execute(&db::projection::render(include_str!("revisit.sql"))).await?;
        Ok(())
    }).await.map_err(|_|"archive transaction")
}

pub(crate) async fn monitor(database: Arc<Database>) {
    if ["MYMEDIA_ANIME_SYNC", "MYMEDIA_ANIME_CATALOG"]
        .iter()
        .any(|k| std::env::var(k).as_deref() == Ok("0"))
    {
        return;
    }
    loop {
        let mut delay = 15;
        if let Ok(pool)=database.ready().await
           && let Ok(mut c)=db::connection(pool).await
           && let Ok(row)=sql_query(crate::infrastructure::db::projection::render("SELECT EXISTS(SELECT FROM mymedia.library WHERE NOT retired AND kind=@{archive_kind})::text data")).get_result::<TextRow>(&mut *c).await {
            drop(c);
            if row.data=="true" {
                delay=match refresh(pool).await{Ok(())=>86400,Err(reason)=>{tracing::warn!(reason,"番剧季度目录更新失败，保留上次数据");3600}};
            }
        }
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
}
