use super::notify;
use crate::support::{reply, with_env, with_http};
use serde_json::{Value, json};
#[test]
fn webhook_checks_tag_and_forwards_configured_credentials() {
    with_env(&[("WEBHOOK", "https://example.org")], || {
        for tag in ["  ", "a\nb"] {
            with_env(&[("WEBHOOK_TAG", tag)], || {
                assert_eq!(notify("ok"), Err("通知分组无效"))
            });
        }
        for tagged in [false, true] {
            let options = if tagged {
                vec![
                    ("WEBHOOK_TAG", "notify"),
                    ("WEBHOOK_AUTHORIZATION", "Bearer test"),
                ]
            } else {
                vec![]
            };
            with_env(&options, || {
                with_http(
                    move |r| {
                        let body: Value =
                            serde_json::from_slice(r.body().unwrap().as_bytes().unwrap()).unwrap();
                        assert_eq!(body["body"], "ok");
                        if tagged {
                            assert_eq!(body["tag"], "notify");
                            assert_eq!(r.headers()["authorization"], "Bearer test");
                        } else {
                            assert_eq!(body["text"], "ok");
                            assert!(!r.headers().contains_key("authorization"));
                        }
                        reply(json!({}))
                    },
                    || notify("ok").unwrap(),
                )
            });
        }
    });
}
