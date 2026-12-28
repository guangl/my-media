//! Store normalized portraits locally without following any remote URLs.
use super::Source;
use crate::{infrastructure::db::Result, library::poster};
use base64::{Engine, engine::general_purpose::STANDARD};
use connectrpc::ConnectError;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};

static PHOTO: AtomicU64 = AtomicU64::new(0);

impl Source {
    pub(in crate::metadata) async fn person(&self, id: &str) -> Result<Value> {
        store(self.inner.person(id).await?, id).await
    }

    pub(in crate::metadata) async fn character(&self, id: &str) -> Result<Value> {
        store(self.inner.character(id).await?, id).await
    }
}

async fn store(mut profile: Value, id: &str) -> Result<Value> {
    if profile["id"] != id {
        return Err(ConnectError::failed_precondition(
            "来源人物或角色与请求不符",
        ));
    }
    let portrait = profile
        .as_object_mut()
        .and_then(|row| row.remove("portraitBase64"));
    let photo = match portrait {
        Some(Value::String(encoded)) if !encoded.is_empty() => import(&encoded).await,
        _ => None,
    };
    profile["photo"] = Value::String(photo.unwrap_or_default());
    Ok(profile)
}

async fn import(encoded: &str) -> Option<String> {
    let bytes = STANDARD.decode(encoded).ok()?;
    let claim = format!("photo-{}", PHOTO.fetch_add(1, Ordering::Relaxed));
    poster::import_bytes(bytes, &claim).await
}
