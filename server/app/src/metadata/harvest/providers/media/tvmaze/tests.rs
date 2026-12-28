use super::{combine_details, fields, languages};
use crate::metadata::harvest::providers::Failure;
use serde_json::{Value, json};

#[test]
fn distinguishes_reduced_show_details_from_missing_or_conflicting_data() {
    let show = json!({"id":27,"name":"A series"});
    let episodes = json!([{"id":53,"season":1,"number":1,"name":"First"}]);
    let partial = combine_details(27, Ok((show.clone(), true)), Ok(episodes.clone()));
    assert_eq!(partial.status, "partial");
    assert_eq!(partial.data["_embedded"]["episodeswithspecials"], episodes);
    let missing = combine_details(27, Ok((show.clone(), true)), Err(Failure::NotFound));
    assert!(missing.note.unwrap().contains("分集列表暂不可用"));
    let wrong = combine_details(26, Ok((show, true)), Ok(episodes.clone()));
    assert_eq!(wrong.status, "unavailable");
    assert!(wrong.fields.is_empty());
    let malformed = json!({"id":27,"name":"A series","_embedded":"invalid"});
    let answer = combine_details(27, Ok((malformed, false)), Ok(episodes));
    assert_eq!(answer.status, "partial");
    assert_eq!(answer.fields["title"], "A series");
}

#[test]
fn normalizes_tvmaze_languages_without_guessing_unknown_values() {
    let names = "English Chinese Mandarin Cantonese Japanese Korean French German Spanish Italian Russian Portuguese Thai Hindi Turkish Dutch Arabic Danish Norwegian Swedish Finnish Icelandic Polish Czech Hebrew Greek Hungarian Indonesian Vietnamese Ukrainian Persian Bengali Tamil Telugu Malayalam Malay Urdu Tagalog";
    let codes = "en zh cmn yue ja ko fr de es it ru pt th hi tr nl ar da no sv fi is pl cs he el hu id vi uk fa bn ta te ml ms ur tl";
    let actual: Vec<_> = names
        .split_whitespace()
        .map(|name| languages(&json!({"language":name})))
        .collect();
    assert_eq!(
        actual,
        codes
            .split_whitespace()
            .map(|code| vec![code])
            .collect::<Vec<_>>()
    );
    assert!(languages(&Value::Null).is_empty());
    assert!(languages(&json!({"language":"Unknown"})).is_empty());
}

#[test]
fn uses_streaming_channel_and_ignores_incomplete_cast_credits() {
    let mut data =
        json!({"webChannel":{"name":"Stream"},"_embedded":{"cast":[{},{"person":{"name":"Ada"}}]}});
    let result = fields(&data);
    assert_eq!(result["network"], "Stream");
    assert_eq!(result["cast"], json!(["Ada"]));
    data["network"] = json!({"name":"TV"});
    assert_eq!(fields(&data)["network"], "TV");
}
