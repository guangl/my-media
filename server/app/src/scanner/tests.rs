use super::monitor::{managed_id, permission_failure};
use super::{Known, check_missing};
use crate::media::captions::{managed_dir, merge_managed};
use crate::media::files::read_error;
use crate::media::probe::{hdr_format, probe_error};
use crate::media::tracks::{describe, file_details};
use crate::media::version;
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use tempfile::tempdir;

#[test]
fn atmos_requires_an_explicit_audio_label() {
    for audio in [
        json!({"codec_type":"audio","profile":"TrueHD + Atmos"}),
        json!({"codec_type":"audio","tags":{"title":"Dolby ATMOS"}}),
    ] {
        assert_eq!(describe(&[audio], 1.)["atmos"], "yes");
    }
    assert!(describe(&[json!({"codec_type":"audio","codec_name":"truehd","channels":8,"tags":{"title":"Atmosphere"}}),json!({"codec_type":"subtitle","tags":{"title":"Atmos"}})],1.)["atmos"].is_null());
}

fn candidate(path: &Path, fingerprint: String) -> HashMap<String, Known> {
    let path = path.to_str().unwrap().to_owned();
    let item = Known {
        file_id: String::new(),
        id: "episode".into(),
        path: path.clone(),
        fingerprint,
        missing: false,
        retry_probe: false,
    };
    HashMap::from([(path, item)])
}

#[test]
fn rejects_missing_episode_on_detached_submount_but_allows_remount() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let mount = root.join("shows");
    fs::create_dir(&mount).unwrap();
    let path = mount.join("season/episode.mp4");
    let old_device = mount.metadata().unwrap().dev() ^ 1;
    let fp = format!("{old_device}:1:42:0:0:0:0:0");
    assert!(check_missing(root, candidate(&path, fp.clone()), 10).is_err());

    fs::create_dir(mount.join("season")).unwrap();
    fs::write(&path, b"restored").unwrap();
    // A present file excluded by a rule still requires manual confirmation.
    assert_eq!(
        check_missing(root, candidate(&path, fp), 10)
            .unwrap()
            .protected,
        ["episode"]
    );
}

#[test]
fn accepts_missing_subdirectory_on_original_device() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let season = root.join("season");
    fs::create_dir(&season).unwrap();
    let path = season.join("episode.mp4");
    fs::write(&path, b"episode").unwrap();
    let fp = format!("{}:0", version(&path.metadata().unwrap()));
    fs::remove_dir_all(season).unwrap();
    let missing = check_missing(root, candidate(&path, fp), 10).unwrap();
    assert_eq!(missing.absent, ["episode"]);
    assert!(missing.protected.is_empty());
}

#[test]
fn keeps_pq_distinct_from_verified_dynamic_hdr() {
    let pq = json!({"color_transfer":"smpte2084"});
    assert_eq!(hdr_format(&pq), "PQ");
    for (key, name) in [
        (json!({"dv_profile":8}), "Dolby Vision"),
        (
            json!({"side_data_type":"HDR Dynamic Metadata SMPTE2094-40 (HDR10+)"}),
            "HDR10+",
        ),
    ] {
        assert_eq!(
            hdr_format(&json!({"side_data_list":[key],"color_transfer":"smpte2084"})),
            name
        );
    }
    assert_eq!(
        hdr_format(&json!({"codec_tag_string":"dvh1"})),
        "Dolby Vision"
    );
    assert_eq!(hdr_format(&json!({"color_transfer":"arib-std-b67"})), "HLG");
    assert_eq!(hdr_format(&json!({"color_transfer":"bt709"})), "");
}

#[test]
fn denied_watch_does_not_trigger_global_rescan() {
    let path = Path::new("/media/library/private");
    let denied = notify::Error::io(ErrorKind::PermissionDenied.into()).add_path(path.into());
    assert!(permission_failure(&denied));
    assert!(!permission_failure(&notify::Error::io(
        ErrorKind::Other.into()
    )));
    assert_eq!(
        read_error(path, ErrorKind::PermissionDenied),
        "无权读取 /media/library/private，请检查媒体目录权限"
    );
}

#[test]
fn rechecks_deleted_extras_separately_from_existing_exclusions() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let fp = format!("{}:0", version(&root.metadata().unwrap()));
    let excluded = root.join("skip.mp4");
    fs::write(&excluded, b"still here").unwrap();
    let mut known = candidate(&excluded, fp.clone());
    for n in 0..14 {
        let mut extra = candidate(&root.join(format!("Extras/{n}.mp4")), fp.clone());
        for row in extra.values_mut() {
            row.missing = true;
            row.id = n.to_string();
        }
        known.extend(extra);
    }
    let missing = check_missing(root, known, 5174).unwrap();
    assert_eq!(missing.absent.len(), 14);
    assert_eq!(missing.protected, ["episode"]);
    let mass = check_missing(root, candidate(&root.join("gone.mp4"), fp), 2).unwrap();
    assert_eq!(mass.protected, ["episode"]);
}

#[test]
fn ignores_only_optional_h264_user_data_truncation() {
    let sei = "[h264 @ 0x5613c1bd8740] SEI type 5 size 5640 truncated at 4024\n";
    assert!(!probe_error(sei.repeat(2).as_bytes(), "h264"));
    assert!(probe_error(sei.as_bytes(), "hevc"));
    assert!(probe_error(
        sei.replace("type 5", "type 1").as_bytes(),
        "h264"
    ));
    assert!(probe_error(
        format!("{sei}moov atom not found\n").as_bytes(),
        "h264"
    ));
    assert!(!probe_error(b"", "h264"));
}

#[test]
fn managed_subtitles_require_real_file_directories_and_preserve_chinese() {
    let root = tempdir().unwrap();
    let id = "00000000-0000-0000-0000-000000000001";
    assert!(managed_dir(root.path(), "../outside", true).is_none());
    let other = tempdir().unwrap();
    symlink(other.path(), root.path().join(id)).unwrap();
    assert!(managed_dir(root.path(), id, false).is_none());
    assert!(managed_dir(root.path(), id, true).is_none());
    let dir = managed_dir(root.path(), "00000000-0000-0000-0000-000000000002", true).unwrap();
    let mut status = HashMap::new();
    fs::write(dir.join("en.srt"), "English").unwrap();
    fs::write(dir.join("zh.srt"), "").unwrap();
    symlink(dir.join("en.srt"), dir.join("zh.ass")).unwrap();
    merge_managed(&mut status, "show", &dir);
    assert_eq!(status["show"], "no");
    fs::write(dir.join("zh-Hant.ass"), "中文").unwrap();
    merge_managed(&mut status, "show", &dir);
    assert_eq!(status["show"], "yes");
    fs::remove_file(dir.join("zh-Hant.ass")).unwrap();
    merge_managed(&mut status, "show", &dir);
    assert_eq!(status["show"], "yes");
}

#[test]
fn routes_managed_directory_and_file_events_without_requiring_the_path_to_exist() {
    let root = Path::new("/data/shared/subtitles/active");
    let id = "00000000-0000-0000-0000-000000000001";
    assert_eq!(managed_id(root, &root.join(id)), Some(id));
    assert_eq!(managed_id(root, &root.join(id).join("zh.ass")), Some(id));
    assert_eq!(managed_id(root, &root.join("zh.ass")), None);
    assert_eq!(
        managed_id(root, &Path::new("/data/subtitles").join(id)),
        None
    );
    assert_eq!(managed_id(root, root), None);
}

#[test]
fn simplifies_only_dialogue_and_preserves_style_names_and_times() {
    let head = "Style: 學校\r\nDialogue: 0,0:00:00.00,0:00:01.00,學校,,0,0,0,,{\\fn學校}";
    assert_eq!(
        crate::media::captions::simplified(&format!("{head}歡迎來到學校,謝謝\r\n"), true),
        format!("{head}欢迎来到学校,谢谢\r\n")
    );
    assert_eq!(
        crate::media::captions::simplified("<i>電車</i>\n", false),
        "<i>电车</i>\n"
    );
}

#[test]
fn records_file_and_primary_video_parameters_separately() {
    let mut info = describe(
        &[
            json!({"codec_type":"video","disposition":{"attached_pic":1},"pix_fmt":"rgb24"}),
            json!({"codec_type":"video","avg_frame_rate":"24000/1001","pix_fmt":"yuv420p10le",
               "profile":"Main 10","bit_rate":"7800000"}),
        ],
        120.,
    );
    file_details(
        &mut info,
        &json!({"format_name":"matroska,webm","bit_rate":"8000000"}),
        27025912420,
    );
    assert_eq!(info["fileBytes"], 27025912420u64);
    assert_eq!(info["container"], "matroska,webm");
    assert_eq!(info["frameRate"], "24000/1001");
    assert_eq!(info["pixelFormat"], "yuv420p10le");
    assert_eq!(info["videoProfile"], "Main 10");
    assert_eq!(info["videoBitrate"], 7800000);
    assert_eq!(info["bitrate"], 8000000);
    for rate in ["0/0", "30/0", "0/1", "N/A"] {
        let mut info = describe(
            &[json!({"codec_type":"video","avg_frame_rate":rate,"bit_rate":"N/A"})],
            1.,
        );
        file_details(&mut info, &json!({"bit_rate":"0"}), 1);
        for key in ["bitrate", "videoBitrate", "frameRate", "pixelFormat"] {
            assert!(info.get(key).is_none());
        }
    }
}
