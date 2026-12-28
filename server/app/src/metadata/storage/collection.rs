use super::Source;
use crate::infrastructure::db::{self, Result, TextRow, offline};
use diesel::{sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde_json::{Value, json};

impl Source {
    pub(in crate::metadata) async fn collection(
        &self,
        pool: &db::Db,
        fields: &Value,
    ) -> Result<()> {
        let Some(id) = self.collection_key(fields) else {
            return Ok(());
        };
        // Serialize the cache check through the upsert, without holding a DB connection.
        static LOCKS: [tokio::sync::Mutex<()>; 256] =
            [const { tokio::sync::Mutex::const_new(()) }; 256];
        let key = crate::metadata::reuse::digest(&[id.as_bytes(), self.lang.as_bytes()]);
        let _guard = LOCKS[key.as_bytes()[0] as usize].lock().await;
        let cached = sql_query(
            "SELECT EXISTS(
                SELECT 1 FROM mymedia.collection_source
                WHERE external_id=$1 AND language=$2
                  AND updated>now()-interval '12 hours'
            )::text AS data",
        )
        .bind::<Text, _>(&id)
        .bind::<Text, _>(&self.lang)
        .get_result::<TextRow>(&mut *db::connection(pool).await?)
        .await
        .map_err(offline)?;
        if cached.data == "true" {
            return Ok(());
        }
        let collection = self.collection_data(&id, fields).await?;
        let entries = collection
            .parts
            .iter()
            .enumerate()
            .map(|(i, v)| {
                json!([
                    id,
                    self.lang,
                    i + 1,
                    v["key"],
                    v["title"],
                    v["originalTitle"],
                    v["date"],
                    v["poster"]
                ])
            })
            .collect::<Vec<_>>();
        db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |c|{
            sql_query("INSERT INTO mymedia.collection_source(external_id,language,title,poster,backdrop,summary)
                VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(external_id,language) DO UPDATE SET
                title=excluded.title,poster=excluded.poster,backdrop=excluded.backdrop,summary=excluded.summary,updated=now()")
                .bind::<Text,_>(&id).bind::<Text,_>(&self.lang).bind::<Text,_>(collection.title).bind::<Text,_>(collection.poster).bind::<Text,_>(collection.backdrop).bind::<Text,_>(collection.summary).execute(c).await?;
            sql_query("DELETE FROM mymedia.collection_part WHERE external_id=$1 AND language=$2")
                .bind::<Text,_>(&id).bind::<Text,_>(&self.lang).execute(c).await?;
            db::insert(c,"INSERT INTO mymedia.collection_part(external_id,language,position,part,title,original_title,released,poster)",&["text","text","integer","text","text","text","text","text"],&entries).await
        }).await.map_err(offline)
    }
}
