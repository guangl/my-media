use super::{MAX_BYTES, collect};
use crate::playback::{Session, process};
use axum::http::StatusCode;

pub(super) async fn render(
    session: &Session,
    index: usize,
    start: u32,
) -> Result<Vec<u8>, StatusCode> {
    let mut cmd = process("ffmpeg");
    let end = u64::from(start) + 16;
    let slice = session.input(&mut cmd, start.into(), end as f64, false);
    cmd.args(["-t", "16"]);
    cmd.args([
        "-filter_complex",
        &format!("[0:s:{index}]fps=2:start_time=0,scale=960:-2,format=rgba"),
        "-frames:v",
        "32",
        "-c:v",
        "png",
        "-threads",
        "1",
        "-f",
        "image2pipe",
    ]);
    collect(cmd, Some((session, slice)), MAX_BYTES).await
}
