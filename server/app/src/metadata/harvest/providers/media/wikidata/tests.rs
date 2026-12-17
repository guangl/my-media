// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::{bangumi_id, entity, entity_from_response, entity_response, languages};
use crate::metadata::harvest::providers::{Failure, media::EntityCache};
use reqwest::Client;
use serde_json::{Value, json};
use std::sync::Arc;
#[tokio::test]
async fn detail_can_reuse_the_entity_fetched_during_search() {
    let client = Client::new();
    let cache = EntityCache::default();
    let entity_data = Arc::new(json!({"id": "Q155653", "claims": {}}));
    cache.insert("Q155653", Arc::clone(&entity_data));
    let entry = entity(&client, &cache, "Q155653").await.ok().unwrap();
    assert!(Arc::ptr_eq(&entity_data, &entry));
}

#[tokio::test]
async fn a_slow_entity_download_can_use_the_action_api() {
    let response = json!({"entities":{"Q155653":{"id":"Q155653","claims":{}}}});
    let entity = entity_response(std::future::pending(), async {
        entity_from_response(response, "Q155653")
    })
    .await
    .unwrap_or_else(|error| panic!("{}", error.description()));
    assert_eq!(entity["id"], "Q155653");
}

#[tokio::test]
async fn a_completed_entity_response_does_not_query_the_action_api() {
    let result = entity_response(async { Err(Failure::NotFound) }, async {
        panic!("the alternate endpoint should not be requested");
    })
    .await;
    assert!(matches!(result, Err(Failure::NotFound)));
}

#[test]
fn rejects_ambiguous_bangumi_links() {
    let statement =
        |id: &str, rank: &str| json!({"rank": rank, "mainsnak": {"datavalue": {"value": id}}});
    let mut entity = json!({"claims": {"P5732": [
        statement("253", "normal"),
        statement("253", "preferred"),
        statement("160209", "deprecated")
    ]}});
    assert_eq!(bangumi_id(&entity), Some(253));
    entity["claims"]["P5732"][2]["rank"] = json!("normal");
    assert_eq!(bangumi_id(&entity), None);
}

#[test]
fn preserves_multiple_original_languages_and_ignores_deprecated_statements() {
    let language = |id: &str, rank: &str| {
        json!({
            "rank": rank, "mainsnak": {"datavalue": {"value": {"id": id}}}
        })
    };
    let entity = json!({"claims": {"P364": [
        language("Q1860","normal"), language("Q9186","normal"), language("Q9176","deprecated")
    ]}});
    assert_eq!(languages(&entity, &Value::Null), ["en", "yue"]);
}
