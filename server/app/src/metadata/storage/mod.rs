//! Database and candidate-cache adapters for the metadata client.
use super::{endpoint, reuse};
use crate::infrastructure::{
    cache::candidates::Cache,
    db::{self, Result},
};
use crate::mymedia::v1::Candidate;
use metadata_providers::source::{self, Executor, Fetch, Response};
use std::{
    ops::{Deref, DerefMut},
    sync::{Arc, LazyLock},
};

mod collection;
mod guide;
mod portrait;
mod relations;

struct LibraryRequests(db::Db);

impl Executor for LibraryRequests {
    fn execute<'a>(&'a self, job: Fetch<'a>) -> Response<'a> {
        Box::pin(async move {
            let key = job.key;
            if !job.refresh
                && let Some(value) = reuse::read(&self.0, key).await
                && job.accepts(&value)
            {
                return Ok(value);
            }
            let value = job.run().await?;
            reuse::write(&self.0, key, &value).await;
            Ok(value)
        })
    }
}

#[derive(Clone)]
pub(super) struct Source {
    pub(in crate::metadata) inner: source::Source,
}

impl Deref for Source {
    type Target = source::Source;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl DerefMut for Source {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

impl From<source::Candidate> for Candidate {
    fn from(c: source::Candidate) -> Self {
        Self {
            external_id: c.external_id,
            title: c.title,
            original: c.original,
            year: c.year,
            summary: c.summary,
            poster: c.poster,
            media_type: c.media_type,
            ..Default::default()
        }
    }
}

impl Source {
    pub(super) fn profile(
        pool: &db::Db,
        profile: metadata_providers::fields::Profile,
    ) -> Result<Self> {
        let (provider, language, kind) = profile.source();
        Self::load(pool, provider, language, kind.into())
    }

    pub(in crate::metadata) fn attach(pool: &db::Db, client: source::Source) -> Self {
        static RESPONSES: LazyLock<source::Responses> = LazyLock::new(Default::default);
        Self {
            inner: client.with_responses(RESPONSES.clone()).with_executor(
                Arc::new(LibraryRequests(pool.clone())),
                endpoint().map(|e| e.cloned()),
            ),
        }
    }

    pub(super) fn load(pool: &db::Db, name: &str, lang: &str, kind: String) -> Result<Self> {
        let remote = endpoint()?.cloned();
        let client = source::Source::managed(name, lang, kind, remote)?;
        Ok(Self::attach(pool, client))
    }

    pub(super) async fn lookup(
        &self,
        title: &str,
        year: &str,
        series: bool,
    ) -> Result<Vec<Candidate>> {
        let scope = self.inner.cache_scope().to_hex();
        let mut cache =
            Cache::open(&[&scope, title, year, if series { "series" } else { "" }]).await;
        if let Some(cache) = cache.as_mut()
            && let Some(rows) = cache.read().await
        {
            return Ok(rows);
        }
        let rows: Vec<_> = self
            .inner
            .search(title, year, series)
            .await?
            .into_iter()
            .map(Into::into)
            .collect();
        if let Some(cache) = cache {
            cache.fill(&rows).await;
        }
        Ok(rows)
    }
}
