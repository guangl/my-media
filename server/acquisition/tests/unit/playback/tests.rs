use super::{
    BAD, CARD, avi, boundary, card, disc, dvd, identify, ordinal, prepare, read_output, run,
};
use crate::{
    rows,
    support::{reply, with_env, with_http},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempfile};

#[path = "disc/fixture/tests.rs"]
pub(super) mod iso;

#[test]
fn no_chapter_order_as_episode_evidence() {
    let names = BTreeMap::from([("初次见面".into(), 2), ("找到海岸".into(), 3)]);
    assert_eq!(card("第二集 初次見面", &names), Some((2, true)));
    assert_eq!(card("初次见面", &names), Some((2, false)));
    assert_eq!(card("他说初次见面很高兴", &names), None);
    assert_eq!(card("第三集 初次见面", &names), None);
    assert_eq!(card("初次见面 找到海岸", &names), None);
}
#[test]
fn partial_ac3_packet_only_after_the_entire_video() {
    let video = json!({"codec_type":"video","nb_frames":"80","duration":"3.20","start_time":"0"});
    let mut audio = json!({"codec_type":"audio","codec_name":"ac3","sample_rate":"48000","start_time":"0","bit_rate":"192000","nb_frames":"76850","time_base":"1/24000"});
    assert_eq!(
        boundary(&[video.clone(), audio.clone()]),
        Some((80, 100, 768, 50))
    );
    audio["nb_frames"] = json!("76800");
    assert!(boundary(&[video.clone(), audio.clone()]).is_none());
    audio["nb_frames"] = json!("76060");
    assert!(boundary(&[video, audio]).is_none());
}
#[test]
fn linear_iso_crosses_files_and_rejects_scrambling() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("source.iso");
    let mut raw = iso::fixture();
    fs::write(&path, &raw).unwrap();
    let file = File::open(&path).unwrap();
    let disc = disc::parse(&file).unwrap();
    assert_eq!(disc.chapters, vec![(0, 3, 2.0), (3, 9, 4.0)]);
    let out = dir.path().join("chapter.mpg");
    disc.extract(&file, 1, &out, false).unwrap();
    let bytes = fs::read(&out).unwrap();
    assert_eq!(bytes.len(), 6 * 2048);
    assert_eq!(bytes[2 * 2048 - 1], b'B');
    assert_eq!(bytes[6 * 2048 - 1], b'C');
    assert_eq!(fs::read(path).unwrap(), raw);
    assert_eq!(bytes, [iso::clip(b'B'), iso::clip(b'C')].concat());
    raw[33 * 2048 + 20] |= 0x30;
    let damaged = dir.path().join("bad.iso");
    fs::write(&damaged, &raw).unwrap();
    assert!(
        disc.extract(
            &File::open(&damaged).unwrap(),
            0,
            &dir.path().join("bad.mpg"),
            false
        )
        .is_none()
    );
    raw[16 * 2048 + 80] ^= 1;
    fs::write(&damaged, &raw).unwrap();
    assert!(disc::parse(&File::open(&damaged).unwrap()).is_none());
}

pub(super) fn configure(command: &mut Command) {
    if let Ok(path) = crate::config("TEST_MEDIA_PATH") {
        command.env("PATH", path);
    }
}

pub(crate) fn tool(folder: &Path, name: &str, script: &str) {
    let path = folder.join(name);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn external_tools_fail_closed_on_timeout_and_excessive_output() {
    assert_eq!(run(&mut Command::new("/no/such/program"), 1), Err(BAD));
    assert_eq!(
        run(Command::new("/bin/sh").args(["-c", "exit 2"]), 1),
        Err(BAD)
    );
    assert_eq!(run(Command::new("/bin/sleep").arg("5"), 0), Err(BAD));
    let flood = "/bin/dd if=/dev/zero bs=1048576 count=9; exec /bin/sleep 5";
    assert_eq!(
        run(Command::new("/bin/sh").args(["-c", flood]), 2),
        Err(BAD)
    );
    let out = tempfile().unwrap();
    out.set_len(8_388_609).unwrap();
    assert_eq!(read_output(out), Err(BAD));
}

fn streams() -> Value {
    json!([
        {"codec_type":"video","nb_frames":"80","duration":"3.20","start_time":"0"},
        {"codec_type":"audio","codec_name":"ac3","sample_rate":"48000","start_time":"0",
         "bit_rate":"192000","nb_frames":"76850","time_base":"1/24000"}
    ])
}
#[test]
fn avi_rejects_non_ac3_misaligned_and_unbounded_streams() {
    assert!(boundary(&[]).is_none());
    for (i, key, value) in [
        (0, "codec_type", json!("subtitle")),
        (0, "disposition", json!({"attached_pic":1})),
        (1, "codec_type", json!("video")),
        (1, "codec_name", json!("aac")),
        (1, "sample_rate", json!("44100")),
        (1, "start_time", json!("0.1")),
        (1, "bit_rate", json!("31000")),
        (1, "bit_rate", json!("32001")),
        (1, "time_base", json!("1/24001")),
        (0, "nb_frames", json!("0")),
        (0, "duration", json!("2")),
        (0, "duration", json!("86401")),
        (1, "nb_frames", json!("1537")),
        (0, "duration", json!("3.168")),
    ] {
        let mut header = streams();
        header[i][key] = value;
        assert!(boundary(rows(&header)).is_none(), "{key}");
    }
}
fn in_stage(body: impl FnOnce(&Path)) {
    let dir = TempDir::new().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join(".media-subscriptions-root"), "1").unwrap();
    with_env(
        &[
            ("TEST_MEDIA_PATH", root.to_str().unwrap()),
            ("STAGE", root.to_str().unwrap()),
        ],
        || body(&root),
    );
}

#[test]
fn avi_verifies_tail_packets_and_preserves_every_complete_frame() {
    in_stage(|root| {
        let src = root.join("video.avi");
        let target = root.join("out.mkv");
        fs::write(&src, "avi").unwrap();
        assert!(prepare(&src, &Value::Null, &Value::Null).unwrap().is_none());
        let job = json!({"_file":{}});
        assert!(
            prepare(&root.join("other.mov"), &Value::Null, &job)
                .unwrap()
                .is_none()
        );
        tool(
            root,
            "ffprobe",
            r#"
case "$*" in
  *packet=pts_time*) /bin/cat "$PATH/packets" ;;
  *matroska*) /bin/cat "$PATH/output" ;;
  *) /bin/cat "$PATH/header" ;;
esac"#,
        );
        let header = root.join("header");
        fs::write(&header, "bad").unwrap();
        assert_eq!(avi(&src, &target), Err(BAD));
        fs::write(&header, "{}").unwrap();
        assert!(prepare(&src, &Value::Null, &job).unwrap().is_none());
        fs::write(&header, json!({"streams":streams()}).to_string()).unwrap();
        let packets = json!([
            {"size":"768","pts_time":"3.104"},
            {"size":"768","pts_time":"3.136"},
            {"size":"768","pts_time":"3.168"},
            {"size":"50","pts_time":"3.200"}
        ]);
        let set_packets = |value: Value| {
            fs::write(root.join("packets"), json!({"packets":value}).to_string()).unwrap()
        };
        set_packets(json!([]));
        assert_eq!(avi(&src, &target), Ok(false));
        for (field, bad) in [("size", "769"), ("pts_time", "3.5")] {
            let mut wrong = packets.clone();
            wrong[0][field] = json!(bad);
            set_packets(wrong);
            assert_eq!(avi(&src, &target), Ok(false));
        }
        set_packets(packets);
        tool(root, "ffmpeg", r#"for last do :; done; echo mkv > "$last""#);
        let tracks = json!([{"codec_type":"video","nb_read_packets":"80"},{"codec_type":"audio","nb_read_packets":"100"}]);
        let set_tracks = |value: Value| {
            fs::write(root.join("output"), json!({"streams":value}).to_string()).unwrap()
        };
        set_tracks(json!([]));
        assert_eq!(avi(&src, &target), Err(BAD));
        for (i, key) in [
            (0, "codec_type"),
            (1, "codec_type"),
            (0, "nb_read_packets"),
            (1, "nb_read_packets"),
        ] {
            let mut wrong = tracks.clone();
            wrong[i][key] = Value::Null;
            set_tracks(wrong);
            assert_eq!(avi(&src, &target), Err(BAD));
        }
        set_tracks(tracks);
        let (dir, path) = prepare(&src, &Value::Null, &job).unwrap().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mkv\n");
        assert_eq!(fs::read_to_string(&src).unwrap(), "avi");
        drop(dir);
        assert!(!path.exists());
        tool(root, "ffmpeg", r#"echo replaced >> "$PATH/video.avi""#);
        assert_eq!(prepare(&src, &Value::Null, &job).unwrap_err(), BAD);
    });
}

#[test]
fn ordinals_and_ambiguous_titles() {
    assert_eq!(ordinal("兩百十二"), Some(212));
    assert_eq!(ordinal("12"), Some(12));
    assert_eq!(
        card("重复名称", &BTreeMap::from([("重复名称".to_string(), 0)])),
        None
    );
}
#[test]
fn ocr_requires_consistent_evidence_across_separated_frames() {
    in_stage(|root| {
        let src = root.join("title.mpg");
        let refs = BTreeMap::from([("第一章".to_string(), 1), ("第二章".to_string(), 2)]);
        let check = || identify(&src, &refs, Instant::now() + Duration::from_secs(30));
        tool(root, "tesseract", r#"/bin/cat "$1""#);
        for (frame, text, expected) in [
            ("002", "未知标题", Ok(None)),
            ("002", "第二章", Err(CARD)),
            ("005", "第一章", Ok(Some(1))),
            ("invalid", "第二章", Err(BAD)),
        ] {
            tool(
                root,
                "ffmpeg",
                &format!(
                    r#"for last do :; done
cd "$(/usr/bin/dirname "$last")"
echo 第一章 > 001.png
echo {text} > {frame}.png"#
                ),
            );
            assert_eq!(check(), expected);
        }
        assert_eq!(identify(&src, &refs, Instant::now()), Err("核对片头超时"));
    });
}

#[test]
fn dvd_requires_unique_catalogue_and_chapter_evidence_then_validates_duration() {
    let input = TempDir::new().unwrap();
    let path = input.path().canonicalize().unwrap().join("movie.iso");
    let src = path.as_path();
    fs::write(src, iso::fixture()).unwrap();
    let show = json!({"kind":"series","season":1,"ref":"tvmaze:1"});
    let job = json!({"_file":{},"_disc":true,"n":2});
    in_stage(|root| {
        let target = root.join("out.mkv");
        assert_eq!(dvd(src, &target, &show, 2), Err(CARD));
        with_env(&[("VIDEO_DVD_EPISODES", "1")], || {
            with_http(
                |req| {
                    match req.url().path(){
                "/shows/1"=>reply(json!({"id":1,"_embedded":{"seasons":[{"number":1,"id":2}]}})),
                "/seasons/2/episodes"=>reply(Value::Array(["初次见面","找到海岸","再度相逢","再度相逢","短","123","第七集","重返陆地"].into_iter().enumerate().map(|(i,name)|json!({"number":i+1,"season":1,"type":"regular","airdate":"2000-01-01","name":name})).collect())),
                other=>panic!("{other}")
            }
                },
                || {
                    assert_eq!(dvd(src, &target, &json!({"kind":"movie"}), 2), Err(CARD));
                    assert_eq!(
                        dvd(src, &target, &json!({"kind":"series","season":2}), 2),
                        Err(CARD)
                    );
                    assert_eq!(dvd(src, &target, &show, 3), Err(CARD));
                    tool(
                        root,
                        "ffmpeg",
                        r#"for last do :; done
case "$last" in
  *.png)
    cd "$(/usr/bin/dirname "$last")"
    case "$(/bin/dd if="$(/usr/bin/dirname "$PWD")/opening.mpg" bs=1 skip=4095 count=1 2>/dev/null)" in
      A) echo 第一集初次见面 > 001.png ;;
      B) echo 第二集找到海岸 > 001.png ;;
      *) exit 1 ;;
    esac ;;
  *) echo output > "$last" ;;
esac"#,
                    );
                    tool(root, "tesseract", "echo 第一集初次见面");
                    assert_eq!(prepare(src, &show, &job).unwrap_err(), CARD);
                    tool(root, "tesseract", "echo unknown");
                    assert_eq!(prepare(src, &show, &job).unwrap_err(), CARD);
                    tool(root, "tesseract", r#"/bin/cat "$1""#);
                    for duration in ["30", "4"] {
                        let data = json!({"format":{"duration":duration},"streams":[{"codec_type":"video","width":720,"height":480},{"codec_type":"audio","codec_name":"ac3"}]});
                        tool(root, "ffprobe", &format!("echo '{data}'"));
                        let output = prepare(src, &show, &job);
                        if duration == "30" {
                            assert_eq!(output.unwrap_err(), BAD)
                        } else {
                            let (dir, path) = output.unwrap().unwrap();
                            assert_eq!(fs::read_to_string(path).unwrap(), "output\n");
                            assert_eq!(
                                fs::read(dir.path().join("chapter.mpg")).unwrap()[4095],
                                b'B'
                            );
                        }
                    }
                },
            )
        });
    });
}
