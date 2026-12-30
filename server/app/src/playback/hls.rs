use super::{Http, Session, process, recent};
use crate::infrastructure::telemetry;
use axum::{
    body::Body,
    http::{StatusCode, header},
    response::IntoResponse,
};
use std::{fmt::Write, sync::Arc, time::Duration};
use tokio::{io::AsyncReadExt, sync::Semaphore};
use tokio_stream::StreamExt;
use tokio_util::io::ReaderStream;

pub(super) static ENCODERS: Semaphore = Semaphore::const_new(4);
pub(super) fn playlist(s: &Session) -> axum::response::Response {
    let mut body = String::new();
    let (version, map, ext) = if s.fmp4 {
        (7, "#EXT-X-MAP:URI=\"init.mp4\"\n", "m4s")
    } else {
        (3, "", "ts")
    };
    let mut longest = 1;
    for (i, w) in s.points.windows(2).enumerate() {
        let length = w[1] - w[0];
        longest = longest.max(length.ceil() as u32);
        let _ = writeln!(body, "#EXTINF:{length:.6},\n{i}.{ext}");
    }
    manifest(format!(
        "#EXTM3U\n#EXT-X-VERSION:{version}\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-TARGETDURATION:{longest}\n{map}{body}#EXT-X-ENDLIST\n"
    ))
}

// Transfer accounting wraps the body in a stream and loses its exact size.
// FFmpeg 9.0 reports an I/O error at EOF for chunked VOD playlists.
pub(super) fn manifest(body: String) -> axum::response::Response {
    let length = body.len();
    let mut response = (
        [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")],
        body,
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, length.into());
    response
}

// FFmpeg emits ftyp and moov before the fragments. Read only those two boxes
// so the initialization segment is bounded and media data can still stream.
pub(super) async fn read_init(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
) -> std::io::Result<Vec<u8>> {
    let mut init = Vec::new();
    for kind in [b"ftyp", b"moov"] {
        let mut header = [0; 8];
        reader.read_exact(&mut header).await?;
        let size = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        if &header[4..] != kind || !(8..=1024 * 1024).contains(&size) {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        init.extend_from_slice(&header);
        let offset = init.len();
        init.resize(offset + size - 8, 0);
        reader.read_exact(&mut init[offset..]).await?;
    }
    Ok(init)
}

// Independent AAC encoders each produce a priming frame and round their
// last frame up. Align both ends to the same absolute AAC clock so seeks
// and out-of-order requests produce exactly adjacent packets.
fn aac_filters(start: f64, end: f64) -> (String, String) {
    let boundary = |seconds: f64| (seconds * 48000. / 1024.).round() as i64 * 1024;
    // first_pts uses input samples. Normalize before aligning 44.1 kHz sources.
    let first = boundary(start);
    let last = boundary(end);
    let samples = last - first;
    (
        format!(
            "aresample=48000,aresample=async=1000:first_pts={first},apad=whole_len={samples},atrim=end_sample={samples}"
        ),
        format!("noise=drop='lt(pts,{first})+gte(pts,{last})'"),
    )
}

pub(super) async fn segment(s: Arc<Session>, index: usize, head: bool, init: bool) -> Http {
    let pair = s
        .points
        .get(index..)
        .and_then(|v| v.get(..2))
        .ok_or(StatusCode::NOT_FOUND)?;
    let headers = [(
        header::CONTENT_TYPE,
        if s.fmp4 { "video/mp4" } else { "video/mp2t" },
    )];
    if head {
        return Ok((headers, Body::empty()).into_response());
    }
    if let Some(i) = s.companion
        && !s.companions[i].valid()
    {
        return Err(StatusCode::GONE);
    }
    if !init && let Some(bytes) = recent::RECENT.lock().unwrap().get(&s, index) {
        return Ok((headers, bytes).into_response());
    }
    let slot = ENCODERS
        .try_acquire()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let guard = telemetry::Counter::enter(&telemetry::CHILDREN);
    let start = pair[0];
    // Demuxers can seek one GOP before the requested keyframe. Trim copied
    // packets by presentation time, so adjacent segments never replay a GOP.
    let trim = format!(
        "noise=drop='lt(pts*tb,{})+gte(pts*tb,{})'",
        start - 0.00001,
        pair[1] - 0.00001
    );
    // Keep each HEVC GOP together in decode order. Leading B-frames can
    // precede their keyframe in presentation time but depend on that frame.
    // With delayed moov FFmpeg sees the first packet and accounts for the
    // composition offset itself. Applying setts again shifts video early.
    let video_filter = if s.fmp4 && !s.av1 {
        let mut filter = format!(
            "noise=drop='if(key,st(0,between(pts*tb,{},{})));not(ld(0))'",
            start - 0.00001,
            pair[1] - 0.00001
        );
        if !s.delay_moov {
            filter.push_str(",setts=pts=PTS-STARTPTS+STARTDTS:dts=DTS-STARTPTS+STARTDTS");
        }
        filter
    } else {
        trim.clone()
    };
    let mut cmd = process("ffmpeg");
    let video = s.mode == "video";
    if video {
        cmd.args(["-threads", "4"]);
    }
    let slice = s.input(&mut cmd, start, pair[1], true);
    let mapping = if let Some(index) = s.companion {
        let track = &s.companions[index];
        cmd.args(["-ss", &start.to_string(), "-i", &track.path]);
        "1:a:0".to_owned()
    } else {
        format!("0:a:{}", s.audio)
    };
    cmd.args([
        "-to",
        &pair[1].to_string(),
        // Chapter metadata is returned by the RPC. MP4 muxers otherwise
        // synthesize an extra text track that breaks AVPlayer HLS.
        "-map_chapters",
        "-1",
        "-map",
        "0:V:0",
        "-map",
        &mapping,
        "-c:v",
        if video { "libx264" } else { "copy" },
        "-c:a",
        if video || s.mode == "audio" {
            "aac"
        } else {
            "copy"
        },
    ]);
    if video {
        // Cluster reads include a preceding GOP. Trim before encoding so every
        // independently fetched TS starts with a fresh IDR on the shared clock.
        cmd.args([
            "-vf",
            &format!(
                "trim=start={start}:end={},pad=ceil(iw/2)*2:ceil(ih/2)*2",
                pair[1]
            ),
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-threads:v",
            "4",
            "-pix_fmt",
            "yuv420p",
            "-fps_mode",
            "passthrough",
            "-enc_time_base:v",
            "1:90000",
        ]);
    } else {
        // Filtering encoded packets a second time can discard the first IDR
        // when the encoder rounds its timestamp below the segment boundary.
        cmd.args(["-bsf:v", &video_filter]);
    }
    if video || s.mode == "audio" {
        // Keep the same bitrate and sample clock, but avoid the expensive
        // two-loop quantizer on the latency-sensitive streaming path.
        cmd.args(["-aac_coder", "fast"]);
        let (filter, packets) = aac_filters(start, pair[1]);
        cmd.args([
            "-b:a", "192k", "-ac", "2", "-af", &filter, "-bsf:a", &packets,
        ]);
    } else {
        cmd.args(["-bsf:a", &trim]);
    }
    // Preserve a common presentation clock across independently requested segments.
    cmd.args(["-avoid_negative_ts", "disabled", "-output_ts_offset", "1"]);
    if s.fmp4 {
        // Flush subfragments while encoding audio so the client can download
        // a long GOP before its final packet. HLS boundaries stay keyframes.
        if s.mode == "audio" {
            cmd.args(["-frag_duration", "500000"]);
        }
        if s.vision.is_some() {
            // Preserve the Dolby Vision configuration record in the init segment.
            cmd.args(["-strict", "unofficial"]);
        }
        cmd.args([
            "-tag:v",
            if s.av1 {
                "av01"
            } else if s.vision == Some(5) {
                "dvh1"
            } else {
                "hvc1"
            },
            "-movflags",
            if s.delay_moov {
                // AC-3 and E-AC-3 sample descriptions require the first packet.
                "+empty_moov+delay_moov+default_base_moof+frag_keyframe+frag_discont+skip_trailer"
            } else {
                "+empty_moov+default_base_moof+frag_keyframe+frag_discont+skip_trailer"
            },
            // A shared init cannot carry a different edit list for every open GOP.
            // Keep original decode times in tfdt when delaying the Dolby header.
            "-use_editlist",
            if s.delay_moov { "0" } else { "1" },
            "-f",
            "mp4",
        ]);
    } else {
        // Every independently muxed TS segment restarts its continuity counters.
        cmd.args([
            "-muxdelay",
            "0",
            "-mpegts_flags",
            "+initial_discontinuity",
            "-f",
            "mpegts",
        ]);
    }
    let mut child = cmd
        .arg("pipe:1")
        .spawn()
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    s.feed(&mut child, slice);
    let mut stdout = child.stdout.take().unwrap();
    if s.fmp4 {
        let bytes = tokio::time::timeout(Duration::from_secs(12), read_init(&mut stdout))
            .await
            .map_err(|_| StatusCode::GATEWAY_TIMEOUT)?
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        if init {
            return Ok((headers, bytes).into_response());
        }
    }
    let mut reader = ReaderStream::with_capacity(stdout, 65536);
    let first = tokio::time::timeout(Duration::from_secs(12), reader.next())
        .await
        .ok()
        .flatten()
        .and_then(|r| r.ok())
        .ok_or(StatusCode::BAD_GATEWAY)?;
    // Dropping the HTTP body on a seek drops the process and its permits as well.
    // Forward chunks immediately. Only publish a replay after EOF and a clean exit.
    let stream = futures_util::stream::try_unfold(
        (Some(first), reader, child, Some(Vec::new()), slot, guard),
        move |(first, mut reader, mut child, mut copy, slot, guard)| {
            let session = s.clone();
            async move {
                let chunk = match first {
                    Some(bytes) => bytes,
                    None => match reader.next().await.transpose()? {
                        Some(bytes) => bytes,
                        None => {
                            if !child.wait().await?.success() {
                                return Err(std::io::Error::other("incomplete media segment"));
                            }
                            if let Some(data) = copy {
                                recent::RECENT
                                    .lock()
                                    .unwrap()
                                    .insert(&session, index, data.into());
                            }
                            return Ok(None);
                        }
                    },
                };
                if let Some(data) = &mut copy {
                    if data.len() + chunk.len() <= recent::MAX_SEGMENT {
                        data.extend_from_slice(&chunk);
                    } else {
                        copy = None;
                    }
                }
                Ok(Some((chunk, (None, reader, child, copy, slot, guard))))
            }
        },
    );
    Ok((headers, Body::from_stream(stream)).into_response())
}
