use super::{HTTP, Source, fail, fetch, fetch_bytes, first, tmdb_image};
use crate::db::Result;
use crate::poster;
use crate::{metadata::string, providers::valid_person as valid};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

static PHOTO: AtomicU64 = AtomicU64::new(0);

pub(super) fn credits(data: &Value) -> Value {
    let mut rows = Vec::new();
    for group in ["cast", "crew"] {
        for entry in data[group]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| group == "cast" || entry["job"] == "Director")
            .take(32)
        {
            let id = string(&entry["id"]);
            let name = string(&entry["name"]);
            if valid(&id) && !name.is_empty() {
                let role = if group == "cast" {
                    "actors"
                } else {
                    "directors"
                };
                rows.push(json!({"id":id,"name":name,"role":role,"character":string(&entry["character"])}));
            }
        }
    }
    Value::Array(rows)
}

impl Source {
    pub(in crate::metadata) async fn people(&self, name: &str) -> Result<Value> {
        let data = fetch(self.get("/search/person").query(&[("query", name)])).await?;
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for row in data["results"].as_array().ok_or_else(fail)?.iter().take(20) {
            let id = string(&row["id"]);
            let name = first(row, &["name", "original_name"]);
            if !valid(&id) || name.is_empty() || !seen.insert(id.clone()) {
                continue;
            }
            let known = row["known_for"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|w| first(w, &["title", "name", "original_title", "original_name"]))
                .filter(|t| !t.is_empty())
                .take(4)
                .collect::<Vec<_>>()
                .join("、");
            rows.push(json!({
                "id": id, "name": name, "original": string(&row["original_name"]),
                "knownFor": known, "photo": ""
            }));
        }
        Ok(Value::Array(rows))
    }

    async fn portrait(&self, path: &Value) -> Option<String> {
        let file = path.as_str()?.strip_prefix('/')?;
        if file.len() > 128
            || !file.ends_with(".jpg")
            || !file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return None;
        }
        let mut url = tmdb_image(path);
        if cfg!(debug_assertions) && self.base.starts_with("http://127.0.0.1:") {
            url = format!("{}/photo/{file}", self.base);
        }
        Self::save_portrait(url).await
    }

    pub(super) async fn save_portrait(url: String) -> Option<String> {
        let bytes = fetch_bytes(HTTP.get(url)).await.ok()?;
        let claim = format!("photo-{}", PHOTO.fetch_add(1, Ordering::Relaxed));
        poster::import_bytes(bytes, &claim).await
    }

    pub(in crate::metadata) async fn person(&self, id: &str) -> Result<Value> {
        let row =
            fetch(self.get(&format!("/person/{id}?append_to_response=combined_credits"))).await?;
        let name = first(&row, &["name", "original_name"]);
        if string(&row["id"]) != id || name.is_empty() {
            return Err(fail());
        }
        let mut works = Vec::new();
        let mut seen = HashSet::new();
        for group in ["cast", "crew"] {
            for work in row["combined_credits"][group].as_array().ok_or_else(fail)? {
                let key = string(&work["id"]);
                let kind = string(&work["media_type"]);
                let title = first(work, &["title", "name", "original_title", "original_name"]);
                if !valid(&key) || !matches!(kind.as_str(), "movie" | "tv") || title.is_empty() {
                    continue;
                }
                let role = match string(&work["job"]).as_str() {
                    "" if group == "cast" => "演员".to_owned(),
                    "Director" => "导演".to_owned(),
                    "Writer" => "编剧".to_owned(),
                    "Producer" => "制片人".to_owned(),
                    other => other.to_owned(),
                };
                let character = string(&work["character"]);
                if !seen.insert((kind.clone(), key.clone(), role.clone(), character.clone())) {
                    continue;
                }
                let year = first(work, &["release_date", "first_air_date"])
                    .chars()
                    .take(4)
                    .collect::<String>();
                works.push(json!({
                    "id": key, "kind": kind, "title": title, "year": year,
                    "rating": string(&work["vote_average"]), "role": role,
                    "character": character, "itemId": "", "favorite": false
                }));
            }
        }
        let aliases = row["also_known_as"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        let photo = self
            .portrait(&row["profile_path"])
            .await
            .unwrap_or_default();
        Ok(json!({
            "id": id, "name": name, "original": string(&row["original_name"]),
            "aliases": aliases, "photo": photo, "birthday": string(&row["birthday"]),
            "birthplace": string(&row["place_of_birth"]), "biography": string(&row["biography"]),
            "url": format!("https://www.themoviedb.org/person/{id}"), "works": works
        }))
    }
}
