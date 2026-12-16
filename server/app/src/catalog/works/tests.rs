use super::{Edit, Query};

#[test]
fn restricts_work_requests_to_video_and_explicit_edits() {
    assert!(Query::default().valid());
    assert!(
        !Query {
            kind: "music".into(),
            ..Query::default()
        }
        .valid()
    );
    assert!(!Edit::Assign { name: "  ".into() }.valid());
    assert!(
        Edit::Assign {
            name: "蜘蛛侠".into()
        }
        .valid()
    );
    assert!(serde_json::from_str::<Edit>("{}").is_err());
}
