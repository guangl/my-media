use super::Job;
use crate::{
    db,
    metadata::{artwork, source::cover_bytes},
    poster, resources,
};
use reqwest::Url;
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

struct Entry {
    cached: Instant,
    image: Option<(usize, String)>,
}
type Covers = Mutex<HashMap<String, Entry>>;
// Serialize identical requests across episode workers, including failed downloads.
static COVERS: LazyLock<[Covers; 16]> =
    LazyLock::new(|| std::array::from_fn(|_| Mutex::new(HashMap::new())));

pub(super) fn original_url(address: &str) -> Option<String> {
    let mut url = Url::parse(address).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.path();
    let original = match url.host_str()? {
        "image.tmdb.org" => format!(
            "/t/p/original/{}",
            path.strip_prefix("/t/p/")?.split_once('/')?.1
        ),
        "lain.bgm.tv" => format!(
            "/pic/cover/l/{}",
            path.split_once("/pic/cover/")?.1.split_once('/')?.1
        ),
        "static.tvmaze.com" if path.starts_with("/uploads/images/") => {
            path.replace("/medium_portrait/", "/original_untouched/")
        }
        _ => return None,
    };
    url.set_path(&original);
    Some(url.to_string())
}

async fn remote(url: &str, claim: &str) -> Option<(usize, String)> {
    let key = blake3::hash(url.as_bytes()).as_bytes()[0] as usize % COVERS.len();
    let mut cache = COVERS[key].lock().await;
    if let Some(entry) = cache.get(url)
        && entry.cached.elapsed()
            < Duration::from_secs(if entry.image.is_some() { 21600 } else { 300 })
    {
        return entry.image.clone();
    }
    let image = async {
        let bytes = if let Some(name) = url.strip_prefix("https://image.tmdb.org/t/p/original/")
            && crate::providers::valid_artwork("original", name)
        {
            artwork::cached("original", name, false).await?
        } else {
            cover_bytes(url).await?
        };
        let d = imagesize::blob_size(&bytes).ok()?;
        let image = poster::import_cover(bytes, claim).await?;
        Some((d.width.min(d.height), image))
    }
    .await;
    if cache.len() >= 64 {
        cache.clear();
    }
    cache.insert(
        url.to_owned(),
        Entry {
            cached: Instant::now(),
            image: image.clone(),
        },
    );
    image
}

pub(super) async fn best(job: &Job, mut local: String, mut covers: Vec<String>) -> String {
    if job.root.ends_with("/.private-video") || job.provider == "av" {
        return job.fields["poster"]
            .as_str()
            .filter(|s| poster::is_poster(s))
            .map_or(local, str::to_owned);
    }
    if job.locked.iter().any(|key| key == "poster") {
        return job.thumbnail.clone();
    }
    let mut width = poster::cover_width(&local).await;
    if job.thumbnail != local && job.thumbnail.ends_with("-1440-q90-v1.webp") {
        let previous = poster::cover_width(&job.thumbnail).await;
        if previous > width {
            width = previous;
            local = job.thumbnail.clone();
        }
    }
    if width >= 1440 {
        return local;
    }
    if let Some(current) = job.fields["poster"].as_str() {
        covers.push(current.to_owned());
    }
    let mut tried = Vec::new();
    for path in covers.iter().filter(|s| poster::is_poster(s)) {
        let size = poster::cover_width(path).await;
        if size > width {
            width = size;
            local = path.clone();
        }
    }
    for url in covers.iter().filter_map(|s| original_url(s)) {
        if tried.contains(&url) {
            continue;
        }
        if let Some((remote_width, image)) = remote(&url, &job.claim).await
            && remote_width > width
        {
            width = remote_width;
            local = image;
            if width >= 1440 {
                break;
            }
        }
        tried.push(url);
    }
    local
}

pub(super) async fn frame(job: &Job) -> String {
    if !job.root.ends_with("/.private-video")
        && let Some(url) = crate::poster::import(&job.path, &job.root, &job.claim).await
    {
        return url;
    }
    if job.thumbnail.starts_with("/images/catalog/v2-")
        || (!job.thumbnail.is_empty() && !job.thumbnail.starts_with("/images/catalog/"))
    {
        return job.thumbnail.clone();
    }
    let dir = db::data().join("shared/images/catalog");
    let stem = format!("v2-{}-{}", job.id, job.claim);
    let temp = dir.join(format!("{stem}.png")).display().to_string();
    let output = dir.join(format!("{stem}.webp")).display().to_string();
    // Skip opening slates. Short clips and unseekable files can still start at zero.
    let ok = (extract(&job.path, &temp, "24", SAMPLE).await
        || extract(&job.path, &temp, "0", SAMPLE).await
        || extract(&job.path, &temp, "0", "scale=640:-2").await)
        && (resources::tool(
            "vips",
            &["thumbnail", &temp, &format!("{output}[Q=82]"), "480"],
        )
        .await
            || resources::tool(
                "cwebp",
                &[
                    "-quiet", "-q", "82", "-resize", "480", "0", &temp, "-o", &output,
                ],
            )
            .await
            || resources::tool(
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

pub(super) async fn episode_frame(job: &Job) -> Option<String> {
    let temp = db::data()
        .join("shared/images/catalog")
        .join(format!("episode-{}.png", job.claim));
    let path = temp.to_str()?;
    let bytes = if extract(&job.path, path, "90", SAMPLE).await
        || extract(&job.path, path, "24", SAMPLE).await
        || extract(&job.path, path, "0", SAMPLE).await
    {
        tokio::fs::read(&temp).await.ok()
    } else {
        None
    };
    let _ = tokio::fs::remove_file(&temp).await;
    poster::import_bytes(bytes?, &job.claim).await
}

const SAMPLE: &str = "scale=640:-2,blackframe=amount=0:threshold=32,metadata=mode=select:key=lavfi.blackframe.pblack:value=90:function=less";

async fn extract(path: &str, temp: &str, start: &str, filter: &str) -> bool {
    if crate::media::hls::manifest(path) {
        return false;
    }
    let ok = resources::tool(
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
