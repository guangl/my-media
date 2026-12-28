use crate::infrastructure::db::{Result, invalid, offline};
use crate::media::{
    files::{Rules, walk},
    probe::{below, probe},
};
use crate::mymedia::v1::{FieldValue, ScanRulesRequest, ScanRulesResponse};
use crate::{infrastructure::db, infrastructure::services, library};
use diesel::sql_query;
use diesel::sql_types::{BigInt, Bool, Integer, Text};
use diesel_async::RunQueryDsl;

use super::{config, settings};
use std::path::Path;
use tokio::sync::watch;

pub async fn rules(pool: &db::Db, mut r: ScanRulesRequest) -> Result<ScanRulesResponse> {
    let cfg = config(pool, &r.library_id).await?;
    let mut reply = ScanRulesResponse::default();
    match r.action.as_str() {
        "get" => {
            r = settings(&cfg, &r.library_id)?;
        }
        "save" => {
            metadata_providers::refresh::scan::library_source(&cfg.kind, &r.provider, false)
                .map_err(invalid)?;
            Rules::parse(&r)?;
            r.action.clear();
            r.after.clear();
            let mut c = db::connection(pool).await?;
            sql_query("WITH updated AS (UPDATE mymedia.library SET provider=$2,rule_folders=$3,rule_extensions_list=$5,rule_globs=$6,rule_patterns=$7,
                rule_min_kib=$8,rule_min_seconds=$9,refresh_days=$10,watch=$11,rules_version=rules_version+1,dirty_at=now() WHERE id=$1::uuid RETURNING id)
            UPDATE mymedia.catalog_item SET provider=CASE WHEN external_id='' THEN $2 ELSE provider END,
            refresh_at=CASE WHEN problem='' AND $12 THEN now() END,claim=NULL,revision=revision+1
            WHERE library_id IN (SELECT id FROM updated) AND NOT removed AND ((external_id='' AND provider<>$2) OR $4)")
                .bind::<Text,_>(&r.library_id).bind::<Text,_>(&r.provider).bind::<Text,_>(&r.folders)
                .bind::<Bool,_>(settings(&cfg,&r.library_id)?.refresh_days!=r.refresh_days)
                .bind::<Text,_>(&r.extensions).bind::<Text,_>(&r.globs).bind::<Text,_>(&r.patterns)
                .bind::<BigInt,_>(r.min_kib as i64).bind::<BigInt,_>(r.min_seconds as i64)
                .bind::<Integer,_>(r.refresh_days as i32).bind::<Bool,_>(r.watch).bind::<Bool,_>(!library::local_only(&cfg.kind)).execute(&mut c).await.map_err(offline)?;
        }
        "preview" => {
            let downloading = services::downloads().await?;
            let mut rows = Vec::new();
            for root in cfg.roots {
                let (tx, _rx) = watch::channel((0, 0));
                let w = walk(&root, &cfg.kind, &cfg.language, &r, tx).await?;
                reply.excluded += w.skip.len() as u32;
                rows.extend(w.skip);
                for f in w.files {
                    let reason = if downloading
                        .iter()
                        .any(|p| Path::new(&f.path).starts_with(p))
                    {
                        reply.excluded += 1;
                        "下载中"
                    } else if r.min_seconds > 0
                        && !matches!(cfg.kind.as_str(), "novel" | "comic")
                        && below(probe(&f, cfg.kind == "music").await.2, r.min_seconds)
                    {
                        reply.excluded += 1;
                        "低于最小时长"
                    } else {
                        reply.included += 1;
                        "纳入扫描"
                    };
                    rows.push((f.path, reason.into()));
                }
            }
            rows.sort_unstable();
            for (key, value) in rows.into_iter().filter(|(k, _)| k > &r.after).take(101) {
                if reply.preview.len() == 100 {
                    reply.next = reply.preview.last().unwrap().key.clone();
                    break;
                }
                reply.preview.push(FieldValue {
                    key,
                    value,
                    ..Default::default()
                })
            }
        }
        _ => return Err(invalid("未知规则操作")),
    }
    reply.rules = Some(r).into();
    Ok(reply)
}
