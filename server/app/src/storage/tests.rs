use super::{directory, library, prepare, save};
use crate::db::TextRow;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::symlink};
use tempfile::tempdir;

#[test]
fn refuses_symlink_and_unknown_layout() {
    let tmp = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let root = tmp.path();
    prepare(root).unwrap();
    symlink(outside.path(), root.join("libraries/escape")).unwrap();
    assert!(directory(root, "libraries/escape/child").is_err());
    assert!(directory(root, "../child").is_err());
    assert!(outside.path().read_dir().unwrap().next().is_none());
    save(&root.join("layout.json"), &json!({"version":2})).unwrap();
    assert!(prepare(root).is_err());
}
#[test]
fn groups_versions_preserves_allocation_and_isolates_private_assets() {
    let tmp = tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    prepare(&base).unwrap();
    let lib = "11111111-1111-1111-1111-111111111111";
    let first = "22222222-2222-2222-2222-222222222222";
    let second = "33333333-3333-3333-3333-333333333333";
    let info = json!({"id":lib,"private":true});
    let row = |id: &str, key: &str| {
        TextRow{data:json!({"id":id,"identity":key,"season":"0","episode":"4","file":{"id":id},"thumbnail":"/images/catalog/art.webp"}).to_string()}
    };
    fs::write(
        directory(&base, &format!("shared/subtitles/original/{second}"))
            .unwrap()
            .join("a.srt"),
        "caption",
    )
    .unwrap();
    fs::write(
        directory(&base, "shared/images/catalog")
            .unwrap()
            .join("art.webp"),
        "image",
    )
    .unwrap();
    library(
        &base,
        info.clone(),
        vec![row(first, "show"), row(second, "show")],
    )
    .unwrap();
    let work = base.join(format!("private/{lib}/works/{first}"));
    let episode = work.join("seasons/00/episodes/04.json");
    let read = || serde_json::from_slice::<Value>(&fs::read(&episode).unwrap()).unwrap();
    assert_eq!(read()["files"], json!([first, second]));
    library(&base, info, vec![row(second, "edited")]).unwrap();
    assert_eq!(read()["files"], json!([second]));
    assert!(base.join("libraries").read_dir().unwrap().next().is_none());
    assert_eq!(
        fs::read_to_string(work.join(format!("files/{second}/subtitles/original/a.srt"))).unwrap(),
        "caption"
    );
    assert_eq!(
        fs::read_to_string(work.join("artwork/images/catalog/art.webp")).unwrap(),
        "image"
    );
}
