use crate::infrastructure::db::{Result, invalid};
use crate::mymedia::v1::CatalogRequest;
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
    pub fn parse(request: &'a CatalogRequest, work_wall: bool) -> Result<Self> {
        let sort = request.sort.as_str();
        let after = request.after.as_str();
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
                r#"coalesce(nullif(meta_title,''),nullif(series,''),path) COLLATE pg_catalog."zh-Hans-x-icu""#
            }
            "original" => "lower(nullif(meta_original,''))",
            "release" => {
                "CASE WHEN meta_date ~ '^[0-9]{4}(-[0-9]{2}-[0-9]{2})?$' THEN meta_date WHEN year ~ '^[0-9]{4}$' THEN year END"
            }
            "filmed" => {
                "CASE WHEN meta_filming_date ~ '^[0-9]{4}(-[0-9]{2}-[0-9]{2})?$' THEN meta_filming_date WHEN meta_date ~ '^[0-9]{4}(-[0-9]{2}-[0-9]{2})?$' THEN meta_date WHEN year ~ '^[0-9]{4}$' THEN year END"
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
                "coalesce(probe_duration,substring(technical from '([0-9]+[.]?[0-9]*) 秒')::float8)"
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
            if !valid || !(first_page || crate::infrastructure::db::uuid(last)) {
                return Err(bad());
            }
            (key.to_string(), last)
        };
        let (projection, _) = PAGE
            .split_once("/* default cursor */")
            .expect("page cursor");
        let limit = if field == "last_watch" && request.episode_index {
            501
        } else {
            51
        };
        let (projection, source) = if work_wall {
            // Choose one matching file per work once, before pagination. The
            // unfiltered wall can use catalog_work_added without reading metadata.
            let candidates = if request.criteria.is_empty() && request.filter.is_empty() {
                "mymedia.catalog_item WHERE library_id=$1::uuid AND NOT removed"
            } else {
                "filtered"
            };
            let (filters, _) = projection.split_once("/* filtered end */").unwrap();
            let (_, columns) = projection.split_once("/* custom order */").unwrap();
            let sql = format!(
                "{filters}, works AS (
                  SELECT DISTINCT ON (library_id,coalesce(nullif(series,''),id::text),year) id,added_at
                  FROM {candidates}
                  ORDER BY library_id,coalesce(nullif(series,''),id::text),year,added_at DESC,id
                ), results AS NOT MATERIALIZED (SELECT * FROM filtered)
                /* custom order */ {columns}"
            );
            (sql, "works")
        } else if field == "episode" {
            // The ordered IDs and projected rows must share the filtered episode set.
            (
                projection.replace("results AS NOT MATERIALIZED", "results AS MATERIALIZED"),
                "results",
            )
        } else {
            (projection.to_owned(), "results")
        };
        let ranked = format!(
            ", ordered AS MATERIALIZED (
          SELECT id,row_number() OVER (ORDER BY {expr} {dir} NULLS LAST,id) AS ordinal
          FROM {source} {history} WHERE $6::text<>''), selected AS (
          SELECT id,ordinal FROM ordered
          WHERE $2='' OR ordinal>(SELECT ordinal FROM ordered WHERE id=nullif($2,'')::uuid)
          ORDER BY ordinal LIMIT {limit})"
        );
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
    let items = items.replace("$7", "$2").replace("$5", "''").replace(
        "VALUES ($11::text, $12::text)",
        "VALUES ($4::text, $5::text)",
    );
    format!("{items} SELECT DISTINCT state, caption_state AS caption FROM items")
}

// Resolve the resume point and season totals on narrow rows. Only expand
// metadata for twelve logical episodes, keeping every version together.
pub(super) fn episode_window<'a>(anchor: &'a str, work: &str) -> Result<Order<'a>> {
    if anchor != "recent"
        && !crate::infrastructure::db::uuid(anchor.strip_prefix("start:").unwrap_or(anchor))
    {
        return Err(invalid("无效的选集位置"));
    }
    let (base, projection) = PAGE
        .split_once("/* custom order */")
        .expect("catalog order");
    let (projection, _) = projection
        .split_once("/* default cursor */")
        .expect("page cursor");
    let sql = format!(
        "{base}, ranked AS MATERIALIZED (
          SELECT c.id,c.season,c.path,c.episode,
            dense_rank() OVER (ORDER BY
              CASE WHEN season ~ '^[0-9]{{1,9}}$' THEN season::int ELSE 0 END,season,
              CASE WHEN episode ~ '^[0-9]{{1,9}}$' THEN episode::int ELSE 0 END,episode,
              CASE WHEN episode='' THEN path END) AS n,
            c.problem='' AND c.missing_since IS NULL AND c.state<>'offline' AS available,
            mymedia.cut_key(c.library_id,c.path,c.manual_cut) AS cut
          FROM results c WHERE $6='' OR mymedia.work_key(c.library_id,c.series,c.year,c.id)=$6
        ), indexed AS MATERIALIZED (
          SELECT c.*,r.watched,r.position,r.item_id FROM ranked c
          LEFT JOIN mymedia.resume r ON r.watch_key=c.cut
        ), recent AS (
          SELECT coalesce(actual.id,c.id) AS id FROM indexed c
          LEFT JOIN (SELECT watch_key,max(updated) AS latest FROM mymedia.play_session
            WHERE sequence>0 AND NOT hidden GROUP BY watch_key) h ON h.watch_key=c.cut
          LEFT JOIN indexed actual ON actual.id=c.item_id
          WHERE c.watched OR c.position>0 ORDER BY h.latest DESC NULLS LAST,c.id LIMIT 1
        ), slots AS MATERIALIZED (
          SELECT DISTINCT ON(n) n,season,episode,id,watched,available FROM indexed
          ORDER BY n,available DESC,path,id
        ), origin AS (
          SELECT greatest(1,n-CASE WHEN starts_with($2,'start:') THEN 0 ELSE 4 END) AS lo
          FROM indexed WHERE id=CASE WHEN $2='recent' THEN coalesce(
            (SELECT id FROM recent),
            (SELECT id FROM slots ORDER BY available DESC,
              (season='' OR season ~ '^[1-9][0-9]*$') AND episode ~ '^[1-9][0-9]*$' DESC,n LIMIT 1))
            ELSE replace($2,'start:','')::uuid END
        ), seasons AS (
          SELECT season,(SELECT first_slot.id FROM slots first_slot WHERE first_slot.n=min(s.n)) AS \"firstId\",count(*) AS count,
            count(*) FILTER(WHERE watched) AS watched,min(n) AS first_n FROM slots s GROUP BY season
        ), page AS (
          {projection} JOIN (SELECT id,n FROM indexed) i USING(id) CROSS JOIN origin
          WHERE i.n BETWEEN lo AND lo+11 ORDER BY i.n,path,id
        )
        SELECT page.*, (SELECT id FROM recent) AS \"episodeRecent\",
          (SELECT 'start:'||id FROM slots,origin WHERE lo>1 AND n=greatest(1,lo-12)) AS \"episodePrevious\",
          (SELECT 'start:'||id FROM slots,origin WHERE n=lo+12) AS \"episodeFollowing\",
          s.season AS season_name,s.\"firstId\",s.count,s.watched
        FROM seasons s LEFT JOIN page ON page.season=s.season
        LEFT JOIN indexed i ON i.id=page.id
        ORDER BY s.first_n,i.n,page.path,page.id"
    );
    Ok(Order {
        sql: Cow::Owned(sql),
        after: anchor,
        key: work.into(),
        custom: false,
    })
}
