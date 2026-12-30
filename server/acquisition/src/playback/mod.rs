//! Prepare verified archive media in an isolated work directory.
use crate::{Result, delivery, discovery, model::matches, num, rows, s, var};
use ferrous_opencc::{OpenCC, config::BuiltinConfig};
use regex::Regex;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::LazyLock,
    thread,
    time::{Duration, Instant},
};
use tempfile::{TempDir, tempfile};
use unicode_normalization::UnicodeNormalization;

mod disc;
#[cfg(test)]
#[path = "../../tests/unit/playback/tests.rs"]
pub(crate) mod tests;

const BAD: &str = "媒体核验失败，保留原始文件";
const CARD: &str = "片头未能确认目标集，保留原始 DVD";
fn media_io(_: io::Error) -> &'static str {
    BAD
}
pub fn run(cmd: &mut Command, seconds: u64) -> Result<Vec<u8>> {
    run_checked(cmd, seconds, BAD)
}
pub(crate) fn run_checked(
    cmd: &mut Command,
    seconds: u64,
    rejected: &'static str,
) -> Result<Vec<u8>> {
    let (status, out) = execute(cmd, seconds, false)?;
    match status.code() {
        Some(0) => read_output(out),
        Some(1) => Err(rejected),
        _ => Err(BAD),
    }
}

pub(crate) fn diagnostics(cmd: &mut Command, seconds: u64) -> Result<(bool, String)> {
    let (status, out) = execute(cmd, seconds, true)?;
    Ok((
        status.success(),
        String::from_utf8_lossy(&read_output(out)?).into_owned(),
    ))
}

fn execute(cmd: &mut Command, seconds: u64, stderr: bool) -> Result<(ExitStatus, File)> {
    #[cfg(test)]
    tests::configure(cmd);
    let out = tempfile().map_err(media_io)?;
    let capture = out.try_clone().map_err(media_io)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if stderr {
        cmd.stderr(capture);
    } else {
        cmd.stdout(capture);
    }
    let mut child = cmd.spawn().map_err(media_io)?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok((status, out)),
            Ok(None)
                if Instant::now() < deadline
                    && out.metadata().is_ok_and(|m| m.len() < 8_388_608) =>
            {
                thread::sleep(Duration::from_millis(40))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(BAD);
            }
        }
    }
}
fn read_output(mut out: File) -> Result<Vec<u8>> {
    let mut data = vec![];
    out.rewind().map_err(media_io)?;
    out.take(8_388_609)
        .read_to_end(&mut data)
        .map_err(media_io)?;
    if data.len() > 8_388_608 {
        return Err(BAD);
    }
    Ok(data)
}
fn probe(src: &Path, fmt: &str, fields: &str, args: &[&str]) -> Result<Value> {
    let data = run(
        Command::new("ffprobe")
            .args(["-v", "error", "-protocol_whitelist", "file", "-f", fmt])
            .args(args)
            .args(["-show_entries", fields, "-of", "json"])
            .arg(src),
        120,
    )?;
    serde_json::from_slice(&data).map_err(|_| BAD)
}
fn boundary(streams: &[Value]) -> Option<(u64, u64, u64, u64)> {
    let [v, a] = streams else { return None };
    if v["codec_type"] != "video"
        || v["disposition"]["attached_pic"] == 1
        || a["codec_type"] != "audio"
        || a["codec_name"] != "ac3"
        || a["sample_rate"] != "48000"
        || streams
            .iter()
            .any(|r| s(&r["start_time"]).parse::<f64>() != Ok(0.))
    {
        return None;
    }
    let rate = s(&a["bit_rate"]).parse::<u64>().ok()?;
    if !(32000..=640000).contains(&rate)
        || rate % 1000 != 0
        || a["time_base"] != format!("1/{}", rate / 8)
    {
        return None;
    }
    let size = rate / 250;
    let bytes = s(&a["nb_frames"]).parse::<u64>().ok()?;
    let frames = s(&v["nb_frames"]).parse::<u64>().ok()?;
    let count = bytes / size;
    let duration = s(&v["duration"]).parse::<f64>().ok()?;
    (frames > 0
        && duration > 2.
        && duration <= 86400.
        && count >= 3
        && duration * 1000. > (count - 1) as f64 * 32.
        && duration * 1000. <= count as f64 * 32.
        && bytes % size != 0)
        .then_some((frames, count, size, bytes % size))
}
fn avi(src: &Path, target: &Path) -> Result<bool> {
    let header = probe(
        src,
        "avi",
        "stream=codec_name,codec_type,start_time,bit_rate,sample_rate,duration,time_base,nb_frames:stream_disposition=attached_pic",
        &[],
    )?;
    let Some((frames, count, size, tail)) = boundary(rows(&header["streams"])) else {
        return Ok(false);
    };
    let packets = probe(
        src,
        "avi",
        "packet=pts_time,size",
        &[
            "-select_streams",
            "a:0",
            "-read_intervals",
            &format!("{}%+#256", count * 32 / 1000 - 1),
        ],
    )?;
    let packets = rows(&packets["packets"]);
    if !(4..256).contains(&packets.len()) {
        return Ok(false);
    }
    for (i, p) in packets.iter().rev().take(4).enumerate() {
        if s(&p["size"]).parse::<u64>() != Ok(if i == 0 { tail } else { size })
            || s(&p["pts_time"]).parse::<f64>() != Ok((count - i as u64) as f64 * 32. / 1000.)
        {
            return Ok(false);
        }
    }
    run(
        ffmpeg(src, "avi")
            .args([
                "-map",
                "0",
                "-frames:a",
                &count.to_string(),
                "-c",
                "copy",
                "-fflags",
                "+bitexact",
            ])
            .arg(target),
        240,
    )?;
    let d = probe(
        target,
        "matroska",
        "stream=codec_type,nb_read_packets",
        &["-count_packets"],
    )?;
    let [v, a] = rows(&d["streams"]) else {
        return Err(BAD);
    };
    if v["codec_type"] != "video"
        || a["codec_type"] != "audio"
        || s(&v["nb_read_packets"]).parse::<u64>() != Ok(frames)
        || s(&a["nb_read_packets"]).parse::<u64>() != Ok(count)
    {
        return Err(BAD);
    }
    Ok(true)
}
fn ffmpeg(src: &Path, fmt: &str) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-nostdin",
        "-n",
        "-v",
        "error",
        "-xerror",
        "-threads",
        "2",
        "-filter_threads",
        "1",
        "-protocol_whitelist",
        "file",
        "-f",
        fmt,
        "-fflags",
        "+genpts",
        "-i",
    ])
    .arg(src);
    cmd
}
fn clean(text: &str) -> String {
    static CC: LazyLock<OpenCC> =
        LazyLock::new(|| OpenCC::from_config(BuiltinConfig::T2s).expect("embedded T2S"));
    CC.convert(&text.nfkc().collect::<String>())
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn ordinal(text: &str) -> Option<i64> {
    if let Ok(n) = text.parse() {
        return Some(n);
    }
    let mut total = 0;
    let mut current = 0;
    for c in text.replace(['两', '兩'], "二").chars() {
        match c {
            '十' | '百' => {
                total += current.max(1) * if c == '十' { 10 } else { 100 };
                current = 0
            }
            c => current = "零一二三四五六七八九".chars().position(|d| d == c)? as i64,
        }
    }
    Some(total + current)
}
fn card(text: &str, refs: &BTreeMap<String, i64>) -> Option<(i64, bool)> {
    static ORDINAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"第([0-9]{1,4}|[零一二三四五六七八九十百两兩]{1,6})[集话話]").unwrap()
    });
    let full = clean(text);
    let mut found = refs.iter().filter(|(t, _)| full.contains(t.as_str()));
    let (title, &n) = found.next()?;
    if n == 0 || found.next().is_some() {
        return None;
    }
    let mut explicit = false;
    for m in ORDINAL.captures_iter(&full) {
        if ordinal(&m[1])? != n {
            return None;
        }
        explicit = true
    }
    (explicit || text.lines().any(|line| clean(line) == *title)).then_some((n, explicit))
}
fn identify(src: &Path, refs: &BTreeMap<String, i64>, deadline: Instant) -> Result<Option<i64>> {
    let mut seen = vec![];
    for (fps, effect, layout) in [
        (2., ",crop=iw*0.62:ih*0.4,scale=iw:ih*1.5", "6"),
        (0.5, "", "11"),
    ] {
        let images = TempDir::new_in(src.parent().ok_or(BAD)?).map_err(media_io)?;
        run(
            ffmpeg(src, "mpeg")
                .args([
                    "-map",
                    "0:V:0",
                    "-an",
                    "-sn",
                    "-vf",
                    &format!("fps={fps},scale=864:480,format=gray{effect}"),
                    "-frames:v",
                    &format!("{}", (fps * 300.) as usize),
                    "-compression_level",
                    "1",
                    "-threads",
                    "1",
                ])
                .arg(images.path().join("%03d.png")),
            32,
        )?;
        let mut frames: Vec<_> = images
            .path()
            .read_dir()
            .map_err(media_io)?
            .flatten()
            .map(|f| f.path())
            .collect();
        frames.sort_by_key(|p| (p.metadata().map_or(u64::MAX, |m| m.len()), p.clone()));
        for frame in frames.into_iter().take(90) {
            if Instant::now() > deadline {
                return Err("核对片头超时");
            }
            let text = run(
                Command::new("tesseract")
                    .arg(&frame)
                    .args(["stdout", "-l", "chi_sim", "--psm", layout]),
                8,
            )?;
            if let Some((n, explicit)) = card(&String::from_utf8_lossy(&text), refs) {
                let t = (delivery::stem(&frame).parse::<f64>().map_err(|_| BAD)? - 0.5) / fps;
                if seen.iter().any(|&(ep, _)| ep != n) {
                    return Err(CARD);
                }
                if explicit
                    || seen
                        .iter()
                        .any(|&(_, prev): &(i64, f64)| (t - prev).abs() >= 2.)
                {
                    return Ok(Some(n));
                }
                seen.push((n, t))
            }
        }
    }
    Ok(None)
}
fn dvd(src: &Path, target: &Path, show: &Value, n: i64) -> Result<()> {
    if var("VIDEO_DVD_EPISODES") != "1" || show["kind"] != "series" || show["season"] != 1 {
        return Err(CARD);
    }
    let mut refs = BTreeMap::new();
    for (episode, title) in discovery::episode_names(show)? {
        let name = clean(&title);
        if (3..=80).contains(&name.chars().count())
            && !name.chars().all(char::is_numeric)
            && !matches(r"^第[零一二三四五六七八九十百两0-9]+[集话]$", &name)
        {
            refs.entry(name).and_modify(|v| *v = 0).or_insert(episode);
        }
    }
    if !refs.values().any(|&v| v == n) {
        return Err(CARD);
    }
    let file = File::open(src).map_err(media_io)?;
    let disc = disc::parse(&file).ok_or(BAD)?;
    let work = target.parent().ok_or(BAD)?;
    let deadline = Instant::now() + Duration::from_secs(600);
    let mut unique = BTreeSet::new();
    let mut found = None;
    for i in 0..disc.chapters.len() {
        let opening = work.join("opening.mpg");
        disc.extract(&file, i, &opening, true).ok_or(BAD)?;
        if let Some(ep) = identify(&opening, &refs, deadline)? {
            if !unique.insert(ep) {
                return Err(CARD);
            }
            if ep == n {
                found = Some(i)
            }
        }
        fs::remove_file(opening).map_err(media_io)?;
    }
    let i = found.ok_or(CARD)?;
    let path = work.join("chapter.mpg");
    disc.extract(&file, i, &path, false).ok_or(BAD)?;
    run(
        ffmpeg(&path, "mpeg")
            .args([
                "-map",
                "0:V:0",
                "-map",
                "0:a:0",
                "-map_metadata",
                "-1",
                "-c",
                "copy",
                "-fflags",
                "+bitexact",
                "-avoid_negative_ts",
                "make_zero",
            ])
            .arg(target),
        90,
    )?;
    let d = delivery::probe(target)?;
    if (d["duration"].as_f64().ok_or(BAD)? - disc.chapters[i].2).abs() > 2. {
        return Err(BAD);
    }
    Ok(())
}
pub fn prepare(src: &Path, show: &Value, j: &Value) -> Result<Option<(TempDir, PathBuf)>> {
    if !j["_file"].is_object() || !matches!(delivery::ext(src).as_str(), "avi" | "iso") {
        return Ok(None);
    }
    let dir = TempDir::new_in(delivery::root("stage")?).map_err(media_io)?;
    let output = dir.path().join("playback.mkv");
    let version = delivery::identity(src)?;
    if j["_disc"] == true {
        dvd(src, &output, show, num(&j["n"]))?
    } else if !avi(src, &output)? {
        return Ok(None);
    }
    if version != delivery::identity(src)? {
        return Err(BAD);
    }
    Ok(Some((dir, output)))
}
