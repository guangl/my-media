//! Explicit ownership of collections. Keys are independent of the display
//! title and a list position is never used as a business identifier.
use serde_json::Value;
use uuid::Uuid;

pub(super) fn child(parent: &str, key: &str) -> Option<&'static str> {
    Some(match (parent, key) {
        ("control", "_switching") => "switch",
        ("switch", "prior" | "next") => "list:item",
        ("control", "_quality") => "quality",
        ("control", "_pendingMigration") => "pending",
        ("control", "_personalFeed") => "credential",
        ("control" | "pending", "shows" | "templates") => "map:show",
        ("control" | "pending", "status") => "map:status",
        ("control" | "pending", "history") => "map:map:receipt",
        ("control" | "pending", "people") => "map:person",
        ("control" | "pending", "jobs" | "_upgrades" | "cleanup") => "map:download",
        ("control" | "pending", "seen") => "map:map:item",
        ("control" | "pending", "inventory") => "map:list:item",
        ("control", "_metadata") => "map:metadata",
        ("control", "_revisions") => "map:list:revision",
        ("control", "notes") => "map:item",
        ("control", "events") => "list:event",
        ("control", "anibtIgnored" | "anibtPaused" | "outbox") => "list:item",
        ("show", "feeds") => "list:feed",
        ("show", "skip" | "locked" | "groups" | "prefer" | "include" | "exclude") => "list:item",
        ("show", "corrections") => "map:item",
        ("person", "seen") => "list:item",
        ("person", "_pending") => "map:show",
        // Keep optional provider warnings in the ordered acquisition_property rows.
        // Older v41 readers reject unknown child relations on rollback.
        ("status", "have" | "gaps" | "errors" | "matches" | "aired") => "list:item",
        ("status", "decisions") => "list:decision",
        ("status", "metadata") => "metadata",
        ("quality", "unchanged") => "map:comparison",
        ("quality", "retry") => "map:retry_at",
        ("quality", "available") => "map:available_at",
        ("quality", "manual") => "map:manual_request",
        ("quality", "titles") => "map:work_title",
        ("quality", "later") => "map:deferred",
        ("quality", "bindRetries") => "map:retry_count",
        ("quality", "explanation" | "errors") => "map:item",
        ("selection", "sizes") => "map:file_size",
        ("quality", "cleanup" | "standby") => "map:download",
        ("quality", "switch" | "rejected") => "map:attempt",
        ("quality", "recheck" | "remaining") => "list:item",
        ("quality", "failures" | "recent") => "list:download",
        ("attempt", "attempts") => "map:attempt",
        ("attempt", "cooldown") => "map:cooldown_until",
        ("attempt", "versions") => "map:item",
        ("download", "version") => "version",
        ("download", "_xl") => "xunlei",
        ("download", "transfer" | "next" | "_swap") => "download",
        ("download", "_watch" | "_slowWatch") => "watch",
        ("download", "_selectFeature" | "_pack") => "selection",
        ("download", "_movieLabel" | "_episodes" | "_linkedTarget" | "_tried" | "_wanted") => {
            "list:item"
        }
        ("download", "_legacyShow") => "show",
        ("download", "_legacyStatus") => "status",
        ("download" | "receipt", "_copies") => "list:list:item",
        ("download" | "xunlei" | "selection", "files") => "map:file",
        ("download" | "selection", "episodeFile" | "_file") => "file",
        ("receipt", "previous") => "receipt",
        ("receipt", "identity")
        | ("revision", "current")
        | ("download" | "attempt" | "revision", "original")
        | ("xunlei", "indices")
        | ("watch", "point") => "list:item",
        _ => return None,
    })
}

pub(super) fn shape(v: &Value) -> &'static str {
    match v {
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::Null => "null",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Bool(_) => "boolean",
    }
}

pub(super) const ROOT: &str = "00000000-0000-0000-0000-000000000001";

pub(super) fn identity(parent: &str, relation: &str, key: &str) -> String {
    // Fixed-width parent ID and static relation name. IDs remain stable
    // across process restarts, independent of insertion order.
    let mut h = blake3::Hasher::new();
    h.update(parent.as_bytes());
    h.update(relation.as_bytes());
    h.update(&[0]);
    h.update(key.as_bytes());
    Uuid::from_bytes(h.finalize().as_bytes()[..16].try_into().unwrap()).to_string()
}
