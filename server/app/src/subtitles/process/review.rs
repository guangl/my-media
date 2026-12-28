use super::{output, tool};
use crate::{db, media, resources, subtitles::Task};
use subtitle_core::Work;

// Require changing dialogue, not just Han characters shared with Japanese.
// Only keep normalized lines in memory for the duration of this review.
#[derive(Default)]
pub(in crate::subtitles) struct Dialogue(Vec<String>);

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
                || self.0.iter().any(|old| {
                    chars
                        .windows(4)
                        .any(|w| old.contains(&w.iter().collect::<String>()))
                })
            {
                continue;
            }
            self.0.push(han);
            return true;
        }
        false
    }
}

pub(super) async fn review(pool: &db::Db, t: &Task) -> Work<(String, bool)> {
    let temp = tempfile::tempdir_in(db::data()).map_err(|_| "无法创建抽帧目录")?;
    let image = temp.path().join("frame.png");
    let mut hits = Vec::new();
    let mut dialogue = Dialogue::default();
    let mut confirmed = Vec::new();
    let limit = media::captions::review_frames(t.duration);
    for i in 1..=limit {
        t.update_stage(pool, &format!("画面核查 {i}/{limit}"), i)
            .await?;
        if !t.valid() {
            return Err("抽帧前版本已变化");
        }
        // After the initial passes, check a wider region at new timestamps
        // for raised or bilingual subtitles. Never infer absence from silence.
        let offset = [0., 0.5, -0.25, 0.25, -0.125, 0.375][(i - 1) / 6];
        let time = t.duration * (((i - 1) % 6 + 1) as f64 + offset) / 7.;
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
        if dialogue.observe(&text) {
            confirmed.push(format!("{time:.1} 秒"));
        }
        if text
            .chars()
            .filter(|ch| ('\u{3400}'..='\u{9fff}').contains(ch))
            .count()
            >= 3
        {
            hits.push(format!("{time:.1} 秒"));
        }
        tokio::fs::remove_file(&image)
            .await
            .map_err(|_| "抽帧异常，请重试")?;
        if confirmed.len() == 3 {
            if !t.valid() {
                return Err("核查期间文件已变化");
            }
            return Ok((
                format!(
                    "抽样 {i} 帧，识别到 3 处不同的中文对白 · {}",
                    confirmed.join("、")
                ),
                true,
            ));
        }
    }
    let detail = if hits.is_empty() {
        format!("抽样 {limit} 帧，未检出中文硬字幕")
    } else {
        format!(
            "抽样 {limit} 帧，存在疑似汉字，未识别到足够的中文对白 · {}",
            hits.join("、")
        )
    };
    Ok((detail, false))
}
