use super::{
    Session, apple, external_audio, inspection,
    inspection::boundaries,
    menu, now_valid, number,
    plan::{self, Plan, codec},
    register, subtitles,
};
use crate::{
    infrastructure::db::{self, Result, invalid, offline},
    infrastructure::db::{TupleRow, ValueRow},
    infrastructure::resources::{prioritize_playback, yield_to_playback},
    media::segments::analysis,
    media::{
        self,
        bandwidth::{Input, Source},
        discs,
    },
    mymedia::v1::{Chapter, PlaybackRequest, PlaybackResponse},
};
use diesel::{
    sql_query,
    sql_types::{Double, Text},
};
use diesel_async::RunQueryDsl;
use media_format_core::Container;
use std::{
    sync::{Arc, atomic::AtomicU64},
    time::Duration,
};

pub async fn start(
    pool: &db::Db,
    r: PlaybackRequest,
    client: String,
    av1_hardware: bool,
) -> Result<PlaybackResponse> {
    if !matches!(r.player.as_str(), "mpv" | "apple")
        || r.device.len() > 128
        || r.disc_title.len() > 10
        || !r
            .disc_title
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
        || !matches!(
            r.mode.as_str(),
            "" | "auto" | "direct" | "remux" | "audio" | "compatible"
        )
    {
        return Err(invalid("播放设备或模式无效"));
    }
    if r.mode == "compatible" && (r.player != "apple" || r.download) {
        return Err(invalid("兼容音轨模式仅用于 Apple 在线播放"));
    }
    if r.download {
        yield_to_playback().await;
    } else {
        prioritize_playback();
    }
    let permit = inspection::reserve().await?;
    let suffix = if r.disc_title.is_empty() {
        String::new()
    } else {
        format!(":disc:{}", r.disc_title)
    };
    let row=sql_query("SELECT c.series<>'' AND c.episode<>'' AND l.kind IN ('anime','series','documentary') AS analyze,
        c.revision, c.path, c.fingerprint AS fp, f.id AS file,
        mymedia.cut_key(c.library_id,c.path,c.manual_cut) AS key,
        cfg.playback_cache_mode AS \"cacheMode\", cfg.playback_cache_mib AS \"cacheMiB\",
        CASE WHEN r.watched THEN 0 ELSE r.position END AS position, r.speed, r.audio,
        cfg.subtitle_mode AS \"subtitleMode\", l.language,
        c.id AS receipt_id,c.receipt_tag,c.generated_subtitle_digest AS receipt_digest,c.receipt_timing,
        cfg.completion_mode AS \"completionMode\"
        FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
        CROSS JOIN mymedia.settings cfg JOIN mymedia.edition e ON e.media_id=c.id JOIN mymedia.media_file f ON f.edition_id=e.id
        LEFT JOIN mymedia.resume r ON r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)||$2
        WHERE c.id=$1::uuid AND l.kind NOT IN ('music','novel','comic') AND NOT removed AND problem='' AND missing_since IS NULL AND NOT root=ANY(l.unavailable)")
        .bind::<Text,_>(&r.item_id).bind::<Text,_>(&suffix).load::<ValueRow>(&mut *db::connection(pool).await?).await.map_err(offline)?
        .pop().ok_or_else(||invalid("条目不可播放"))?;
    let mut row = row;
    db::probe::receipts(
        &mut *db::connection(pool).await?,
        std::slice::from_mut(&mut row),
    )
    .await
    .map_err(offline)?;
    let mut v = row.data;
    v["generatedSubtitle"] = v["generated"].take();
    let field = |name: &str| v[name].as_str().unwrap_or_default().to_owned();
    let path = field("path");
    let fp = field("fp");
    if !now_valid(&path, &fp) {
        return Err(invalid("文件已变化，请重新扫描"));
    }
    let playlist = if media::hls::manifest(&path) {
        let list = media::hls::Playlist::open(&path)
            .await
            .ok_or_else(|| invalid("本地 HLS 清单或分片不可用"))?;
        if !fp
            .rsplit_once(':')
            .and_then(|(v, _)| v.split_once(":hls:"))
            .is_some_and(|(_, stamp)| stamp == list.stamp())
        {
            return Err(invalid("HLS 分片已变化，请重新扫描"));
        }
        Some(list)
    } else {
        None
    };
    let title = if discs::image(&path) {
        Some(
            discs::selected_title(&path, r.disc_angle, &r.disc_title)
                .await
                .ok_or_else(|| invalid("无法识别原盘主视频、所选角度或蓝光剪辑边界"))?,
        )
    } else {
        None
    };
    if title.is_none() && !suffix.is_empty() {
        return Err(invalid("仅支持原盘标题"));
    }
    let disc_titles = title
        .as_ref()
        .map(|t| t.alternatives.clone())
        .unwrap_or_default();
    let disc_angles = title.as_ref().map_or(0, |title| title.angles);
    if r.disc_angle > disc_angles {
        return Err(invalid("没有所选原盘角度"));
    }
    let disc = title.map(|t| Arc::new(t.layout));
    let reader = if let Some(layout) = &disc {
        Some(
            Input::optical(&path, layout.clone())
                .await
                .map_err(|_| invalid("无法读取原盘分段"))?,
        )
    } else {
        None
    };
    let source = reader.as_ref().map_or(Source::File(&path), Source::Reader);
    // Directory walks and the cold container probe are independent on a NAS.
    let file_id = field("file");
    let subtitle_mode = field("subtitleMode");
    let locale = v["language"].as_str().unwrap_or_default();
    let (raw, companions, (mut sidecars, preferences)) = tokio::join!(
        inspection::load(&path, &fp, reader.as_ref()),
        async {
            if playlist.is_some() || r.download && r.player != "mpv" && r.mode != "auto" {
                Vec::new()
            } else {
                external_audio::discover(&path).await
            }
        },
        async {
            let files = media::sidecars::available(&path, &file_id, true).await;
            let selected = subtitles::preferences(
                &subtitle_mode,
                locale,
                &v["generatedSubtitle"],
                &files,
                move || media::captions::active_dir(&file_id),
            )
            .await;
            (files, selected)
        },
    );
    let (info, pending) = raw?;
    let streams = info["streams"]
        .as_array()
        .ok_or_else(|| invalid("没有媒体轨道"))?;
    let container = Container::path(&path).detected(info["format"]["format_name"].as_str());
    let Plan {
        video,
        audio,
        companion,
        silent,
        native,
        av1,
        prepare,
        mode,
        reason,
        delay_moov,
    } = plan::select(&r, container, streams, &companions, av1_hardware)?;
    let duration = inspection::duration(
        container,
        &path,
        &info,
        streams,
        video,
        (mode != "direct" && companion.is_none()).then_some(audio),
    )
    .await?;
    // Long compatibility conversions have their own admission limit. They
    // must not occupy both probe slots and block unrelated direct playback.
    let index_permit = (!prepare).then_some(permit);
    let mut assets = apple::Assets::default();
    if prepare {
        let (selected, extra) = if r.download && native {
            (
                apple::download_audio(container, streams, &companions),
                companions.as_slice(),
            )
        } else if silent || r.download {
            (apple::Audio::All, companions.as_slice())
        } else if let Some(index) = companion {
            (apple::Audio::External, &companions[index..=index])
        } else {
            (apple::Audio::Embedded(audio), &companions[..0])
        };
        assets
            .prepare(
                source,
                if native {
                    video["codec_name"].as_str().unwrap_or_default()
                } else {
                    "convert"
                },
                selected,
                extra,
                duration,
            )
            .await?;
    }
    if r.player == "apple" {
        assets
            .captions(
                &mut sidecars,
                (r.download && r.mode == "auto" && disc.is_none())
                    .then_some((path.as_str(), streams.as_slice())),
            )
            .await;
    }
    let (points, clusters) = if mode == "direct" {
        (vec![], None)
    } else {
        tokio::time::timeout(
            Duration::from_secs(90),
            boundaries(&fp, source, duration, number(&info["format"]["start_time"])),
        )
        .await
        .map_err(|_| invalid("建立索引超时"))??
    };
    if !now_valid(&path, &fp) {
        return Err(invalid("文件版本已变化"));
    }
    drop(index_permit);
    if let Some(raw) = pending {
        inspection::remember(&path, &fp, raw);
    }
    let row=sql_query("INSERT INTO mymedia.play_session(file_id,item_id,device,duration,watch_key) SELECT $1::uuid,id,$3,$4,$5||$6 FROM mymedia.catalog_item WHERE id=$2::uuid AND NOT removed AND mymedia.cut_key(library_id,path,manual_cut)=$5 AND fingerprint=$7 AND NOT EXISTS(SELECT FROM mymedia.acquisition_switch WHERE item_id=$2::uuid::text) FOR SHARE RETURNING id, gen_random_uuid() AS token")
        .bind::<Text,_>(field("file")).bind::<Text,_>(&r.item_id).bind::<Text,_>(&r.device)
        .bind::<Double,_>(duration).bind::<Text,_>(field("key")).bind::<Text,_>(suffix).bind::<Text,_>(&fp).get_result::<TupleRow>(&mut *db::connection(pool).await?).await.map_err(offline)?;
    let [id, token]: [String; 2] = serde_json::from_value(row.data).map_err(offline)?;
    let url = format!(
        "/play/{token}/{}",
        if playlist.is_some() {
            "index.m3u8"
        } else if prepare {
            "compatible.mp4"
        } else if mode == "direct" {
            "original"
        } else {
            "index.m3u8"
        }
    );
    let subtitle = preferences.choose(&subtitle_mode, locale, &path, &sidecars, streams);
    let names: Vec<String> = sidecars
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let mut external_audio: Vec<_> = companions.iter().map(|a| a.label.clone()).collect();
    let bundled = if prepare && r.download {
        std::mem::take(&mut external_audio)
    } else {
        Vec::new()
    };
    let session = Session {
        playlist,
        container,
        assets,
        download: r.download,
        menu: menu::Menu::default(),
        companions,
        companion,
        disc,
        reader,
        sidecars,
        id: id.clone(),
        path,
        fp,
        mode: mode.into(),
        audio,
        duration,
        fonts: subtitles::font_indices(streams),
        subtitles: streams
            .iter()
            .filter(|s| s["codec_type"] == "subtitle")
            .map(|s| codec(s).to_owned())
            .collect(),
        vision: media_probe_core::vision_profile(video),
        fmp4: av1 || codec(video) == "hevc",
        av1,
        delay_moov,
        points,
        clusters,
        canvas: (
            number(&video["width"]) as u32,
            number(&video["height"]) as u32,
        ),
        preview: AtomicU64::new(0),
    };
    if v["analyze"] == true
        && let Some(revision) = v["revision"].as_i64()
    {
        let pool = pool.clone();
        let id = r.item_id.clone();
        tokio::spawn(async move {
            if let Ok(mut conn) = db::connection(&pool).await {
                let _ = analysis::queue(&mut conn, &id, revision, true).await;
            }
        });
    }
    register(token, session, client, number(&info["format"]["bit_rate"]));
    let fps = video[if container.elementary() {
        "r_frame_rate"
    } else {
        "avg_frame_rate"
    }]
    .as_str()
    .and_then(|s| s.split_once('/'))
    .and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))
    .filter(|v| v.is_finite() && *v > 0.)
    .unwrap_or(24.);
    Ok(PlaybackResponse {
        playback_cache_mode: field("cacheMode"),
        playback_cache_mib: v["cacheMiB"].as_u64().unwrap_or(1024) as u32,
        disc_angles,
        disc_titles,
        disc_title: r.disc_title.clone(),
        external_audio,
        completion_mode: field("completionMode"),
        subtitle_mode,
        subtitle,
        sidecars: names,
        session: id,
        url,
        mode: mode.into(),
        reason: if disc_angles > 0 {
            if r.disc_title.is_empty() {
                format!("ISO 主视频 · {reason}")
            } else {
                format!("ISO {} · {reason}", r.disc_title)
            }
        } else {
            reason.into()
        },
        duration,
        position: number(&v["position"]).min(duration),
        speed: v["speed"].as_f64().unwrap_or(1.),
        audio: if silent {
            "no".into()
        } else {
            (audio + 1).to_string()
        },
        fps,
        bitrate: number(&info["format"]["bit_rate"]),
        tracks: streams
            .iter()
            .map(|s| {
                let mut label = format!(
                    "{} · {} {}",
                    s["codec_type"].as_str().unwrap_or(""),
                    codec(s),
                    s["tags"]["language"].as_str().unwrap_or("")
                );
                if matches!(s["codec_type"].as_str(), Some("audio" | "subtitle")) {
                    if let Some(title) =
                        s["tags"]["title"].as_str().filter(|v| !v.trim().is_empty())
                    {
                        if s["codec_type"] == "subtitle"
                            && let Some(tag) = media_probe_core::tracks::script_tag(title)
                        {
                            label.push(' ');
                            label.push_str(tag);
                        }
                        label.push_str(" · ");
                        label.extend(title.chars().filter(|c| !c.is_control()).take(128));
                    }
                    for (flag, name) in [
                        ("comment", " · commentary"),
                        ("forced", " · forced"),
                        ("hearing_impaired", " · hearing impaired"),
                    ] {
                        if s["disposition"][flag] == 1 {
                            label.push_str(name);
                        }
                    }
                    for (key, unit, scale) in [
                        ("channels", "ch", 1.),
                        ("sample_rate", "Hz", 1.),
                        ("bit_rate", "kbps", 1000.),
                    ] {
                        let value = number(&s[key]) / scale;
                        if value > 0. {
                            label.push_str(&format!(" · {value:.0}{unit}"));
                        }
                    }
                }
                label
            })
            .chain(
                bundled
                    .into_iter()
                    .map(|label| format!("audio · aac {label}")),
            )
            .collect(),
        chapters: info["chapters"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|ch| Chapter {
                seconds: number(&ch["start_time"]),
                title: ch["tags"]["title"].as_str().unwrap_or("").into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    })
}
