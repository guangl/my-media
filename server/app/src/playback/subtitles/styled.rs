use super::{MAX_BYTES, collect};
use crate::playback::{Session, process};
use axum::http::StatusCode;

// Keep subtitle timing, script headers, override tags and embedded fonts.
// Never pass a media filename to the filter parser or render the video itself.
pub(super) async fn render(
    session: &Session,
    index: usize,
    start: u32,
) -> Result<Vec<u8>, StatusCode> {
    let dir = tempfile::tempdir().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let fonts = dir.path().join("fonts");
    tokio::fs::create_dir(&fonts)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut extract = process("ffmpeg");
    // Mapping attachments as output streams makes FFmpeg wait for packets that
    // never arrive and scan to EOF. Dump only the font headers at input open.
    for i in &session.fonts {
        extract
            .arg(format!("-dump_attachment:t:{i}"))
            .arg(fonts.join(i.to_string()));
    }
    let slice = session.input(
        &mut extract,
        start.saturating_sub(16).into(),
        f64::from(start) + 16.,
        true,
    );
    extract.args([
        "-to",
        &(u64::from(start) + 16).to_string(),
        "-map",
        &format!("0:s:{index}"),
        "-map_chapters",
        "-1",
        "-c",
        "copy",
        "-avoid_negative_ts",
        "disabled",
        "-f",
        "matroska",
    ]);
    let track = collect(extract, Some((session, slice)), 32 << 20).await?;
    tokio::fs::write(dir.path().join("track.mkv"), track)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (w, h) = session.canvas;
    let ratio = (w as f64 / h.max(1) as f64).clamp(0.25, 4.);
    let width = (960f64.min(960. * ratio) / 2.).round() as u32 * 2;
    let height = (width as f64 / ratio / 2.).round() as u32 * 2;
    let mut render = process("ffmpeg");
    render.env("XDG_CACHE_HOME", crate::infrastructure::db::data().join("cache")).current_dir(dir.path()).args([
        "-f",
        "lavfi",
        "-i",
        &format!("color=c=black@0:s={width}x{height}:r=8,format=rgba"),
        "-vf",
        &format!("setpts=PTS+{start}/TB,subtitles=track.mkv:fontsdir=fonts:alpha=1,setpts=PTS-STARTPTS"),
    ]);
    styled_png_output(&mut render);
    collect(render, None, MAX_BYTES).await
}

// image2pipe can default to 25 fps after setpts. Keep the 128 frames
// aligned with the client's 16-second window even when cues are sparse.
pub(in crate::playback) fn styled_png_output(cmd: &mut tokio::process::Command) {
    cmd.args([
        "-r",
        "8",
        "-frames:v",
        "128",
        "-c:v",
        "png",
        "-compression_level",
        "1",
        "-threads",
        "4",
        "-f",
        "image2pipe",
    ]);
}
