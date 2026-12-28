use super::{output, tool};
use crate::{
    infrastructure::{db, resources},
    subtitles::Task,
};
use std::path::Path;
use subtitle_core::{
    Work,
    captions::{Review, review_frames},
};

pub(super) async fn review(pool: &db::Db, t: &Task) -> Work<(String, bool)> {
    let temp = tempfile::tempdir_in(db::data()).map_err(|_| "无法创建抽帧目录")?;
    let image = temp.path().join("frame.png");
    let mut review = Review::new(t.duration);
    let limit = review_frames(t.duration);
    for sample in review.samples() {
        let i = sample.number;
        t.update_stage(pool, &format!("画面核查 {i}/{limit}"), i)
            .await?;
        if !t.valid() {
            return Err("抽帧前版本已变化");
        }
        capture_frame(&t.path, &image, sample.time, sample.filter).await?;
        let bytes = recognize_frame(&image).await?;
        let text = String::from_utf8_lossy(&bytes);
        tokio::fs::remove_file(&image)
            .await
            .map_err(|_| "抽帧异常，请重试")?;
        if let Some(detail) = review.record(&sample, &text) {
            if !t.valid() {
                return Err("核查期间文件已变化");
            }
            return Ok((detail, true));
        }
    }
    Ok((review.inconclusive(), false))
}

async fn capture_frame(video: &str, image: &Path, time: f64, filter: &str) -> Work<()> {
    let _guard = resources::background_child(true).await;
    let mut capture = tool("ffmpeg");
    capture
        .args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-protocol_whitelist",
            "file",
        ])
        .args([
            "-ss",
            &time.to_string(),
            "-i",
            video,
            "-map",
            "0:V:0",
            "-frames:v",
            "1",
        ])
        .args(["-vf", filter, "-threads", "1"])
        .arg(image);
    if !capture.status().await.is_ok_and(|s| s.success()) {
        return Err("无法抽取视频帧");
    }
    Ok(())
}

async fn recognize_frame(image: &Path) -> Work<Vec<u8>> {
    // Tesseract's single-block layout can abort on an individual frame.
    let recognize = |mode: &str| {
        let mut ocr = tool("tesseract");
        ocr.env("OMP_THREAD_LIMIT", "1").arg(image).args([
            "stdout",
            "-l",
            "chi_sim+chi_tra",
            "--psm",
            mode,
        ]);
        output(ocr, 65536)
    };
    match recognize("6").await {
        Ok(bytes) => Ok(bytes),
        Err(_) => recognize("11")
            .await
            .map_err(|_| "两种布局均识别失败，请检查 Tesseract 和简繁中文模型"),
    }
}
