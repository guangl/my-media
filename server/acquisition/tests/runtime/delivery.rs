//! Restart with persisted jobs to verify deliveries that do not need an index.
use super::{CAPTION, Environment, load, now, save, site::Site, support::Service, until};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{fs, path::Path};

fn complete(site: &Site, tag: &str, hash: &str) {
    let task = json!({"tags":tag,"hash":hash,"save_path":format!("/stage/{tag}"),"state":"stalledUP","progress":1});
    assert!(site.index().tasks.insert(tag.to_owned(), task).is_none());
}

fn verify(config: &Environment, count: usize) -> Value {
    let app = Service::start(config);
    let view = until(&app, |st| {
        st["_deliveries"]
            .as_object()
            .is_some_and(|deliveries| deliveries.len() == count)
    });
    app.post("pause", json!({}));
    view
}

pub fn season_pack(config: &Environment, sample: &Path, site: &Site) {
    let tag = "af-season";
    let season = json!({
        "kind":"series","ref":"tvmaze:123","title":"12.3","originalTitle":"12.3",
        "year":2018,"season":2,"total":2,"enabled":true,"skip":[]
    });
    let folder = Path::new(&config["STAGE"]).join(tag).join("Season");
    fs::create_dir_all(&folder).unwrap();
    for n in [1, 2] {
        let stem = format!("12.3.Some.Name.S02EP{n:02}");
        fs::copy(sample, folder.join(format!("{stem}.mkv"))).unwrap();
        fs::write(
            folder.join(format!("{stem}.cht.srt")),
            format!("{CAPTION}{n}"),
        )
        .unwrap();
    }
    let mut sizes = json!({});
    for entry in folder.read_dir().unwrap() {
        let file = entry.unwrap();
        sizes[file.file_name().to_str().unwrap()] = json!(file.metadata().unwrap().len());
    }
    let digest = "e".repeat(40);
    let pack = json!({"alias":"12.3: Some Name","root":"Season","digest":digest,"ref":season["ref"],"season":2,"sizes":sizes});
    let job = json!({
        "tag":tag,"key":"show","kind":"series","n":1,"state":"downloading","url":"https://example.org/season.torrent",
        "at":now(),"score":1,"_episodes":[1,2],"_pack":pack,"_expected":digest
    });
    save(
        config,
        &json!({
            "live":true,"shows":{"show":season},"jobs":{(tag):job},
            "status":{"show":{"at":now(),"aired":[1,2],"gaps":[1,2]}}
        }),
    );
    complete(site, tag, &digest);
    let view = verify(config, 2);
    assert_eq!(view["status"]["show"]["finished"], true);
    assert_eq!(view["jobs"].as_object().unwrap().len(), 2);
    assert!(!view.to_string().contains(&digest));
    let state = load(config);
    let expected = fs::read(sample).unwrap();
    for n in [1, 2] {
        let dest = Path::new(
            state["history"]["show"][n.to_string()]["path"]
                .as_str()
                .unwrap(),
        );
        assert!(dest.ends_with(format!("12.3/Season 02/12.3 S02E{n:02}.mkv")));
        assert_eq!(fs::read(dest).unwrap(), expected);
        let stem = dest.file_stem().unwrap().to_str().unwrap();
        let subtitle = dest
            .parent()
            .unwrap()
            .join("Subs")
            .join(format!("{stem}.cht.srt"));
        assert_eq!(
            fs::read_to_string(subtitle).unwrap(),
            format!("{CAPTION}{n}")
        );
    }
}

pub fn paused_inventory(config: &Environment, sample: &Path) {
    let root = Path::new(&config["LIBRARY"]);
    let show = json!({
        "kind":"anime","title":"季风 (2021) [tmdbid=22]","season":1,"bgm":121,
        "include":[],"exclude":[],"prefer":[],"enabled":false,"start":1,"total":3,"skip":[],
        "feeds":[{"url":"https://example.org/rss"}]
    });
    save(config, &json!({"live":true,"shows":{"series":show}}));
    for (folder, title) in [
        ("季风/Season 01", "季风 S01E01 [bangumiid=121]"),
        ("季风 (2021) [tmdbid=22]/Season 1", "Archive S01E02"),
        ("季风/Season 1", "季风 S01E03 [bangumiid=122]"),
    ] {
        let dest = root.join(folder);
        fs::create_dir_all(&dest).unwrap();
        fs::copy(sample, dest.join(format!("{title}.mkv"))).unwrap();
    }
    let app = Service::start(config);
    let view = until(&app, |st| st["status"].get("series").is_some());
    assert_eq!(view["status"]["series"]["have"], json!([1, 2]));
    assert_eq!(view["status"]["series"]["gaps"], json!([3]));
    assert_eq!(view["jobs"], json!({}));
    app.expect("backfill", json!({"all":true}), 400);
}

pub fn archive(config: &Environment, sample: &Path, site: &Site) {
    let tag = "af-archive";
    let show = json!({"kind":"movie","title":"Archive Film","ref":"tmdb:88","season":1,"year":2025,"enabled":true,"total":1,"skip":[]});
    let digest = "f".repeat(40);
    let relative = "verified/Archive Film.mkv";
    let source = Path::new(&config["STAGE"]).join(tag).join(relative);
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::copy(sample, &source).unwrap();
    let bytes = fs::read(sample).unwrap();
    let sha1 = Sha1::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let job = json!({
        "tag":tag,"key":"show","kind":"movie","n":1,"at":now(),"state":"downloading","score":1,
        "url":"https://archive.org/download/verified/verified_archive.torrent",
        "_file":{"path":relative,"size":bytes.len(),"sha1":sha1},"_expected":digest
    });
    complete(site, tag, &digest);
    save(
        config,
        &json!({"live":true,"shows":{"show":show},"jobs":{(tag):job},"status":{"show":{"at":now()}}}),
    );
    let view = verify(config, 1);
    assert_eq!(view["jobs"][tag]["state"], "完成");
    assert!(!view.to_string().contains(&sha1));
    assert_eq!(fs::read(source).unwrap(), bytes);
    let state = load(config);
    let dest = state["history"]["show"]["1"]["path"].as_str().unwrap();
    assert_eq!(fs::read(dest).unwrap(), bytes);
}
