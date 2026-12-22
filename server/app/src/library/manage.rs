use super::paths::validate;
use crate::{
    db::{self, invalid, offline},
    shelf,
    viewing::Data,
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
    let row=sql_query("SELECT jsonb_build_object('version',rules_version,'name',name,'language',language,
 'kind',kind,'roots',roots,'hasCover',cover IS NOT NULL,'hidden',coalesce((SELECT jsonb_agg(jsonb_build_object(
 'identity',identity,'title',title) ORDER BY added DESC) FROM mymedia.hidden_work WHERE library_id=l.id),'[]'))::text data
 FROM mymedia.library l WHERE id=$1::uuid AND NOT retired").bind::<Text,_>(id).get_result::<Data>(c).await.map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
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
    if !shelf::uuid(id) {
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
    let old=sql_query("SELECT name AS data FROM mymedia.library WHERE id=$1::uuid AND rules_version=$2 AND NOT retired AND NOT EXISTS(SELECT FROM mymedia.file_plan WHERE library_id=$1::uuid AND status='running') FOR UPDATE")
      .bind::<Text,_>(id).bind::<BigInt,_>(version).get_result::<Data>(conn).await?;
    let abort=diesel::result::Error::RollbackTransaction;
    let n=match action{
      Action::Edit{name,kind,language,roots,..}=>{
       let changed=sql_query("SELECT (kind<>$2 OR language<>$3 OR roots<>$4)::text data FROM mymedia.library WHERE id=$1::uuid
        AND kind NOT IN ('music','novel','comic') AND NOT EXISTS(SELECT FROM mymedia.scan WHERE library_id=$1::uuid AND status IN ('running','paused','queued'))")
        .bind::<Text,_>(id).bind::<Text,_>(&kind).bind::<Text,_>(language.trim()).bind::<Array<Text>,_>(&roots).get_result::<Data>(conn).await?;
       if changed.data=="true"{
         sql_query("UPDATE mymedia.catalog c SET revision=revision+1,claim=NULL,refresh_at=NULL,
          removed=removed OR NOT root=ANY($2), fingerprint=CASE WHEN l.kind<>$3 THEN split_part(c.fingerprint,':',1)||':kind' ELSE fingerprint END,
          external_id=CASE WHEN l.kind<>$3 THEN '' ELSE c.external_id END,
          fields=coalesce((SELECT jsonb_object_agg(key,value) FROM jsonb_each(c.fields) WHERE key=ANY(c.locked) OR (l.kind=$3 AND key IN ('_tmdbHint','_automatic','_releaseName','_sourceAliases','groupId'))),'{}')
          FROM mymedia.library l WHERE c.library_id=l.id AND l.id=$1::uuid AND (NOT root=ANY($2) OR l.kind<>$3 OR l.language<>$4)")
          .bind::<Text,_>(id).bind::<Array<Text>,_>(&roots).bind::<Text,_>(&kind).bind::<Text,_>(language.trim()).execute(conn).await?;
         sql_query("UPDATE mymedia.catalog SET refresh_at=now() WHERE library_id=$1::uuid AND NOT removed AND problem='' AND missing_since IS NULL")
          .bind::<Text,_>(id).execute(conn).await?;
       }
       sql_query("UPDATE mymedia.library SET name=$2,kind=$3,language=$4,roots=$5,
          unavailable=ARRAY(SELECT r FROM unnest(unavailable) r WHERE r=ANY($5)),
          cover=CASE WHEN $6::bytea IS NULL THEN cover ELSE nullif($6,''::bytea) END,
          dirty_at=CASE WHEN $7='true' THEN now() ELSE dirty_at END WHERE id=$1::uuid")
          .bind::<Text,_>(id).bind::<Text,_>(name.trim()).bind::<Text,_>(kind).bind::<Text,_>(language.trim())
          .bind::<Array<Text>,_>(roots).bind::<Nullable<Binary>,_>(bytes).bind::<Text,_>(changed.data).execute(conn).await?
      }
      Action::Remove{confirm}=>{
        if confirm!=old.data{return Err(abort)}
        sql_query("UPDATE mymedia.scan SET status='cancelled',lease=NULL,retry_at=NULL,updated=now()
          WHERE library_id=$1::uuid AND status IN ('running','paused','queued','failed')").bind::<Text,_>(id).execute(conn).await?;
        sql_query("UPDATE mymedia.catalog SET removed=true,revision=revision+1,claim=NULL,refresh_at=NULL WHERE library_id=$1::uuid AND NOT removed")
          .bind::<Text,_>(id).execute(conn).await?;
        sql_query("UPDATE mymedia.library SET name='retired-'||id::text,retired=true,cover=NULL,roots='{}',
          cron='',next_scan=NULL,provider='local',rules='{}',unavailable='{}',dirty_at=NULL WHERE id=$1::uuid").bind::<Text,_>(id).execute(conn).await?
      }
      Action::Hide{item,revision}=>{
         sql_query("WITH hidden AS (INSERT INTO mymedia.hidden_work(library_id,identity,title)
          SELECT library_id,mymedia.work_key(library_id,series,year,id),coalesce(nullif(fields->>'title',''),series)
          FROM mymedia.catalog WHERE library_id=$1::uuid AND id=$2::uuid AND revision=$3 AND NOT removed RETURNING identity)
          UPDATE mymedia.catalog SET removed=true,claim=NULL,refresh_at=NULL,revision=revision+1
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
