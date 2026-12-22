use crate::db;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, fs::File, io::BufReader};
use tokio::sync::OnceCell;

#[derive(Deserialize)]
struct Rating {
    value: f64,
    count: u64,
}

static RATINGS: OnceCell<HashMap<String, Rating>> = OnceCell::const_new();

pub(super) async fn add(record: &mut Value) {
    let Some(id) = record["fields"]["imdb_id"].as_str() else {
        return;
    };
    let ratings = RATINGS
        .get_or_init(|| async {
            tokio::task::spawn_blocking(|| {
                let file = File::open(db::data().join("shared/imdb-ratings.json")).ok()?;
                serde_json::from_reader(BufReader::new(file)).ok()
            })
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
        })
        .await;
    if let Some(r) = ratings.get(id)
        && (1.0..=10.0).contains(&r.value)
        && r.count > 0
    {
        record["fields"]["imdb_rating"] = json!({"value":r.value,"scale":10,"count":r.count});
        record["field_sources"]["imdb_rating"] = json!("IMDb");
    }
}
