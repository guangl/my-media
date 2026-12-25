use std::fmt::Write;

pub type Work<T> = Result<T, &'static str>;
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

fn timestamp(s: &str) -> Option<i64> {
    let (h, rest) = s.split_once(':')?;
    let (m, rest) = rest.split_once(':')?;
    let (sec, ms) = rest.split_once([',', '.'])?;
    if ms.len() != 3
        || ![h, m, sec, ms]
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let h = h.parse::<i64>().ok()?;
    let m = m.parse::<i64>().ok()?;
    let sec = sec.parse::<i64>().ok()?;
    let ms = ms.parse::<i64>().ok()?;
    (h <= 24 && m < 60 && sec < 60).then(|| (((h * 60 + m) * 60 + sec) * 1000) + ms)
}

pub fn parse(bytes: &[u8]) -> Work<Vec<Cue>> {
    let bad = "SRT 字幕时间、顺序或内容无效";
    let raw = std::str::from_utf8(bytes)
        .map_err(|_| "需要 UTF-8 字幕")?
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n");
    let mut cues = Vec::new();
    let mut last = 0;
    for block in raw.split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
        let mut lines = block.lines();
        lines
            .next()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .ok_or(bad)?;
        let (a, b) = lines.next().and_then(|s| s.split_once("-->")).ok_or(bad)?;
        let start = timestamp(a.trim()).ok_or(bad)?;
        let end = timestamp(b.split_whitespace().next().ok_or(bad)?).ok_or(bad)?;
        let text = lines.collect::<Vec<_>>().join(" ");
        if start < last
            || start >= end
            || text.trim().is_empty()
            || text.len() > 4000
            || text.contains(['\0', '\r'])
            || text.contains("-->")
            || cues.len() >= 10000
        {
            return Err(bad);
        }
        last = start;
        cues.push(Cue { start, end, text });
    }
    if cues.is_empty() {
        return Err("字幕为空");
    }
    Ok(cues)
}

fn clock(ms: i64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

pub fn render(cues: &[Cue], duration: f64, offset: i64) -> Work<String> {
    if !cues.iter().any(|c| {
        c.text
            .chars()
            .any(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch))
    }) {
        return Err("未检测到中文文本，已停止写入");
    }
    let mut result = String::new();
    for (idx, c) in cues.iter().enumerate() {
        if c.start + offset < 0 || c.end + offset > (duration * 1000.).round() as i64 + 250 {
            return Err("字幕时间超出视频范围，请检查版本");
        }
        writeln!(
            &mut result,
            "{}\n{} --> {}\n{}\n",
            idx + 1,
            clock(c.start + offset),
            clock(c.end + offset),
            c.text
        )
        .unwrap();
        if result.len() > 4 * 1024 * 1024 {
            return Err("字幕过大");
        }
    }
    Ok(result)
}

// Compare 100 ms audio energy with subtitle activity for a bounded constant
// offset. A broad or ambiguous peak must not shift an already synced track.
pub fn align(cues: &[Cue], pcm: &[u8]) -> i64 {
    let energy: Vec<f64> = pcm
        .as_chunks::<1600>()
        .0
        .iter()
        .map(|chunk| {
            let power = chunk
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| f64::from(i16::from_le_bytes(*pair)).powi(2))
                .sum::<f64>()
                / 800.;
            (1. + power).ln()
        })
        .collect();
    if cues.len() < 3 || energy.len() < 30 {
        return 0;
    }
    let mut activity = vec![false; energy.len()];
    for cue in cues {
        let start = (cue.start / 100) as usize;
        let end = (cue.end / 100) as usize;
        if end <= energy.len() {
            activity[start..end].fill(true);
        }
    }
    let indexes: Vec<_> = activity
        .iter()
        .enumerate()
        .filter_map(|(i, &v)| v.then_some(i as i64))
        .collect();
    if indexes.len() < 12 || indexes.len() * 10 >= energy.len() * 9 {
        return 0;
    }
    let mut scores = Vec::new();
    for lag in -100i64..=100 {
        if cues[0].start + lag * 100 < 0 {
            continue;
        }
        let score = indexes
            .iter()
            .map(|&i| energy.get((i + lag) as usize).copied().unwrap_or_default())
            .sum::<f64>()
            / indexes.len() as f64;
        scores.push((lag, score));
    }
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (lag, best) = scores[0];
    let next = scores
        .iter()
        .filter(|(i, _)| (i - lag).abs() > 3 || *i == 0)
        .map(|v| v.1)
        .next()
        .unwrap_or(best);
    if best - next > 0.7 { lag * 100 } else { 0 }
}

#[cfg(test)]
mod tests;
