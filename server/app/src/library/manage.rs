use super::paths::validate;
use crate::infrastructure::db::ValueRow;
use crate::{
    infrastructure::db::TextRow,
    infrastructure::db::{self, invalid, offline},
};
use diesel::{
    sql_query,
    sql_types::{Array, BigInt, Binary, Nullable, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Action {
    Edit {
        name: String,
        kind: String,
        language: String,
        roots: Vec<String>,
        cover: Option<String>,
    },
    Remove {
        confirm: String,
    },
    Hide {
        item: String,
        revision: i64,
    },
    Restore {
        identity: String,
    },
}

#[derive(Deserialize)]
pub(crate) struct Request {
    version: i64,
    #[serde(flatten)]
    action: Action,
}

pub(crate) async fn info(c: &mut db::Conn, id: &str) -> db::Result<Value> {
    let rows = sql_query(
        "SELECT l.rules_version AS version,l.name,l.language,l.kind,l.roots,
        l.cover IS NOT NULL AS \"hasCover\", h.identity,h.title
        FROM mymedia.library l LEFT JOIN mymedia.hidden_work h ON h.library_id=l.id
        WHERE l.id=$1::uuid AND NOT l.retired ORDER BY h.added DESC,h.identity",
    )
    .bind::<Text, _>(id)
    .load::<ValueRow>(c)
    .await
    .map_err(offline)?;
    let mut library = None;
    let mut hidden = Vec::new();
    for mut row in rows {
        let obj = row.data.as_object_mut().unwrap();
        let identity = obj.remove("identity").unwrap();
        let title = obj.remove("title").unwrap();
        if !identity.is_null() {
            hidden.push(serde_json::json!({"identity":identity,"title":title}));
        }
        library.get_or_insert(row.data);
    }
    let mut result = library.ok_or_else(|| invalid("未找到媒体库"))?;
    result["hidden"] = Value::Array(hidden);
    Ok(result)
}

pub(crate) async fn cover(c: &mut db::Conn, id: &str) -> db::Result<(String, Option<Vec<u8>>)> {
    sql_query("SELECT kind,cover FROM mymedia.library WHERE id=$1::uuid AND NOT retired")
        .bind::<Text, _>(id)
        .load::<Artwork>(c)
        .await
        .map_err(offline)?
        .pop()
        .map(|a| (a.kind, a.cover))
        .ok_or_else(|| invalid("媒体库不存在"))
}
#[derive(diesel::QueryableByName)]
struct Artwork {
    #[diesel(sql_type=Text)]
    kind: String,
    #[diesel(sql_type=Nullable<Binary>)]
    cover: Option<Vec<u8>>,
}

fn image(hex: &str) -> db::Result<Vec<u8>> {
    let bad = || invalid("请使用 900 KiB 以内的 JPEG 或 PNG 封面");
    if hex.is_empty() {
        return Ok(vec![]);
    }
    if !hex.len().is_multiple_of(2) || hex.len() > 1843200 || !hex.is_ascii() {
        return Err(bad());
    }
    let data = (0..hex.len())
        .step_by(2)
        .map(|n| u8::from_str_radix(&hex[n..n + 2], 16).map_err(|_| bad()))
        .collect::<db::Result<Vec<_>>>()?;
    let size = imagesize::blob_size(&data).map_err(|_| bad())?;
    if size.width.saturating_mul(size.height) > 40_000_000
        || !(data.starts_with(b"\x89PNG\r\n\x1a\n") || data.starts_with(b"\xff\xd8\xff"))
    {
        return Err(bad());
    }
    Ok(data)
}

pub(crate) async fn change(c: &mut db::Conn, id: &str, req: Request) -> db::Result<()> {
    if !crate::infrastructure::db::uuid(id) {
        return Err(invalid("媒体库无效"));
    }
    let Request {
        version,
        mut action,
    } = req;
    let mut bytes = None;
    if let Action::Edit {
        name,
        kind,
        language,
        roots,
        cover,
    } = &mut action
    {
        if name.trim().is_empty()
            || name.len() > 160
            || language.trim().is_empty()
            || language.len() > 32
            || !matches!(kind.as_str(), "series" | "documentary" | "movie" | "anime")
        {
            return Err(invalid("请检查媒体库资料"));
        }
        let input = std::mem::take(roots);
        *roots = tokio::task::spawn_blocking(move || validate(input))
            .await
            .map_err(offline)??;
        bytes = cover.as_deref().map(image).transpose()?;
    }
    c.transaction::<_,diesel::result::Error,_>(async |conn|{
    // Serialize configuration changes with file plan admission.
    sql_query("SELECT pg_advisory_xact_lock(484917303)").execute(conn).await?;
    let old=sql_query("SELECT name,unavailable FROM mymedia.library WHERE id=$1::uuid AND rules_version=$2 AND NOT retired AND NOT EXISTS(SELECT FROM mymedia.file_plan WHERE library_id=$1::uuid AND status='running') FOR UPDATE")
      .bind::<Text,_>(id).bind::<BigInt,_>(version).get_result::<ValueRow>(conn).await?;
    let abort=diesel::result::Error::RollbackTransaction;
    let n=match action{
      Action::Edit{name,kind,language,roots,..}=>{
       let changed=sql_query("SELECT (kind<>$2 OR language<>$3 OR roots<>$4)::text data FROM mymedia.library WHERE id=$1::uuid
        AND kind NOT IN ('music','novel','comic') AND NOT EXISTS(SELECT FROM mymedia.scan WHERE library_id=$1::uuid AND status IN ('running','paused','queued'))")
        .bind::<Text,_>(id).bind::<Text,_>(&kind).bind::<Text,_>(language.trim()).bind::<Array<Text>,_>(&roots).get_result::<TextRow>(conn).await?;
       if changed.data=="true"{
         let mut records=sql_query("SELECT c.id,l.kind,c.locked
          FROM mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
          WHERE l.id=$1::uuid AND (NOT root=ANY($2) OR l.kind<>$3 OR l.language<>$4) ORDER BY c.id FOR UPDATE OF c")
          .bind::<Text,_>(id).bind::<Array<Text>,_>(&roots).bind::<Text,_>(&kind).bind::<Text,_>(language.trim()).load::<ValueRow>(conn).await?;
         db::catalog::load(conn,&mut records).await?;
         let (updates,changes):(Vec<_>,Vec<_>)=records.into_iter().map(|mut row|{
             let mut fields=row.data["fields"].take();
             let locks=row.data["locked"].as_array().unwrap();
             fields.as_object_mut().unwrap().retain(|k,_|locks.iter().any(|v|v==k) ||
               (row.data["kind"]==kind && matches!(k.as_str(),"_tmdbHint"|"_automatic"|"_releaseName"|"_sourceAliases"|"groupId")));
             (serde_json::json!([row.data["id"],row.data["kind"]!=kind]),(row.data["id"].take(),fields))
         }).unzip();
         db::catalog::store(conn,&changes).await?;
         for part in updates.chunks(500){
             db::batch("UPDATE mymedia.catalog_item c SET revision=revision+1,claim=NULL,refresh_at=NULL,
              removed=removed OR NOT root=ANY($1::text[]),fingerprint=CASE WHEN v.changed THEN split_part(c.fingerprint,':',1)||':kind' ELSE fingerprint END,
              external_id=CASE WHEN v.changed THEN '' ELSE c.external_id END
              FROM (VALUES ($2::uuid, $3::boolean)) v(id,changed) WHERE c.id=v.id",
                &[serde_json::json!(roots)],&["uuid","boolean"],part)?.execute(conn).await?;
         }
         sql_query("UPDATE mymedia.catalog_item SET refresh_at=now() WHERE library_id=$1::uuid AND NOT removed AND problem='' AND missing_since IS NULL")
          .bind::<Text,_>(id).execute(conn).await?;
       }
       let unavailable=old.data["unavailable"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|v|roots.iter().any(|r|r==v)).collect::<Vec<_>>();
       sql_query("UPDATE mymedia.library SET name=$2,kind=$3,language=$4,roots=$5,
          unavailable=$8,
          cover=CASE WHEN $6::bytea IS NULL THEN cover ELSE nullif($6,''::bytea) END,
          dirty_at=CASE WHEN $7='true' THEN now() ELSE dirty_at END WHERE id=$1::uuid")
          .bind::<Text,_>(id).bind::<Text,_>(name.trim()).bind::<Text,_>(kind).bind::<Text,_>(language.trim())
          .bind::<Array<Text>,_>(roots).bind::<Nullable<Binary>,_>(bytes).bind::<Text,_>(changed.data).bind::<Array<Text>,_>(unavailable).execute(conn).await?
      }
      Action::Remove{confirm}=>{
        if confirm!=old.data["name"]{return Err(abort)}
        sql_query("UPDATE mymedia.scan SET status='cancelled',lease=NULL,retry_at=NULL,updated=now()
          WHERE library_id=$1::uuid AND status IN ('running','paused','queued','failed')").bind::<Text,_>(id).execute(conn).await?;
        sql_query("UPDATE mymedia.catalog_item SET removed=true,revision=revision+1,claim=NULL,refresh_at=NULL WHERE library_id=$1::uuid AND NOT removed")
          .bind::<Text,_>(id).execute(conn).await?;
        sql_query("UPDATE mymedia.library SET name='retired-'||id::text,retired=true,cover=NULL,roots='{}',
          cron='',next_scan=NULL,provider='local',rule_folders=NULL,rule_extensions_list=NULL,rule_globs=NULL,rule_patterns=NULL,rule_min_kib=NULL,rule_min_seconds=NULL,refresh_days=NULL,watch=true,unavailable='{}',dirty_at=NULL WHERE id=$1::uuid").bind::<Text,_>(id).execute(conn).await?
      }
      Action::Hide{item,revision}=>{
         sql_query("WITH hidden AS (INSERT INTO mymedia.hidden_work(library_id,identity,title)
          SELECT library_id,mymedia.work_key(library_id,series,year,id),coalesce(nullif(meta_title,''),series)
          FROM mymedia.catalog_item WHERE library_id=$1::uuid AND id=$2::uuid AND revision=$3 AND NOT removed RETURNING identity)
          UPDATE mymedia.catalog_item SET removed=true,claim=NULL,refresh_at=NULL,revision=revision+1
          WHERE library_id=$1::uuid AND NOT removed AND mymedia.work_key(library_id,series,year,id) IN (SELECT identity FROM hidden)")
          .bind::<Text,_>(id).bind::<Text,_>(item).bind::<BigInt,_>(revision).execute(conn).await?
      }
      Action::Restore{identity}=>{
        sql_query("UPDATE mymedia.library SET dirty_at=now() WHERE id=$1::uuid").bind::<Text,_>(id).execute(conn).await?;
        sql_query("DELETE FROM mymedia.hidden_work WHERE library_id=$1::uuid AND identity=$2")
          .bind::<Text,_>(id).bind::<Text,_>(identity).execute(conn).await?
      }
    };
    if n==0{return Err(abort)}
    sql_query("UPDATE mymedia.library SET rules_version=rules_version+1 WHERE id=$1::uuid").bind::<Text,_>(id).execute(conn).await?;
    Ok(())
 }).await.map_err(|_|invalid("未保存，请检查名称、版本、确认内容及扫描任务状态"))
}
