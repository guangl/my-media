use crate::db::{Result, invalid, offline};
use crate::media::{
    files::{Rules, walk},
    probe::{below, probe},
};
use crate::mymedia::v1::{FieldValue, ScanRulesRequest, ScanRulesResponse};
use crate::{db, library, providers, services};
use diesel::sql_query;
use diesel::sql_types::{Bool, Text};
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
            if library::local_only(&cfg.kind) && r.provider != "local" {
                return Err(invalid("此媒体库仅支持本地识别"));
            }
            Rules::parse(&r)?;
            if r.provider != "auto" {
                providers::provider(&r.provider)?;
            }
            r.action.clear();
            r.after.clear();
            let mut c = db::connection(pool).await?;
            sql_query("WITH updated AS (UPDATE mymedia.library SET provider=$2,rules=$3::jsonb,rules_version=rules_version+1,dirty_at=now() WHERE id=$1::uuid RETURNING id)
            UPDATE mymedia.catalog SET provider=CASE WHEN external_id='' THEN $2 ELSE provider END,
            refresh_at=CASE WHEN problem='' AND library_id NOT IN (SELECT id FROM mymedia.library WHERE kind IN ('music','novel','comic')) THEN now() END,claim=NULL,revision=revision+1
            WHERE library_id IN (SELECT id FROM updated) AND NOT removed AND ((external_id='' AND provider<>$2) OR $4)")
                .bind::<Text,_>(&r.library_id).bind::<Text,_>(&r.provider).bind::<Text,_>(serde_json::to_string(&r).map_err(offline)?)
                .bind::<Bool,_>(settings(&cfg,&r.library_id)?.refresh_days!=r.refresh_days).execute(&mut c).await.map_err(offline)?;
        }
        "preview" => {
            let downloading = services::downloads(pool).await?;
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
