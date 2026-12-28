use super::manifest::verify;
use crate::{
    downloads::torrent_hash,
    season_packs::tests::{data, sample, show},
};
use mymedia_subscriptions::season_packs::manifest::{dict, integer, items, parse, safe, string};
use serde_json::json;

#[test]
fn enforces_bencode_limits_and_safe_flat_names() {
    assert!(string(b"i1e").is_none());
    assert!(dict(b"d1:a1:b1:a1:ce").is_none());
    assert!(dict(b"d1:ae").is_none());
    assert!(items(format!("l{}e", "0:".repeat(2049)).as_bytes(), b'l').is_none());
    for name in ["", &"x".repeat(241), ".hidden", "x/y", "a:b", "a\nb"] {
        assert!(!safe(name));
    }
}

#[test]
fn refuses_invalid_info_or_file_attributes_even_with_correct_digest() {
    let original = String::from_utf8(sample()).unwrap();
    let check = |data: &[u8], count| {
        let mut row = show();
        row["total"] = json!(count);
        parse(
            data,
            &torrent_hash(data).unwrap(),
            &row,
            &["12.3: Some Name".into()],
        )
    };
    assert!(
        check(
            original
                .replace("5:files", "7:privatei0e5:files")
                .as_bytes(),
            2
        )
        .is_some()
    );
    for (from, to) in [
        ("5:files", "7:privatei1e5:files"),
        ("5:files", "1:xi0e5:files"),
        ("6:Season", "1:."),
        ("i8388608e", "i100000e"),
        ("i8388608e", "i8192e"),
        ("4:pathl", "4:pathl1:x"),
        ("4:pathl", "1:xi1e4:pathl"),
        ("1048576", "0"),
        ("1048576", "68719476737"),
        ("1048576", "1"),
        ("20:12345678901234567890", "1:x"),
    ] {
        assert!(
            check(original.replace(from, to).as_bytes(), 2).is_none(),
            "{to}"
        );
    }
    let one = "12.3.Some.Name.S02EP01.mkv";
    assert!(check(&data(&[one, one]), 2).is_none());
    assert!(check(&data(&[one]), 1).is_none());
    let two = "12.3.Some.Name.S02EP02.mp4";
    let sub = "12.3.Some.Name.S02EP01X.ass";
    assert!(check(&data(&[one, two, sub]), 2).is_none());
    let oversized = String::from_utf8(data(&["12.3.Some.Name.S02EP01.ass", one, two]))
        .unwrap()
        .replacen("1048576", "16777216", 1);
    assert!(check(oversized.as_bytes(), 2).is_none());
}

#[test]
fn rechecks_job_identity_before_delivery() {
    let job = json!({"_pack":{"ref":"tvmaze:42","season":2,"root":"Season","digest":"abc"},"hash":"ABC","_episodes":[1,2]});
    assert_eq!(verify(&show(), &job), Ok(()));
    for (key, invalid) in [
        ("kind", json!("movie")),
        ("ref", json!("tvmaze:43")),
        ("season", json!(1)),
        ("total", json!(101)),
        ("total", json!(3)),
    ] {
        let mut row = show();
        row[key] = invalid;
        assert!(verify(&row, &job).is_err());
    }
    for path in ["/hash", "/_pack/root"] {
        let mut bad = job.clone();
        *bad.pointer_mut(path).unwrap() = json!("..");
        assert!(verify(&show(), &bad).is_err());
    }
}

#[test]
fn checks_the_limits_for_every_allowed_extension() {
    assert_eq!(integer(b"i\xffe"), None);
    let one = "12.3.Some.Name.S02EP01.mkv";
    let two = "12.3.Some.Name.S02EP02.mp4";
    let valid = |bytes: &[u8]| {
        parse(
            bytes,
            &torrent_hash(bytes).unwrap(),
            &show(),
            &["12.3: Some Name".into()],
        )
        .is_some()
    };
    let order = String::from_utf8(data(&[two, one])).unwrap();
    assert!(!valid(order.replacen("1048576", "1", 1).as_bytes()));
    for ext in ["srt", "ass", "ssa", "vtt"] {
        let sub = format!("12.3.Some.Name.S02EP01.{ext}");
        let files = String::from_utf8(data(&[&sub, one, two])).unwrap();
        assert!(valid(files.as_bytes()));
        assert!(!valid(files.replacen("1048576", "16777216", 1).as_bytes()));
    }
}
