use crate::{catalog::inventory::rollup, db};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Double, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(QueryableByName)]
struct Media {
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Nullable<Text>)]
    codec: Option<String>,
    #[diesel(sql_type=Nullable<Text>)]
    resolution: Option<String>,
    #[diesel(sql_type=Text)]
    bytes: String,
    #[diesel(sql_type=Double)]
    duration: f64,
    #[diesel(sql_type=Bool)]
    recent: bool,
    #[diesel(sql_type=Bool)]
    hdr: bool,
    #[diesel(sql_type=Bool)]
    no_chinese: bool,
}

pub(super) async fn fill(c: &mut AsyncPgConnection, l: &mut Value) -> db::Result<()> {
    let lib = l["id"].as_str().unwrap_or_default().to_owned();
    let files = rollup::files(c, &lib).await?;
    let (gaps, _) = rollup::compute(c, &lib, &files, false).await?;
    let mut works = HashSet::new();
    let mut seasons = HashSet::new();
    let mut episodes = HashSet::new();
    let (mut unavailable, mut problems, mut unmatched) = (0, 0, 0);
    for f in &files {
        let key = (&f.series, &f.year);
        works.insert(key);
        if !f.season.is_empty() {
            seasons.insert((key, &f.season));
        }
        if !f.episode.is_empty() {
            episodes.insert((key, &f.season, &f.episode));
        }
        unavailable += usize::from(f.unavailable);
        problems += usize::from(f.broken);
        unmatched += usize::from(f.external_id.is_empty());
    }
    let mut codecs: HashMap<String, usize> = HashMap::new();
    let mut pixels: HashMap<String, usize> = HashMap::new();
    let (mut bytes, mut seconds, mut hdr, mut recent, mut no_chinese) = (0u64, 0.0, 0, 0, 0);
    let mut after = String::new();
    // Stream bounded pages from catalog_page. No JSON blobs or paths are returned.
    loop {
        let rows=sql_query("SELECT id::text,media_info->>'video' codec,media_info->>'resolution' resolution,
    coalesce(media_info->>'hdr'='yes',false) hdr,
    coalesce(media_info->>'captionReview'='missing',false) AND coalesce(media_info->>'chinese','')<>'yes' AND coalesce(media_info->>'sidecar','no')<>'yes' no_chinese,
    coalesce((media_info->>'duration')::float8,0) duration,split_part(fingerprint,':',3) bytes,
    added_at>now()-interval '24 hours' recent
    FROM mymedia.catalog WHERE library_id=$1::uuid AND NOT removed AND ($2='' OR id>NULLIF($2,'')::uuid)
    ORDER BY mymedia.catalog.id LIMIT 512").bind::<Text,_>(&lib).bind::<Text,_>(&after)
      .load::<Media>(c).await.map_err(db::offline)?;
        let last = rows.len() < 512;
        for m in rows {
            after = m.id;
            if let Some(codec) = m.codec {
                *codecs.entry(codec).or_default() += 1;
            }
            if let Some(resolution) = m.resolution {
                *pixels.entry(resolution).or_default() += 1;
            }
            bytes = bytes.saturating_add(m.bytes.parse().unwrap_or(0));
            seconds += m.duration;
            hdr += usize::from(m.hdr);
            recent += usize::from(m.recent);
            no_chinese += usize::from(m.no_chinese);
        }
        if last {
            break;
        }
    }
    let totals = json!({"gaps":gaps,"files":files.len(),"works":works.len(),"seasons":seasons.len(),"episodes":episodes.len(),
 "unavailable":unavailable,"problems":problems,"unmatched":unmatched,"codecs":codecs,"pixels":pixels,
 "seconds":seconds,"bytes":bytes,"hdr":hdr,"recent":recent,"no_chinese":no_chinese});
    if let (Some(row), Value::Object(fields)) = (l.as_object_mut(), totals) {
        row.extend(fields);
    }
    Ok(())
}
