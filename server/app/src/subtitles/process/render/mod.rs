//! Only timed dialogue crosses the service boundary. Private libraries stay local.
use crate::infrastructure::rpc::{
    self,
    mymedia::subtitles::v1::{Cue as TimedText, RenderRequest, RenderResponse},
};
use crate::subtitles::{Task, setting};
use subtitle_core::{Cue, Work, render_text, verify_rendered};

#[cfg(test)]
#[path = "../../../../../tests/app/subtitles/process/render/tests.rs"]
mod tests;

const METHOD: &str = "/mymedia.subtitles.v1.SubtitlesService/Render";

pub(super) async fn subtitle(task: &Task, cues: &[Cue], offset: i64) -> Work<String> {
    render(
        setting("MYMEDIA_SUBTITLES_URL").as_deref(),
        task.private_media(),
        cues,
        task.duration,
        offset,
    )
    .await
}

async fn render(
    base: Option<&str>,
    private: bool,
    cues: &[Cue],
    duration: f64,
    offset: i64,
) -> Work<String> {
    let Some(url) = base.filter(|_| !private) else {
        return render_text(cues, duration, offset);
    };
    let request = RenderRequest {
        duration,
        offset_ms: offset,
        cues: cues
            .iter()
            .map(|cue| TimedText {
                start_ms: cue.start,
                end_ms: cue.end,
                text: cue.text.clone(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let Some(response) = rpc::compute::<_, RenderResponse>(url, METHOD, &request).await? else {
        return render_text(cues, duration, offset);
    };
    verify_rendered(cues, duration, offset, response.count, &response.srt)?;
    Ok(response.srt)
}
