//! Stable library-local identities for confirmed actress credits. Neither the
//! combined cast nor a generated display name is evidence of a second person.
use crate::infrastructure::db::{self, ValueRow};
use diesel::{
    QueryResult, sql_query,
    sql_types::{Array, BigInt, Bool, Integer, Nullable, SmallInt, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use metadata_providers::av::credits::{Actress, CreditNames};
use serde_json::Value;
use std::{collections::BTreeSet, io::ErrorKind, path::PathBuf};
use tokio::fs;

pub(crate) fn review_path(library: &str) -> PathBuf {
    db::data()
        .join("config/credit-names/reviewed")
        .join(format!("{library}.tsv"))
}

pub(crate) async fn saved(library: &str) -> std::io::Result<String> {
    match fs::read_to_string(review_path(library)).await {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        result => result,
    }
}

async fn table(library: &str) -> CreditNames {
    if !db::uuid(library) {
        return CreditNames::default();
    }
    let file = db::data()
        .join("config/credit-names")
        .join(format!("{library}.tsv"));
    let config = fs::read_to_string(file).await.unwrap_or_default();
    let evidence = saved(library).await.unwrap_or_default();
    CreditNames::with_evidence(&config, &evidence)
}

async fn lookup(
    conn: &mut db::Conn,
    library: &str,
    person: &Actress,
) -> QueryResult<Option<Value>> {
    let aliases: Vec<_> = person
        .aliases
        .iter()
        .map(|a| a.to_ascii_lowercase())
        .collect();
    let rows = sql_query(
        "SELECT p.id,p.display_name,p.name_rank,p.r18_id
        FROM mymedia.av_actress p WHERE p.library_id=$1::uuid AND
        (p.r18_id=$2 OR (($2 IS NULL OR p.r18_id IS NULL) AND EXISTS(
            SELECT FROM mymedia.av_actress_alias a WHERE a.actress_id=p.id
            AND a.identity_name AND lower(a.name)=ANY($3))))
        ORDER BY (p.r18_id=$2) DESC NULLS LAST LIMIT 2",
    )
    .bind::<Text, _>(library)
    .bind::<Nullable<BigInt>, _>(person.r18_id)
    .bind::<Array<Text>, _>(aliases)
    .load::<ValueRow>(conn)
    .await?;
    if rows.len() > 1
        && (person.r18_id.is_none() || rows[0].data["r18_id"].as_i64() != person.r18_id)
    {
        return Ok(None);
    }
    Ok(rows.into_iter().next().map(|row| row.data))
}

pub(crate) async fn history(pool: &db::Db, library: &str, fields: &Value, names: &mut CreditNames) {
    let cast = names.actresses(fields, &fields["_actressSources"]);
    if cast.is_empty() {
        return;
    }
    let Ok(mut conn) = db::connection(pool).await else {
        return;
    };
    for person in cast {
        if person.rank != 2
            && let Ok(Some(row)) = lookup(&mut conn, library, &person).await
            && row["name_rank"].as_i64().unwrap_or_default() > 0
            && let Some(name) = row["display_name"].as_str()
        {
            names.previous(false, &person.original, name);
        }
    }
}

async fn identify(
    conn: &mut db::Conn,
    library: &str,
    item: &str,
    person: &Actress,
) -> QueryResult<(String, String)> {
    let mut existing = lookup(conn, library, person).await?;
    if existing.is_none() {
        // If no unique cross-film match exists, preserve the previous link for
        // this item only. An incompatible provider ID always rules it out.
        let prior = sql_query(
            "SELECT p.id,p.display_name,p.name_rank,p.r18_id FROM mymedia.av_actress_item i
            JOIN mymedia.av_actress p ON p.id=i.actress_id WHERE i.item_id=$1::uuid
            AND p.library_id=$2::uuid AND i.original_name=$3
            AND ($4 IS NULL OR p.r18_id IS NULL OR p.r18_id=$4) LIMIT 2",
        )
        .bind::<Text, _>(item)
        .bind::<Text, _>(library)
        .bind::<Text, _>(&person.original)
        .bind::<Nullable<BigInt>, _>(person.r18_id)
        .load::<ValueRow>(conn)
        .await?;
        if prior.len() == 1 {
            existing = prior.into_iter().next().map(|r| r.data);
        }
    }
    let (id, display) = if let Some(row) = existing {
        let id = row["id"].as_str().unwrap().to_owned();
        let rank = row["name_rank"].as_i64().unwrap_or_default();
        let promote = i64::from(person.rank) > rank || person.rank == 2;
        let display = if promote {
            person.display.clone()
        } else {
            row["display_name"].as_str().unwrap().to_owned()
        };
        if row["display_name"] != display
            || i64::from(person.rank) > rank
            || (row["r18_id"].is_null() && person.r18_id.is_some())
        {
            sql_query("UPDATE mymedia.av_actress SET r18_id=coalesce(r18_id,$2),display_name=$3,name_rank=greatest(name_rank,$4) WHERE id=$1::uuid")
                .bind::<Text,_>(&id).bind::<Nullable<BigInt>,_>(person.r18_id).bind::<Text,_>(&display)
                .bind::<SmallInt,_>(person.rank).execute(conn).await?;
        }
        (id, display)
    } else {
        let row = sql_query(
            "INSERT INTO mymedia.av_actress(library_id,r18_id,display_name,name_rank)
            VALUES($1::uuid,$2,$3,$4) RETURNING id::text AS data",
        )
        .bind::<Text, _>(library)
        .bind::<Nullable<BigInt>, _>(person.r18_id)
        .bind::<Text, _>(&person.display)
        .bind::<SmallInt, _>(person.rank)
        .get_result::<db::TextRow>(conn)
        .await?;
        (row.data, person.display.clone())
    };
    let mut aliases = person.aliases.clone();
    aliases.insert(person.original.clone());
    aliases.insert(person.display.clone());
    let mut query=sql_query(db::values(
        "INSERT INTO mymedia.av_actress_alias AS a(actress_id,name,identity_name)
         SELECT $1::uuid,v.name,v.strong FROM (VALUES ($2::text, $3::boolean)) v(name,strong)
         ON CONFLICT (actress_id,name) DO UPDATE SET identity_name=true WHERE excluded.identity_name AND NOT a.identity_name",
        1,&["text","boolean"],aliases.len())).bind::<Text,_>(&id).into_boxed::<diesel::pg::Pg>();
    for alias in aliases {
        let strong = person.aliases.contains(&alias);
        query = query.bind::<Text, _>(alias).bind::<Bool, _>(strong);
    }
    query.execute(conn).await?;
    Ok((id, display))
}

// The caller has locked the catalogue item. Serialize identity creation per
// library, including concurrent first appearances in different movies.
pub(crate) async fn link(
    conn: &mut db::Conn,
    library: &str,
    item: &str,
    fields: &mut Value,
    sources: &Value,
    locks: &[String],
    language: &str,
) -> QueryResult<()> {
    let names = table(library).await;
    let cast = names.actresses(fields, sources);
    if !cast.is_empty() {
        sql_query("SELECT pg_advisory_xact_lock(hashtextextended($1, 341978))")
            .bind::<Text, _>(library)
            .execute(conn)
            .await?;
    }
    let mut links = Vec::new();
    let mut seen = BTreeSet::new();
    let mut history = CreditNames::default();
    for person in cast {
        let (id, display) = identify(conn, library, item, &person).await?;
        if seen.insert(id.clone()) {
            links.push((id, person.original.clone()));
        }
        if display != person.original {
            history.previous(false, &person.original, &display);
        }
    }
    history.apply(fields, locks, language);
    sql_query("DELETE FROM mymedia.av_actress_item WHERE item_id=$1::uuid")
        .bind::<Text, _>(item)
        .execute(conn)
        .await?;
    for (index, (id, name)) in links.iter().enumerate() {
        sql_query(
            "INSERT INTO mymedia.av_actress_item(item_id,position,actress_id,original_name)
            VALUES($1::uuid,$2,$3::uuid,$4)",
        )
        .bind::<Text, _>(item)
        .bind::<Integer, _>(index as i32 + 1)
        .bind::<Text, _>(id)
        .bind::<Text, _>(name)
        .execute(conn)
        .await?;
    }
    Ok(())
}

// Add missing links without editing metadata, revisions or active leases.
pub(crate) async fn backfill(pool: &db::Db, library: &str) -> db::Result<()> {
    let mut conn = db::connection(pool).await?;
    let ids = sql_query(
        "SELECT id::text AS data FROM mymedia.catalog_item c
        WHERE library_id=$1::uuid AND provider=$2 AND NOT removed AND claim IS NULL
        AND coalesce(meta_actresses,'')<>'' AND NOT EXISTS
        (SELECT FROM mymedia.av_actress_item i WHERE i.item_id=c.id) ORDER BY id",
    )
    .bind::<Text, _>(library)
    .bind::<Text, _>(CreditNames::PROVIDER)
    .load::<db::TextRow>(&mut conn)
    .await
    .map_err(db::offline)?;
    for id in ids {
        conn.transaction::<_,diesel::result::Error,_>(async |conn|{
            let mut rows=sql_query("SELECT id FROM mymedia.catalog_item WHERE id=$1::uuid
                AND library_id=$2::uuid AND provider=$3 AND NOT removed AND claim IS NULL FOR UPDATE SKIP LOCKED")
                .bind::<Text,_>(&id.data).bind::<Text,_>(library).bind::<Text,_>(CreditNames::PROVIDER).load::<ValueRow>(conn).await?;
            db::catalog::load(conn,&mut rows).await?;
            if let Some(row)=rows.first_mut() {
                link(conn,library,&id.data,&mut row.data["fields"],&Value::Null,&[],"").await?;
            }
            Ok(())
        }).await.map_err(db::offline)?;
    }
    Ok(())
}

// Manual edits can replace the provider as well as the credit list. Run this
// after the item update, within the same transaction as the metadata write.
pub(crate) async fn relink(conn: &mut db::Conn, ids: &[&str], sources: &Value) -> QueryResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut rows = sql_query(
        "SELECT id,library_id FROM mymedia.catalog_item
        WHERE id=ANY($1::uuid[]) AND provider=$2 AND NOT removed ORDER BY library_id,id",
    )
    .bind::<Array<Text>, _>(ids)
    .bind::<Text, _>(CreditNames::PROVIDER)
    .load::<ValueRow>(conn)
    .await?;
    sql_query(
        "DELETE FROM mymedia.av_actress_item i USING mymedia.catalog_item c
        WHERE c.id=i.item_id AND c.id=ANY($1::uuid[]) AND (c.provider<>$2 OR c.removed)",
    )
    .bind::<Array<Text>, _>(ids)
    .bind::<Text, _>(CreditNames::PROVIDER)
    .execute(conn)
    .await?;
    db::catalog::load(conn, &mut rows).await?;
    for mut row in rows {
        let mut fields = row.data["fields"].take();
        link(
            conn,
            row.data["library_id"].as_str().unwrap(),
            row.data["id"].as_str().unwrap(),
            &mut fields,
            sources,
            &[],
            "",
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../tests/app/library/actresses/tests.rs"]
mod tests;
