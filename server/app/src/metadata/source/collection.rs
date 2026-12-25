use super::{Source, fail, fetch, first, tmdb_image};
use crate::db::TextRow;
use crate::db::{self, Result, offline};
use crate::metadata::string;
use crate::providers::valid_id;
use chrono::NaiveDate;
use diesel::{sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use serde_json::{Value, json};
use std::collections::HashSet;

impl Source {
    pub(in crate::metadata) async fn collection(
        &self,
        pool: &db::Db,
        fields: &Value,
    ) -> Result<()> {
        let id = string(&fields["_setId"]);
        if self.name != "tmdb" || self.kind != "movie" || !valid_id("tmdb", &id) {
            return Ok(());
        }
        // Serialize the cache check through the upsert, without holding a DB connection.
        static LOCKS: [tokio::sync::Mutex<()>; 256] =
            [const { tokio::sync::Mutex::const_new(()) }; 256];
        let key = crate::metadata::reuse::digest(&[id.as_bytes(), self.lang.as_bytes()]);
        let _guard = LOCKS[key.as_bytes()[0] as usize].lock().await;
        let cached=sql_query("SELECT EXISTS(SELECT 1 FROM mymedia.collection_source WHERE external_id=$1 AND language=$2 AND updated>now()-interval '12 hours')::text data")
     .bind::<Text,_>(&id).bind::<Text,_>(&self.lang).get_result::<TextRow>(&mut db::connection(pool).await?).await.map_err(offline)?;
        if cached.data == "true" {
            return Ok(());
        }
        let data = fetch(self.get(&format!("/collection/{id}"))).await?;
        let title = string(&data["name"]);
        if title.is_empty() || string(&data["id"]) != id {
            return Err(fail());
        }
        let mut seen = HashSet::new();
        let mut parts = Vec::new();
        for part in data["parts"].as_array().ok_or_else(fail)? {
            let movie = string(&part["id"]);
            if !valid_id("tmdb", &movie) || !seen.insert(movie.clone()) {
                continue;
            }
            let date = NaiveDate::parse_from_str(&string(&part["release_date"]), "%Y-%m-%d")
                .ok()
                .map(|v| v.to_string())
                .unwrap_or_default();
            parts.push(json!({"key":format!("tmdb:{movie}"),"title":first(part,&["title","original_title"]),"date":date,"poster":tmdb_image(&part["poster_path"])}));
        }
        if !seen.contains(&string(&fields["_setMovie"])) {
            return Err(fail());
        }
        sql_query("INSERT INTO mymedia.collection_source(external_id,language,title,poster,backdrop,summary,parts)
      VALUES ($1,$2,$3,$4,$5,$6,$7::jsonb) ON CONFLICT(external_id,language) DO UPDATE SET
      title=excluded.title,poster=excluded.poster,backdrop=excluded.backdrop,summary=excluded.summary,parts=excluded.parts,updated=now()")
      .bind::<Text,_>(id).bind::<Text,_>(&self.lang).bind::<Text,_>(title)
      .bind::<Text,_>(tmdb_image(&data["poster_path"])).bind::<Text,_>(tmdb_image(&data["backdrop_path"]))
      .bind::<Text,_>(string(&data["overview"])).bind::<Text,_>(json!(parts).to_string())
      .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
        Ok(())
    }
}
