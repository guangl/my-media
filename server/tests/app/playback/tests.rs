use super::apple::{Assets, Audio, download_audio};
use super::downloads::Turn;
use super::live::{Health, Reading, Transfer};
use super::matroska::packet_end;
use super::recent::{RECENT, Recent};
use super::subtitles::{automatic, font_indices, preferences, text_window, timed};
use super::{
    Entry, SESSIONS, Session, close, deliver,
    delivery::{PREVIEWS, preview},
    hls::{ENCODERS, read_init, segment},
    inspection::{ProbeCache, acquire_probe, boundaries, inspect, probe_bytes},
    plan::{self, primary_audio},
};
use crate::infrastructure::resources::{self, INTERACTIVE_WINDOW};
use crate::media::bandwidth::{Input, Source};
use crate::media::discs::{Extent, Layout};
use crate::media::version;
use crate::media::{
    captions::sidecar_key,
    probe::{self, probe_file, usable_probe},
    range::{READ_BLOCK, original, range},
};
use crate::mymedia::v1::PlaybackRequest;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::Path;
use axum::http::{HeaderMap, Request, StatusCode, header};
use flate2::read::GzDecoder;
use media_format_core::Container;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::os::unix::fs::symlink;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::{NamedTempFile, tempdir};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::{Mutex, Semaphore};

// Registering a new session also prunes expired tokens from the shared store.
static SESSION_TEST: Mutex<()> = Mutex::const_new(());

#[tokio::test]
async fn probe_queue_bounds_waiters_and_releases_slots() {
    let probes = Semaphore::new(1);
    let waiting = Semaphore::new(1);
    let hold = probes.acquire().await.unwrap();
    let limit = Duration::from_secs(2);
    {
        let queued = acquire_probe(&probes, &waiting, limit);
        tokio::pin!(queued);
        tokio::select! {
            biased;
            _ = &mut queued => panic!("a busy probe should queue"),
            _ = std::future::ready(()) => {}
        }
        assert_eq!(waiting.available_permits(), 0);
        let busy = acquire_probe(&probes, &waiting, limit).await.unwrap_err();
        assert_eq!(busy.code, connectrpc::ErrorCode::Unavailable);
    }
    assert_eq!(waiting.available_permits(), 1);
    assert!(
        acquire_probe(&probes, &waiting, Duration::ZERO)
            .await
            .is_err()
    );
    assert_eq!(waiting.available_permits(), 1);
    let (result, ()) =
        tokio::join!(biased; acquire_probe(&probes, &waiting, limit), async {drop(hold)});
    let permit = result.unwrap();
    assert_eq!(waiting.available_permits(), 1);
    assert_eq!(probes.available_permits(), 0);
    drop(permit);
    assert_eq!(probes.available_permits(), 1);
}

#[tokio::test]
async fn missing_video_cannot_produce_a_keyframe_index() {
    let path = "/dev/null/missing.mp4";
    assert!(inspect(path).await.is_err());
    assert!(boundaries("", Source::File(path), 12., 0.).await.is_err());
}

#[test]
fn handles_single_media_ranges() {
    for (input, expected) in [
        ("bytes=0-0", Some((0, 0))),
        ("bytes=3-99", Some((3, 7))),
        ("bytes=-2", Some((6, 7))),
        ("bytes=7-", Some((7, 7))),
        ("bytes=8-", None),
        ("bytes=1-0", None),
        ("bytes=-0", None),
        ("bytes=0-2,5-7", None),
    ] {
        assert_eq!(range(input, 8), expected);
    }
}

#[tokio::test]
async fn rejects_invalid_and_truncated_mp4_initialization_boxes() {
    for bytes in [
        &b"\0\0\0\x08moov"[..],
        b"\0\0\0\x07ftyp",
        b"\0\x10\0\x01ftyp",
        b"\0\0\0\x08ftyp\0\0\0\x09moov",
        b"\0\0\0\x08ftyp\0\0\0\x08moof",
    ] {
        assert!(read_init(&mut &bytes[..]).await.is_err());
    }
}

fn sample_session() -> Session {
    Session {
        container: Container::Mp4,
        playlist: None,
        assets: Default::default(),
        download: false,
        menu: Default::default(),
        disc: None,
        reader: None,
        sidecars: Vec::new(),
        id: String::new(),
        path: String::new(),
        fp: String::new(),
        mode: "direct".into(),
        audio: 0,
        companions: Vec::new(),
        companion: None,
        fonts: Vec::new(),
        subtitles: [
            "hdmv_pgs_subtitle",
            "dvd_subtitle",
            "ssa",
            "subrip",
            "unknown",
        ]
        .map(String::from)
        .into(),
        duration: 16.,
        vision: None,
        fmp4: false,
        av1: false,
        delay_moov: false,
        points: vec![],
        clusters: None,
        canvas: (1920, 1080),
        preview: 0.into(),
    }
}

#[tokio::test]
async fn subtitle_headers_distinguish_bitmap_styled_text_and_unavailable_tracks() {
    let session = sample_session();
    for (resource, expected) in [
        ("0-0", "application/octet-stream"),
        ("1-0", "application/octet-stream"),
        ("2-0", "application/x-mymedia-ass-png"),
        ("3-15", "text/vtt; charset=utf-8"),
    ] {
        let response = super::subtitles::deliver(&session, resource, true, &HeaderMap::new())
            .await
            .unwrap();
        assert_eq!(response.headers()[header::CONTENT_TYPE], expected);
    }
    for (resource, status) in [
        ("4-0", StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ("3-16", StatusCode::NOT_FOUND),
        ("0", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            super::subtitles::deliver(&session, resource, true, &HeaderMap::new())
                .await
                .unwrap_err(),
            status
        );
    }
}

#[tokio::test]
async fn resumes_only_when_if_range_matches_the_strong_media_tag() {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(b"abcdefgh").unwrap();
    let path = file.path().to_str().unwrap();
    let fp = format!("{}:0", version(&file.as_file().metadata().unwrap()));
    let head = Request::head("/").body(Body::empty()).unwrap();
    let response = original(path, &fp, None, head).await.unwrap();
    let tag = response.headers()[header::ETAG].to_str().unwrap();
    let weak = format!("W/{tag}");
    for (validator, range, status, expected) in [
        (tag, "bytes=4-", StatusCode::PARTIAL_CONTENT, "efgh"),
        (&weak, "bytes=4-", StatusCode::OK, "abcdefgh"),
        (r#""old""#, "bytes=4-", StatusCode::OK, "abcdefgh"),
        (r#""old""#, "bytes=20-", StatusCode::OK, "abcdefgh"),
    ] {
        let req = Request::get("/")
            .header(header::IF_RANGE, validator)
            .header(header::RANGE, range)
            .body(Body::empty())
            .unwrap();
        let reply = original(path, &fp, None, req).await.unwrap();
        assert_eq!(reply.status(), status);
        assert_eq!(reply.headers()[header::ETAG], tag);
        assert_eq!(
            reply.headers().contains_key(header::CONTENT_RANGE),
            status == StatusCode::PARTIAL_CONTENT
        );
        assert_eq!(to_bytes(reply.into_body(), 8).await.unwrap(), expected);
    }
}

#[tokio::test]
async fn sustained_download_keeps_source_active_without_progress_reports() {
    let transfer = Arc::<Transfer>::default();
    let previous = Instant::now() - Duration::from_secs(60);
    assert_eq!(transfer.latest(previous), previous);
    let before = Instant::now();
    let body = transfer.clone().track(Body::from("download"));
    assert_eq!(to_bytes(body, 8).await.unwrap(), "download");
    assert!(transfer.latest(previous) >= before);
    let heartbeat = Instant::now();
    assert_eq!(transfer.latest(heartbeat), heartbeat);
}

#[tokio::test]
async fn rejects_expired_playback_tokens_without_reviving_them() {
    let _guard = SESSION_TEST.lock().await;
    let token = "expired-playback-test";
    let session = Session {
        id: token.into(),
        ..sample_session()
    };
    let last = Instant::now() - Duration::from_secs(14_401);
    SESSIONS.lock().unwrap().insert(
        token.into(),
        Entry {
            session: Arc::new(session),
            transfer: Arc::default(),
            client: "test".into(),
            buffer: None,
            source_bitrate: 0.,
            media_bitrate: None,
            health: Default::default(),
            last,
        },
    );
    let resource = || Path((token.to_owned(), "original".to_owned()));
    let request = || Request::get("/").body(Body::empty()).unwrap();
    let result = deliver(resource(), request()).await;
    let activity = SESSIONS.lock().unwrap()[token].activity();
    close(token);
    assert_eq!(result.unwrap_err(), StatusCode::GONE);
    assert_eq!(activity, last);
    assert_eq!(
        deliver(resource(), request()).await.unwrap_err(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn original_rejects_replaced_removed_and_truncated_disc_sources() {
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(b"abcdefgh").unwrap();
    let path = file.path().to_str().unwrap().to_owned();
    let fp = format!("{}:0", version(&file.as_file().metadata().unwrap()));
    let request = || Request::get("/").body(Body::empty()).unwrap();
    let outside = Layout::from(Extent {
        start: 4,
        length: 5,
    });
    assert_eq!(
        original(&path, &fp, Some(&outside), request())
            .await
            .unwrap_err(),
        StatusCode::GONE
    );
    file.as_file().set_len(4).unwrap();
    assert_eq!(
        original(&path, &fp, None, request()).await.unwrap_err(),
        StatusCode::GONE
    );
    file.close().unwrap();
    assert_eq!(
        original(&path, &fp, None, request()).await.unwrap_err(),
        StatusCode::GONE
    );
}

#[tokio::test]
async fn original_recognizes_container_extensions_case_insensitively() {
    for (suffix, mime) in [(".MoV", "video/quicktime"), (".WEBM", "video/webm")] {
        let file = tempfile::Builder::new().suffix(suffix).tempfile().unwrap();
        let fp = format!("{}:0", version(&file.as_file().metadata().unwrap()));
        let req = Request::head("/").body(Body::empty()).unwrap();
        let response = original(file.path().to_str().unwrap(), &fp, None, req)
            .await
            .unwrap();
        assert_eq!(response.headers()[header::CONTENT_TYPE], mime);
    }
}

#[tokio::test]
async fn encoder_saturation_preserves_head_and_failed_initialization_releases_capacity() {
    let file = NamedTempFile::new().unwrap();
    let session = Arc::new(Session {
        path: file.path().to_str().unwrap().to_owned(),
        points: vec![0., 4.],
        fmp4: true,
        delay_moov: false,
        mode: "remux".into(),
        ..sample_session()
    });
    let slots = ENCODERS.available_permits();
    let permits = ENCODERS.acquire_many(slots as u32).await.unwrap();
    let head = segment(session.clone(), 0, true, true).await.unwrap();
    assert_eq!(head.headers()[header::CONTENT_TYPE], "video/mp4");
    assert_eq!(
        segment(session.clone(), 0, false, false).await.unwrap_err(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    RECENT
        .lock()
        .unwrap()
        .insert(&session, 0, Bytes::from_static(b"cached"));
    let replay = segment(session.clone(), 0, false, false).await.unwrap();
    assert_eq!(to_bytes(replay.into_body(), 16).await.unwrap(), "cached");
    assert_eq!(
        segment(session.clone(), 0, false, true).await.unwrap_err(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    drop(permits);
    assert_eq!(
        segment(session, 0, false, true).await.unwrap_err(),
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(ENCODERS.available_permits(), slots);
}

#[tokio::test]
async fn newer_preview_supersedes_queued_request_and_missing_frame_is_not_returned() {
    let file = NamedTempFile::new().unwrap();
    let session = Arc::new(Session {
        path: file.path().to_str().unwrap().to_owned(),
        ..sample_session()
    });
    let hold = PREVIEWS.acquire_many(2).await.unwrap();
    let older = preview(session.clone(), 2);
    let newer = preview(session, 3);
    let (first, second, ()) = tokio::join!(biased; older, newer, async { drop(hold) });
    assert_eq!(first.unwrap_err(), StatusCode::CONFLICT);
    assert_eq!(second.unwrap_err(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn range_crosses_first_block_without_losing_or_replaying_bytes() {
    let mut file = NamedTempFile::new().unwrap();
    let data: Vec<u8> = (0..READ_BLOCK * 3 + 17).map(|i| (i % 251) as u8).collect();
    file.write_all(&data).unwrap();
    let path = file.path().to_str().unwrap();
    let fp = format!("{}:0", version(&file.as_file().metadata().unwrap()));
    for length in [
        READ_BLOCK - 1,
        READ_BLOCK,
        READ_BLOCK + 1,
        READ_BLOCK * 2 + 19,
    ] {
        let req = Request::get("/")
            .header(header::RANGE, format!("bytes=37-{}", 36 + length))
            .body(Body::empty())
            .unwrap();
        let response = original(path, &fp, None, req).await.unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            response.headers()[header::CONTENT_LENGTH],
            length.to_string()
        );
        assert_eq!(
            to_bytes(response.into_body(), length).await.unwrap(),
            &data[37..37 + length]
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("replaced.mp4");
    symlink(path, &link).unwrap();
    assert_eq!(
        original(link.to_str().unwrap(), &fp, None, Request::default())
            .await
            .unwrap_err(),
        StatusCode::GONE
    );
}

#[test]
fn download_yields_once_then_makes_progress_during_repeated_seeks() {
    let mut turn = Turn::default();
    let start = Instant::now();
    let end = start + INTERACTIVE_WINDOW;
    assert_eq!(turn.reserve(start, start), Duration::ZERO);
    assert_eq!(turn.reserve(start, end), INTERACTIVE_WINDOW);
    assert_eq!(turn.reserve(start, end), Duration::ZERO);
    let renewed = end + INTERACTIVE_WINDOW;
    assert_eq!(turn.reserve(end, renewed), Duration::ZERO);
    let later = renewed + Duration::from_millis(11);
    assert_eq!(turn.reserve(renewed, later), Duration::from_millis(11));
    assert_eq!(turn.reserve(later, later), Duration::ZERO);
}

#[tokio::test]
async fn paced_download_preserves_data_and_propagates_read_errors() {
    let body = Body::from_stream(tokio_stream::iter([
        Ok::<_, std::io::Error>("first"),
        Ok("second"),
    ]));
    assert_eq!(
        to_bytes(Turn::default().pace(body), 11).await.unwrap(),
        "firstsecond"
    );
    let failure = Body::from_stream(tokio_stream::iter([Err::<&str, _>(std::io::Error::other(
        "read failure",
    ))]));
    assert!(to_bytes(Turn::default().pace(failure), 11).await.is_err());
}

#[test]
fn download_pacing_is_per_response_and_expires_without_storing_credit() {
    let mut turn = Turn::default();
    let start = Instant::now();
    let until = start + INTERACTIVE_WINDOW;
    let bytes = 16 * 1024;
    let spacing = Duration::from_micros(15_625);
    assert_eq!(turn.interval(start, until, bytes), INTERACTIVE_WINDOW);
    assert_eq!(turn.interval(until, until, bytes), spacing);
    assert_eq!(
        Turn::default().interval(until, until, bytes),
        Duration::ZERO
    );
    let later = until + Duration::from_secs(2);
    assert_eq!(turn.interval(later, until, bytes), Duration::ZERO);
    assert_eq!(turn.interval(later, until, bytes), spacing);
    let edge = until + Duration::from_secs(3);
    assert_eq!(
        turn.interval(edge - Duration::from_millis(1), until, bytes),
        Duration::ZERO
    );
    assert_eq!(turn.interval(edge, until, bytes), Duration::ZERO);
    assert_eq!(turn.interval(edge, until, bytes), Duration::ZERO);
    assert_eq!(
        turn.interval(edge, edge + INTERACTIVE_WINDOW, bytes),
        INTERACTIVE_WINDOW
    );
}

#[test]
fn probe_cache_is_bounded_and_requires_the_same_file_version() {
    assert_ne!(probe_file("a", "1"), probe_file("a", "2"));
    assert_ne!(probe_file("a", "1"), probe_file("b", "1"));
    let mut cache = ProbeCache::default();
    let first = Bytes::from_static(b"first");
    cache.insert("a", "v1", first.clone());
    assert_eq!(cache.get("a", "v1"), Some(first.clone()));
    assert!(cache.get("a", "v2").is_none());
    assert!(cache.get("b", "v1").is_none());
    cache.insert("a", "v2", Bytes::from_static(b"second"));
    assert!(cache.get("a", "v1").is_none());
    cache.insert("large", "v1", Bytes::from(vec![0; 65537]));
    assert!(cache.get("large", "v1").is_none());
    for i in 0..32 {
        cache.insert(&i.to_string(), "v1", first.clone());
    }
    assert!(cache.get("a", "v2").is_none());
    assert_eq!(cache.get("31", "v1"), Some(first));
}

#[test]
fn primary_audio_prefers_dialogue_over_commentary_and_breaks_ties_by_quality() {
    let commentary = json!({"tags":{"title":"Director Commentary"}, "disposition":{"default":1}});
    let english = json!({"tags":{"language":"eng"}});
    let chinese = json!({"tags":{"language":"chi"},"channels":2});
    let surround = json!({"tags":{"language":"zho"},"channels":6});
    let original = json!({"disposition":{"default":1}});
    assert_eq!(primary_audio(&[&commentary, &english]), 1);
    assert_eq!(
        primary_audio(&[&english, &chinese, &surround, &surround]),
        2
    );
    assert_eq!(primary_audio(&[&surround, &original]), 1);
    assert_eq!(primary_audio(&[]), 0);
}

#[test]
fn selects_chinese_subtitles_by_script_and_preserves_stream_ordinals() {
    let video = "episode.mkv";
    let streams = [
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"eng"}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"chs"}}),
    ];
    let bitmap=["繁日图形字幕","简日图形字幕"].map(|title|json!({"codec_type":"subtitle","codec_name":"hdmv_pgs_subtitle","tags":{"title":title}}));
    assert_eq!(automatic("zh", "zh-CN", video, &[], &bitmap), "2");
    assert_eq!(automatic("zh", "zh-TW", video, &[], &bitmap), "1");
    let names = ["episode.cht.ass".into(), "episode.chs.sdh.srt".into()];
    assert_eq!(automatic("zh", "zh", video, &names, &streams), "2");
    assert_eq!(automatic("off", "zh", video, &names, &streams), "no");
    assert_eq!(automatic("zh", "zh", video, &[], &streams[..1]), "no");
    assert_eq!(
        automatic(
            "zh",
            "zh-CN",
            video,
            &["episode.zh-CN.ass".into()],
            &streams
        ),
        "external-0-reVgSh4JvO1791D/wcSJIKjdRdSrlGVqnQ3VUANEP+U="
    );
    let scripts = [
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"zho"}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"zh-HK"}}),
    ];
    assert_eq!(automatic("zh", "zh-HK", video, &[], &scripts), "2");
    assert_eq!(automatic("zh", "zh-CN", video, &[], &scripts), "1");
}

#[test]
fn selects_library_subtitles_without_renumbering_rejected_tracks() {
    let streams = [
        json!({"codec_type":"audio","tags":{"language":"jpn"}}),
        json!({"codec_type":"subtitle","codec_name":"unknown","tags":{"language":"jpn"}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"jpn"},"disposition":{"comment":1}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"jpn"},"disposition":{"hearing_impaired":1}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"title":"Japanese"}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"eng"}}),
    ];
    let sidecars = ["Film.zh.srt".into(), "Film.ja.commentary.srt".into()];
    let select = |mode, locale| automatic(mode, locale, "Film.mkv", &sidecars, &streams);
    assert_eq!(select("zh", "ja-JP"), "4");
    assert_eq!(select("zh", "en-GB"), "5");
    assert_eq!(select("off", "en-US"), "no");
    assert_eq!(select("zh", "ko-KR"), "no");
    assert_eq!(select("zh", ""), "no");
    assert_eq!(select("zh", "und"), "no");
}

#[test]
fn partial_subtitles_remain_selectable_but_never_override_full_dialogue() {
    let files = [
        "Film.en.forced.srt".into(),
        "Film.ENG.Signs.ass".into(),
        "Film.en.commentary.srt".into(),
    ];
    let streams = [
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"eng"},"disposition":{"forced":1}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"en","title":"Signs & Songs"}}),
        json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"eng","title":"Full dialogue"}}),
    ];
    let select = |mode, streams| automatic(mode, "en-US", "Film.mkv", &files, streams);
    assert_eq!(select("zh", &streams[..2]), "no");
    assert_eq!(select("zh", &streams), "3");
    assert_eq!(select("off", &streams), "no");
    let full = ["Film.en.srt".into()];
    assert_eq!(
        automatic(
            "zh",
            "en-US",
            "Film.mkv",
            &[files.as_slice(), &full].concat(),
            &streams
        ),
        automatic("zh", "en-US", "Film.mkv", &full, &[]),
    );
}

#[test]
fn selects_sdh_only_as_a_full_dialogue_fallback() {
    let files = ["Film.en.sdh.srt".into()];
    let sdh = json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"eng"},"disposition":{"hearing_impaired":1}});
    let standard = json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"eng"}});
    assert_eq!(
        automatic("zh", "en-US", "Film.mkv", &[], std::slice::from_ref(&sdh)),
        "1"
    );
    assert!(automatic("zh", "en-US", "Film.mkv", &files, &[]).starts_with("external-"));
    assert_eq!(
        automatic("zh", "en-US", "Film.mkv", &files, &[sdh, standard]),
        "2"
    );
    assert_eq!(automatic("off", "en-US", "Film.mkv", &files, &[]), "no");
}

#[tokio::test]
async fn prefers_verified_retimed_sidecars_without_changing_manual_choices() {
    let dir = tempdir().unwrap();
    let active = dir.path().canonicalize().unwrap();
    let copy = active.join("mymedia.zh.srt");
    let original = "1\n00:00:00,000 --> 00:00:01,000\n你好\n";
    let shifted = original.replace(",000", ",500");
    std::fs::write(&copy, &shifted).unwrap();
    let record = json!({
        "tag":"zh",
        "digest":blake3::hash(shifted.as_bytes()).to_hex().as_str(),
        "timingSource":blake3::hash(original.as_bytes()).to_hex().as_str()
    });
    let files = [
        active.join("import-0123456789abcdef.zh-Hans.srt"),
        "/movies/Film.zh-CN.srt".into(),
        copy.clone(),
    ];
    let video = "/movies/Film.mkv";
    let regular = automatic("zh", "zh-CN", video, &files, &[]);
    let expected = automatic("zh", "zh-CN", video, &files[2..], &[]);
    assert_ne!(regular, expected);
    let check = |mode, locale, record, files| {
        let root = active.clone();
        timed(mode, locale, record, files, move || Some(root))
    };
    assert_eq!(check("zh", "zh-CN", &record, &files).await, Some(expected));
    assert!(check("off", "zh-CN", &record, &files).await.is_none());
    assert!(check("zh", "en-US", &record, &files).await.is_none());
    assert!(check("zh", "zh-CN", &record, &files[..2]).await.is_none());
    let ordinary = json!({"tag":"zh","digest":record["digest"]});
    assert!(check("zh", "zh-CN", &ordinary, &files).await.is_none());
    std::fs::write(&copy, original).unwrap();
    assert!(check("zh", "zh-CN", &record, &files).await.is_none());
    assert_eq!(regular, automatic("zh", "zh-CN", video, &files, &[]));
}

#[tokio::test]
async fn restricts_fallback_to_the_exact_failed_source_and_verified_copy() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let active = dir.join("active");
    std::fs::create_dir(&active).unwrap();
    let video = dir.join("Film.mkv");
    let video = video.to_str().unwrap();
    let source = dir.join("Film.zh-Hans.srt");
    let copy = active.join("mymedia.zh.srt");
    let files = [source.clone(), copy.clone()];
    std::fs::write(&source, b"bad").unwrap();
    std::fs::write(&copy, b"good").unwrap();
    let record = json!({
        "tag": "zh",
        "digest": blake3::hash(b"good").to_hex().as_str(),
        "rejectedSources": {
            (sidecar_key(&source)): blake3::hash(b"bad").to_hex().as_str()
        }
    });
    let decide = |mode, locale| {
        let active = active.clone();
        preferences(mode, locale, &record, &files, move || Some(active))
    };
    let auto = async || {
        decide("zh", "zh-CN")
            .await
            .choose("zh", "zh-CN", video, &files, &[])
    };
    let first = automatic("zh", "zh-CN", video, &files[..1], &[]);
    let second = automatic("zh", "zh-CN", video, &files[1..], &[]);
    assert_ne!(first, second);
    assert_eq!(auto().await, second);
    assert_eq!(
        decide("off", "zh-CN")
            .await
            .choose("off", "zh-CN", video, &files, &[]),
        "no"
    );
    assert_eq!(
        decide("zh", "zh-TW")
            .await
            .choose("zh", "zh-TW", video, &files, &[]),
        "no"
    );
    let manual = dir.join("Film.zh.srt");
    std::fs::write(&manual, b"new").unwrap();
    let additional = [copy.clone(), source.clone(), manual];
    let root = active.clone();
    let choice = preferences("zh", "zh-CN", &record, &additional, move || Some(root)).await;
    assert_eq!(
        choice.choose("zh", "zh-CN", video, &additional, &[]),
        automatic("zh", "zh-CN", video, &additional[2..], &[])
    );
    std::fs::write(&copy, b"edit").unwrap();
    assert_eq!(auto().await, "no");
    std::fs::write(&source, b"new").unwrap();
    assert_eq!(auto().await, first);
    std::fs::write(&copy, b"good").unwrap();
    assert_eq!(auto().await, first);
}

#[test]
fn refreshes_legacy_track_probes_only_when_subtitle_flags_are_missing() {
    let mut info = json!({"format":{"format_name":"matroska"},"streams":[{"codec_type":"audio"}]});
    assert!(usable_probe(&info));
    info["streams"][0]["codec_type"] = json!("subtitle");
    assert!(!usable_probe(&info));
    info["streams"][0]["disposition"]["forced"] = json!(0);
    assert!(usable_probe(&info));
    info["streams"][0]["disposition"]["forced"] = json!(1);
    assert!(usable_probe(&info));
}

#[test]
fn selects_region_specific_libraries_from_iso_track_codes() {
    let languages = [
        ("en-US", "eng"),
        ("ja-JP", "jpn"),
        ("ko-KR", "kor"),
        ("fr-FR", "fre"),
        ("de-DE", "ger"),
        ("es-ES", "spa"),
        ("it-IT", "ita"),
        ("pt-BR", "pob"),
        ("ru-RU", "rus"),
        ("th-TH", "tha"),
        ("hi-IN", "hin"),
    ];
    let streams = languages.map(
        |(_, code)| json!({"codec_type":"subtitle","codec_name":"subrip","tags":{"language":code}}),
    );
    for (index, (locale, _)) in languages.iter().enumerate() {
        assert_eq!(
            automatic("zh", locale, "Film.mkv", &[], &streams),
            (index + 1).to_string(),
            "{locale}"
        );
    }
}

#[test]
fn selects_matching_sidecar_by_suffix_and_keeps_the_full_name_as_key() {
    let video = "/movies/It.mkv";
    let names = ["/movies/It.srt".into(), "/movies/Subs/It.en.srt".into()];
    assert_eq!(automatic("zh", "it-IT", video, &names, &[]), "no");
    let english = [json!({"codec_type":"subtitle","codec_name":"ass","tags":{"language":"eng"}})];
    let external = automatic("zh", "en-US", video, &names, &english);
    assert_eq!(
        external,
        "external-0-+mCZ1x3SDC/z5/GPv1FiLSw0Wdmh+Amvydxv2JHyUsk="
    );
    assert_eq!(external, automatic("zh", "en-US", video, &names[1..], &[]));
    let managed = ["/data/sub/file-id/mymedia.en.srt".into()];
    assert_eq!(
        automatic("zh", "en-US", "/movies/mymedia.en.mkv", &managed, &[]),
        "external-0-Tzup7hJUYpgqIVCW7Vpok+cdngcgwHIrQ2J6f6KDN3I="
    );
}

#[test]
fn automatic_diagnostics_ignore_pauses_and_tail_and_rearm_after_recovery() {
    let now = Instant::now();
    let mut health = Health::default();
    let mut reading = Reading {
        buffer: Some(1),
        drops: Some(0),
        ..Default::default()
    };
    for _ in 0..3 {
        assert_eq!(health.observe(now, &reading, 100.), None);
    }
    reading.playing = true;
    for _ in 0..3 {
        assert_eq!(health.observe(now, &reading, 4.), None);
    }
    assert_eq!(health.observe(now, &reading, 100.), None);
    assert_eq!(health.observe(now, &reading, 100.), Some("连续低缓冲"));
    assert_eq!(health.observe(now, &reading, 100.), None);
    reading.buffer = Some(90);
    reading.drops = Some(4);
    assert_eq!(health.observe(now, &reading, 100.), Some("连续丢帧"));
    assert_eq!(health.observe(now, &reading, 100.), None);
    reading.waiting = true;
    assert_eq!(health.observe(now, &reading, 100.), Some("播放停滞"));
    assert_eq!(health.observe(now, &reading, 100.), None);
    assert_eq!(
        health.observe(now + Duration::from_secs(31), &reading, 100.),
        Some("播放停滞")
    );
}

#[test]
fn recent_parts_are_bounded_and_isolated_by_playback_session() {
    let mut cache = Recent::default();
    let session = Arc::new(sample_session());
    let other = Arc::new(sample_session());
    let data = Bytes::from_static(b"segment");
    for i in 0..128 {
        cache.insert(&session, i, data.clone());
    }
    assert_eq!(cache.get(&session, 0), Some(data.clone()));
    assert_eq!(cache.get(&other, 0), None);
    cache.insert(&session, 128, data.clone());
    assert_eq!(cache.get(&session, 1), None);
    assert_eq!(cache.get(&session, 0), Some(data));
    cache.insert(&other, 0, Bytes::new());
    assert_eq!(cache.get(&other, 0), None);
    drop(session);
    cache.insert(&other, 1, Bytes::from_static(b"new"));
    assert_eq!(cache.get(&other, 1).unwrap(), "new");
    let chunk = Bytes::from(vec![0; 1 << 20]);
    for i in 0..65 {
        cache.insert(&other, i, chunk.clone());
    }
    assert_eq!(cache.get(&other, 0), None);
    assert_eq!(cache.get(&other, 1), Some(chunk));
}

#[test]
fn playlist_excludes_subtitles_and_unselected_audio_tails() {
    let rows = "0,6297.249,0.042\n1,6305.494,0.024\n2,6298.112,0.032\n3,6307.0,3.0";
    assert!((packet_end(rows, 0, 2).unwrap() - 6298.144).abs() < 0.0001);
    assert!((packet_end(rows, 0, 1).unwrap() - 6305.518).abs() < 0.0001);
    assert_eq!(packet_end("0,15,1\n0,12,1\n1,10,2", 0, 1), Some(16.));
    assert_eq!(packet_end(rows, 0, 4), None);
    assert_eq!(packet_end("0,10,1\n1,N/A,1", 0, 1), None);
    assert_eq!(packet_end(&"0,1,1\n1,2,1\n".repeat(4096), 0, 1), None);
}

#[test]
fn text_windows_preserve_source_timing_after_seeks_and_clip_overlaps() {
    let raw = b"WEBVTT\n\n09:52.700 --> 09:55.560\nprevious\n\n09:59.100 --> 10:01.960\nfirst\nline two\n\n10:01.960 --> 10:03.710\nsecond\n\n10:15.100 --> 10:16.010\nlast\n";
    assert_eq!(
        text_window(raw, 600).unwrap(),
        "WEBVTT\n\n00:00.000 --> 00:01.960\nfirst\nline two\n\n00:01.960 --> 00:03.710\nsecond\n\n00:15.100 --> 00:16.000\nlast\n\n"
    );
    assert_eq!(text_window(raw, 720).unwrap(), "WEBVTT\n\n");
    assert_eq!(
        text_window(
            b"WEBVTT\n\n01:00:01.120 --> 01:00:02.000 align:start\nhello\n",
            3600
        )
        .unwrap(),
        "WEBVTT\n\n00:01.120 --> 00:02.000 align:start\nhello\n\n"
    );
    assert_eq!(text_window(raw, 588).unwrap().matches(" --> ").count(), 3);
}

#[test]
fn text_window_clips_at_both_edges_and_preserves_adjacent_milliseconds() {
    let cues = b"WEBVTT\n\n\
        00:00.000 --> 00:45.000\nlong\n\n\
        00:11.000 --> 00:12.000\nexpired\n\n\
        00:11.999 --> 00:12.001\nleft\n\n\
        00:12.001 --> 00:12.002\nnext\n\n\
        00:27.999 --> 00:28.001\nright\n\n\
        00:28.000 --> 00:30.000\nfuture\n";
    assert_eq!(
        text_window(cues, 12).unwrap(),
        "WEBVTT\n\n\
        00:00.000 --> 00:16.000\nlong\n\n\
        00:00.000 --> 00:00.001\nleft\n\n\
        00:00.001 --> 00:00.002\nnext\n\n\
        00:15.999 --> 00:16.000\nright\n\n"
    );
}

#[test]
fn damaged_cues_do_not_hide_following_dialogue() {
    for clock in [
        "",
        "bad",
        "01:00",
        "60:00.000",
        "00:60.000",
        "00:01.9",
        "00:01.0000",
        "00:00:00:01.000",
        "4294967296:01:02.345",
        "00:02.000",
        "00:03.000",
    ] {
        let raw =
            format!("WEBVTT\n\n{clock} --> 00:02.000\nbad\n\n00:03.000 --> 00:04.000\ngood\n");
        assert_eq!(
            text_window(raw.as_bytes(), 0).unwrap(),
            "WEBVTT\n\n00:03.000 --> 00:04.000\ngood\n\n",
            "{clock}"
        );
    }
    assert_eq!(text_window(&[0xff], 0), Err(StatusCode::BAD_GATEWAY));
}

#[tokio::test]
async fn subtitle_png_windows_cover_sixteen_seconds_without_duplicate_frames() {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=64x64:rate=8:duration=16",
        "-vf",
        "setpts=PTS+12/TB,setpts=PTS-STARTPTS",
    ]);
    super::subtitles::styled_png_output(&mut cmd);
    let result = cmd.arg("pipe:1").output().await.unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut frames = result
        .stdout
        .windows(8)
        .enumerate()
        .filter_map(|(i, b)| (b == b"\x89PNG\r\n\x1a\n").then_some(i))
        .collect::<Vec<_>>();
    assert_eq!(frames.len(), 128);
    frames.push(result.stdout.len());
    for indices in frames.windows(3) {
        assert!(result.stdout[indices[0]..indices[1]] != result.stdout[indices[1]..indices[2]]);
    }
}

#[test]
fn embedded_fonts_ignore_other_tracks_and_never_trust_attachment_names() {
    let tracks = [
        json!({"codec_type":"video"}),
        json!({"codec_type":"attachment","codec_name":"bin_data"}),
        json!({"codec_type":"attachment","codec_name":"ttf","tags":{"filename":"../../outside"}}),
        json!({"codec_type":"subtitle","codec_name":"ass"}),
        json!({"codec_type":"attachment","codec_name":"otf"}),
    ];
    assert_eq!(font_indices(&tracks), [1, 2]);
    assert!(font_indices(&[]).is_empty());
}

#[tokio::test]
async fn only_styled_png_windows_negotiate_gzip() {
    for (encoding, compressed) in [
        ("br, gzip, deflate", true),
        ("GZIP;q=0.8", true),
        ("gzip;q=0", false),
        ("identity", false),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_ENCODING, encoding.parse().unwrap());
        for resource in ["0-0", "2-0", "3-0"] {
            let response = super::subtitles::deliver(&sample_session(), resource, true, &headers)
                .await
                .unwrap();
            assert_eq!(
                response.headers().contains_key(header::CONTENT_ENCODING),
                resource == "2-0" && compressed
            );
        }
    }
}

// Run against a local MKV with an embedded ASS track and fonts under the
// production FFmpeg build. No media, progress or database writes are needed.
#[tokio::test]
async fn embedded_ass_seek_and_reopen_preserve_frames() {
    let Ok(path) = std::env::var("MYMEDIA_TEST_ASS_FILE") else {
        return;
    };
    let info: Value = serde_json::from_slice(&probe_bytes(&path).await.unwrap()).unwrap();
    let streams = info["streams"].as_array().unwrap();
    let fonts = font_indices(streams);
    let video = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    let mut session = Session {
        path,
        fonts,
        canvas: (
            video["width"].as_u64().unwrap() as u32,
            video["height"].as_u64().unwrap() as u32,
        ),
        duration: super::number(&info["format"]["duration"]),
        subtitles: streams
            .iter()
            .filter(|s| s["codec_type"] == "subtitle")
            .map(|s| s["codec_name"].as_str().unwrap().to_owned())
            .collect(),
        ..sample_session()
    };
    assert!(matches!(session.subtitles[0].as_str(), "ass" | "ssa"));
    let mut headers = HeaderMap::new();
    headers.insert(header::ACCEPT_ENCODING, "gzip".parse().unwrap());
    for offset in [0, 12, 24, 36, 48, 600, 1200] {
        if offset as f64 >= session.duration {
            continue;
        }
        let key = format!("0-{offset}");
        let start = Instant::now();
        let response = super::subtitles::deliver(&session, &key, false, &headers)
            .await
            .unwrap();
        assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
        let bytes = to_bytes(response.into_body(), 9 << 20).await.unwrap();
        let elapsed = start.elapsed();
        let mut decoded = Vec::new();
        GzDecoder::new(&bytes[..])
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(
            decoded
                .windows(8)
                .filter(|b| *b == b"\x89PNG\r\n\x1a\n")
                .count(),
            128
        );
        session.id.push('x');
        let cached = Instant::now();
        let replay = super::subtitles::deliver(&session, &key, false, &headers)
            .await
            .unwrap();
        assert_eq!(to_bytes(replay.into_body(), 9 << 20).await.unwrap(), bytes);
        let hit = cached.elapsed();
        eprintln!(
            "window {offset}: {elapsed:?}, {} bytes, repeat {hit:?}",
            bytes.len()
        );
        if offset == 12 {
            let plain = super::subtitles::deliver(&session, &key, false, &HeaderMap::new())
                .await
                .unwrap();
            assert!(!plain.headers().contains_key(header::CONTENT_ENCODING));
            assert_eq!(to_bytes(plain.into_body(), 8 << 20).await.unwrap(), decoded);
            let old_path =
                std::mem::replace(&mut session.path, String::from("/missing-test-input"));
            assert!(
                super::subtitles::deliver(&session, &key, false, &headers)
                    .await
                    .is_err()
            );
            session.path = old_path;
        }
    }
}

#[tokio::test]
async fn local_filenames_cannot_grant_http_access_to_media_tools() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let path = format!("http://{}/track.mkv", listener.local_addr().unwrap());
    let checks = async {
        assert!(
            probe::inspect(&path)
                .await
                .is_some_and(|out| !out.status.success())
        );
        assert!(probe_bytes(&path).await.is_err());
        assert!(boundaries("", Source::File(&path), 12., 0.).await.is_err());
        let mut assets = Assets::default();
        assert!(
            assets
                .prepare(Source::File(&path), "h264", Audio::All, &[], 1.0)
                .await
                .is_err()
        );
    };
    tokio::select! {
        biased;
        _ = listener.accept() => panic!("a local filename triggered a network request"),
        () = checks => {}
    }
}

#[tokio::test]
async fn cached_tracks_are_reused_only_for_matching_regular_files() {
    let path = "/nonexistent/mymedia-playback-cache-test.mkv";
    super::inspection::remember(
        path,
        "test:1",
        Bytes::from_static(br#"{"streams":[{"codec_name":"hevc"}]}"#),
    );
    let (info, pending) = super::inspection::load(path, "test:1", None).await.unwrap();
    assert_eq!(info["streams"][0]["codec_name"], "hevc");
    assert!(pending.is_none());
    let reader = Input::start("test", "test", path.into(), "test:1".into(), 1)
        .await
        .unwrap();
    assert!(
        super::inspection::load(path, "test:1", Some(&reader))
            .await
            .is_err()
    );
    assert!(super::inspection::load(path, "test:2", None).await.is_err());
}

#[test]
fn av1_delivery_distinguishes_device_support_from_download_preparation() {
    let streams = [
        json!({"codec_type":"video","codec_name":"av1","pix_fmt":"yuv420p10le"}),
        json!({"codec_type":"audio","codec_name":"aac"}),
    ];
    let mut request = PlaybackRequest {
        player: "apple".into(),
        mode: "auto".into(),
        ..Default::default()
    };
    let choose = |r: &PlaybackRequest, hardware| {
        plan::select(r, Container::Matroska, &streams, &[], hardware).unwrap()
    };
    assert_eq!(choose(&request, true).mode, "remux");
    assert_eq!(choose(&request, false).mode, "video");
    request.mode = "compatible".into();
    assert_eq!(choose(&request, true).mode, "video");
    request.mode = "auto".into();
    request.download = true;
    let copy = choose(&request, true);
    assert!(copy.prepare);
    assert_eq!(copy.mode, "direct");
}

#[test]
fn incompatible_secondary_audio_requires_a_copy_only_for_apple_downloads() {
    let streams = [
        json!({"codec_type":"video","codec_name":"h264"}),
        json!({"codec_type":"audio","codec_name":"aac"}),
        json!({"codec_type":"audio","codec_name":"dts"}),
    ];
    let mut request = PlaybackRequest {
        player: "apple".into(),
        mode: "auto".into(),
        ..Default::default()
    };
    let choose = |r: &PlaybackRequest| plan::select(r, Container::Mp4, &streams, &[], false);
    assert!(!choose(&request).unwrap().prepare);
    request.download = true;
    assert!(choose(&request).unwrap().prepare);
    request.player = "mpv".into();
    assert!(!choose(&request).unwrap().prepare);
    request.audio = 9;
    assert!(choose(&request).is_err());
}

#[test]
fn resource_monitor_observes_companion_files_until_session_closes() {
    let _guard = SESSION_TEST.blocking_lock();
    resources::observe_playback(resources::PlaybackUsage {
        active: super::active,
        in_use: super::live::in_use,
    });
    let mut session = sample_session();
    let id = "resource-monitor-test";
    session.id = id.into();
    session.path = "/monitor/movie.mkv".into();
    session.sidecars.push("/monitor/movie.srt".into());
    session.companions.push(super::external_audio::Track {
        path: "/monitor/movie.flac".into(),
        fingerprint: String::new(),
        label: String::new(),
        codec: "flac".into(),
    });
    super::register(id.into(), session, String::new(), 0.);
    assert!(resources::playback_active());
    let paths = [
        "/monitor/movie.mkv",
        "/monitor/movie.flac",
        "/monitor/movie.srt",
    ];
    for path in paths {
        assert!(resources::in_use(path.as_ref()));
    }
    assert!(!resources::in_use("/monitor/movie2.mkv".as_ref()));
    close(id);
    for path in paths {
        assert!(!resources::in_use(path.as_ref()));
    }
}

#[test]
fn apple_uses_compatible_hevc_tags_and_fragmented_audio() {
    for (container, codec, tag, audio, expected) in [
        (Container::Matroska, "hevc", "", "mp3", "audio"),
        (Container::Matroska, "h264", "", "mp3", "remux"),
        (Container::Mp4, "hevc", "hev1", "aac", "remux"),
        (Container::Mp4, "hevc", "hev1", "mp3", "audio"),
        (Container::Mp4, "hevc", "hvc1", "aac", "direct"),
        (Container::Mp4, "hevc", "hvc1", "mp3", "direct"),
    ] {
        let streams = [
            json!({"codec_type":"video","codec_name":codec,"codec_tag_string":tag}),
            json!({"codec_type":"audio","codec_name":audio}),
        ];
        let mut request = PlaybackRequest {
            player: "apple".into(),
            mode: "auto".into(),
            ..Default::default()
        };
        let select =
            |r: &PlaybackRequest| plan::select(r, container, &streams, &[], false).unwrap();
        assert_eq!(select(&request).mode, expected);
        if tag == "hev1" {
            request.download = true;
            assert!(select(&request).prepare);
            request.download = false;
        }
        request.player = "mpv".into();
        assert_eq!(select(&request).mode, "direct");
    }
}

#[test]
fn plans_by_actual_video_and_audio_ignoring_cover_art() {
    let mut r = PlaybackRequest {
        player: "apple".into(),
        mode: "auto".into(),
        ..Default::default()
    };
    for (container, audio, mode) in [
        (Container::Mp4, "aac", "direct"),
        (Container::QuickTime, "mp3", "direct"),
        (Container::Transport, "ac3", "remux"),
        (Container::Matroska, "eac3", "remux"),
        (Container::WebM, "opus", "audio"),
        (Container::Mp4, "dts", "audio"),
        (Container::Disc, "truehd", "audio"),
        (Container::Unknown, "aac", "remux"),
    ] {
        let streams = [
            json!({"codec_type":"video","codec_name":"mjpeg","disposition":{"attached_pic":1}}),
            json!({"codec_type":"video","codec_name":"hevc","pix_fmt":"yuv420p10le"}),
            json!({"codec_type":"audio","codec_name":audio}),
        ];
        let result = plan::select(&r, container, &streams, &[], false).unwrap();
        assert_eq!(result.mode, mode);
        assert_eq!(plan::codec(result.video), "hevc");
        assert_eq!(result.delay_moov, matches!(audio, "ac3" | "eac3"));
    }
    let streams = [json!({"codec_type":"video","codec_name":"h264"})];
    let live = plan::select(&r, Container::Hls, &streams, &[], false).unwrap();
    assert!(live.silent && !live.prepare);
    r.download = true;
    assert!(plan::select(&r, Container::Hls, &streams, &[], false).is_err());
}

#[tokio::test]
async fn apple_download_keeps_aac_and_exports_subtitles_in_source_order() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("episode.mkv");
    let text = dir.path().join("line.srt");
    std::fs::write(&text, "1\n00:00:00,010 --> 00:00:00,800\nhello\n").unwrap();
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=64x64:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=1",
            "-i",
        ])
        .arg(text)
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:s",
            "-map",
            "2:s",
            "-metadata:s:s:0",
            "language=chi",
            "-metadata:s:s:1",
            "language=eng",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-c:s",
            "srt",
        ])
        .arg(&source)
        .status()
        .await
        .unwrap();
    assert!(status.success());
    let path = source.to_str().unwrap();
    let info = inspect(path).await.unwrap();
    let streams = info["streams"].as_array().unwrap();
    let audio = download_audio(Container::Matroska, streams, &[]);
    assert!(matches!(audio, Audio::CopyAac));
    assert!(matches!(
        download_audio(Container::Transport, streams, &[]),
        Audio::All
    ));
    let mut mixed = streams.clone();
    mixed.push(json!({"codec_type":"audio","codec_name":"flac"}));
    assert!(matches!(
        download_audio(Container::Matroska, &mixed, &[]),
        Audio::All
    ));
    let mut assets = Assets::default();
    assets
        .prepare(Source::File(path), "h264", audio, &[], 1.0)
        .await
        .unwrap();
    let (output, _) = assets.video.as_ref().unwrap();
    let result = inspect(output).await.unwrap();
    assert_eq!(result["streams"][0]["codec_name"], "h264");
    assert_eq!(result["streams"][1]["codec_name"], "aac");
    let mut paths = vec![dir.path().join("existing.srt")];
    assets.captions(&mut paths, Some((path, streams))).await;
    assert_eq!(paths.len(), 3);
    assert!(paths[1].ends_with("track-1.chi.srt"));
    assert!(paths[2].ends_with("track-2.eng.srt"));
    assert!(
        paths[1..]
            .iter()
            .all(|p| std::fs::read_to_string(p).unwrap().contains("hello"))
    );
    // A stale probe listing a third subtitle must not hide the two working tracks.
    mixed.push(json!({"codec_type":"subtitle","codec_name":"subrip"}));
    let mut recovered = vec![];
    assets.captions(&mut recovered, Some((path, &mixed))).await;
    assert_eq!(recovered.len(), 2);
    assert!(recovered[1].ends_with("track-1.eng.srt"));
}
