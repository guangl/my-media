//! Convert physical image ranges into title-relative reads for libdvdread /
//! libbluray. The worker never receives the client token or a network URL.
use super::{BLOCK, Extent, Image, Layout};
use axum::body::Body;
use std::{collections::BTreeMap, env, io, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::Semaphore,
};
use tokio_util::io::ReaderStream;

static READERS: Semaphore = Semaphore::const_new(12);

pub(crate) fn helper() -> io::Result<Command> {
    let path = PathBuf::from(
        env::var_os("MYMEDIA_DISC_HELPER").ok_or_else(|| io::Error::other("no optical worker"))?,
    );
    if !path.is_absolute() {
        return Err(io::Error::other("invalid optical worker"));
    }
    let mut cmd = Command::new(path);
    cmd.kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin");
    for var in [
        "HOME",
        "JAVA_HOME",
        "XDG_CONFIG_HOME",
        "LIBBLURAY_CP",
        "LIBBLURAY_JAVA_HOME",
        "DVDCSS_CACHE",
    ] {
        if let Some(v) = env::var_os(var) {
            cmd.env(var, v);
        }
    }
    Ok(cmd)
}

#[derive(Clone, Debug)]
pub(crate) struct Native {
    title: u32,
    angle: u32,
    dvd: Option<Box<Layout>>,
}

impl Layout {
    pub(super) fn dvd(&mut self, image: &mut Image, set: u32, vobs: &Self) -> Option<()> {
        self.name = format!("VTS_{set:02}");
        if self.length < BLOCK {
            return Some(());
        }
        let prefix = self.range(0, self.length.min(512 * 1024))?.read(image)?;
        // The PES scrambling control flags are outside the encrypted payload.
        let css = prefix.as_chunks::<{ BLOCK as usize }>().0.iter().any(|p| {
            p.starts_with(&[0, 0, 1, 0xba])
                && p[20] & 0x30 != 0
                && p[14..17] == [0, 0, 1]
                && (p[17] == 0xbd || (0xc0..=0xef).contains(&p[17]))
        });
        if !css && env::var_os("MYMEDIA_NATIVE_DVD").as_deref() != Some("1".as_ref()) {
            return Some(());
        }
        let mut physical = BTreeMap::new();
        let mut base = 0;
        for p in &vobs.parts {
            physical.insert(p.start, (base, p.length));
            base += p.length;
        }
        let mut logical = Self::default();
        for part in &self.parts {
            let (&physical_start, &(offset, _)) = physical.range(..=part.start).next_back()?;
            let start = offset + part.start - physical_start;
            if vobs.range(start, part.length)?.parts != [*part] {
                return None;
            }
            logical.append(
                &Extent {
                    start,
                    length: part.length,
                }
                .into(),
            )?;
        }
        self.native = Some(Native {
            title: set,
            angle: 1,
            dvd: Some(Box::new(logical)),
        });
        Some(())
    }
    pub(super) fn bluray(&mut self, protected: bool, angle: u32) -> Option<()> {
        if protected || env::var_os("MYMEDIA_NATIVE_BD").as_deref() == Some("1".as_ref()) {
            self.native = Some(Native {
                title: self.name.strip_suffix(".MPLS")?.parse().ok()?,
                angle,
                dvd: None,
            });
        }
        Some(())
    }
}

impl Native {
    pub(crate) async fn stream(&self, path: &str, start: u64, length: u64) -> io::Result<Body> {
        let permit = tokio::time::timeout(Duration::from_secs(3), READERS.acquire())
            .await?
            .map_err(io::Error::other)?;
        let mut child = helper()?
            .arg("read")
            .arg(if self.dvd.is_some() { "dvd" } else { "bd" })
            .arg(path)
            .arg(self.title.to_string())
            .arg(self.angle.to_string())
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let ranges = if let Some(vob) = &self.dvd {
            vob.range(start, length)
                .ok_or_else(|| io::Error::other("bad optical range"))?
                .parts
        } else {
            vec![Extent { start, length }]
        };
        let (mut tx, rx) = tokio::io::duplex(256 * 1024);
        // Do not send a successful HTTP status until the native reader has
        // produced bytes. A missing provider must not look like an empty title.
        let (started, ready) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _permit = permit;
            let write = async move {
                for p in ranges {
                    stdin
                        .write_all(format!("{} {}\n", p.start, p.length).as_bytes())
                        .await?;
                }
                io::Result::Ok(())
            };
            let read = async {
                let mut bytes = vec![0; 128 * 1024];
                let mut started = Some(started);
                let mut left = length;
                while left > 0 {
                    let len =
                        tokio::time::timeout(Duration::from_secs(20), stdout.read(&mut bytes))
                            .await??;
                    if len == 0 || len as u64 > left {
                        return Err(io::Error::other("optical short read"));
                    }
                    if let Some(signal) = started.take() {
                        let _ = signal.send(());
                    }
                    tx.write_all(&bytes[..len]).await?;
                    left -= len as u64;
                }
                io::Result::Ok(())
            };
            if tokio::try_join!(write, read).is_ok() {
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            }
        });
        ready
            .await
            .map_err(|_| io::Error::other("optical reader unavailable"))?;
        Ok(Body::from_stream(ReaderStream::new(rx)))
    }
}
