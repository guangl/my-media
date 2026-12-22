use crate::db::{Result, invalid};
use std::borrow::Cow;
use std::hash::{BuildHasher, RandomState};

const PAGE: &str = include_str!("page.sql");

pub(super) struct Order<'a> {
    pub sql: Cow<'static, str>,
    pub after: &'a str,
    pub key: String,
    pub custom: bool,
}

impl<'a> Order<'a> {
    pub fn parse(sort: &str, after: &'a str) -> Result<Self> {
        if matches!(sort, "" | "path_asc" | "path_desc") {
            return Ok(Self {
                sql: Cow::Borrowed(PAGE),
                after,
                key: sort.into(),
                custom: false,
            });
        }
        // Only these fixed SQL fragments are interpolated. Bind the cursor and
        // shuffle seed as values, never SQL. Missing metadata always comes last.
        let (field, dir) = if sort == "random" {
            ("random", "ASC")
        } else if let Some(name) = sort.strip_suffix("_asc") {
            (name, "ASC")
        } else if let Some(name) = sort.strip_suffix("_desc") {
            (name, "DESC")
        } else {
            return Err(invalid("不支持的片库排序"));
        };
        let expr = match field {
            "pinyin" => {
                r#"coalesce(nullif(fields->>'title',''),nullif(series,''),path) COLLATE pg_catalog."zh-Hans-x-icu""#
            }
            "original" => "lower(nullif(fields->>'original',''))",
            "release" => {
                "CASE WHEN fields->>'date' ~ '^[0-9]{4}(-[0-9]{2}-[0-9]{2})?$' THEN fields->>'date' WHEN year ~ '^[0-9]{4}$' THEN year END"
            }
            "filmed" => {
                "CASE WHEN fields->>'filmingDate' ~ '^[0-9]{4}(-[0-9]{2}-[0-9]{2})?$' THEN fields->>'filmingDate' WHEN fields->>'date' ~ '^[0-9]{4}(-[0-9]{2}-[0-9]{2})?$' THEN fields->>'date' WHEN year ~ '^[0-9]{4}$' THEN year END"
            }
            "added" => "added_at",
            "episode" => {
                "ARRAY[CASE WHEN season ~ '^[0-9]{1,5}$' THEN season::int END,CASE WHEN episode ~ '^[0-9]{1,5}$' THEN episode::int END]"
            }
            "updated" => "changed_at",
            "rating" => {
                "CASE WHEN selected_score ~ '^[0-9]{1,2}([.][0-9]{1,16})?$' THEN (selected_score)::float8 END"
            }
            "votes" => {
                "CASE WHEN selected_votes ~ '^[0-9]{1,18}$' THEN (selected_votes)::bigint END"
            }
            "last_watch" => "history.latest",
            "plays" => "coalesce(history.plays,0)",
            "size" => {
                "CASE WHEN split_part(fingerprint,':',3) ~ '^[0-9]{1,20}$' THEN split_part(fingerprint,':',3)::numeric END"
            }
            "duration" => {
                "coalesce((media_info->>'duration')::float8,substring(technical from '([0-9]+[.]?[0-9]*) 秒')::float8)"
            }
            "random" if sort == "random" => "md5(id::text||$6)",
            _ => return Err(invalid("不支持的片库排序")),
        };
        let history = if matches!(field, "last_watch" | "plays") {
            "LEFT JOIN (SELECT watch_key,max(updated) latest,count(*) plays FROM mymedia.play_session WHERE sequence>0 AND NOT hidden GROUP BY watch_key) history ON history.watch_key=mymedia.cut_key(results.library_id,results.path,results.manual_cut)"
        } else {
            ""
        };
        let bad = || invalid("排序或游标已变化，请重新查询");
        let (key, last) = if after.is_empty() {
            let key = if field == "random" {
                format!("random-{:016x}", RandomState::new().hash_one(0u8))
            } else {
                sort.to_owned()
            };
            (key, "")
        } else {
            let (key, last) = after.split_once(':').ok_or_else(bad)?;
            let valid = if field == "random" {
                key.strip_prefix("random-")
                    .is_some_and(|v| v.len() == 16 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            } else {
                key == sort
            };
            // A seed with no anchor reproduces page one when navigating back.
            let first_page = field == "random" && last.is_empty();
            if !valid || !(first_page || crate::shelf::uuid(last)) {
                return Err(bad());
            }
            (key.to_string(), last)
        };
        let (projection, _) = PAGE
            .split_once("/* default cursor */")
            .expect("page cursor");
        let ranked = format!(
            ", ordered AS MATERIALIZED (
          SELECT id,row_number() OVER (ORDER BY {expr} {dir} NULLS LAST,id) AS ordinal
          FROM results {history} WHERE $6::text<>''), selected AS (
          SELECT id,ordinal FROM ordered
          WHERE $2='' OR ordinal>(SELECT ordinal FROM ordered WHERE id=nullif($2,'')::uuid)
          ORDER BY ordinal LIMIT CASE WHEN $12 THEN 501 ELSE 51 END)"
        );
        // The ordered IDs and projected rows must share the filtered episode set.
        let projection = if field == "episode" {
            projection.replace("results AS NOT MATERIALIZED", "results AS MATERIALIZED")
        } else {
            projection.to_owned()
        };
        let sql = projection.replace("/* custom order */", &ranked)
            + " JOIN selected USING(id) ORDER BY selected.ordinal";
        Ok(Self {
            sql: Cow::Owned(sql),
            after: last,
            key,
            custom: true,
        })
    }
}

pub(super) fn series_sql() -> String {
    let (filtered, _) = PAGE
        .split_once("/* filtered end */")
        .expect("catalog filters");
    format!("{filtered} {}", include_str!("series.sql"))
}

// Reuse the catalogue's state and search rules, before pagination or either dropdown.
pub(super) fn filter_sql() -> String {
    let (items, _) = PAGE.split_once(", filtered AS").expect("catalog items");
    let items = items
        .replace("$10", "$4")
        .replace("$7", "$2")
        .replace("$5", "''");
    format!(
        "{items} SELECT DISTINCT jsonb_build_object('state',state,'caption',caption_state)::text AS data FROM items"
    )
}
