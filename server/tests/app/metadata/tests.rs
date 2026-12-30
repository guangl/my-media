use super::{artwork, kind};
use axum::{
    extract::Path,
    http::{StatusCode, header},
};
use std::{env, fs, process::Command, thread};
use tempfile::tempdir;

#[test]
fn explicit_media_type_overrides_documentary_inference() {
    assert_eq!(kind("documentary", "", ""), "movie");
    assert_eq!(kind("documentary", "1", ""), "tv");
    assert_eq!(kind("documentary", "1", "movie"), "movie");
}

#[tokio::test]
async fn cached_public_artwork_uses_the_content_type_of_the_bytes() {
    const CHILD: &str = "MYMEDIA_TEST_CACHED_ARTWORK";
    let Some(root) = env::var_os(CHILD) else {
        let dir = tempdir().unwrap();
        assert!(
            Command::new(env::current_exe().unwrap())
                .args(["--exact", thread::current().name().unwrap()])
                .env(CHILD, dir.path())
                .env("MYMEDIA_DATA_DIR", dir.path())
                .env_remove("MYMEDIA_METADATA_URL")
                .status()
                .unwrap()
                .success()
        );
        return;
    };
    let dir = std::path::PathBuf::from(root).join("shared/metadata/tmdb/w342");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("cached.jpg");
    for (bytes, mime) in [
        (b"\x89PNG\r\n\x1a\n".as_slice(), "image/png"),
        (b"GIF89a", "image/gif"),
        (b"RIFF....WEBP", "image/webp"),
        (b"\xff\xd8\xff", "image/jpeg"),
    ] {
        fs::write(&file, bytes).unwrap();
        let response = artwork::serve(Path(("w342".into(), "cached.jpg".into()))).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], mime);
    }
    fs::write(&file, b"<html>not an image").unwrap();
    let response = artwork::serve(Path(("w342".into(), "cached.jpg".into()))).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(
        artwork::cached("w342", "../cached.jpg", false)
            .await
            .is_none()
    );
}
