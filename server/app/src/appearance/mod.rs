use crate::{db::Conn, db::TextRow};
use diesel::{
    OptionalExtension, sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Update {
    revision: i64,
    settings: Value,
}

pub(crate) enum Failure {
    Conflict,
    Invalid,
    Database,
}

pub(crate) async fn load(c: &mut Conn, change: Option<Update>) -> Result<Value, Failure> {
    let row = if let Some(change) = change {
        let settings = change.settings.to_string();
        if change.revision < 0
            || !change.settings.is_object()
            || settings.len() > 1 << 20
            || settings.contains("\\u0000")
        {
            return Err(Failure::Invalid);
        }
        sql_query(
            "UPDATE mymedia.appearance SET settings=$1::jsonb,revision=revision+1
          WHERE singleton AND revision=$2
          RETURNING json_build_object('revision',revision,'settings',settings)::text AS data",
        )
        .bind::<Text, _>(settings)
        .bind::<BigInt, _>(change.revision)
        .get_result::<TextRow>(c)
        .await
        .optional()
        .map_err(|_| Failure::Database)?
        .ok_or(Failure::Conflict)?
    } else {
        sql_query("SELECT json_build_object('revision',revision,'settings',settings)::text AS data FROM mymedia.appearance WHERE singleton")
        .get_result::<TextRow>(c).await.map_err(|_|Failure::Database)?
    };
    serde_json::from_str(&row.data).map_err(|_| Failure::Database)
}
