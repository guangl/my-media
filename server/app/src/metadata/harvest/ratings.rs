use crate::infrastructure::db;
use metadata_providers::harvest::manual::Rating;
use std::{collections::HashMap, fs::File, io::BufReader};
use tokio::sync::OnceCell;

static RATINGS: OnceCell<HashMap<String, Rating>> = OnceCell::const_new();

pub(super) async fn read(id: &str) -> Option<Rating> {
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
    ratings.get(id).copied()
}
