use super::{
    OutputOptions, Role,
    media::{Kind, links},
};
use serde_json::json;

#[test]
fn validates_export_limits_and_role_names() {
    let mut options = OutputOptions {
        prefix: "a".repeat(256),
        ..Default::default()
    };
    assert!(options.validate().is_ok());
    options.prefix.push('b');
    assert!(options.validate().is_err());
    for role in [
        Role::Actor,
        Role::Director,
        Role::Voice,
        Role::Crew,
        Role::Writer,
    ] {
        assert_eq!(json!(role), role.code());
    }
}

#[test]
fn merges_video_sources_without_credentials_or_duplicates() {
    let result = links(&json!({
        "fields":{"videos":[
            {"type":"Teaser","url":"https://example.org/1"},
            {"type":"Theme Video","url":"https://example.org/2"},
            {"type":"Theme Music","url":"https://example.org/3"},
            {"type":"Interview","url":"https://example.org/4"},
            {"type":"Trailer","url":"https://user@example.org/private"}
        ]},
        "sources":[{"provider":"other","fields":{"trailer_url":"https://example.org/1","extra_url":"file:///tmp/local"}}]
    }));
    assert_eq!(result.len(), 4);
    assert!(result[0].kind == Kind::Trailer);
    assert!(result[3].kind == Kind::Extra);
}
