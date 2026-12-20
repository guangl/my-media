// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::providers::{
    av,
    media::{self, MediaKind, MediaProvider, SearchResult, Tmdb, bangumi::Bangumi},
};
pub(crate) use identifier::Identifier;
pub(super) use model::make_lookup;
pub(crate) use model::{Fields, Source};
use reqwest::Client;
use serde_json::Value;
mod identifier;
pub(super) mod localization;
mod model;
pub(super) struct LookupResponse {
    pub(super) record: Value,
}
impl LookupResponse {
    pub(super) fn has_fields(&self) -> bool {
        self.record["fields"]
            .as_object()
            .is_some_and(|obj| !obj.is_empty())
    }
}
pub(super) struct Collector {
    client: Client,
    entities: media::EntityCache,
    tmdb: Option<Tmdb>,
    bangumi: Bangumi,
    languages: localization::LanguageSettings,
    targets: Vec<String>,
}
impl Collector {
    pub(super) fn new(client: Client, tmdb: &str, bangumi: &str, targets: Vec<String>) -> Self {
        Self {
            client,
            entities: Default::default(),
            tmdb: Tmdb::new(tmdb),
            bangumi: Bangumi::authenticated(bangumi).unwrap_or_default(),
            languages: localization::LanguageSettings::new(),
            targets,
        }
    }
    pub(super) async fn validate(&self, provider: MediaProvider) -> Result<(), String> {
        match provider {
            MediaProvider::Tmdb => {
                self.tmdb
                    .as_ref()
                    .ok_or("请先保存 TMDB 凭据")?
                    .validate(&self.client)
                    .await
            }
            MediaProvider::Bangumi => self.bangumi.validate(&self.client).await,
            _ => Err("来源无需验证".into()),
        }
    }
    pub(super) async fn gather_av(&self, query: &str) -> Result<LookupResponse, String> {
        let code = Identifier::parse(query)?;
        let sources = av::collect(&self.client, &code).await;
        let lookup = make_lookup(MediaKind::Av, &code.formatted, None, sources)?;
        Ok(self.localize_lookup(lookup, self.targets.clone()).await)
    }

    pub(super) async fn gather_candidates(
        &self,
        kind: MediaKind,
        query: &str,
        provider: Option<MediaProvider>,
    ) -> Result<SearchResult, String> {
        let query = query
            .trim()
            .trim_start_matches('《')
            .trim_end_matches('》')
            .trim();
        if kind == MediaKind::Av
            || query.is_empty()
            || query.chars().count() > 160
            || !query.chars().any(char::is_alphanumeric)
        {
            return Err("请输入电影或剧集名称（最多 160 个字符）。".into());
        }
        Ok(media::search(
            &self.client,
            &self.entities,
            (self.tmdb.as_ref(), &self.bangumi),
            kind,
            query,
            &self.targets[0],
            provider,
        )
        .await)
    }

    pub(super) async fn gather_media(
        &self,
        kind: MediaKind,
        provider: MediaProvider,
        id: &str,
    ) -> Result<LookupResponse, String> {
        let targets = self.targets.clone();
        let sources = self.media_sources(kind, provider, id, &targets[0]).await?;
        let key = match provider {
            MediaProvider::Wikidata => format!("Wikidata-{id}"),
            MediaProvider::Tvmaze => format!("TVmaze-{id}"),
            MediaProvider::Tmdb => format!("TMDB-{}-{id}", kind.code()),
            MediaProvider::Bangumi => format!(
                "Bangumi-{}",
                media::bangumi::id(id).ok_or("Bangumi ID 无效。")?
            ),
        };
        let query = sources
            .iter()
            .find_map(|source| source.fields.get("title")?.as_str())
            .unwrap_or(id)
            .to_owned();
        let lookup = make_lookup(kind, &query, Some(&key), sources)?;
        Ok(self.localize_lookup(lookup, targets).await)
    }

    async fn media_sources(
        &self,
        kind: MediaKind,
        provider: MediaProvider,
        id: &str,
        language: &str,
    ) -> Result<Vec<Source>, String> {
        media::collect(
            &self.client,
            &self.entities,
            (self.tmdb.as_ref(), &self.bangumi),
            kind,
            provider,
            id,
            language,
        )
        .await
    }
}

#[cfg(test)]
mod tests;
