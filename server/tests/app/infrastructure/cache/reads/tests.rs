use super::{Entry, MAX_AGE, REFRESH_AFTER, Reads, first_files, first_grid, lookup};
use crate::{
    infrastructure::db,
    mymedia::v1::{CatalogRequest, CatalogResponse, ShelfRequest, ShelfResponse},
};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

#[tokio::test]
async fn uncached_requests_delegate_once_without_opening_a_connection() {
    let reads = Reads::default();
    let pool = db::pool("invalid-url".into());
    let position = AtomicU64::new(0);
    let mut calls = 0;
    let request = CatalogRequest {
        skip_stats: true,
        sort: "random".into(),
        ..Default::default()
    };
    let page = reads
        .catalog(&pool, &position, request, async |request| {
            calls += 1;
            assert_eq!(request.sort, "random");
            Ok(CatalogResponse::default())
        })
        .await
        .unwrap();
    assert!(page.items.is_empty());
    let request = ShelfRequest {
        action: "save".into(),
        ..Default::default()
    };
    let result = reads
        .shelf(&pool, request, async |request| {
            calls += 1;
            assert_eq!(request.action, "save");
            Err::<ShelfResponse, _>(db::invalid("rejected"))
        })
        .await;
    assert_eq!(
        result.unwrap_err().code,
        connectrpc::ErrorCode::InvalidArgument
    );
    assert_eq!(calls, 2);
}

#[test]
fn refresh_keeps_only_the_current_revision_available_until_expiry() {
    let entries = Mutex::new(VecDeque::from([Entry {
        key: vec![],
        version: "7".into(),
        created: Instant::now() - REFRESH_AFTER - Duration::from_secs(1),
        value: 42,
    }]));
    assert_eq!(lookup(&entries, &[], "7", REFRESH_AFTER), None);
    assert_eq!(lookup(&entries, &[], "7", MAX_AGE), Some(42));
    assert_eq!(lookup(&entries, &[], "8", MAX_AGE), None);
    entries.lock().unwrap()[0].created = Instant::now() - MAX_AGE;
    assert_eq!(lookup(&entries, &[], "7", MAX_AGE), None);
}
#[test]
fn grid_cache_does_not_capture_search_filters_pagination_or_playback() {
    let grid = CatalogRequest {
        library_id: "00000000-0000-4000-8000-000000000001".into(),
        search_group: "series".into(),
        ..Default::default()
    };
    assert!(first_grid(&grid));
    let files = |request: CatalogRequest| CatalogRequest {
        search_group: String::new(),
        sort: "pinyin_asc".into(),
        ..request
    };
    assert!(first_files(&files(grid.clone())));
    assert!(!first_files(&grid));
    assert!(!first_files(&CatalogRequest {
        sort: "random".into(),
        ..files(grid.clone())
    }));
    for request in [
        CatalogRequest {
            query: "title".into(),
            ..grid.clone()
        },
        CatalogRequest {
            filter: "missing".into(),
            ..grid.clone()
        },
        CatalogRequest {
            after: "next".into(),
            ..grid.clone()
        },
        CatalogRequest {
            include_progress: true,
            ..grid.clone()
        },
        CatalogRequest {
            criteria: vec![Default::default()],
            ..grid.clone()
        },
        CatalogRequest {
            library_id: String::new(),
            ..grid
        },
    ] {
        assert!(!first_grid(&request));
        assert!(!first_files(&files(request)));
    }
}
