use super::{TTL, clean, name, read, root, store};
use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
    process::Command,
    thread,
    time::{Duration, SystemTime},
};
use tempfile::tempdir;

#[tokio::test]
async fn candidates_are_private_bounded_and_evicted_oldest_first() {
    if env::var_os("MYMEDIA_CACHE_TEST_CHILD").is_none() {
        let dir = tempdir().unwrap();
        for enabled in ["1", "0"] {
            assert!(
                Command::new(env::current_exe().unwrap())
                    .args(["--exact", thread::current().name().unwrap()])
                    .env("MYMEDIA_CACHE_TEST_CHILD", "1")
                    .env("MYMEDIA_DATA_DIR", dir.path())
                    .env("MYMEDIA_SUBSCRIPTION_PREFETCH", enabled)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        return;
    }
    let path = |key: &str| root().join(name(key));
    if !crate::library::prefetch::enabled() {
        assert!(path("live").exists());
        assert_eq!(read("live", 20).await, None);
        return;
    }
    let outside = tempdir().unwrap();
    let keep = outside.path().join(name("outside"));
    fs::write(&keep, b"outside").unwrap();
    symlink(outside.path(), root()).unwrap();
    assert!(read("outside", 20).await.is_none());
    assert!(store("outside", b"replacement").await.is_err());
    fs::File::open(&keep)
        .unwrap()
        .set_modified(SystemTime::now() - TTL - Duration::from_secs(1))
        .unwrap();
    clean().await;
    assert_eq!(fs::read(&keep).unwrap(), b"outside");
    fs::remove_file(root()).unwrap();
    clean().await;
    assert_eq!(read("missing", 1).await, None);
    store("live", b"original").await.unwrap();
    store("live", b"fresh").await.unwrap();
    assert_eq!(
        fs::metadata(path("live")).unwrap().permissions().mode() & 0o077,
        0
    );
    assert_eq!(read("live", 5).await.unwrap(), b"fresh");
    assert_eq!(read("live", 4).await, None);
    symlink(path("live"), path("link")).unwrap();
    assert_eq!(read("link", 8).await, None);
    fs::create_dir(path("directory")).unwrap();
    assert_eq!(read("directory", usize::MAX).await, None);
    assert!(store("directory", b"unpublished").await.is_err());
    assert_eq!(fs::read_dir(root()).unwrap().count(), 3);

    let now = SystemTime::now();
    let unrelated = path("live").with_extension("notes");
    let abandoned = path("live").with_extension("123-4");
    let writing = path("live").with_extension(uuid::Uuid::new_v4().to_string());
    fs::write(&writing, b"building").unwrap();
    for file in [&unrelated, &abandoned] {
        fs::File::create(file)
            .unwrap()
            .set_modified(now - TTL - Duration::from_secs(1))
            .unwrap();
    }
    let expired = fs::File::create(path("expired")).unwrap();
    expired
        .set_modified(now - TTL - Duration::from_secs(1))
        .unwrap();
    assert_eq!(read("expired", 5).await, None);
    // A read-only mount can prevent eviction. Keep usable entries readable
    // and retry expired entries after write access returns.
    fs::set_permissions(root(), fs::Permissions::from_mode(0o500)).unwrap();
    clean().await;
    assert_eq!(read("live", 5).await.unwrap(), b"fresh");
    assert!(read("expired", 5).await.is_none());
    fs::set_permissions(root(), fs::Permissions::from_mode(0o700)).unwrap();
    clean().await;
    assert!(!path("expired").exists());
    let large = fs::File::create(path("large")).unwrap();
    large.set_len(512 * 1024 * 1024).unwrap();
    large.set_modified(now - Duration::from_secs(60)).unwrap();
    clean().await;
    assert!(!path("large").exists());
    assert!(path("link").is_symlink());
    assert!(unrelated.exists());
    assert!(!abandoned.exists());
    assert_eq!(fs::read(writing).unwrap(), b"building");
    assert_eq!(read("live", usize::MAX).await.unwrap(), b"fresh");
}
