use crate::infrastructure::cache::reads::Reads;
use crate::infrastructure::db::Database;
use crate::infrastructure::resources::Diagnostics;
use crate::library::search::Search;
use crate::tasks::jobs::{ScanQueue, TaskFeed};
use mymedia_core::Budget;
use std::sync::Arc;

/// Composition root for request handlers. Workers receive individual resources.
pub(crate) struct System {
    pub(crate) database: Arc<Database>,
    pub(crate) reads: Arc<Reads>,
    pub(crate) search: Arc<Search>,
    pub(crate) budget: Budget,
    pub(crate) scans: Arc<ScanQueue>,
    pub(crate) diagnostics: Diagnostics,
    pub(crate) tasks: Arc<TaskFeed>,
}

impl System {
    pub(crate) fn new(url: Option<String>) -> Self {
        Self {
            database: Arc::new(Database::new(url)),
            reads: Default::default(),
            search: Default::default(),
            budget: Budget::new(2, 1),
            scans: Default::default(),
            diagnostics: Default::default(),
            tasks: Default::default(),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/app/system/tests.rs"]
mod tests;
