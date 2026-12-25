use super::TaskFeed;
use crate::mymedia::v1::Task;
use tokio_stream::StreamExt;

#[tokio::test]
async fn slow_subscriber_only_retains_latest_snapshot() {
    let svc = TaskFeed::default();
    let mut slow = svc.subscribe(vec![]);
    let mut fast = svc.subscribe(vec![]);
    slow.next().await.unwrap().unwrap();
    fast.next().await.unwrap().unwrap();
    for files in 1..=1000 {
        svc.events.send_replace(Some(vec![Task {
            files,
            ..Default::default()
        }]));
        assert_eq!(fast.next().await.unwrap().unwrap().tasks[0].files, files);
    }
    assert_eq!(slow.next().await.unwrap().unwrap().tasks[0].files, 1000);
}

#[tokio::test]
async fn shutdown_notifies_only_subscribers_of_this_feed() {
    let feed = TaskFeed::default();
    let other = TaskFeed::default();
    let mut stream = feed.subscribe(vec![]);
    assert!(stream.next().await.unwrap().is_ok());
    feed.shutdown();
    assert!(stream.next().await.unwrap().is_err());
    assert!(other.events.borrow().is_some());
    drop(stream);
    assert_eq!(feed.events.receiver_count(), 0);
}
