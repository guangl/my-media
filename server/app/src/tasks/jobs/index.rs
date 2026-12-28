use crate::{infrastructure::db::Database, infrastructure::resources, library::search};
use std::{sync::Arc, time::Duration};
pub(crate) async fn search_worker(database: Arc<Database>, index: Arc<search::Search>) {
    loop {
        if let Ok(pool) = database.ready().await
            && let Err(e) = search::run(
                &index,
                pool,
                resources::playback_active,
                &database.wake.index,
            )
            .await
        {
            tracing::warn!(error=%e,"search index unavailable; using database search");
            index.invalidate();
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), database.wake.index.notified()).await;
    }
}
