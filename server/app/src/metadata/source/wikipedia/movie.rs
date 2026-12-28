//! Require the article to point back to the selected Wikidata film.
use super::attribution;
use crate::metadata::source::Source;
use crate::providers::valid_id;
use serde_json::{Value, json};

pub(super) fn plot(data: &Value, id: &str, title: &str) -> Option<(String, Value)> {
    let [page] = data["query"]["pages"].as_array()?.as_slice() else {
        return None;
    };
    let revision = page["lastrevid"].as_u64().filter(|n| *n > 0)?;
    if page["ns"] != 0
        || page["title"] != title
        || page["pageprops"]["wikibase_item"] != id
        || page["pageprops"].get("disambiguation").is_some()
        || ["redirect", "missing", "invalid"]
            .iter()
            .any(|key| page.get(key).is_some())
        || data["query"].get("redirects").is_some()
    {
        return None;
    }
    // Use one short paragraph from an explicit story section. Never substitute
    // production credits, the technical overview, or an arbitrary article lead.
    let extract = page["extract"].as_str().filter(|s| s.len() <= 256 * 1024)?;
    let mut lines = extract.lines().map(str::trim);
    let heading =
        lines.find(|s| matches!(*s, "== Premise ==" | "== Synopsis ==" | "== Plot =="))?;
    let paragraph = lines.find(|s| !s.is_empty())?;
    if paragraph.starts_with(['=', '*', '#'])
        || paragraph.contains(['<', '>', '\0'])
        || paragraph.contains("://")
    {
        return None;
    }
    let mut excerpt: String = paragraph.chars().take(700).collect();
    if excerpt.len() < paragraph.len() {
        excerpt.truncate(excerpt.rfind(". ")? + 1);
    }
    if excerpt.chars().count() < 64 || !excerpt.ends_with(['.', '!', '?', '"', '”']) {
        return None;
    }
    Some((
        excerpt,
        attribution(revision, heading.trim_matches('=').trim(), "en"),
    ))
}

impl Source {
    pub(in crate::metadata) async fn supplement_movie_summary(
        &self,
        fields: &mut Value,
    ) -> Option<()> {
        let title = fields["_enwiki"].as_str()?.trim();
        let id = fields["wikidata"].as_str()?;
        if self.name != "wikipedia"
            || !valid_id("wikidata", id)
            || title.is_empty()
            || title.len() > 255
            || title.contains(['/', '\\', '#', '|'])
            || title.chars().any(char::is_control)
        {
            return None;
        }
        let data = self
            .shared(self.wikipedia_request().query(&[
                ("action", "query"),
                ("titles", title),
                ("prop", "pageprops|info|extracts"),
                ("ppprop", "wikibase_item|disambiguation"),
                ("explaintext", "1"),
                ("exsectionformat", "wiki"),
            ]))
            .await
            .ok()?;
        let (summary, origin) = plot(&data, id, title)?;
        fields["summary"] = json!(summary);
        fields["_summarySource"] = origin;
        Some(())
    }
}
