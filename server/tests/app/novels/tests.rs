use super::{
    Input,
    source::{address, selector},
};
use serde_json::{from_str, json};

#[test]
fn only_accepts_uncredentialed_online_sources_and_bounded_rules() {
    for path in [
        "broken",
        "file:///etc/hosts",
        "https://a@books.example/index",
        "https://:secret@books.example/index",
        "https://books.example/#list",
        &format!("https://books.example/{}", "a".repeat(1800)),
    ] {
        assert!(address(path).is_err());
    }
    assert_eq!(
        address(" https://books.example ").unwrap().as_str(),
        "https://books.example/"
    );
    for rule in ["[", &"x".repeat(251), &"div > ".repeat(14)] {
        assert!(selector(rule).is_err());
    }
    assert!(selector(".chapters li a").is_ok());
    assert!(from_str::<Input>(&json!({"op":"subscribe","path":"/tmp"}).to_string()).is_err());
}
