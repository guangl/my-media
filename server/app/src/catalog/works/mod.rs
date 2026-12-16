use crate::db::{self, Conn};
use crate::search::Search;
use crate::shelf::uuid;
use crate::viewing::Data;
use diesel::sql_query;
use diesel::sql_types::{Array, Bool, Integer, Text};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Query {
    search: String,
    kind: String,
    favorites: bool,
    item: String,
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
            && self.offset >= 0
    }
}

pub(crate) async fn read(pool: &db::Db, search: &Search, q: Query) -> Option<Value> {
    let matches = search
        .candidates(pool, "", q.search.trim())
        .await
        .unwrap_or_default();
    let mut c = db::connection(pool).await.ok()?;
    let row = sql_query(include_str!("read.sql"))
        .bind::<Text, _>(q.search.trim())
        .bind::<Text, _>(q.kind)
        .bind::<Bool, _>(q.favorites)
        .bind::<Text, _>(q.item)
        .bind::<Integer, _>(q.offset)
        .bind::<Array<Text>, _>(matches)
        .get_result::<Data>(&mut c)
        .await
        .ok()?;
    serde_json::from_str(&row.data).ok()
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub(crate) enum Edit {
    Assign { name: String },
    Separate,
    Reset,
}

impl Edit {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Assign { name } => {
                (1..=160).contains(&name.trim().chars().count())
                    && !name.chars().any(char::is_control)
            }
            _ => true,
        }
    }
}

pub(crate) async fn edit(c: &mut Conn, id: String, edit: Edit) -> Option<bool> {
    let name = match edit {
        Edit::Assign { name } => name.trim().to_owned(),
        Edit::Separate => String::new(),
        Edit::Reset => {
            return sql_query(
                "DELETE FROM mymedia.work_group_override o USING mymedia.catalog c
                 WHERE c.id=$1::uuid AND o.identity=mymedia.work_key(c.library_id,c.series,c.year,c.id)",
            )
            .bind::<Text, _>(id)
            .execute(c)
            .await
            .ok()
            .map(|_| true);
        }
    };
    let statement = "INSERT INTO mymedia.work_group_override(identity,library_id,name)
        SELECT mymedia.work_key(c.library_id,c.series,c.year,c.id),c.library_id,$2
        FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
        WHERE c.id=$1::uuid AND NOT c.removed AND NOT l.retired AND l.kind IN ('movie','series','anime','documentary')
        ON CONFLICT(identity) DO UPDATE SET name=excluded.name";
    sql_query(statement)
        .bind::<Text, _>(id)
        .bind::<Text, _>(name)
        .execute(c)
        .await
        .ok()
        .map(|n| n == 1)
}

#[cfg(test)]
mod tests;
