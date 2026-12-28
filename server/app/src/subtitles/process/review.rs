use super::{output, tool};
use crate::{db, media, resources, subtitles::Task};
use std::collections::HashSet;
use subtitle_core::Work;

// Require changing dialogue, not just Han characters shared with Japanese.
// Keep four-character fragments in memory only for this review.
#[derive(Default)]
pub(in crate::subtitles) struct Dialogue {
    fragments: HashSet<[char; 4]>,
    times: Vec<f64>,
}

impl Dialogue {
    pub(in crate::subtitles) fn observe(&mut self, text: &str) -> bool {
        const MARKERS: &str = "你妳我他她们們这這哪么麼吗嗎吧呢啊没沒让讓还還说說怎谁誰";
        const WORDS: &[&str] = &[
            "觉得", "覺得", "就是", "不是", "可以", "那個", "那个", "的话", "的話", "真的", "实在",
            "實在", "不要", "已经", "已經", "毕竟", "畢竟", "一起", "到底", "居然",
        ];
        const COMMON: &str = "的了是不就要也很都在有去来來能太会會给給把个個好可真到看吃";
        for line in text.lines() {
            let han: String = line.chars().filter(|c| ('一'..='鿿').contains(c)).collect();
            if !(5..=32).contains(&han.chars().count())
                || line.chars().any(|c| {
                    ('ぁ'..='ヿ').contains(&c) || c.is_ascii_alphabetic() || "|/[]()".contains(c)
                })
                || (!han.contains(|c| MARKERS.contains(c))
                    && !WORDS.iter().any(|word| han.contains(word)))
                || han
                    .chars()
                    .filter(|c| MARKERS.contains(*c) || COMMON.contains(*c))
                    .count()
                    < 2
            {
                continue;
            }
            // Ignore repeated overlays even if OCR changes a prefix or suffix.
            let chars: Vec<_> = han.chars().collect();
            if chars.iter().all(|c| *c == chars[0])
                || chars
                    .array_windows::<4>()
                    .any(|w| self.fragments.contains(w))
            {
                continue;
            }
            self.fragments.extend(chars.array_windows::<4>().copied());
            return true;
        }
        false
    }

    pub(super) fn confirm(&mut self, text: &str, time: f64, duration: f64) -> bool {
        // Remember all lines in a caption block, even in an already confirmed
        // section. A repeated multi-line overlay must not vote once per line.
        let mut fresh = false;
        for line in text.lines().take(12) {
            fresh |= self.observe(line);
        }
        let third = |at: f64| (at * 3. / duration) as usize;
        if fresh
            && (media::captions::review_frames(duration) == 6
                || !self.times.iter().any(|at| third(*at) == third(time)))
        {
            self.times.push(time);
        }
        self.times.len() == 3
    }
}

pub(super) fn sample_time(duration: f64, frame: usize) -> f64 {
    let slot = (frame - 1) % 6;
    // The original six timestamps and offsets are unchanged. Long videos
    // visit each third first so clear dialogue can still finish in three frames.
    let position = if media::captions::review_frames(duration) > 6 {
        [1, 3, 5, 2, 4, 6][slot]
    } else {
        slot + 1
    };
    let offset = [0., 0.5, -0.25, 0.25, -0.125, 0.375][(frame - 1) / 6];
    duration * (position as f64 + offset) / 7.
}

pub(super) async fn review(pool: &db::Db, t: &Task) -> Work<(String, bool)> {
    let temp = tempfile::tempdir_in(db::data()).map_err(|_| "无法创建抽帧目录")?;
    let image = temp.path().join("frame.png");
    let mut hits = Vec::new();
    let mut dialogue = Dialogue::default();
    let limit = media::captions::review_frames(t.duration);
    for i in 1..=limit {
        t.update_stage(pool, &format!("画面核查 {i}/{limit}"), i)
            .await?;
        if !t.valid() {
            return Err("抽帧前版本已变化");
        }
        // After the initial passes, check a wider region at new timestamps
        // for raised or bilingual subtitles. Never infer absence from silence.
        let time = sample_time(t.duration, i);
        let _guard = resources::background_child(true).await;
        let mut capture = tool("ffmpeg");
        // Stack luminance and a red-ink mask for coloured text on light backgrounds.
        // Even a short clip needs three wide samples to confirm three distinct lines.
        let filter = if i <= limit - (limit / 3).max(3) {
            concat!(
                "crop=iw*0.78:ih*0.095:iw*0.11:ih*0.89,scale=1280:180:force_original_aspect_ratio=decrease,",
                "format=yuv444p,split[a][b];[a]extractplanes=y[y];",
                "[b]extractplanes=v,lut=y='if(gt(val,162),0,255)'[v];[y][v]vstack"
            )
        } else {
            "crop=iw:ih/4:0:ih-oh,scale=1280:400:force_original_aspect_ratio=decrease,format=gray"
        };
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
                &t.path,
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
            ])
            .args(["-vf", filter, "-threads", "1"])
            .arg(&image);
        if !capture.status().await.is_ok_and(|s| s.success()) {
            return Err("无法抽取视频帧");
        }
        drop(_guard);
        // Tesseract's single-block layout can abort on an individual frame.
        let recognize = |mode: &str| {
            let mut ocr = tool("tesseract");
            ocr.env("OMP_THREAD_LIMIT", "1").arg(&image).args([
                "stdout",
                "-l",
                "chi_sim+chi_tra",
                "--psm",
                mode,
            ]);
            output(ocr, 65536)
        };
        let bytes = match recognize("6").await {
            Ok(bytes) => bytes,
            Err(_) => recognize("11")
                .await
                .map_err(|_| "两种布局均识别失败，请检查 Tesseract 和简繁中文模型")?,
        };
        let text = String::from_utf8_lossy(&bytes);
        let confirmed = dialogue.confirm(&text, time, t.duration);
        if text
            .chars()
            .filter(|ch| ('\u{3400}'..='\u{9fff}').contains(ch))
            .count()
            >= 3
        {
            hits.push(time);
        }
        tokio::fs::remove_file(&image)
            .await
            .map_err(|_| "抽帧异常，请重试")?;
        if confirmed {
            if !t.valid() {
                return Err("核查期间文件已变化");
            }
            let finding = if limit > 6 {
                "前、中、后三段均识别到不同的中文对白"
            } else {
                "识别到 3 处不同的中文对白"
            };
            return Ok((
                format!("抽样 {i} 帧，{finding} · {}", times(&mut dialogue.times)),
                true,
            ));
        }
    }
    let detail = if hits.is_empty() {
        format!("抽样 {limit} 帧，未检出中文硬字幕")
    } else {
        let reason = if limit > 6 {
            "未能在前、中、后三段都确认不同的中文对白"
        } else {
            "未识别到足够的中文对白"
        };
        format!(
            "抽样 {limit} 帧，存在疑似汉字，{reason} · {}",
            times(&mut hits)
        )
    };
    Ok((detail, false))
}

fn times(values: &mut [f64]) -> String {
    values.sort_unstable_by(f64::total_cmp);
    values
        .iter()
        .map(|time| format!("{time:.1} 秒"))
        .collect::<Vec<_>>()
        .join("、")
}
