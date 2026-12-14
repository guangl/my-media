use crate::{System, mymedia::v1::Task};
use tokio_stream::StreamExt;

#[tokio::test]
async fn slow_subscriber_only_retains_latest_snapshot() {
    let svc = System::new(None);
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
