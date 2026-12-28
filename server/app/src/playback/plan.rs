//! Choose audio and delivery mode without touching the filesystem or session store.
use super::{external_audio::Track, number};
use crate::{
    infrastructure::db::{Result, invalid},
    mymedia::v1::PlaybackRequest,
};
use media_format_core::{Container, audio};
use serde_json::Value;

pub(super) struct Plan<'a> {
    pub video: &'a Value,
    pub audio: usize,
    pub companion: Option<usize>,
    pub silent: bool,
    pub native: bool,
    pub av1: bool,
    pub prepare: bool,
    pub mode: &'static str,
    pub reason: &'static str,
    pub delay_moov: bool,
}

pub(super) fn codec(stream: &Value) -> &str {
    stream["codec_name"].as_str().unwrap_or_default()
}

pub(super) fn select<'a>(
    r: &PlaybackRequest,
    container: Container,
    streams: &'a [Value],
    companions: &[Track],
    av1_hardware: bool,
) -> Result<Plan<'a>> {
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        .ok_or_else(|| invalid("缺少视频"))?;
    if container == Container::Hls {
        if r.download || r.audio != 0 || !matches!(r.mode.as_str(), "" | "auto" | "direct") {
            return Err(invalid("本地 HLS 仅支持在线原始播放"));
        }
        return Ok(Plan {
            video,
            audio: 0,
            companion: None,
            silent: !streams.iter().any(|s| s["codec_type"] == "audio"),
            native: true,
            av1: false,
            prepare: false,
            mode: "direct",
            reason: "本地 HLS 点播",
            delay_moov: false,
        });
    }
    let embedded: Vec<_> = streams
        .iter()
        .filter(|s| s["codec_type"] == "audio")
        .collect();
    let audio = if r.audio == 0 {
        primary_audio(&embedded)
    } else {
        r.audio as usize
    };
    let silent =
        embedded.is_empty() && companions.is_empty() && audio == 0 && container.elementary();
    let companion = audio.checked_sub(embedded.len()).filter(|_| !silent);
    let selected = match companion {
        Some(i) => companions
            .get(i)
            .ok_or_else(|| invalid("没有所选音轨"))?
            .codec
            .as_str(),
        None if silent => "",
        None => codec(embedded[audio]),
    };
    let native = !container.elementary()
        && matches!(
            (codec(video), video["pix_fmt"].as_str()),
            (
                "h264" | "hevc",
                None | Some("yuv420p" | "yuvj420p" | "nv12")
            ) | ("hevc", Some("yuv420p10le" | "p010le" | "yuv420p12le"))
        );
    // AVPlayer can advance the clock without exposing any video for hev1.
    // The HLS muxer and offline MP4 writer both tag copied HEVC as hvc1.
    let retag =
        r.player == "apple" && codec(video) == "hevc" && video["codec_tag_string"] == "hev1";
    let direct = container.apple_direct() && !retag;
    // MP3 works in MPEG-TS, but not in the fragmented MP4 used for HEVC/AV1.
    let fragmented = matches!(codec(video), "hevc" | "av1")
        && (!direct || audio != 0 || companion.is_some() || codec(video) == "av1");
    let compatible =
        audio::apple_copy(selected) && !(r.player == "apple" && fragmented && selected == "mp3");
    // An entire AV1 feature can take longer than the session creation timeout.
    // Encode only the requested GOPs online. Downloads still need one complete MP4.
    let stream_av1 = r.player == "apple"
        && !r.download
        && matches!(r.mode.as_str(), "auto" | "compatible")
        && codec(video) == "av1";
    let av1 = stream_av1
        && av1_hardware
        && r.mode == "auto"
        && matches!(video["pix_fmt"].as_str(), Some("yuv420p" | "yuv420p10le"));
    let prepare = !stream_av1
        && r.player == "apple"
        && (r.mode == "compatible"
            || (r.mode == "auto"
                && (!native
                    || (r.download
                        && (!direct
                            || !compatible
                            || !companions.is_empty()
                            || embedded.iter().any(|s| !audio::apple_copy(codec(s))))))));
    let (mode, reason) = match r.mode.as_str() {
        _ if av1 && compatible => ("remux", "保留 AV1 视频和原音轨"),
        _ if av1 => ("audio", "保留 AV1 视频，仅将音轨转换为 AAC"),
        _ if stream_av1 => ("video", "AV1 按需转换为 H.264 和 AAC"),
        _ if prepare => ("direct", "Apple 兼容 MP4 副本"),
        _ if companion.is_some() && r.player == "apple" => {
            if compatible {
                ("remux", "合并外挂音轨，保留原始音视频流")
            } else {
                ("audio", "合并外挂音轨，仅将音轨转换为 AAC")
            }
        }
        "audio" => ("audio", "指定兼容音轨，视频原样复制"),
        "remux" => ("remux", "指定更换封装，音视频原样复制"),
        "direct" => ("direct", "指定原文件直放"),
        _ if r.player == "mpv" => ("direct", "libmpv 在本机解码原文件"),
        _ if !compatible => ("audio", "音频编码不兼容，仅将音轨转换为 AAC"),
        _ if retag => ("remux", "将 HEVC 标记为 hvc1，保留原始音视频流"),
        _ if !direct || (!r.download && audio != 0) => ("remux", "容器不兼容，保留原始音视频流"),
        _ => ("direct", "设备支持原容器和编码"),
    };
    if !prepare
        && r.download
        && (mode != "direct" || (r.player == "apple" && (!direct || !compatible)))
    {
        return Err(invalid("此版本无法在设备上离线直放，请选择兼容版本"));
    }
    if !stream_av1 && !prepare && !native && (mode != "direct" || r.player == "apple") {
        return Err(invalid("请使用支持原始视频编码的客户端，服务端不转码视频"));
    }

    Ok(Plan {
        video,
        audio,
        companion,
        silent,
        native,
        av1,
        prepare,
        mode,
        reason,
        delay_moov: mode == "remux" && audio::dolby(selected),
    })
}

// Prefer the main dialogue mix. File order breaks ties deterministically.
pub(super) fn primary_audio(streams: &[&Value]) -> usize {
    streams
        .iter()
        .enumerate()
        .max_by_key(|(index, stream)| {
            let flags = &stream["disposition"];
            let title = stream["tags"]["title"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            let auxiliary = [
                "comment",
                "visual_impaired",
                "hearing_impaired",
                "descriptions",
            ]
            .iter()
            .any(|name| flags[*name] == 1)
                || [
                    "commentary",
                    "audio description",
                    "导演评论",
                    "導演評論",
                    "解说",
                    "解說",
                    "口述影像",
                ]
                .iter()
                .any(|label| title.contains(label));
            let language = stream["tags"]["language"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            let chinese = matches!(language.as_str(), "chi" | "zh" | "zho" | "cmn" | "yue");
            (
                !auxiliary,
                flags["default"] == 1,
                chinese,
                flags["original"] == 1,
                number(&stream["channels"]) as u32,
                number(&stream["bit_rate"]) as u64,
                std::cmp::Reverse(*index),
            )
        })
        .map_or(0, |(index, _)| index)
}
