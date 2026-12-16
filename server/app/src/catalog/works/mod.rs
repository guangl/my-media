use crate::db::{self, Conn};
use crate::search::Search;
use crate::shelf::uuid;
use crate::viewing::Data;
use diesel::sql_query;
use diesel::sql_types::{Array, Bool, Integer, Text};
use diesel_async::{RunQueryDsl, SimpleAsyncConnection};
use serde::Deserialize;
use serde_json::Value;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Query {
    search: String,
    kind: String,
    favorites: bool,
    item: String,
    work: String,
    offset: i32,
}

impl Query {
    pub(crate) fn valid(&self) -> bool {
        self.search.chars().count() <= 160
            && !self.search.contains('\0')
            && matches!(
                self.kind.as_str(),
                "" | "movie" | "anime" | "series" | "documentary"
            )
            && (self.item.is_empty() || uuid(&self.item))
            && (self.work.is_empty() || uuid(&self.work))
            && self.offset >= 0
    }
}

pub(crate) async fn read(pool: &db::Db, search: &Search, q: Query) -> Option<Value> {
    let matches = search
        .candidates(pool, "", q.search.trim())
        .await
        .unwrap_or_default();
    let mut c = db::connection(pool).await.ok()?;
    c.batch_execute("SELECT mymedia.sync_works()").await.ok()?;
    let row = sql_query(include_str!("read.sql"))
        .bind::<Text, _>(q.search.trim())
        .bind::<Text, _>(q.kind)
        .bind::<Bool, _>(q.favorites)
        .bind::<Text, _>(q.item)
        .bind::<Integer, _>(q.offset)
        .bind::<Array<Text>, _>(matches)
        .bind::<Text, _>(q.work)
        .get_result::<Data>(&mut c)
        .await
        .ok()?;
    serde_json::from_str(&row.data).ok()
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub(crate) enum Edit {
    Assign { name: String },
    Join { work: String },
    Rename { name: String },
    Save,
    Unsave,
    Separate,
    Reset,
}

impl Edit {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Join { work } => uuid(work),
            Self::Assign { name } | Self::Rename { name } => {
                (1..=160).contains(&name.trim().chars().count())
                    && !name.chars().any(char::is_control)
            }
            _ => true,
        }
    }
}

pub(crate) async fn edit(c: &mut Conn, id: String, edit: Edit) -> Option<bool> {
    c.batch_execute("SELECT mymedia.sync_works()").await.ok()?;
    let (action, name, work) = match &edit {
        Edit::Assign { name } => ("assign", name.trim(), ""),
        Edit::Separate => ("separate", "", ""),
        Edit::Reset => ("reset", "", ""),
        Edit::Join { work } => ("join", "", work.as_str()),
        Edit::Rename { name } => {
            return sql_query("UPDATE mymedia.work SET title=$2,renamed=true WHERE id=$1::uuid")
                .bind::<Text, _>(id)
                .bind::<Text, _>(name.trim())
                .execute(c)
                .await
                .ok()
                .map(|n| n == 1);
        }
        Edit::Save | Edit::Unsave => {
            return sql_query("UPDATE mymedia.work SET saved=$2 WHERE id=$1::uuid")
                .bind::<Text, _>(id)
                .bind::<Bool, _>(matches!(edit, Edit::Save))
                .execute(c)
                .await
                .ok()
                .map(|n| n == 1);
        }
    };
    sql_query(include_str!("edit.sql"))
        .bind::<Text, _>(id)
        .bind::<Text, _>(action)
        .bind::<Text, _>(name)
        .bind::<Text, _>(work)
        .execute(c)
        .await
        .ok()
        .map(|n| n == 1)
}

#[cfg(test)]
mod tests;
