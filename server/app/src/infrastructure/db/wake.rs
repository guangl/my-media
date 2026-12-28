use super::Database;
use diesel_async::{AsyncConnection, AsyncPgConnection, SimpleAsyncConnection};
use futures_util::StreamExt;
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc::Sender},
    time::{sleep, timeout},
};

#[derive(Default)]
pub(crate) struct Wake {
    pub(crate) index: Notify,
    pub(crate) notices: Notify,
    pub(crate) roots: Notify,
    pub(crate) file_changes: OnceLock<Sender<PathBuf>>,
}

impl Wake {
    fn signal(&self, table: &str) {
        match table {
            "outbox" => self.index.notify_one(),
            "notice" => self.notices.notify_one(),
            "library" => self.roots.notify_one(),
            _ => (),
        }
    }

    async fn listen(&self, url: &str) {
        // LISTEN is session scoped. Never borrow a worker connection for it.
        let Ok(Ok(mut connection)) =
            timeout(Duration::from_secs(5), AsyncPgConnection::establish(url)).await
        else {
            return;
        };
        if connection
            .batch_execute("LISTEN mymedia_workers")
            .await
            .is_err()
        {
            return;
        }
        self.index.notify_one();
        self.notices.notify_one();
        self.roots.notify_one();
        loop {
            let next = {
                let mut events = std::pin::pin!(connection.notifications_stream());
                timeout(Duration::from_secs(60), events.next()).await
            };
            match next {
                Ok(Some(Ok(event))) => self.signal(&event.payload),
                Ok(_) => return,
                Err(_) => {
                    if !matches!(
                        timeout(Duration::from_secs(5), connection.batch_execute("SELECT 1")).await,
                        Ok(Ok(()))
                    ) {
                        return;
                    }
                }
            }
        }
    }
}

pub(crate) async fn listen(database: Arc<Database>) {
    loop {
        if let Some(url) = database.endpoint.get() {
            database.wake.listen(url).await;
        }
        sleep(Duration::from_secs(2)).await;
    }
}
