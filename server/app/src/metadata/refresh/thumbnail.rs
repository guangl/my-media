use super::Job;
use crate::{db, metrics};

pub(super) async fn frame(job: &Job) -> String {
    if let Some(url) = crate::poster::import(&job.path, &job.claim).await {
        return url;
    }
    if !job.thumbnail.is_empty() && !crate::poster::is_poster(&job.thumbnail) {
        return job.thumbnail.clone();
    }
    let dir = db::data().join("images/catalog");
    let stem = format!("{}-{}", job.id, job.claim);
    let temp = dir.join(format!("{stem}.png")).display().to_string();
    let output = dir.join(format!("{stem}.webp")).display().to_string();
    let ok = metrics::tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-v",
            "error",
            "-threads",
            "1",
            "-protocol_whitelist",
            "file",
            "-i",
            &job.path,
            "-frames:v",
            "1",
            "-filter_threads",
            "1",
            "-vf",
            "scale=640:-2",
            "-threads",
            "1",
            &temp,
        ],
    )
    .await
        && (metrics::tool(
            "vips",
            &["thumbnail", &temp, &format!("{output}[Q=82]"), "480"],
        )
        .await
            || metrics::tool(
                "cwebp",
                &[
                    "-quiet", "-q", "82", "-resize", "480", "0", &temp, "-o", &output,
                ],
            )
            .await
            || metrics::tool(
                "ffmpeg",
                &[
                    "-nostdin",
                    "-v",
                    "error",
                    "-i",
                    &temp,
                    "-vf",
                    "scale=480:-2",
                    "-quality",
                    "82",
                    "-threads",
                    "1",
                    &output,
                ],
            )
            .await);
    let _ = tokio::fs::remove_file(temp).await;
    if ok {
        format!("/images/catalog/{stem}.webp")
    } else {
        String::new()
    }
}
