//! One shared cursor per stable catalog item, independent of video watch state.
use crate::infrastructure::db::Conn;
use diesel::{
    OptionalExtension, QueryResult, QueryableByName, sql_query,
    sql_types::{BigInt, Bool, Double, Integer, Nullable, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "../../../../tests/app/user/local_progress/tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, QueryableByName, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Progress {
    #[diesel(sql_type = BigInt)]
    version: i64,
    #[diesel(sql_type = Integer)]
    index: i32,
    #[diesel(sql_type = BigInt)]
    position_ms: i64,
    #[diesel(sql_type = Double)]
    fraction: f64,
}

pub(crate) enum Outcome {
    Current(Progress),
    Conflict(Progress),
    Invalid,
    Missing,
}

#[derive(QueryableByName)]
struct Cursor {
    #[diesel(embed)]
    progress: Progress,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Bool)]
    indexed: bool,
    #[diesel(sql_type = Nullable<Double>)]
    duration: Option<f64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    start_ms: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    next_ms: Option<i64>,
}

impl Cursor {
    fn accepts(&self, value: Progress) -> bool {
        if !self.indexed || value.version < 0 || value.position_ms < 0 {
            return false;
        }
        match self.kind.as_str() {
            "comic" => value.position_ms == 0 && value.fraction == 0.,
            "novel" => value.position_ms == 0 && (0.0..=1.0).contains(&value.fraction),
            "music" => {
                value.fraction == 0.
                    && self.duration.is_some_and(|seconds| {
                        seconds.is_finite()
                            && seconds > 0.
                            && value.position_ms <= (seconds * 1000.).round() as i64
                    })
                    && self
                        .start_ms
                        .is_some_and(|start| value.index == 0 || value.position_ms >= start)
                    && self.next_ms.is_none_or(|end| value.position_ms < end)
            }
            _ => false,
        }
    }

    fn current(&self) -> Progress {
        // Rescanning may shrink the directory or move CUE boundaries. Restart
        // at the beginning but preserve the concurrency token in that case.
        if self.accepts(self.progress) {
            self.progress
        } else {
            Progress {
                version: self.progress.version,
                ..Progress::default()
            }
        }
    }
}

async fn load(
    conn: &mut Conn,
    id: &str,
    revision: i64,
    fingerprint: &str,
    requested: Option<i32>,
) -> QueryResult<Option<Cursor>> {
    // Recheck the source after the filesystem check and keep it stable until
    // the update commits. Writers can share this lock and race on the cursor.
    let lock = if requested.is_some() {
        " FOR SHARE OF s"
    } else {
        ""
    };
    sql_query(format!(
        "SELECT s.kind, s.probe_duration AS duration, t.position IS NOT NULL AS indexed,
                t.start_ms, n.start_ms AS next_ms, coalesce(p.version,0) AS version,
                coalesce(p.unit_index,0) AS index, coalesce(p.position_ms,0) AS position_ms,
                coalesce(p.fraction,0) AS fraction
         FROM mymedia.local_media_source s
         LEFT JOIN mymedia.local_media_progress p ON p.item_id=s.id
         LEFT JOIN mymedia.catalog_content t ON t.item_id=s.id
             AND t.position=1+coalesce($4,p.unit_index,0)
         LEFT JOIN mymedia.catalog_content n ON n.item_id=s.id AND n.position=t.position+1
         WHERE s.id=$1::uuid AND s.revision=$2 AND s.fingerprint=$3{lock}",
    ))
    .bind::<Text, _>(id)
    .bind::<BigInt, _>(revision)
    .bind::<Text, _>(fingerprint)
    .bind::<Nullable<Integer>, _>(requested)
    .get_result(conn)
    .await
    .optional()
}

pub(crate) async fn access(
    conn: &mut Conn,
    id: &str,
    revision: i64,
    fingerprint: &str,
    change: Option<Progress>,
) -> QueryResult<Outcome> {
    let Some(change) = change else {
        return Ok(load(conn, id, revision, fingerprint, None)
            .await?
            .map_or(Outcome::Missing, |row| Outcome::Current(row.current())));
    };
    if !(0..20_000).contains(&change.index) {
        return Ok(Outcome::Invalid);
    }
    conn.transaction(async |conn| {
        let Some(row) = load(conn, id, revision, fingerprint, Some(change.index)).await? else {
            return Ok(Outcome::Missing);
        };
        if !row.accepts(change) {
            return Ok(Outcome::Invalid);
        }
        let sql = if change.version == 0 {
            "INSERT INTO mymedia.local_media_progress(item_id,unit_index,position_ms,fraction,version)
             VALUES($1::uuid,$2,$3,$4,$5+1) ON CONFLICT(item_id) DO NOTHING"
        } else {
            "UPDATE mymedia.local_media_progress
             SET unit_index=$2, position_ms=$3, fraction=$4, version=version+1
             WHERE item_id=$1::uuid AND version=$5"
        };
        let changed = sql_query(sql)
            .bind::<Text, _>(id)
            .bind::<Integer, _>(change.index)
            .bind::<BigInt, _>(change.position_ms)
            .bind::<Double, _>(change.fraction)
            .bind::<BigInt, _>(change.version)
            .execute(conn)
            .await?;
        if changed == 1 {
            return Ok(Outcome::Current(Progress { version: change.version + 1, ..change }));
        }
        // A competing insert might have been invisible in the first snapshot.
        // Read its committed value in a new READ COMMITTED statement.
        Ok(load(conn, id, revision, fingerprint, None).await?
            .map_or(Outcome::Missing, |row| Outcome::Conflict(row.current())))
    }).await
}
