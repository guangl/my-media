use super::{HTTP, Source, fail, fetch, first};
use crate::db::Result;
use crate::{metadata::string, providers::valid_person as valid};
use serde_json::{Value, json};
use std::collections::HashSet;

fn names(row: &Value) -> Vec<String> {
    let mut names = Vec::new();
    for field in row["infobox"].as_array().into_iter().flatten() {
        if !matches!(
            field["key"].as_str(),
            Some("简体中文名" | "别名" | "繁体中文名")
        ) {
            continue;
        }
        let value = &field["value"];
        for entry in value
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(std::slice::from_ref(value))
        {
            let name = string(entry.get("v").unwrap_or(entry));
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

fn identity(row: &Value) -> Option<(String, String)> {
    let id = string(&row["id"]);
    let name = first(row, &["name_cn", "name"]);
    (valid(&id) && !name.is_empty()).then_some((id, name))
}

impl Source {
    pub(in crate::metadata) async fn cast(&self, id: &str) -> Result<Value> {
        let rows = self
            .shared(self.get(&format!("/subjects/{id}/characters")))
            .await?;
        let mut cast = Vec::new();
        for row in rows.as_array().ok_or_else(fail)?.iter().take(32) {
            let Some((id, name)) = identity(row) else {
                continue;
            };
            let actors: Vec<_> = row["actors"]
                .as_array()
                .into_iter()
                .flatten()
                .take(12)
                .filter_map(identity)
                .map(|(id, name)| json!({"id":id,"name":name}))
                .collect();
            cast.push(json!({"id":id,"name":name,"role":string(&row["relation"]),"actors":actors}));
        }
        Ok(Value::Array(cast))
    }

    pub(in crate::metadata) async fn characters(&self, name: &str) -> Result<Value> {
        let mut request = HTTP
            .post(format!("{}/search/characters?limit=20", self.base))
            .json(&json!({"keyword":name}));
        if !self.key.is_empty() {
            request = request.bearer_auth(&self.key);
        }
        let rows = fetch(request).await?;
        let mut seen = HashSet::new();
        let mut matches = Vec::new();
        for row in rows["data"].as_array().ok_or_else(fail)?.iter().take(20) {
            let Some((id, name)) = identity(row) else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let summary = string(&row["summary"])
                .chars()
                .take(140)
                .collect::<String>();
            matches.push(json!({"id":id,"name":name,"aliases":names(row),"summary":summary}));
        }
        Ok(Value::Array(matches))
    }

    async fn character_image(&self, row: &Value) -> Option<String> {
        let image = first(&row["images"], &["medium", "common", "large"]);
        let url = reqwest::Url::parse(&image).ok()?;
        if url.scheme() != "https"
            || !matches!(url.host_str(), Some("lain.bgm.tv" | "lain.bangumi.tv"))
            || url.port().is_some()
            || !url.path().starts_with("/pic/crt/")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        let target = if cfg!(debug_assertions) && self.base.starts_with("http://127.0.0.1:") {
            format!("{}{}", self.base, url.path())
        } else {
            image
        };
        Self::save_portrait(target).await
    }

    pub(in crate::metadata) async fn character(&self, id: &str) -> Result<Value> {
        let (profile, subjects, actors) = tokio::join!(
            fetch(self.get(&format!("/characters/{id}"))),
            fetch(self.get(&format!("/characters/{id}/subjects"))),
            fetch(self.get(&format!("/characters/{id}/persons")))
        );
        let row = profile?;
        let Some((key, name)) = identity(&row) else {
            return Err(fail());
        };
        if key != id {
            return Err(fail());
        }
        let mut works = Vec::new();
        let mut people = Vec::new();
        let mut seen = HashSet::new();
        let subjects = subjects?;
        let actors = actors?;
        for subject in subjects.as_array().ok_or_else(fail)? {
            let Some((id, title)) = identity(subject) else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            works.push(
                json!({"id":id,"title":title,"role":string(&subject["staff"]),
                "episodes":string(&subject["eps"]),"itemId":""}),
            );
        }
        for actor in actors.as_array().ok_or_else(fail)? {
            let Some((id, name)) = identity(actor) else {
                continue;
            };
            let work = string(&actor["subject_id"]);
            if !valid(&work) {
                continue;
            }
            let title = first(actor, &["subject_name_cn", "subject_name"]);
            people.push(json!({"id":id,"name":name,"work":work,"title":title,
                "role":string(&actor["staff"])}));
        }
        let photo = self.character_image(&row).await.unwrap_or_default();
        Ok(
            json!({"id":id,"name":name,"photo":photo,"summary":string(&row["summary"]),
            "aliases":names(&row),"works":works,"people":people}),
        )
    }
}
