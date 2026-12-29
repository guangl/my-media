//! One probe result per call. Use the local analyzer only if the peer is unavailable.
use crate::infrastructure::rpc::{
    compute,
    mymedia::inspector::v1::{
        InspectRequest, InspectResponse, MatchSamplesRequest, MatchSamplesResponse,
        Region as WireRegion, Sample,
    },
};
use media_probe_core::report::{Inspection, Options, analyze, public_diagnostic};
use media_probe_core::samples::{self, Region};
use serde_json::Value;
use std::env;

const METHOD: &str = "/mymedia.inspector.v1.InspectorService/Inspect";
const MATCH: &str = "/mymedia.inspector.v1.InspectorService/MatchSamples";
const INVALID: &str = "媒体检测服务返回了无效报告";

fn endpoint() -> String {
    env::var("MYMEDIA_INSPECTOR_URL")
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub(super) async fn inspect(
    data: &Value,
    stderr: &[u8],
    options: Options,
) -> Result<Inspection, &'static str> {
    resolve(&endpoint(), data, stderr, options).await
}

async fn resolve(
    base: &str,
    data: &Value,
    stderr: &[u8],
    options: Options,
) -> Result<Inspection, &'static str> {
    if base.is_empty() {
        return Ok(analyze(data, stderr, options));
    }
    let request = InspectRequest {
        ffprobe_json: data.to_string(),
        stderr: public_diagnostic(stderr),
        failed: options.failed,
        elementary: options.elementary,
        music: options.music,
        manifest: options.manifest,
        file_bytes: options.file_bytes,
        disc_image: options.disc_image,
        invalid_subtitles: options.invalid_subtitles,
        hdr10_plus: options.hdr10_plus,
        ..Default::default()
    };
    let Some(response) = compute::<_, InspectResponse>(base, METHOD, &request).await? else {
        return Ok(analyze(data, stderr, options));
    };
    decode(response, options)
}

fn decode(response: InspectResponse, options: Options) -> Result<Inspection, &'static str> {
    let details: Value = serde_json::from_str(&response.details_json).map_err(|_| INVALID)?;
    if !details.is_object()
        || response.summary.is_empty()
        || (response.issue.is_empty()
            && (response.damaged
                || !response.duration.is_finite()
                || response.duration <= 0.
                || (!options.music && details["fileBytes"] != options.file_bytes)))
    {
        return Err(INVALID);
    }
    Ok(Inspection {
        details,
        summary: response.summary,
        issue: response.issue,
        duration: response.duration,
        damaged: response.damaged,
        audio: response.audio,
        video: response.video,
        dynamic: response.dynamic,
    })
}

fn regions(values: &[Region]) -> Vec<WireRegion> {
    values
        .iter()
        .map(|region| WireRegion {
            video: region.video.clone(),
            audio: region.audio.clone(),
            ..Default::default()
        })
        .collect()
}

pub(crate) async fn match_samples(
    source: &[Region],
    candidates: &[Vec<Region>],
) -> Result<Vec<bool>, &'static str> {
    compare(&endpoint(), source, candidates).await
}

async fn compare(
    base: &str,
    source: &[Region],
    candidates: &[Vec<Region>],
) -> Result<Vec<bool>, &'static str> {
    if base.is_empty() || candidates.is_empty() {
        return Ok(samples::match_samples(source, candidates));
    }
    let request = MatchSamplesRequest {
        source: regions(source),
        candidates: candidates
            .iter()
            .map(|values| Sample {
                regions: regions(values),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let Some(response) = compute::<_, MatchSamplesResponse>(base, MATCH, &request).await? else {
        return Ok(samples::match_samples(source, candidates));
    };
    if response.matches.len() != candidates.len() {
        return Err("媒体检测服务返回的比对结果数量不符");
    }
    Ok(response.matches)
}

#[cfg(test)]
#[path = "../../../../tests/app/media/inspector/tests.rs"]
mod tests;
