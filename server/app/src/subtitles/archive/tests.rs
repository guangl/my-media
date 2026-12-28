use super::{
    BAD, MAX_ITEMS, Search,
    files::tracks,
    http::{mirror, url},
    identity::Release,
    public,
    snapshot::{Metadata, wait_for},
};
use crate::{
    media::{subtitle_text, version},
    subtitles::Task,
};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use std::{env, fs, time::Duration};
use tempfile::tempdir;

fn task() -> Task {
    serde_json::from_value(json!({
        "kind":"movie",
        "path":"/not-shared/my.copy.mkv", "root":"/not-shared",
        "version":"local-version", "lease":"local-lease", "file_id":"local-id",
        "language":"zh-CN", "review":false, "auto_fill":false, "duration":3600.0
    }))
    .unwrap()
}

fn metadata() -> Metadata {
    Metadata {
        kind: "movie".into(),
        provider: "wikidata".into(),
        external_id: "Q123".into(),
        series: "青鸟远行".into(),
        original: String::new(),
        year: 1985,
        season: 0,
        episode: 0,
        guard: "verified item".into(),
    }
}

#[test]
fn only_waits_for_pending_metadata_within_its_budget() {
    assert!(wait_for(None, Duration::ZERO).is_none());
    assert!(wait_for(Some("failed"), Duration::ZERO).is_none());
    assert!(wait_for(Some("queued"), Duration::from_secs(6)).is_none());
    assert_eq!(
        wait_for(Some("queued"), Duration::from_secs(5)),
        Some(Duration::from_secs(1))
    );
    assert!(wait_for(Some("running"), Duration::from_secs(120)).is_none());
    assert_eq!(
        wait_for(Some("running"), Duration::from_secs(22)),
        Some(Duration::from_secs(5))
    );
    let mut row = metadata();
    row.external_id = "invalid".into();
    assert!(Release::new(&row).is_none());
    row.external_id = "Q123".into();
    row.guard.clear();
    assert!(Release::new(&row).is_none());
}

fn item() -> Value {
    json!({
        "identifier":"blue_bird", "mediatype":"movies",
        "title":"A Travelling Bird (青鳥遠行)", "year":1985, "date":"1985-03-12",
        "licenseurl":"http://creativecommons.org/licenses/publicdomain/"
    })
}

fn hits(r: &Release, row: Value) -> Vec<String> {
    r.items(&json!({"response":{"docs":[row]}})).into()
}

#[test]
fn searches_the_public_title_in_both_scripts_and_rechecks_the_edition() {
    for title in ["青鸟远行", "青鳥遠行"] {
        let mut t = metadata();
        t.series = title.to_owned();
        let release = Release::new(&t).unwrap();
        let address = release.query();
        assert_eq!(address.host_str(), Some("archive.org"));
        assert_eq!(address.path(), "/advancedsearch.php");
        let params = address.query_pairs().collect::<Vec<_>>();
        assert_eq!(params.len(), 4);
        assert_eq!(
            params[0].1,
            r#"mediatype:movies AND year:1985 AND (title:"青鸟远行" OR title:"青鳥遠行")"#
        );
        assert_eq!(hits(&release, item()), ["blue_bird"]);
        assert!(release.accepts(&item(), "blue_bird"));
        assert!(!release.accepts(&item(), "something_else"));
        let mut row = item();
        row["date"] = json!("1986");
        assert!(!release.accepts(&row, "blue_bird"));
        row["date"] = json!("1985-13-01");
        assert!(!release.accepts(&row, "blue_bird"));
        row["date"] = json!("1985");
        row["mediatype"] = json!("texts");
        assert!(!release.accepts(&row, "blue_bird"));
        t.original = "A Travelling Bird".into();
        let alternate = Release::new(&t).unwrap();
        row["title"] = json!("An Unrelated Sequel (青鳥遠行)");
        assert!(hits(&alternate, row.clone()).is_empty());
        row["title"] = json!("A Travelling Bird (1985)");
        assert_eq!(hits(&alternate, row), ["blue_bird"]);
    }
}

#[test]
fn rejects_unsafe_items_remakes_restrictions_and_ambiguous_licenses() {
    let release = Release::new(&metadata()).unwrap();
    for (key, value) in [
        ("year", json!(1986)),
        ("year", Value::Null),
        ("title", json!("青鸟远行 2")),
        ("title", json!("A Bird 2 (青鸟远行)")),
        ("title", json!("青鸟远行 (2020)")),
        ("title", json!("青鸟远行 S01E01")),
        ("title", json!("青鸟远行 (预告)")),
        ("identifier", json!("release/../name")),
        ("identifier", json!("other%2Fname")),
        ("identifier", json!("episode.S02E01")),
        ("identifier", json!("blue-bird-1999")),
        ("identifier", json!(".cache")),
        ("licenseurl", Value::Null),
        (
            "licenseurl",
            json!("https://creativecommons.org.evil/licenses/by/4.0/"),
        ),
        (
            "licenseurl",
            json!("https://creativecommons.org/licenses/by-nd/4.0/"),
        ),
        ("access-restricted-item", json!("true")),
        ("is_dark", json!(true)),
    ] {
        let mut row = item();
        row[key] = value;
        assert!(hits(&release, row.clone()).is_empty(), "{row}");
    }
    let mut docs = Vec::new();
    for (n, license) in [
        "publicdomain/zero/1.0",
        "licenses/by/4.0",
        "licenses/by-sa/3.0",
        "publicdomain/mark/1.0",
    ]
    .iter()
    .enumerate()
    {
        let mut row = item();
        row["licenseurl"] = json!(format!("https://creativecommons.org/{license}/"));
        row["identifier"] = json!(format!("item-{n}"));
        assert_eq!(hits(&release, row.clone()).len(), 1);
        docs.extend([row.clone(), row]);
    }
    assert_eq!(
        release.items(&json!({"response":{"docs":docs}})).len(),
        MAX_ITEMS
    );
}

#[test]
fn requires_one_episode_in_both_the_title_and_subtitle_stem() {
    let mut t = metadata();
    t.kind = "tv".into();
    t.season = 2;
    assert!(Release::new(&t).is_none());
    t.episode = 5;
    let release = Release::new(&t).unwrap();
    assert!(
        release
            .query()
            .query_pairs()
            .next()
            .unwrap()
            .1
            .ends_with(r#" AND title:"S02E05""#)
    );
    let mut row = item();
    row["identifier"] = json!("blue_bird.S02E05");
    row["title"] = json!("青鳥遠行 S02E05");
    assert_eq!(hits(&release, row.clone()), ["blue_bird.S02E05"]);
    assert!(release.accepts(&row, "blue_bird.S02E05"));
    for (name, id) in [
        ("青鸟远行", "blue_bird.S02E05"),
        ("青鸟远行 S01E05", "blue_bird.S02E05"),
        ("青鸟远行 S02E05-E06", "blue_bird.S02E05"),
        ("青鸟远行 S02E05", "blue_bird"),
        ("青鸟远行 S02E05", "blue_bird.S02E04"),
        ("青鸟远行 S02E05", "blue_bird.S01E04.S02E05"),
    ] {
        row["title"] = json!(name);
        row["identifier"] = json!(id);
        assert!(hits(&release, row.clone()).is_empty(), "{row}");
    }
}

#[tokio::test]
async fn skips_private_review_and_unsafe_or_incomplete_metadata_before_networking() {
    for (key, value) in [
        ("private", json!(true)),
        ("review", json!(true)),
        ("root", json!("/media/.private-video")),
        ("path", json!("/media/.PRIVATE-VIDEO/abc.mkv")),
        ("year", json!(0)),
        ("episode", json!(1)),
        ("season", json!(-1)),
        ("language", json!("n/a")),
        ("series", json!("")),
        ("series", json!("film.mkv")),
        ("series", json!("folder/name")),
        ("series", json!("http://example.invalid")),
        ("series", json!("title\nprivate")),
        ("kind", json!("music")),
    ] {
        let mut v = json!({"kind":"movie", "series":"Blue Bird", "year":1985, "language":"en",
            "review":false,"auto_fill":false,"root":"/media","path":"/media/something",
            "version":"v","lease":"","file_id":"","duration":120});
        v[key] = value;
        let mut row = metadata();
        row.series = v["series"].as_str().unwrap().to_owned();
        row.year = v["year"].as_i64().unwrap() as i32;
        row.season = v["season"].as_i64().unwrap_or(0) as i32;
        row.episode = v["episode"].as_i64().unwrap_or(0) as i32;
        row.kind = v["kind"].as_str().unwrap().to_owned();
        let t: Task = serde_json::from_value(v).unwrap();
        assert!(
            Search::lookup(&t, row, true).await.unwrap().is_none(),
            "{key}"
        );
    }
    let mut t = metadata();
    assert!(public(&task()));
    t.original = "my@email.invalid".into();
    assert!(!Release::new(&t).unwrap().query().as_str().contains("email"));
}

fn file(name: &str, body: &[u8]) -> Value {
    let digest = u128::from_be_bytes(Md5::digest(body).into());
    json!({"name":name,"source":"original","size":body.len().to_string(),"md5":format!("{digest:032x}")})
}

#[test]
fn uses_only_safe_labeled_original_tracks_and_validates_body_and_source() {
    let bytes = b"1\n00:00:01,000 --> 00:00:02,000\nHello\n";
    let mut files = Vec::new();
    for invalid in [
        "blue_bird.asr.srt",
        "blue_bird.srt",
        "blue_bird-zh-hans-gb.srt",
        "blue_bird.en.srt.zip",
        "different.en.srt",
        "blue_bird-../en.srt",
        "blue_bird-en?new.srt",
        "blue_bird-zh%2Fen.srt",
    ] {
        files.push(file(invalid, bytes));
    }
    for (key, value) in [
        ("source", json!("derivative")),
        ("size", json!("4194305")),
        ("md5", json!("bad")),
        ("private", json!(true)),
    ] {
        let mut row = file("blue_bird.en.srt", bytes);
        row[key] = value;
        files.push(row);
    }
    let mut data = json!({"files":files});
    assert!(tracks(&data, "blue_bird", "zh-Hant", true).is_empty());
    data["files"].as_array_mut().unwrap().extend(
        [
            "blue_bird.en.srt",
            "blue_bird-zh-hans.srt",
            "blue_bird-zh-hant.srt",
            "blue_bird-zh-hans.srt",
        ]
        .map(|name| file(name, bytes)),
    );
    let targets = tracks(&data, "blue_bird", "zh-TW", false);
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].candidate.label, "zh-Hant");
    assert!(targets[1].candidate.matched);
    let mut candidates = tracks(&data, "blue_bird", "zh-CN", true);
    assert_eq!(candidates.len(), 3);
    assert_eq!(candidates[0].candidate.label, "zh");
    let english = candidates.pop().unwrap();
    assert_eq!(
        english.url.as_str(),
        "https://archive.org/download/blue_bird/blue_bird.en.srt"
    );
    let (choice, cues) = english.parse(bytes).unwrap();
    assert!(!choice.matched);
    assert_eq!(choice.source, "https://archive.org/details/blue_bird");
    assert_eq!(cues[0].text, "Hello");
    let mut corrupted = bytes.to_vec();
    corrupted[0] = b'2';
    assert!(matches!(
        candidates.pop().unwrap().parse(&corrupted),
        Err(BAD)
    ));
    assert!(matches!(
        candidates.pop().unwrap().parse(&bytes[1..]),
        Err(BAD)
    ));
}

#[test]
fn redirects_only_to_the_same_file_on_an_archive_storage_mirror() {
    let request = url("/download/bird/bird.en.srt");
    for location in [
        "https://ia800123.us.archive.org/1/items/bird/bird.en.srt",
        "https://dn123456.ca.archive.org/31/items/bird/bird.en.srt",
    ] {
        assert!(mirror(&request, location).is_some());
    }
    for location in [
        "http://ia800123.us.archive.org/1/items/bird/bird.en.srt",
        "https://ia800123.us.archive.org.invalid/1/items/bird/bird.en.srt",
        "https://ia800123.us.archive.org:8080/1/items/bird/bird.en.srt",
        "https://user@ia800123.us.archive.org/1/items/bird/bird.en.srt",
        "https://ia800123.us.archive.org/1/items/bird/bird.en.srt?token=secret",
        "https://ia800123.us.archive.org/1/items/bird/bird.zh.srt",
        "https://ia800123.us.archive.org/1/items/other/bird.en.srt",
        "https://archive.org/1/items/bird/bird.en.srt",
        "https://127.0.0.1/1/items/bird/bird.en.srt",
    ] {
        assert!(mirror(&request, location).is_none(), "{location}");
    }
}

#[tokio::test]
#[ignore = "requires an explicit public movie title, year and isolated media root"]
async fn public_subrip_smoke() {
    let title = env::var("MYMEDIA_TEST_ARCHIVE_TITLE").unwrap();
    let year = env::var("MYMEDIA_TEST_ARCHIVE_YEAR")
        .unwrap()
        .parse()
        .unwrap();
    let directory = tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let path = root.join("placeholder.mp4");
    fs::write(&path, b"fixture").unwrap();
    let mut t = task();
    t.path = path.to_string_lossy().into_owned();
    t.root = root.to_string_lossy().into_owned();
    t.version = format!("{}:0", version(&path.metadata().unwrap()));
    let mut row = metadata();
    row.series = title;
    row.year = year;
    t.language = env::var("MYMEDIA_TEST_ARCHIVE_LANGUAGE").unwrap_or_else(|_| "zh-CN".into());
    assert!(t.valid());
    let mut lookup = Search::lookup(&t, row, false).await.unwrap().unwrap();
    let (choice, cues) = lookup.next(&t).await.unwrap().unwrap();
    assert!(choice.matched && subtitle_text::matches(&cues, &t.language, true));
    assert!(cues.len() > 6);
    assert!(t.archive_guard().is_none());
    lookup.select(&t);
    assert_eq!(t.archive_guard(), Some("verified item"));
    eprintln!("{} · {} · {} cues", choice.source, choice.label, cues.len());
}
