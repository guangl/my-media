use super::Reads;
use crate::{
    infrastructure::db,
    mymedia::v1::{CatalogRequest, CatalogResponse, ShelfRequest, ShelfResponse},
};
use std::sync::atomic::AtomicU64;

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
