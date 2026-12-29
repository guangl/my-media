//! Stream typed rows into transaction-local tables without per-field SQL binds.
use super::ImportResult;
use crate::infrastructure::db;
use metadata_providers::mapping::Record;
use serde::Deserialize;
use serde_json::{Number, Value};
use std::pin::pin;
use tokio_postgres::{
    Transaction,
    binary_copy::BinaryCopyInWriter,
    types::{ToSql, Type},
};

#[cfg(test)]
#[path = "../../../../tests/app/metadata/mapping_sync/stage/tests.rs"]
mod tests;

pub(super) async fn load(
    tx: &Transaction<'_>,
    rows: Vec<Record>,
    episode: bool,
) -> ImportResult<()> {
    // Only episode targets carry an additional parent subject. The provider
    // has already checked unique parent keys and non-empty target lists.
    let types = [
        Type::INT4,
        Type::INT4,
        Type::TEXT,
        Type::INT4,
        Type::INT4,
        Type::INT4,
        Type::INT4,
    ];
    let (sql, types) = if episode {
        (
            "COPY new_episode_target(bangumi_episode,position,kind,tmdb_id,season,episode,bangumi) FROM STDIN WITH (FORMAT binary)",
            types.as_slice(),
        )
    } else {
        (
            "COPY new_subject_target(bangumi,position,kind,tmdb_id,season,episode) FROM STDIN WITH (FORMAT binary)",
            &types[..6],
        )
    };
    let mut writer = pin!(BinaryCopyInWriter::new(tx.copy_in(sql).await?, types));
    let mut properties = Vec::new();
    for row in rows {
        let key = if episode {
            row.bangumi_episode.ok_or("missing episode key")?
        } else {
            row.bangumi
        };
        for (index, target) in row.targets.into_iter().enumerate() {
            let position = i32::try_from(index + 1)?;
            let fields: [&(dyn ToSql + Sync); 7] = [
                &key,
                &position,
                &target.kind,
                &target.id,
                &target.season,
                &target.episode,
                &row.bangumi,
            ];
            writer.as_mut().write(&fields[..types.len()]).await?;
            if !target.extra.is_empty() {
                db::properties(
                    &mut properties,
                    &[key.into(), position.into()],
                    &Value::Object(target.extra),
                );
            }
        }
    }
    writer.as_mut().finish().await?;
    if !properties.is_empty() {
        copy_properties(tx, episode, properties).await?;
    }
    Ok(())
}

// The shared property encoder preserves nested paths, nulls and empty containers.
// Numeric literals travel as text until the final cast to PostgreSQL numeric.
#[derive(Deserialize)]
struct Property {
    key: i32,
    position: i32,
    ordinal: i32,
    path: Vec<String>,
    kind: String,
    string_value: Option<String>,
    number_value: Option<Number>,
    boolean_value: Option<bool>,
}

async fn copy_properties(
    tx: &Transaction<'_>,
    episode: bool,
    rows: Vec<Value>,
) -> ImportResult<()> {
    let sql = if episode {
        "COPY new_episode_property(bangumi_episode,position,ordinal,path,kind,string_value,number_value,boolean_value) FROM STDIN WITH (FORMAT binary)"
    } else {
        "COPY new_subject_property(bangumi,position,ordinal,path,kind,string_value,number_value,boolean_value) FROM STDIN WITH (FORMAT binary)"
    };
    let mut writer = pin!(BinaryCopyInWriter::new(
        tx.copy_in(sql).await?,
        &[
            Type::INT4,
            Type::INT4,
            Type::INT4,
            Type::TEXT_ARRAY,
            Type::TEXT,
            Type::TEXT,
            Type::TEXT,
            Type::BOOL
        ],
    ));
    for row in rows {
        let p: Property = serde_json::from_value(row)?;
        let number = p.number_value.map(|v| v.to_string());
        writer
            .as_mut()
            .write(&[
                &p.key,
                &p.position,
                &p.ordinal,
                &p.path,
                &p.kind,
                &p.string_value,
                &number,
                &p.boolean_value,
            ])
            .await?;
    }
    writer.as_mut().finish().await?;
    Ok(())
}
