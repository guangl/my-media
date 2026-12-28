use super::edit_row;
use crate::mymedia::v1::ChangeItemsRequest;
use serde_json::json;

#[test]
fn changing_or_unlocking_a_title_clears_only_its_verification() {
    let item = json!({"id":"1","locked":["title"],"fields":{"title":"Film","_verifiedTitle":true,"_verifiedOriginal":true}});
    let mut request = ChangeItemsRequest::default();
    let (_, unchanged) = edit_row(&item, &request, &json!({"title":"Film"}));
    assert_eq!(unchanged, item["fields"]);
    let (_, changed) = edit_row(&item, &request, &json!({"title":"Personal label"}));
    assert!(changed.get("_verifiedTitle").is_none());
    assert_eq!(changed["_verifiedOriginal"], true);
    request.unlock.push("title".into());
    let (row, unlocked) = edit_row(&item, &request, &json!({}));
    assert_eq!(row[1], json!([]));
    assert!(unlocked.get("_verifiedTitle").is_none());
    assert_eq!(unlocked["title"], "Film");
}

#[test]
fn edits_preserve_other_translations_and_locked_values() {
    let item = json!({"id":"1","provider":"tmdb","external_id":"2","locked":["title"],
        "fields":{"title":"Film","summary":"Old","_summarySource":{"url":"old"},
                  "_machineSource":{"summary":"source","title":"original"}}});
    let mut request = ChangeItemsRequest::default();
    let (_, edited) = edit_row(&item, &request, &json!({"summary":"New"}));
    assert_eq!(edited["_machineSource"], json!({"title":"original"}));
    assert!(edited.get("_summarySource").is_none());
    request.action = "match".into();
    request.provider = "tmdb".into();
    request.external_id = "3".into();
    let (_, rematched) = edit_row(&item, &request, &json!({}));
    assert_eq!(rematched, json!({"title":"Film"}));
}
