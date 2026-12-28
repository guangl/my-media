use super::{Request, movie};
use serde_json::{Value, json};

#[test]
fn accepts_only_released_missing_movies_from_the_catalog() {
    let film = json!({"key":"tmdb:123","title":"远航","date":"2025-01-01","future":false,"versions":[],"originalTitle":"Voyage"});
    let show = movie(&film).unwrap();
    assert_eq!(show["title"], "远航");
    assert_eq!(show["originalTitle"], "Voyage");
    assert_eq!(show["year"], 2025);
    for (field, value) in [
        ("key", json!("file:1")),
        ("key", json!("tmdb:abc")),
        ("future", json!(true)),
        ("versions", json!([{"playable":false}])),
        ("date", json!("")),
        ("title", Value::Null),
    ] {
        let mut invalid = film.clone();
        invalid[field] = value;
        assert!(movie(&invalid).is_none());
    }
    assert!(
        serde_json::from_value::<Request>(json!({"libraryId":"x","groupId":"tmdb:1","show":show}))
            .is_err()
    );
}
