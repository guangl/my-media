use super::tracks::{describe, file_details, script_tag};
use super::{elementary_duration, hdr_format, probe_error};
use serde_json::json;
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
fn derives_duration_from_packets_only_for_a_valid_rate() {
    for (rate, expected) in [
        ("24000/1001", Some(1.001)),
        ("0/1", None),
        ("25/0", None),
        ("bad", None),
    ] {
        assert_eq!(
            elementary_duration(&json!({"r_frame_rate":rate,"nb_read_packets":"24"})),
            expected
        );
    }
}

#[test]
fn track_tags() {
    let mut streams = vec![
        json!({"codec_type":"video","disposition":{"attached_pic":1}}),
        json!({"codec_type":"video","width":3840,"height":1600,"color_transfer":"smpte2084","codec_name":"hevc"}),
        json!({"codec_type":"audio","codec_name":"aac","tags":{"language":"zho"}}),
        json!({"codec_type":"subtitle","tags":{"language":"zh-Hant"}}),
    ];
    let info = describe(&streams, 70.);
    assert!(info["mandarin"].is_null());
    assert_eq!(info["resolution"], "4k");
    assert_eq!(info["hdr"], "yes");
    assert_eq!(info["chinese"], "yes");
    streams.push(json!({"codec_type":"audio","codec_name":"flac","tags":{"title":"国语"}}));
    assert_eq!(describe(&streams, 70.)["mandarin"], "yes");
}
#[test]
fn retains_subtitle_flags_without_changing_language_statistics() {
    let streams = [
        json!({"codec_type":"audio","tags":{"language":"jpn"},"disposition":{"comment":1}}),
        json!({"codec_type":"subtitle","tags":{"language":"zho"},"disposition":{"forced":1,"comment":0,"hearing_impaired":0}}),
        json!({"codec_type":"subtitle","tags":{"language":"eng"},"disposition":{"forced":0,"comment":1,"hearing_impaired":1}}),
    ];
    let info = describe(&streams, 10.);
    assert_eq!(info["chinese"], "yes");
    assert!(info["tracks"][0].get("disposition").is_none());
    for i in [1, 2] {
        assert_eq!(info["tracks"][i]["disposition"], streams[i]["disposition"]);
    }
}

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

#[test]
fn recognizes_bilingual_track_scripts() {
    assert_eq!(script_tag("简日"), Some("zh-Hans"));
    assert_eq!(script_tag("繁英"), Some("zh-Hant"));
    assert_eq!(script_tag("English"), None);
    assert_eq!(describe(&[], 0.), json!({}));
}
