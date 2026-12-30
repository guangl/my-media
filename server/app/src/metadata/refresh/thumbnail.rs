use crate::{
    infrastructure::db,
    infrastructure::resources,
    library::poster,
    metadata::{artwork, endpoint},
};
use metadata_providers::artwork::{cover, tmdb_parts};
use metadata_providers::refresh::{
    Job,
    workflow::{Image, Images},
};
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
        let bytes = if let Some((size, name)) = tmdb_parts(url) {
            artwork::cached(size, name, false).await?
        } else {
            cover(Some(&endpoint().ok()?), url).await?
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

pub(super) struct Artwork<'a> {
    pub id: &'a str,
    pub claim: &'a str,
}
impl Images for Artwork<'_> {
    async fn local(&self, job: &Job, kind: Image) -> Option<String> {
        match kind {
            Image::Poster => poster::import(&job.path, &job.root, self.claim).await,
            Image::Backdrop => poster::backdrop(&job.path, &job.root, self.claim).await,
            Image::Logo => poster::logo(&job.path, &job.root, self.claim).await,
            Image::Still => poster::still(&job.path, self.claim).await,
        }
    }
    async fn remote(&self, url: &str) -> Option<(usize, String)> {
        remote(url, self.claim).await
    }
    async fn width(&self, url: &str) -> usize {
        poster::cover_width(url).await
    }
    async fn size(&self, url: &str) -> (usize, usize) {
        poster::cover_size(url).await
    }
    fn is_poster(&self, url: &str) -> bool {
        poster::is_poster(url)
    }
    async fn frame(&self, job: &Job, previous: &str) -> String {
        if let Some(url) = crate::library::poster::import(&job.path, &job.root, self.claim).await {
            return url;
        }
        if previous.starts_with("/images/catalog/v2-")
            || (!previous.is_empty() && !previous.starts_with("/images/catalog/"))
        {
            return previous.to_owned();
        }
        let dir = db::data().join("shared/images/catalog");
        let stem = format!("v2-{}-{}", self.id, self.claim);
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
        } else if previous.starts_with("/images/catalog/") {
            previous.to_owned()
        } else {
            String::new()
        }
    }

    async fn episode_frame(&self, job: &Job) -> Option<String> {
        let temp = db::data()
            .join("shared/images/catalog")
            .join(format!("episode-{}.png", self.claim));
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
        poster::import_bytes(bytes?, self.claim).await
    }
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
