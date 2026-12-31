use crate::media::{files::File, probe::probe};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::HashMap, fs::File as Input, io::Read, os::unix::fs::OpenOptionsExt, path::Path,
    sync::LazyLock,
};
use zip::ZipArchive;

pub(crate) mod reading;

type Index = Result<Vec<Value>, &'static str>;
const MAX_ENTRIES: usize = 20_000;
const MAX_TEXT: u64 = 64 << 20;
const MAX_XML: u64 = 4 << 20;

pub(super) async fn inspect(f: &File, kind: &str) -> (String, String, f64, Vec<Value>, Value) {
    let (problem, technical, seconds, media) = if matches!(kind, "novel" | "comic") {
        (String::new(), String::new(), 0., serde_json::json!({}))
    } else {
        probe(f, kind == "music").await
    };
    if !problem.is_empty() || !crate::library::local_only(kind) {
        return (problem, technical, seconds, vec![], media);
    }
    let path = f.path.clone();
    let music = kind == "music";
    let result = tokio::task::spawn_blocking(move || {
        let p = Path::new(&path);
        if music {
            return tracks(p, seconds);
        }
        let input = open(p)?;
        let ext = p
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if ext == "txt" {
            return chapters(&text(input, MAX_TEXT)?);
        }
        let mut zip = archive(input)?;
        if ext == "epub" {
            spine(&mut zip)
        } else {
            pages(&mut zip)
        }
    })
    .await
    .unwrap_or(Err("索引任务中断"));
    match result {
        Ok(entries) => {
            let n = entries.len();
            let info = match kind {
                "music" => format!("{technical} · {n} 首"),
                "comic" => format!("CBZ · {n} 页"),
                _ => format!(
                    "{} · {n} 节",
                    Path::new(&f.path)
                        .extension()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_uppercase()
                ),
            };
            (String::new(), info, seconds, entries, media)
        }
        Err(reason) => (reason.into(), technical, seconds, vec![], media),
    }
}

fn archive(input: Input) -> Result<ZipArchive<Input>, &'static str> {
    let zip = ZipArchive::new(input).map_err(|_| "无法读取压缩目录")?;
    if zip.len() > MAX_ENTRIES {
        return Err("压缩包条目过多");
    }
    Ok(zip)
}

fn open(p: &Path) -> Result<Input, &'static str> {
    Input::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)
        .ok()
        .filter(|f| f.metadata().is_ok_and(|m| m.is_file()))
        .ok_or("文件不可读")
}

fn text(reader: impl Read, limit: u64) -> Result<String, &'static str> {
    let mut data = vec![];
    reader
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|_| "读取失败")?;
    if data.len() as u64 > limit {
        return Err("文本超过索引上限");
    }
    let (encoding, start) =
        encoding_rs::Encoding::for_bom(&data).unwrap_or((encoding_rs::UTF_8, 0));
    let (s, err) = encoding.decode_without_bom_handling(&data[start..]);
    let s = if err {
        encoding_rs::GB18030
            .decode_without_bom_handling_and_without_replacement(&data)
            .ok_or("无法识别文本编码")?
    } else {
        s
    };
    if s.trim().is_empty() || s.contains('\0') {
        return Err("空文本或二进制内容");
    }
    Ok(s.into_owned())
}

fn tracks(path: &Path, duration: f64) -> Index {
    let Some(cue) = ["cue", "CUE"]
        .map(|e| path.with_extension(e))
        .into_iter()
        .find(|p| p.symlink_metadata().is_ok_and(|m| m.is_file()))
    else {
        return Ok(vec![
            json!({"title":path.file_stem().unwrap_or_default().to_string_lossy(),"startMs":0}),
        ]);
    };
    let raw = text(open(&cue)?, 1 << 20)?;
    parse_cue(
        &raw,
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .as_ref(),
        duration,
    )
}

fn parse_cue(raw: &str, file: &str, duration: f64) -> Index {
    let mut title = None;
    let mut entries = Vec::new();
    let mut last = None;
    let mut files = 0;
    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(command) = parts.next() else {
            continue;
        };
        match command.to_ascii_uppercase().as_str() {
            "FILE" => {
                files += 1;
                let reference = line.trim_start()[4..].trim_start();
                let name = reference
                    .strip_prefix('"')
                    .and_then(|s| s.split_once('"'))
                    .map(|p| p.0)
                    .or_else(|| parts.next());
                if files > 1 || !name.is_some_and(|n| n.eq_ignore_ascii_case(file)) {
                    return Err("CUE 与音频文件不匹配");
                }
            }
            "TRACK" => {
                if title.is_some() || entries.len() >= MAX_ENTRIES {
                    return Err("CUE 曲目缺少起点或过多");
                }
                title = Some(format!("曲目 {}", parts.next().ok_or("CUE 缺少曲号")?));
            }
            "TITLE" if title.is_some() => {
                title = Some(
                    line.trim_start()[5..]
                        .trim()
                        .trim_matches('"')
                        .chars()
                        .take(256)
                        .collect(),
                )
            }
            "INDEX" if parts.next() == Some("01") => {
                let time = parts
                    .next()
                    .ok_or("CUE 时间缺失")?
                    .split(':')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "CUE 时间错误")?;
                let [m, s, f] = time[..] else {
                    return Err("CUE 时间错误");
                };
                let frame = (u64::from(m) * 60 + u64::from(s)) * 75 + u64::from(f);
                if s >= 60
                    || f >= 75
                    || frame as f64 >= duration * 75.
                    || last.is_some_and(|n| frame <= n)
                {
                    return Err("CUE 时间越界或逆序");
                }
                last = Some(frame);
                entries.push(
                    json!({"title":title.take().ok_or("CUE 缺少曲号")?,"startMs":frame*1000/75}),
                );
            }
            _ => {}
        }
    }
    if entries.is_empty() || title.is_some() || files != 1 {
        return Err("CUE 曲目不完整");
    }
    Ok(entries)
}

static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^第[零〇一二三四五六七八九十百千万两0-9０-９]+([卷章节回話话部])").unwrap()
});

enum Heading {
    Volume,
    Chapter,
}

fn heading(line: &str) -> Option<Heading> {
    if line.len() > 300 {
        return None;
    }
    let captures = HEADING.captures(line)?;
    Some(match &captures[1] {
        "卷" | "部" => Heading::Volume,
        _ => Heading::Chapter,
    })
}

fn chapters(s: &str) -> Index {
    let mut volume = "";
    let mut entries = Vec::new();
    for (line_no, line) in s.lines().enumerate() {
        let line = line.trim();
        match heading(line) {
            Some(Heading::Volume) => {
                volume = line;
                continue;
            }
            Some(Heading::Chapter) => {}
            None => continue,
        }
        if entries.len() >= MAX_ENTRIES {
            return Err("章节数量超限");
        }
        entries.push(json!({"title":line,"group":volume,"line":line_no+1}));
    }
    if entries.is_empty() {
        entries.push(json!({"title":"全文","line":1}));
    }
    Ok(entries)
}

fn is_page(path: &Path) -> bool {
    if path
        .iter()
        .any(|part| part.to_string_lossy().starts_with('.') || part == "__MACOSX")
    {
        return false;
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "avif")
}

fn pages(zip: &mut ZipArchive<Input>) -> Index {
    let mut names = Vec::new();
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(|_| "页面目录损坏")?;
        let path = f.enclosed_name().ok_or("压缩包内路径无效")?;
        if f.is_file() && is_page(&path) {
            let name = f.name().map_err(|_| "漫画页无效")?;
            if f.size() == 0 || name.len() > 1024 || name.contains('\0') {
                return Err("漫画页无效");
            }
            names.push(name.into_owned());
        }
    }
    if names.is_empty() {
        return Err("没有找到漫画页");
    }
    names.sort_by_cached_key(|s| natural(s));
    Ok(names.iter().map(|s| json!({"title":s})).collect())
}

fn natural(s: &str) -> String {
    static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new("[0-9]+").unwrap());
    NUM.replace_all(s, |m: &regex::Captures| {
        format!(
            "{:04}{}",
            m[0].trim_start_matches('0').len(),
            m[0].trim_start_matches('0')
        )
    })
    .into_owned()
}

fn spine(zip: &mut ZipArchive<Input>) -> Index {
    let container = text(
        zip.by_name("META-INF/container.xml")
            .map_err(|_| "EPUB 缺少目录")?,
        MAX_XML,
    )?;
    let doc = roxmltree::Document::parse(&container).map_err(|_| "EPUB 目录损坏")?;
    let opf = doc
        .descendants()
        .find(|n| n.has_tag_name("rootfile"))
        .and_then(|n| n.attribute("full-path"))
        .ok_or("EPUB 缺少书目")?;
    let book = text(zip.by_name(opf).map_err(|_| "EPUB 书目不存在")?, MAX_XML)?;
    let package = roxmltree::Document::parse(&book).map_err(|_| "EPUB 书目损坏")?;
    let items: HashMap<_, _> = package
        .descendants()
        .filter(|n| n.has_tag_name("item"))
        .filter_map(|n| Some((n.attribute("id")?, n.attribute("href")?)))
        .collect();
    let mut entries = vec![];
    for n in package
        .descendants()
        .filter(|n| n.has_tag_name("itemref") && n.attribute("linear") != Some("no"))
    {
        let name = items
            .get(n.attribute("idref").unwrap_or_default())
            .ok_or("EPUB 章节索引无效")?;
        if entries.len() >= MAX_ENTRIES || name.len() > 1024 {
            return Err("EPUB 索引过大");
        }
        let path = Path::new(opf).parent().unwrap_or(Path::new("")).join(name);
        let key = path.to_str().ok_or("EPUB 章节路径无效")?;
        if key.len() > 1024 || zip.index_for_name(key).is_none() {
            return Err("EPUB 章节文件缺失");
        }
        entries.push(json!({"title":key}));
    }
    if entries.is_empty() {
        return Err("EPUB 无阅读顺序");
    }
    Ok(entries)
}

#[cfg(test)]
#[path = "../../../../../tests/app/ingestion/scanner/contents/tests.rs"]
mod tests;
