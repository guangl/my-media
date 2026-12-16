use super::Job;
use crate::{db, metrics};

pub(super) async fn frame(job: &Job) -> String {
    if let Some(url) = crate::poster::import(&job.path, &job.claim).await {
        return url;
    }
    if job.thumbnail.starts_with("/images/catalog/v2-")
        || (!job.thumbnail.is_empty()
            && !job.thumbnail.starts_with("/images/catalog/")
            && !crate::poster::is_poster(&job.thumbnail))
    {
        return job.thumbnail.clone();
    }
    let dir = db::data().join("images/catalog");
    let stem = format!("v2-{}-{}", job.id, job.claim);
    let temp = dir.join(format!("{stem}.png")).display().to_string();
    let output = dir.join(format!("{stem}.webp")).display().to_string();
    // Skip opening slates. Short clips and unseekable files can still start at zero.
    let ok = (extract(&job.path, &temp, "24", SAMPLE).await
        || extract(&job.path, &temp, "0", SAMPLE).await
        || extract(&job.path, &temp, "0", "scale=640:-2").await)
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
    } else if job.thumbnail.starts_with("/images/catalog/") {
        job.thumbnail.clone()
    } else {
        String::new()
    }
}

const SAMPLE: &str = "scale=640:-2,blackframe=amount=0:threshold=32,metadata=mode=select:key=lavfi.blackframe.pblack:value=90:function=less";

async fn extract(path: &str, temp: &str, start: &str, filter: &str) -> bool {
    let ok = metrics::tool(
        "ffmpeg",
        &[
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-threads",
            "1",
            "-protocol_whitelist",
            "file",
            "-ss",
            start,
            "-t",
            "4",
            "-i",
            path,
            "-map",
            "0:V:0",
            "-frames:v",
            "1",
            "-filter_threads",
            "1",
            "-vf",
            filter,
            "-threads",
            "1",
            temp,
        ],
    )
    .await;
    // FFmpeg can return success without writing a frame when the seek is past EOF.
    ok && tokio::fs::metadata(temp)
        .await
        .is_ok_and(|file| file.len() > 0)
}
