use super::{Container, Subtitle, audio};
use std::path::Path;

#[test]
fn probes_override_misleading_names_without_granting_unrecognized_formats_direct_play() {
    for (ext, probe, mime) in [
        ("MP4", "mov,mp4,m4a,3gp,3g2,mj2", "video/mp4"),
        ("MOV", "mov", "video/quicktime"),
        ("MKV", "matroska,webm", "video/x-matroska"),
        ("webm", "matroska,webm", "video/webm"),
        ("m2ts", "mpegts", "video/mp2t"),
        ("vob", "mpeg", "video/mpeg"),
        ("avi", "avi", "video/x-msvideo"),
        ("flv", "flv", "video/x-flv"),
        ("wmv", "asf", "video/x-ms-wmv"),
        ("M2V", "mpegvideo", "video/mpeg"),
        ("h264", "h264", "video/h264"),
        ("hevc", "hevc", "video/h265"),
        ("iso", "mpegts", "application/octet-stream"),
        ("m3u8", "hls", "application/vnd.apple.mpegurl"),
    ] {
        let container = Container::extension(ext);
        assert_eq!(container.detected(Some(probe)), container);
        assert_eq!(container.mime(), mime);
    }
    assert_eq!(
        Container::Mp4.detected(Some("matroska,webm")),
        Container::Matroska
    );
    assert_eq!(
        Container::Matroska.detected(Some("mov,mp4")),
        Container::Mp4
    );
    assert!(!Container::Mp4.detected(Some("unknown")).apple_direct());
    assert_eq!(Container::Mp4.detected(None), Container::Mp4);
    assert!(audio::companion("dts") && !audio::apple_copy("dts"));
    assert!(audio::music("flac") && !audio::music("aac"));
}

#[test]
fn caption_sources_keep_text_bitmap_and_container_operations_separate() {
    for (name, codec, demuxer, export) in [
        ("x.SRT", "subrip", "srt", "srt"),
        ("x.Vtt", "webvtt", "webvtt", "srt"),
        ("x.ssa", "ass", "ass", "ass"),
        ("x.ASS", "ssa", "ass", "ass"),
    ] {
        let kind = Subtitle::path(Path::new(name)).unwrap();
        assert_eq!(Some(kind), Subtitle::codec(codec));
        assert_eq!(kind.demuxer(), Some(demuxer));
        assert_eq!(kind.export().unwrap().0, export);
        assert!(kind.text() && !kind.large());
    }
    assert_eq!(Subtitle::codec("mov_text"), Some(Subtitle::EmbeddedText));
    assert_eq!(
        Subtitle::codec("hdmv_pgs_subtitle").unwrap().export(),
        Some(("sup", "copy"))
    );
    assert_eq!(Subtitle::codec("dvd_subtitle").unwrap().export(), None);
    for file in ["x.idx", "x.sub", "x.mks", "x.SUP"] {
        let format = Subtitle::path(Path::new(file)).unwrap();
        assert!(!format.text() && format.demuxer().is_none());
    }
    assert_eq!(Subtitle::codec("unknown"), None);
    assert_eq!(Subtitle::path(Path::new("x.zip")), None);
}

#[test]
fn attachment_keeps_the_original_format_where_possible() {
    for (codec, format, extension) in [
        ("microdvd", "srt", "srt"),
        ("dvb_subtitle", "matroska", "mks"),
        ("subrip", "srt", "srt"),
        ("ass", "ass", "ass"),
        ("webvtt", "webvtt", "vtt"),
        ("hdmv_pgs_subtitle", "sup", "sup"),
        ("dvd_subtitle", "matroska", "mks"),
    ] {
        assert_eq!(Subtitle::attachment(codec), Some((format, extension)));
    }
    assert_eq!(Subtitle::attachment("unknown"), None);
    assert!(Container::path("raw.265").elementary());
    assert!(Container::path("a.mov").apple_direct());
    assert!(audio::apple_copy("eac3"));
}
