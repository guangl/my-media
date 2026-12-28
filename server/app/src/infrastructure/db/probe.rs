//! Scalar scan observations and ordered track, marker and receipt rows.
use super::{
    Conn, ValueRow, batch,
    catalog::{children, with_properties},
    restore,
};
use diesel::QueryResult;
use serde_json::{Value, json};
use std::collections::HashMap;

pub(crate) const COLUMNS: &[(&str, &str, &str)] = &[
    ("video", "probe_video", "text"),
    ("resolution", "probe_resolution", "text"),
    ("container", "probe_container", "text"),
    ("range", "probe_range", "text"),
    ("hdr", "probe_hdr", "text"),
    ("mandarin", "probe_mandarin", "text"),
    ("chinese", "probe_chinese", "text"),
    ("sidecar", "probe_sidecar", "text"),
    ("atmos", "probe_atmos", "text"),
    ("captionReview", "probe_caption_review", "text"),
    ("subtitleTarget", "probe_subtitle_target", "text"),
    ("pixelFormat", "probe_pixel_format", "text"),
    ("videoProfile", "probe_video_profile", "text"),
    ("frameRate", "probe_frame_rate", "text"),
    ("hdrFormat", "probe_hdr_format", "text"),
    ("duration", "probe_duration", "float8"),
    ("width", "probe_width", "integer"),
    ("height", "probe_height", "integer"),
    ("bitrate", "probe_bitrate", "bigint"),
    ("videoBitrate", "probe_video_bitrate", "bigint"),
    ("fileBytes", "probe_file_bytes", "bigint"),
    ("audio", "probe_audio", "text[]"),
    ("trackLabels", "probe_track_labels", "text[]"),
];

pub(crate) async fn fill_missing(c: &mut Conn, id: &str, details: &Value) -> QueryResult<()> {
    let mut args = vec![json!(id)];
    let mut set = vec![];
    for &(key, col, ty) in COLUMNS {
        if !details[key].is_null() {
            args.push(details[key].clone());
            set.push(format!("{col}=coalesce({col},${}::{ty})", args.len()));
        }
    }
    if !set.is_empty() {
        let sql = format!(
            "UPDATE mymedia.catalog_item SET {} WHERE id=$1::uuid AND probe_file_bytes IS NULL",
            set.join(",")
        );
        diesel_async::RunQueryDsl::execute(batch(&sql, &args, &[], &[])?, c).await?;
    }
    Ok(())
}

pub(crate) async fn load(c: &mut Conn, rows: &mut [ValueRow]) -> QueryResult<()> {
    let ids = rows
        .iter()
        .filter_map(|r| r.data["id"].as_str())
        .collect::<Vec<_>>();
    if ids.is_empty() {
        return Ok(());
    }
    let mut info = HashMap::<String, Value>::new();
    let query=format!("SELECT id,probe_present,has_segments,receipt_tag,generated_subtitle_digest,receipt_timing,{}
        FROM mymedia.catalog_item WHERE id=ANY($1::uuid[])",COLUMNS.iter().map(|x|x.1).collect::<Vec<_>>().join(","));
    for mut v in children(c, &query, &ids).await? {
        if v["probe_present"] != true {
            continue;
        }
        let mut data = json!({});
        for &(key, col, _) in COLUMNS {
            if !v[col].is_null() {
                data[key] = v[col].take();
            }
        }
        if v["has_segments"] == true {
            data["segments"] = json!({});
        }
        for (key, col) in [
            ("tag", "receipt_tag"),
            ("digest", "generated_subtitle_digest"),
            ("timingSource", "receipt_timing"),
        ] {
            if !v[col].is_null() {
                data["generatedSubtitle"][key] = v[col].take();
            }
        }
        info.insert(v["id"].as_str().unwrap().to_string(), data);
    }
    for mut v in children(c,"SELECT item_id,kind,starts AS start,ends AS \"end\",source,locked FROM mymedia.detected_segment WHERE item_id=ANY($1::uuid[])",&ids).await?{
        let map=v.as_object_mut().unwrap();
        let id=map.remove("item_id").unwrap();
        let kind=map.remove("kind").unwrap();
        map.retain(|_,v|!v.is_null());
        if let Some(data)=info.get_mut(id.as_str().unwrap()){data["segments"][kind.as_str().unwrap()]=v;}
    }
    for v in children(c,"SELECT * FROM mymedia.probe_property WHERE item_id=ANY($1::uuid[]) ORDER BY item_id,ordinal",&ids).await?{
        if let Some(data)=info.get_mut(v["item_id"].as_str().unwrap()){
            restore(data,Value::Array(vec![v])).map_err(diesel::result::Error::DeserializationError)?;
        }
    }
    for (id, rejected) in rejected_sources(c, &ids).await? {
        if let Some(data) = info.get_mut(&id) {
            data["generatedSubtitle"]["rejectedSources"] = rejected;
        }
    }
    for row in rows.iter_mut() {
        if let Some(data) = row.data["id"].as_str().and_then(|id| info.get(id)) {
            row.data["supplement"] = data.clone();
        }
    }
    tracks(c, rows).await
}

pub(crate) async fn tracks(c: &mut Conn, rows: &mut [ValueRow]) -> QueryResult<()> {
    let ids = rows
        .iter()
        .filter(|r| r.data["has_tracks"] == true)
        .filter_map(|r| r.data["id"].as_str())
        .collect::<Vec<_>>();
    let mut by_item = HashMap::<String, Vec<Value>>::new();
    if !ids.is_empty() {
        let mut tracks=children(c,"SELECT item_id,position,kind,codec,profile,language,title,channels,rate,bitrate FROM mymedia.catalog_track WHERE item_id=ANY($1::uuid[]) ORDER BY item_id,position",&ids).await?;
        with_properties(c, "track_property", &ids, &mut tracks).await?;
        for mut track in tracks {
            let obj = track.as_object_mut().unwrap();
            obj.remove("position");
            let id = obj.remove("item_id").unwrap();
            by_item
                .entry(id.as_str().unwrap().to_owned())
                .or_default()
                .push(track);
        }
    }
    for row in rows {
        if row.data.as_object_mut().unwrap().remove("has_tracks") == Some(Value::Bool(true)) {
            row.data["tracks"] = Value::Array(
                by_item
                    .get(row.data["id"].as_str().unwrap())
                    .cloned()
                    .unwrap_or_default(),
            );
        }
    }
    Ok(())
}

pub(crate) async fn receipts(c: &mut Conn, rows: &mut [ValueRow]) -> QueryResult<()> {
    let ids = rows
        .iter()
        .filter_map(|r| r.data["receipt_id"].as_str())
        .collect::<Vec<_>>();
    let mut extra = HashMap::<String, Value>::new();
    if !ids.is_empty() {
        for v in children(c,"SELECT item_id,path[2:] AS path,kind,string_value,number_value,boolean_value FROM mymedia.probe_property
            WHERE item_id=ANY($1::uuid[]) AND path[1]='generatedSubtitle' AND cardinality(path)>1 ORDER BY item_id,ordinal",&ids).await?{
            let data=extra.entry(v["item_id"].as_str().unwrap().to_owned()).or_insert(json!({}));
            restore(data,Value::Array(vec![v])).map_err(diesel::result::Error::DeserializationError)?;
        }
    }
    for (id, rejected) in rejected_sources(c, &ids).await? {
        extra.entry(id).or_insert(json!({}))["rejectedSources"] = rejected;
    }
    for row in rows {
        let obj = row.data.as_object_mut().unwrap();
        let id = obj.remove("receipt_id").unwrap();
        let mut receipt = id
            .as_str()
            .and_then(|id| extra.remove(id))
            .unwrap_or(Value::Null);
        for (key, col) in [
            ("tag", "receipt_tag"),
            ("digest", "receipt_digest"),
            ("timingSource", "receipt_timing"),
        ] {
            if let Some(v) = obj.remove(col).filter(|v| !v.is_null()) {
                receipt[key] = v;
            }
        }
        obj.insert("generated".into(), receipt);
    }
    Ok(())
}

async fn rejected_sources(c: &mut Conn, ids: &[&str]) -> QueryResult<HashMap<String, Value>> {
    let mut by_item = HashMap::new();
    if !ids.is_empty() {
        for row in children(c,"SELECT item_id,source,reason FROM mymedia.subtitle_rejected_source WHERE item_id=ANY($1::uuid[])",ids).await?{
            let item=row["item_id"].as_str().unwrap().to_owned();
            by_item.entry(item).or_insert_with(||json!({}))[row["source"].as_str().unwrap()]=row["reason"].clone();
        }
    }
    Ok(by_item)
}
