use super::{
    API, BAD, BLOCK, MAX_REPLY, Search, decode, fingerprint, languages, lookup, parse, reply,
    ticket_url, tickets,
};
use crate::{
    media::version,
    subtitles::{
        Task,
        providers::{self, UNAVAILABLE},
    },
};
use axum::{Router, body::Body, http::Response, response::Redirect, routing::get};
use encoding_rs::GB18030;
use serde_json::json;
use std::{convert::Infallible, env, fs, os::unix::fs::symlink, process::Command, thread};
use tempfile::tempdir;
use tokio::net::TcpListener;

#[tokio::test]
async fn hashes_splayer_blocks_in_order_and_never_sends_a_path() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("Private name.mp4");
    let bytes: Vec<_> = (0..65_537).map(|n| (n % 251) as u8).collect();
    fs::write(&path, &bytes).unwrap();
    let expected = version(&path.metadata().unwrap());
    let hash = fingerprint(&path, &expected).await.unwrap().unwrap();
    // Size % 3 == 2. Dividing after doubling would shift block two by one byte.
    assert_eq!(
        hash,
        concat!(
            "c67faf40372a3d42b00e265e0f6b36a9;41d7a0fdf11e081cbc580df3730783d8;",
            "e1a844c3df5202aa4433a5e43a74277e;71ce430cdf6c1866c4c6d41d20c0268d"
        )
    );
    for (language, code) in [("zh", "chn"), ("en", "eng")] {
        let req = lookup(&providers::client().unwrap(), &hash, language)
            .build()
            .unwrap();
        assert_eq!(req.url().as_str(), API);
        assert_eq!(req.method(), "POST");
        assert_eq!(
            req.body().unwrap().as_bytes().unwrap(),
            format!(
                "filehash={}&pathinfo=video.mkv&format=json&lang={code}",
                hash.replace(';', "%3B")
            )
            .as_bytes()
        );
    }
    let link = directory.path().join("link.mp4");
    symlink(&path, &link).unwrap();
    assert!(fingerprint(&link, &expected).await.is_err());
    fs::write(&path, vec![0; (BLOCK * 3) as usize]).unwrap();
    assert!(fingerprint(&path, &expected).await.unwrap().is_none());
    fs::write(&path, &bytes[..8192]).unwrap();
    let short = version(&path.metadata().unwrap());
    assert_eq!(
        fingerprint(&path, &short).await.unwrap().unwrap(),
        concat!(
            "c67faf40372a3d42b00e265e0f6b36a9;b389aaf0baa4448238218594f22cbed1;",
            "75b45dcc8f1774f28a7919b89c653ff6;a0c16616c91907bd14e999986cf822d5"
        )
    );
    fs::write(&path, vec![0; (BLOCK * 2 - 1) as usize]).unwrap();
    assert!(
        fingerprint(&path, &version(&path.metadata().unwrap()))
            .await
            .unwrap()
            .is_none()
    );
}

#[test]
fn only_queries_foreign_languages_when_translation_is_available() {
    assert_eq!(languages("zh-TW", true), ["zh", "en"]);
    assert_eq!(languages("zh-CN", false), ["zh"]);
    assert_eq!(languages("en-GB", true), ["en", "zh"]);
    assert_eq!(languages("ja", true), ["en", "zh"]);
    assert!(languages("ja", false).is_empty());
    assert!(languages("und", true).is_empty());
}

fn ticket(id: u8) -> String {
    format!("{API}?fetch={id:040}%3D%3D&nonce=%00%FF0123456789abcd")
}

#[test]
fn keeps_binary_nonce_intact_and_accepts_only_exact_download_tickets() {
    let valid = ticket(1);
    assert_eq!(ticket_url(&valid).unwrap().as_str(), valid);
    for bad in [
        valid.replace("https:", "http:"),
        valid.replace("www.", "user@www."),
        valid.replace("cn/", "cn.external.test/"),
        valid.replace("cn/", "cn:443/"),
        valid.replace("/api/", "/other/../api/"),
        valid.replace("subapi.php", "auth"),
        valid.replace("fetch=", "file="),
        valid.replace("&nonce=", "&extra=a&nonce="),
        valid.replace("&nonce=", "&nonce=x&nonce="),
        valid.replace("%FF", "%GG"),
        valid.replace("%FF", ""),
        valid.replace("%FF", "xy"),
        format!("{valid}#fragment"),
        format!("{valid}\n"),
    ] {
        assert!(ticket_url(&bad).is_none());
    }
}

#[test]
fn skips_unsafe_and_multi_file_rows_and_prefers_distinct_plain_subtitles() {
    let file = |id, ext| json!({"Link":ticket(id),"Ext":ext});
    let body = json!([
        {"Files":[file(1, "ass")],"Delay":-1500},
        {"Files":[file(2, "idx"),file(3, "srt")],"Delay":0},
        {"Files":[file(4, "srt")]},
        {"Files":[file(5, "srt")],"Delay":9_000_000_000i64},
        {"Files":[file(6, "zip")],"Delay":0},
        {"Files":[{"Link":"https://invalid.example/x","Ext":"srt"}],"Delay":0},
        {"Files":[file(7, "SRT")],"Delay":50},
        {"Files":[file(7, "srt")],"Delay":0},
        {"Files":[file(8, "SSA")],"Delay":0},
        {"Files":[file(9, "srt")],"Delay":0},
    ]);
    let choices = tickets(&serde_json::to_vec(&body).unwrap()).unwrap();
    assert_eq!(choices.len(), 3);
    assert_eq!(choices[0].url.as_str(), ticket(7));
    assert!(!choices[0].styled);
    assert_eq!(choices[0].delay, 50);
    assert_eq!(choices[1].url.as_str(), ticket(9));
    assert_eq!(choices[2].url.as_str(), ticket(1));
    assert!(choices[2].styled);
    assert_eq!(choices[2].delay, -1500);
}

#[tokio::test]
async fn distinguishes_no_match_from_unavailable_redirected_and_oversized_replies() {
    let response = |status, body: Vec<u8>| {
        Response::builder()
            .status(status)
            .body(body)
            .unwrap()
            .into()
    };
    for marker in [vec![0xff], b"[]".to_vec()] {
        assert!(reply(response(200, marker)).await.unwrap().is_empty());
    }
    // The shared limiter tests exercise refusal codes on isolated instances.
    for status in [408, 500, 502] {
        assert_eq!(
            reply(response(status, vec![])).await.err(),
            Some(UNAVAILABLE)
        );
    }
    for (status, body) in [
        (302, vec![0xff]),
        (200, b"{}".to_vec()),
        (200, b"not json".to_vec()),
        (200, [b"[]".to_vec(), vec![b' '; MAX_REPLY]].concat()),
    ] {
        assert_eq!(reply(response(status, body)).await.err(), Some(BAD));
    }
}

#[tokio::test]
async fn refuses_redirects_and_enforces_reply_limit_even_on_chunked_responses() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let fixture = Router::new()
        .route(
            "/redirect",
            get(|| async { Redirect::temporary("/chunks") }),
        )
        .route(
            "/chunks",
            get(|| async {
                Body::from_stream(tokio_stream::iter([
                    Ok::<_, Infallible>(b"[]".to_vec()),
                    Ok(vec![b' '; MAX_REPLY]),
                ]))
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, fixture).await.unwrap() });
    let client = providers::client().unwrap();
    let redirect = client.get(format!("{base}/redirect")).send().await.unwrap();
    assert!(redirect.status().is_redirection());
    assert_eq!(reply(redirect).await.err(), Some(BAD));
    let chunks = client.get(format!("{base}/chunks")).send().await.unwrap();
    assert!(chunks.content_length().is_none());
    assert_eq!(reply(chunks).await.err(), Some(BAD));
    server.abort();
}

#[tokio::test]
async fn accepts_legacy_chinese_encodings_and_applies_only_valid_signed_delays() {
    let text = "1\r\n00:00:01,000 --> 00:00:03,000\r\n今天是晴天。\r\n";
    let utf16: Vec<_> = [0xff, 0xfe]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let (gb, _, _) = GB18030.encode(text);
    for data in [utf16.as_slice(), gb.as_ref(), text.as_bytes()] {
        let cues = parse(data, false, 500, 4., "zh").await.unwrap();
        assert_eq!((cues[0].start, cues[0].end), (1500, 3500));
        assert_eq!(cues[0].text, "今天是晴天。");
    }
    let bytes = text.as_bytes();
    let cues = parse(bytes, false, -1000, 4., "zh").await.unwrap();
    assert_eq!((cues[0].start, cues[0].end), (0, 2000));
    for delay in [-1001, 1251, i32::MAX] {
        assert!(parse(bytes, false, delay, 4., "zh").await.is_err());
    }
    assert!(parse(bytes, false, 0, 4., "en").await.is_err());
    assert!(decode(&[0xff, 0xfe, 1]).is_err());
    assert!(decode(b"binary\0payload").is_err());
}

#[tokio::test]
async fn normalizes_bilingual_breaks_without_discarding_malformed_times_or_missing_dialogue() {
    let text = concat!(
        "1\r00:00:01,000 --> 00:00:02,000\r今天是晴天。\r\rSunny today.\r\r",
        "2\r00:00:03,000 --> 00:00:04,000\r \r明天见。\rSee you tomorrow.\r"
    );
    let cues = parse(text.as_bytes(), false, 0, 4., "zh").await.unwrap();
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].text, "今天是晴天。 Sunny today.");
    assert_eq!(cues[1].text, "明天见。 See you tomorrow.");
    for invalid in [
        text.replace("00:00:03,000", "00:00:00,900"),
        text.replace("00:00:04,000", "00:00:03,000"),
        text.replace("今天是晴天。\r\rSunny today.", ""),
        text.replace("明天见。", ""),
    ] {
        assert!(parse(invalid.as_bytes(), false, 0, 4., "zh").await.is_err());
    }
}

#[tokio::test]
async fn isolates_private_and_stale_files_and_cleans_local_ass_on_exit() {
    const CHILD: &str = "MYMEDIA_TEST_SHOOTER_CHILD";
    let Some(parent) = env::var_os(CHILD) else {
        let temp = tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let media = parent.join("media");
        let data = parent.join("data");
        fs::create_dir(&media).unwrap();
        fs::create_dir(&data).unwrap();
        let result = Command::new(env::current_exe().unwrap())
            .args(["--exact", thread::current().name().unwrap()])
            .env(CHILD, &media)
            .env("MYMEDIA_MEDIA_ROOT", &media)
            .env("MYMEDIA_DATA_DIR", &data)
            .env("MYMEDIA_AUTO_CAPTION_REVIEW", "1")
            .env("MYMEDIA_AUTO_IMPORT", "0")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&result.stdout);
        assert!(result.status.success() && log.contains("1 passed"), "{log}");
        assert_eq!(fs::read_dir(data).unwrap().count(), 0);
        return;
    };
    let isolated = tempfile::tempdir_in(parent).unwrap();
    for (directory, private) in [
        (".PrIvAtE-video", false),
        ("movies", true),
        ("ordinary", false),
    ] {
        let root = isolated.path().join(directory);
        fs::create_dir(&root).unwrap();
        let marker = root.join(".media-subscriptions-root");
        fs::write(&marker, b"").unwrap();
        let path = root.join("fixture.mp4");
        fs::write(&path, vec![0; 65_537]).unwrap();
        let mut task: Task = serde_json::from_value(json!({
            "file_id":"fixture", "private":private, "auto_fill":true, "review":false,
            "language":"zh-TW","root":root,"path":path,"duration":60.0,"lease":"",
            "version":format!("{}:0",version(&path.metadata().unwrap())),
        }))
        .unwrap();
        assert!(task.valid());
        let search = Search::new(&task, true).await.unwrap();
        if directory != "ordinary" {
            assert!(search.is_none());
            continue;
        }
        let mut search = search.unwrap();
        assert!(search.current(&task));
        fs::remove_file(&marker).unwrap();
        assert!(!search.current(&task));
        fs::write(&marker, b"").unwrap();
        task.review = true;
        assert!(!search.current(&task));
        task.review = false;
        task.language = "en".into();
        assert!(!search.current(&task));
        task.language = "zh-TW".into();
        task.private = true;
        assert!(search.next(&task).await.is_none());
        assert!(search.remaining.is_zero());
        task.private = false;
        fs::write(&path, b"changed").unwrap();
        assert!(!search.current(&task));
        assert!(Search::new(&task, true).await.unwrap().is_none());
    }
    let ass = concat!(
        "[Script Info]\nScriptType: v4.00+\n[Events]\n",
        "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        "Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,今天天气真好。\n"
    );
    let cues = parse(ass.as_bytes(), true, 250, 4., "zh").await.unwrap();
    assert_eq!(cues.len(), 1);
    assert_eq!((cues[0].start, cues[0].end), (1250, 3250));
    assert!(cues[0].text.contains("今天天气真好"));
    assert!(parse(b"not an ASS file", true, 0, 4., "zh").await.is_err());
}
