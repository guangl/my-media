//! Local, self-contained HLS VOD. Only generated session-relative URLs leave the server.
use super::{files::File, version};
use media_format_core::Container;
use std::{collections::HashSet, fs, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

mod parse;
#[cfg(test)]
#[path = "../../../../tests/app/media/hls/tests.rs"]
mod tests;

pub(crate) fn manifest(path: &str) -> bool {
    Container::path(path) == Container::Hls
}

pub(crate) struct Playlist {
    pub(crate) segments: Vec<File>,
    pub(crate) init: Option<File>,
    pub(crate) body: String,
    pub(crate) duration: f64,
    pub(crate) bytes: u64,
    members: HashSet<String>,
}

fn read(path: &Path) -> Option<String> {
    const LIMIT: u64 = 2 << 20;
    let mut text = String::new();
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    file.take(LIMIT + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= LIMIT).then_some(text)
}

impl Playlist {
    pub(crate) fn load(path: &Path) -> Option<Self> {
        let text = read(path)?;
        let mut remaining = 32768;
        let variants = parse::variants(path, &text)?;
        if variants.is_empty() {
            return parse::media(path, &text, &mut remaining);
        }
        let mut best = None;
        let mut members = HashSet::new();
        for (_, variant) in variants {
            let file = Path::new(&variant.path);
            let mut playlist = parse::media(file, &read(file)?, &mut remaining)?;
            members.insert(variant.path);
            members.extend(playlist.members.drain());
            best = Some(playlist);
        }
        let mut best = best?;
        best.members = members;
        Some(best)
    }

    pub(crate) async fn open(path: &str) -> Option<Self> {
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || Self::load(Path::new(&path)))
            .await
            .ok()?
    }

    pub(crate) fn stamp(&self) -> String {
        let mut hash = blake3::Hasher::new();
        hash.update(self.body.as_bytes());
        for part in self.init.iter().chain(&self.segments) {
            hash.update(part.path.as_bytes())
                .update(&[0])
                .update(part.version.as_bytes())
                .update(&[0]);
        }
        hash.finalize().to_hex().to_string()
    }

    pub(crate) fn resource(&self, name: &str) -> Option<&File> {
        if name == "init.mp4" {
            return self.init.as_ref();
        }
        let suffix = if self.init.is_some() { ".m4s" } else { ".ts" };
        let index = name.strip_suffix(suffix)?.parse::<usize>().ok()?;
        self.segments.get(index)
    }
}

pub(super) fn group(files: &mut Vec<File>, min: u64) {
    let mut members = HashSet::new();
    for file in files.iter_mut().filter(|f| manifest(&f.path)) {
        if let Some(playlist) = Playlist::load(Path::new(&file.path)) {
            file.bytes = playlist.bytes;
            file.version.push_str(&format!(":hls:{}", playlist.stamp()));
            members.extend(playlist.members);
        }
    }
    files.retain(|f| !members.contains(&f.path) && (!manifest(&f.path) || f.bytes >= min));
}

fn resolve(parent: &Path, uri: &str, extensions: &[&str]) -> Option<File> {
    // Do not accept schemes, path traversal, hidden entries, aliases or symlinks.
    if uri.is_empty()
        || uri.len() > 4096
        || uri.contains([':', '?', '#', '\\', '%'])
        || uri.chars().any(char::is_control)
        || uri.split('/').any(|p| p.is_empty() || p.starts_with('.'))
    {
        return None;
    }
    let parent = parent.parent()?;
    let path = parent.join(uri);
    // A playlist must not bypass an ignored subtree of the library.
    if path
        .ancestors()
        .skip(1)
        .take_while(|p| *p != parent)
        .any(|p| p.join(".ignore").try_exists().unwrap_or(true))
    {
        return None;
    }
    if !extensions.contains(&path.extension()?.to_str()?.to_ascii_lowercase().as_str())
        || path.canonicalize().ok()? != path
    {
        return None;
    }
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    Some(File {
        path: path.to_str()?.to_owned(),
        bytes: meta.len(),
        version: version(&meta),
    })
}
