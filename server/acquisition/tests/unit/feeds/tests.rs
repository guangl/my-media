use super::{credentials, episode, mikan, normalize, parse, releases, sync, torrent};
use crate::{
    Acquisition, entries,
    model::{PERSONAL, feed},
    support::{reply, with_http},
};
use axum::http::Response;
use serde_json::{Value, json};
use std::fs;
use tempfile::tempdir;

#[test]
fn torrents_accept_release_ids_and_strip_untrusted_magnet_parameters() {
    let xt = format!("urn:btih:{}", "a".repeat(40));
    let hybrid = format!("{xt}&xt=urn:btmh:1220{}", "f".repeat(64));
    for input in [
        "magnet:?dn=none".to_owned(),
        "magnet:?xt=bad".to_owned(),
        format!("magnet:?xt={hybrid}&xt={xt}"),
        format!("magnet:?xt={xt}&dn={}", "x".repeat(8192)),
    ] {
        assert_eq!(torrent(&input), Err("无效磁力链接"));
    }
    assert_eq!(
        torrent("https://other.test/release/rel_a"),
        Err("无效的 AniBT 发布编号")
    );
    let expected = hybrid.clone();
    with_http(
        move |r| {
            assert_eq!(r.url().host_str(), Some("anibt.net"));
            match r.url().path() {
                "/api/magnet-to-torrent" => {
                    assert_eq!(r.method(), "POST");
                    let body: Value =
                        serde_json::from_slice(r.body().unwrap().as_bytes().unwrap()).unwrap();
                    assert_eq!(body, json!({"magnet":format!("magnet:?xt={expected}")}));
                }
                "/api/torrent/rel_a.torrent" | "/api/other-torrent/orel_b.torrent" => {}
                _ => panic!("{}", r.url()),
            }
            Ok(Response::new("de").into())
        },
        || {
            assert_eq!(
                torrent(&format!("magnet:?dn=foo&xt={hybrid}&tr=bar")).unwrap(),
                json!({"name":"magnet.torrent","content":"ZGU="})
            );
            assert_eq!(torrent("rel_a").unwrap()["name"], "rel_a.torrent");
            assert_eq!(
                torrent("https://anibt.net/other-release/orel_b").unwrap()["name"],
                "orel_b.torrent"
            );
        },
    );
    for body in ["invalid", "dnoend"] {
        with_http(
            move |_| Ok(Response::new(body).into()),
            || assert_eq!(torrent("rel_a"), Err("种子文件无效")),
        );
    }
}

#[test]
fn rss_handles_namespaces_enclosures_and_episode_sources() {
    for invalid in [b"\xff".as_slice(), b"<rss>", b"<rss/>"] {
        assert_eq!(parse(invalid), Err("需要 RSS 2.0"));
    }
    for (title, expected) in [
        ("[1080]", 0),
        ("S2E12", 12),
        ("第 3 話", 3),
        ("EP 08v2", 8),
        ("trailer", 0),
    ] {
        assert_eq!(episode(title), expected);
    }
    let rows=parse(r#"<rss xmlns:a="https://anibt.net/xmlns/rss/1.0/"><channel>
 <item>
 <title>Show - 02</title><a:releaseId>rel_X</a:releaseId><type>anime</type><bgmId>42</bgmId>
 <enclosure url="https://ignored.test" length="123"/><pubDate>Thu, 01 Jan 1970 00:00:01 +0000</pubDate>
 </item>
 <item><title>S01E03</title><type>movie</type><bgmId>2</bgmId><episode>8</episode>
 <releaseId>rel_Y</releaseId><enclosure url="enclosed" length="33"/><fileSize>55</fileSize></item>
 <item><a:releaseId>bogus</a:releaseId><link>fallback</link></item>
 <item><magnetURI>magnet</magnetURI><torrentUrl>direct</torrentUrl></item>
 </channel></rss>"#.as_bytes()).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows[0]["url"],
        "https://anibt.net/api/torrent/rel_X.torrent"
    );
    assert_eq!(rows[0]["ep"], 2);
    assert_eq!(rows[0]["published"], 1);
    assert_eq!(rows[0]["bgm"], 42);
    assert_eq!(rows[0]["size"], 123);
    assert_eq!(rows[1]["url"], "enclosed");
    assert_eq!(rows[1]["bgm"], 0);
    assert_eq!(rows[1]["ep"], 8);
    assert_eq!(rows[1]["size"], 55);
    assert_eq!(rows[2]["url"], "fallback");
    assert_eq!(rows[3]["url"], "direct");
}

#[test]
fn personal_feed_credentials_reject_unknown_or_repeated_parameters() {
    assert!(credentials("invalid").is_err());
    assert!(credentials("https://other.test/?key=secret").is_err());
    for query in [
        "",
        "key=a#fragment",
        "key=",
        "key=%20",
        "key=a&key=b",
        "key=a&token=b",
        "token=",
        "token=%20",
        "limit=2&limit=3&key=a",
        "limit=bad&key=b",
        "token=t&limit=201",
        "token=a&extra=1",
    ] {
        assert!(
            credentials(&format!("{PERSONAL}?{query}")).is_err(),
            "{query}"
        );
    }
    assert_eq!(
        credentials(&format!(" {PERSONAL}?token=a%2Bb ")).unwrap(),
        json!({"key":"a+b","limit":50})
    );
    assert_eq!(
        credentials(&format!("{PERSONAL}?key=a&limit=200")).unwrap(),
        json!({"key":"a","limit":200})
    );
}

#[test]
fn sync_rejects_damaged_credentials_and_invalid_feeds() {
    let dir = tempdir().unwrap();
    let service = Acquisition::open(dir.path().join("state.json"), "test".into(), true, false)
        .unwrap()
        .0;
    let path = service.path.with_extension("anibt");
    assert_eq!(sync(&service, &json!({})), Err("请先连接个人 RSS"));
    fs::write(&path, b"{").unwrap();
    drop(service);
    assert!(matches!(
        Acquisition::open(dir.path().join("state.json"), "test".into(), true, false),
        Err("个人 RSS 无效")
    ));
    fs::remove_file(&path).unwrap();
    let service = Acquisition::open(dir.path().join("state.json"), "test".into(), true, false)
        .unwrap()
        .0;
    with_http(
        |_| Ok(Response::new("malformed").into()),
        || {
            assert_eq!(
                sync(&service, &json!({"link":format!("{PERSONAL}?key=test")})),
                Err("个人 RSS 内容无效")
            );
        },
    );
    assert!(!path.exists());
    assert!(service.read().get("_personalFeed").is_none());
}
fn rss(items: &[(i64, &str, &str)]) -> String {
    let mut xml = "<rss><channel>".to_owned();
    for (bgm, title, url) in items {
        xml.push_str(&format!("<item><bgmId>{bgm}</bgmId><animeTitle>{title}</animeTitle><link>{url}</link><episode>13</episode></item>"));
    }
    xml.push_str("</channel></rss>");
    xml
}
#[test]
fn sync_counts_distinct_matches_and_resumes_only_previously_active_subscriptions() {
    let dir = tempdir().unwrap();
    let (service, wake) =
        Acquisition::open(dir.path().join("state.json"), "test".into(), true, false).unwrap();
    let path = service.path.with_extension("anibt");
    let mut state = service.read();
    state["anibtIgnored"] = json!([2]);
    state["shows"] = json!({"manual":{"enabled":true,"bgm":1,"feeds":[{"url":feed(1)}]},"paused":{"enabled":false,"bgm":9,"feeds":[{"url":PERSONAL}]}});
    state["anibtPaused"] = json!(["removed"]);
    service.commit(&state).unwrap();
    let disconnect = json!({"disconnect":true});
    sync(&service, &disconnect).unwrap();
    let url = "magnet:?xt=urn:btih:abc";
    let page = rss(&[
        (0, "bad id", url),
        (4, "", url),
        (5, "unsafe", "https://other.test"),
        (1, "existing", url),
        (2, "ignored", url),
        (3, "new", url),
        (3, "again", url),
        (6, ".invalid", url),
        (7, "new", url),
    ]);
    let connect = json!({"link":format!("{PERSONAL}?key=secret")});
    with_http(
        move |r| {
            assert_eq!(r.url().as_str(), format!("{PERSONAL}?key=secret&limit=50"));
            Ok(Response::new(page.clone()).into())
        },
        || {
            sync(&service, &connect).unwrap();
            wake.try_recv().unwrap();
            let key = entries(&service.read()["shows"])
                .find(|(_, v)| v["bgm"] == 3)
                .unwrap()
                .0
                .to_owned();
            let status = service.personal.lock().unwrap().clone();
            assert_eq!(status["added"], 1);
            assert_eq!(status["matched"], 5);
            assert_eq!(status["skipped"], 3);
            assert!(!service.snapshot(&json!({})).to_string().contains("secret"));
            assert_eq!(service.read()["shows"][&key]["feeds"][0]["url"], PERSONAL);
            sync(&service, &json!({})).unwrap();
            assert_eq!(service.personal.lock().unwrap()["added"], 0);
            sync(&service, &disconnect).unwrap();
            assert!(!path.exists());
            assert_eq!(service.read()["shows"][&key]["enabled"], false);
            assert_eq!(service.read()["shows"]["manual"]["enabled"], true);
            assert_eq!(service.read()["anibtPaused"], json!([key]));
            sync(&service, &connect).unwrap();
            assert_eq!(service.read()["shows"][&key]["enabled"], true);
            assert_eq!(service.read()["shows"]["paused"]["enabled"], false);
        },
    );
}

#[test]
fn mikan_verifies_subject_and_restricts_torrent_links() {
    let show = json!({"title":"测试","bgm":42});
    with_http(
        |r| match r.url().path() {
            "/Home/Search" if r.url().query() == Some("searchstr=Offline") => Err("offline"),
            "/Home/Search" => Ok(Response::new("/Home/Bangumi/1 /Home/Bangumi/2").into()),
            "/Home/Bangumi/1" => Ok(Response::new("https://bgm.tv/subject/421/").into()),
            "/Home/Bangumi/2" => Ok(Response::new("https://bgm.tv/subject/42/").into()),
            "/RSS/Bangumi" => {
                assert_eq!(r.url().query(), Some("bangumiId=2"));
                Ok(Response::new(rss(&[
                    (42, "bad", "https://other.test"),
                    (
                        42,
                        "good",
                        &format!("https://mikanani.me/Download/2/{}.torrent", "a".repeat(40)),
                    ),
                ]))
                .into())
            }
            _ => panic!("{}", r.url()),
        },
        || {
            let items = mikan(&show).unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0]["animeTitle"], "good");
            for title in ["Offline", "测试"] {
                assert_eq!(
                    mikan(&json!({"title":title,"bgm":42,"originalTitle":"Demo"})).unwrap(),
                    items
                );
            }
        },
    );
    with_http(
        |_| Ok(Response::new("empty").into()),
        || {
            assert!(mikan(&show).unwrap().is_empty());
            for name in ["测试", "Other"] {
                assert!(
                    mikan(&json!({"title":"测试","originalTitle":name}))
                        .unwrap()
                        .is_empty()
                );
            }
        },
    );
}
#[test]
fn normalize_needs_three_distinct_votes_for_one_unambiguous_offset() {
    let mut list = vec![
        json!({"published":0,"group":"high","ep":1}),
        json!({"published":1,"group":"","ep":20}),
    ];
    for n in 1..=3 {
        let day = n * 7 * 86400;
        list.push(json!({"published":day,"group":"low","ep":n}));
        list.push(json!({"published":day,"group":"high","ep":n+12}));
        list.push(json!({"published":day,"group":"highest","ep":n+24}));
    }
    list.push(json!({"published":7*86400,"group":"high","ep":26}));
    list.push(json!({"published":7*86400,"group":"single","ep":40}));
    let original = list.clone();
    normalize(&mut list);
    assert_eq!(list[0], original[0]);
    for i in [2, 5, 8] {
        assert_eq!(list[i + 1]["ep"], original[i]["ep"]);
        assert_eq!(list[i + 2]["ep"], original[i + 2]["ep"]);
    }
}

#[test]
fn releases_filter_personal_feeds_remap_episodes_and_preserve_source_indexes() {
    let dir = tempdir().unwrap();
    let service = Acquisition::open(dir.path().join("state.json"), "test".into(), true, false)
        .unwrap()
        .0;
    let mut show = json!({"automatic":true,"bgm":42,"title":"title","feeds":[{"url":feed(42)},{"url":PERSONAL},{"url":"https://other.test/"}]});
    let mut state = service.read();
    state["_personalFeed"] = json!({"key":"secret","limit":50});
    service.commit(&state).unwrap();
    with_http(
        |r| {
            match r.url().path(){
 "/Home/Search"=>Ok(Response::new("no match").into()),
 "/rss/anime.xml"|"/"=>Ok(Response::new("<rss><channel><item><episode>13</episode></item><item><episode>25</episode></item></channel></rss>").into()),
 "/rss/subscriptions.xml"=>Ok(Response::new(rss(&[(42,"mine","link"),(43,"other","link")])).into()),
 "/api/anime/groups"=>reply(json!({"data":{"seriesNumberMap":[{"seriesFrom":13,"seriesTo":24,"episodeFrom":1}]}})),
 _=>panic!("{}",r.url())
 }
        },
        || {
            let (items, errors) = releases(&service, &show);
            assert!(errors.is_empty());
            assert_eq!(items.len(), 5);
            assert_eq!(items[0]["ep"], 1);
            assert_eq!(items[1]["ep"], 25);
            assert_eq!(items[2]["ep"], 1);
            assert_eq!(items[2]["index"], 1);
            assert_eq!(items[2]["aniBT"], true);
            assert!(items[2].get("bgm").is_none());
            assert!(items[2].get("animeTitle").is_none());
            assert_eq!(items[3]["ep"], 13);
            assert!(items[3].get("aniBT").is_none());
            show["feeds"][0]["offset"] = json!(1);
            assert_eq!(releases(&service, &show).0[0]["ep"], 13);
            show["automatic"] = json!(false);
            assert_eq!(releases(&service, &show).0[2]["ep"], 13);
        },
    );
    state.as_object_mut().unwrap().remove("_personalFeed");
    service.commit(&state).unwrap();
    show["automatic"] = json!(true);
    show["feeds"][0]["offset"] = json!(0);
    with_http(
        |r| {
            if r.url().path() == "/rss/anime.xml" {
                Ok(Response::new(rss(&[(42, "mine", "link")])).into())
            } else {
                Err("offline")
            }
        },
        || {
            let (items, errors) = releases(&service, &show);
            assert_eq!(items[0]["ep"], 13);
            assert_eq!(
                errors,
                [
                    "蜜柑 · offline",
                    "来源 2 · 请先连接个人 RSS",
                    "来源 3 · offline"
                ]
            );
            show["bgm"] = json!(0);
            assert_eq!(releases(&service, &show).0[0]["ep"], 13);
        },
    );
}
