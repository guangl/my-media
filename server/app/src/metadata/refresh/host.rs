//! Library adapter for metadata refresh. The provider selects each request.
use super::{
    super::{
        Source,
        harvest::{self, automatic},
    },
    prepared, translation,
};
use crate::infrastructure::db::{self, TextRow, TupleRow, ValueRow};
use diesel::{
    sql_query,
    sql_types::{Integer, Text},
};
use diesel_async::RunQueryDsl;
use metadata_providers::{
    refresh::{Collected, Host, Job, Links, Related, Sidecar, chapters::Fact},
    resolution::Choice,
    source::{self, Candidate, Result},
};
use serde_json::Value;
use std::{io::ErrorKind, path::Path, sync::LazyLock};
use tokio::io::AsyncReadExt;

pub(super) struct Library<'a> {
    pub pool: &'a db::Db,
    pub claim: &'a str,
}

fn coordinates(rows: Vec<TupleRow>) -> Result<Vec<[u32; 2]>> {
    rows.into_iter()
        .map(|row| serde_json::from_value(row.data).map_err(db::offline))
        .collect()
}
impl Host for Library<'_> {
    async fn related(&self, job: &Job, provider: &str, id: &str) -> Related {
        self.related_rows(job, provider, id)
            .await
            .unwrap_or_default()
    }
    fn source(&self, name: &str, language: &str, kind: String) -> Result<source::Source> {
        Source::load(self.pool, name, language, kind).map(|src| src.inner)
    }
    fn attach(&self, src: source::Source) -> source::Source {
        Source::attach(self.pool, src).inner
    }
    fn links(&self) -> &Links {
        static LINKS: LazyLock<Links> = LazyLock::new(|| {
            match std::fs::read(db::data().join("config/episode-map.json")) {
                Ok(bytes) => {
                    if let Some(links) = Links::parse(&bytes) {
                        return links;
                    }
                }
                Err(e) if e.kind() == ErrorKind::NotFound => return Links::default(),
                Err(_) => (),
            }
            tracing::warn!("无法读取分集映射或存在重复项，忽略 episode-map.json");
            Links::default()
        });

        &LINKS
    }
    async fn import_cover(&self, url: &str) -> Option<String> {
        let bytes =
            metadata_providers::artwork::cover(Some(&crate::metadata::endpoint().ok()?), url)
                .await?;
        crate::library::poster::import_cover(bytes, self.claim).await
    }
    fn ai_enabled(&self, library: &str) -> bool {
        translation::enabled("MYMEDIA_AUTO_AI_LIBRARIES", library)
    }
    async fn sidecar(&self, path: &str) -> Sidecar {
        let path = Path::new(path).with_extension("nfo");
        let Ok(file) = tokio::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .await
        else {
            return Sidecar::Missing;
        };
        if !file
            .metadata()
            .await
            .is_ok_and(|m| m.is_file() && m.len() <= 524288)
        {
            return Sidecar::Unreadable;
        }
        let mut xml = String::new();
        if file.take(524289).read_to_string(&mut xml).await.is_err() {
            return Sidecar::Unreadable;
        }

        Sidecar::Xml(xml)
    }
    async fn reverse(&self, show: i32, season: i32, episode: i32) -> Result<Vec<[u32; 2]>> {
        let hits = sql_query(
            crate::infrastructure::db::projection::render("SELECT a.bangumi, a.bangumi_episode FROM mymedia.anime_episode a JOIN mymedia.episode_target t USING(bangumi_episode)
        WHERE @{target:episode} AND t.kind=@{guide_kind} AND t.tmdb_id=$1 AND t.season=$2 AND t.episode=$3 LIMIT 2"),
        )
        .bind::<Integer, _>(show)
        .bind::<Integer, _>(season)
        .bind::<Integer, _>(episode)
        .load::<TupleRow>(&mut *db::connection(self.pool).await?)
        .await
        .map_err(db::offline)?;
        coordinates(hits)
    }
    async fn chapters(&self, job: &Job, show: i32, season: i32, depth: i32) -> Result<Vec<Fact>> {
        let mut c = db::connection(self.pool).await?;
        let rows = sql_query(crate::infrastructure::db::projection::render(include_str!(
            "chapters.sql"
        )))
        .bind::<Integer, _>(show)
        .bind::<Integer, _>(season)
        .bind::<Integer, _>(depth)
        .bind::<Text, _>(&job.language)
        .bind::<Text, _>(&job.library_id)
        .load::<ValueRow>(&mut *c)
        .await
        .map_err(db::offline)?;
        let mut facts = Vec::new();
        let mut rows = rows.into_iter().map(|r| r.data).peekable();
        while let Some(mut row) = rows.next() {
            if row["fact"] == "subject" {
                let mut sequels = Vec::new();
                if !row["sequel"].is_null() {
                    sequels.push(row["sequel"].take());
                }
                while let Some(mut next) =
                    rows.next_if(|v| v["fact"] == "subject" && v["subject"] == row["subject"])
                {
                    sequels.push(next["sequel"].take());
                }
                row["sequels"] = Value::Array(sequels);
            }
            facts.push(serde_json::from_value(row).map_err(db::offline)?);
        }
        Ok(facts)
    }
    async fn air_dates(&self, language: &str, show: i32, episode: u32) -> Result<Vec<String>> {
        let dates = sql_query(
            crate::infrastructure::db::projection::render("SELECT air::text data FROM mymedia.guide_episode
        WHERE provider=@{guide} AND language=$1 AND external_id=$2 AND mapping=@{default_mapping} AND season=@{air_season}
        AND episode::text=$3 AND air IS NOT NULL LIMIT 2"),
        )
        .bind::<Text, _>(language)
        .bind::<Text, _>(show.to_string())
        .bind::<Text, _>(episode.to_string())
        .load::<TextRow>(&mut *db::connection(self.pool).await?)
        .await
        .map_err(db::offline)?;

        Ok(dates.into_iter().map(|r| r.data).collect())
    }
    async fn prepared(
        &self,
        library: &str,
        language: &str,
        provider: &str,
        id: &str,
    ) -> Option<Value> {
        prepared(library, language, provider, id).await
    }
    async fn private_movie(
        &self,
        path: &str,
        fields: &Value,
        language: &str,
    ) -> Result<Option<Collected>> {
        harvest::private_movie(path, self.claim, fields, language).await
    }
    async fn suggest(
        &self,
        job: &Job,
        movie: bool,
        sources: Vec<(&str, Vec<Candidate>)>,
    ) -> Option<Choice> {
        automatic::suggest(&job.library_id, &job.series, &job.year, movie, sources).await
    }
    async fn complete_fields(&self, job: &Job, evidence: Value, missing: &[&str]) -> Option<Value> {
        automatic::complete_fields(self.pool, &job.library_id, evidence, missing, &job.language)
            .await
    }
    async fn relations(&self, src: &source::Source, id: &str) -> Result<()> {
        Source { inner: src.clone() }.relations(self.pool, id).await
    }
    async fn collection(&self, src: &source::Source, fields: &Value) -> Result<()> {
        Source { inner: src.clone() }
            .collection(self.pool, fields)
            .await
    }
    async fn guide(
        &self,
        src: &source::Source,
        id: &str,
        season: &str,
        group: &str,
        fields: &Value,
    ) -> Result<()> {
        Source { inner: src.clone() }
            .guide(self.pool, id, season, group, fields)
            .await
    }
}

impl metadata_providers::refresh::workflow::RefreshHost for Library<'_> {
    type Permit = tokio::sync::MutexGuard<'static, ()>;
    async fn translate(
        &self,
        job: &mut Job,
        id: &str,
        source: &Value,
    ) -> (Option<Self::Permit>, bool) {
        translation::translate(self.pool, job, id, source).await
    }
    fn today(&self) -> chrono::NaiveDate {
        chrono::Utc::now().date_naive()
    }
}
