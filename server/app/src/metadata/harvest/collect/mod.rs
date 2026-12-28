// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::providers::av;
pub(crate) use identifier::Identifier;
use metadata_providers::api::{Backend, Details, Search, Validate};
use metadata_providers::collect::{LookupResponse, make_lookup};
use metadata_providers::providers::media::{MediaKind, MediaProvider, SearchResult};
use reqwest::Client;

mod identifier;
pub(super) mod localization;
#[cfg(test)]
mod tests;

pub(super) struct Collector {
    client: Client,
    backend: Backend,
    languages: localization::LanguageSettings,
    targets: Vec<String>,
}

impl Collector {
    pub(super) fn new(client: Client, backend: Backend, targets: Vec<String>) -> Self {
        Self {
            client,
            backend,
            languages: localization::LanguageSettings::new(),
            targets,
        }
    }
    pub(super) async fn validate(&self, provider: MediaProvider) -> Result<(), String> {
        self.backend.validate(Validate { provider }).await
    }
    pub(super) async fn gather_candidates(
        &self,
        kind: MediaKind,
        query: &str,
        provider: Option<MediaProvider>,
    ) -> Result<SearchResult, String> {
        self.backend
            .search(Search {
                kind,
                query: query.into(),
                provider,
                language: self.targets[0].clone(),
            })
            .await
    }

    pub(super) async fn gather_media(
        &self,
        kind: MediaKind,
        provider: MediaProvider,
        id: &str,
    ) -> Result<LookupResponse, String> {
        let lookup = self
            .backend
            .details(Details {
                kind,
                provider,
                id: id.into(),
                language: self.targets[0].clone(),
            })
            .await?;
        Ok(self
            .languages
            .localize_lookup(&self.client, lookup, self.targets.clone())
            .await)
    }
}

pub(super) async fn gather_av(
    client: &Client,
    query: &str,
    targets: Vec<String>,
) -> Result<LookupResponse, String> {
    let code = Identifier::parse(query)?;
    let sources = av::collect(client, &code).await;
    let lookup = make_lookup(MediaKind::Av, &code.formatted, None, sources)?;
    Ok(localization::LanguageSettings::new()
        .localize_lookup(client, lookup, targets)
        .await)
}
