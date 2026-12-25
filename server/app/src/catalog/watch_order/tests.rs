use super::ordering::annotate;
use super::valid_page;
use serde_json::json;

#[test]
fn accepts_one_distinct_page() {
    let lib = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let ids: Vec<_> = (0..51)
        .map(|index| format!("aaaaaaaa-aaaa-aaaa-aaaa-{index:012}"))
        .collect();
    assert!(valid_page(lib, &ids[..50]));
    assert!(!valid_page(lib, &ids));
    assert!(!valid_page(lib, &[]));
    assert!(!valid_page(lib, &[lib.into(), lib.into()]));
    assert!(!valid_page("", &ids[..1]));
}

#[test]
fn ranks_story_and_air_dates_independently() {
    let mut rows = [
        json!({"id":"a","primary_work":true,"season":"1","air":"2023"}),
        json!({"id":"b","title":"前傳","air":"2024"}),
        json!({"id":"c","filename":"film.ova.mp4","season":"0"}),
        json!({"id":"d","label":"總集篇","linked_relation":"续作","air":"2022"}),
        json!({"id":"e","title":"外传","linked_relation":"续作","air":"2026"}),
    ];
    annotate(&mut rows);
    assert_eq!(
        rows.each_ref()
            .map(|r| r["plan"]["air_rank"].as_u64().unwrap()),
        [1, 2, 4, 0, 3]
    );
    assert_eq!(
        rows.each_ref()
            .map(|r| r["plan"]["story_rank"].as_u64().unwrap()),
        [1, 0, 3, 2, 4]
    );
    assert_eq!(
        rows.each_ref()
            .map(|r| r["plan"]["relation"].as_str().unwrap()),
        ["main", "prequel", "ova", "recap", "sequel"]
    );
}

#[test]
fn identifies_extras_and_breaks_air_ties_numerically() {
    let mut rows = ["OAD", "劇場版", "外傳", "特别篇", "星空"]
        .map(|title| json!({"title":title,"season":"1"}));
    annotate(&mut rows);
    assert_eq!(
        rows.each_ref()
            .map(|r| r["plan"]["relation"].as_str().unwrap()),
        ["oad", "movie", "side_story", "special", "related"]
    );
    assert_eq!(
        rows.each_ref().map(|r| r["plan"]["special"] == true),
        [true, false, false, true, false]
    );
    let mut tied = [("a", "10"), ("c", "2"), ("b", "2")]
        .map(|(id, episode)| json!({"id":id,"episode":episode}));
    annotate(&mut tied);
    assert_eq!(
        tied.each_ref()
            .map(|r| r["plan"]["air_rank"].as_u64().unwrap()),
        [2, 1, 0]
    );
}

#[test]
fn linked_relations_override_filename_and_preserve_season_zero_filter() {
    for (link, code, special) in [
        ("前传", "prequel", false),
        ("外传", "side_story", false),
        ("剧场版", "movie", false),
        ("OVA", "ova", true),
        ("OAD", "oad", true),
        ("特別篇", "special", true),
        ("关联作品", "sequel", false),
    ] {
        let mut rows = ["1", "0"]
            .map(|season| json!({"season":season,"filename":"续作.mp4","linked_relation":link}));
        annotate(&mut rows);
        assert!(rows.iter().all(|row| row["plan"]["relation"] == code));
        assert_eq!(rows[0]["plan"]["special"], special);
        assert_eq!(rows[1]["plan"]["special"], true);
    }
}
