use crate::infrastructure::db::TextRow;
use crate::infrastructure::db::ValueRow;
use crate::infrastructure::db::{self, Result, invalid, offline};
use crate::mymedia::v1::{WatchStateRequest, WatchStateResponse};
use connectrpc::ConnectError;
use diesel::sql_query;
use diesel::sql_types::{Bool, Double, Integer, Text};
use diesel_async::RunQueryDsl;

fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

pub(super) async fn handle(
    pool: &db::Db,
    request: WatchStateRequest,
) -> Result<WatchStateResponse> {
    let mut reply = WatchStateResponse::default();
    let mut conn = db::connection(pool).await?;
    if request.action == "bookmarks" {
        if (!request.item_id.is_empty() && !uuid(&request.item_id))
            || (!request.after.is_empty() && !uuid(&request.after))
        {
            return Err(invalid("书签查询参数无效"));
        }
        let rows = sql_query(include_str!("bookmarks.sql"))
            .bind::<Text, _>(&request.item_id)
            .bind::<Text, _>(&request.after)
            .load::<ValueRow>(&mut *conn)
            .await
            .map_err(offline)?;
        for row in rows {
            reply
                .bookmarks
                .push(serde_json::from_value(row.data).map_err(offline)?);
        }
        if reply.bookmarks.len() > 50 {
            reply.bookmarks.truncate(50);
            reply.next.clone_from(&reply.bookmarks[49].id);
        }
        return Ok(reply);
    }
    let mark = request
        .bookmark
        .as_option()
        .ok_or_else(|| invalid("缺少书签"))?;
    let remove = request.action == "deleteBookmark";
    if !uuid(&mark.id)
        || !uuid(&mark.item_id)
        || mark.name.chars().count() > 120
        || mark.note.chars().count() > 2000
        || mark.name.contains('\0')
        || mark.note.contains('\0')
        || !mark.start.is_finite()
        || mark.start < 0.
        || !mark.end.is_finite()
        || (mark.end != 0. && mark.end <= mark.start)
        || mark.revision >= i32::MAX as u32
        || (remove && mark.revision == 0)
    {
        return Err(invalid("请检查书签名称、备注、位置和版本"));
    }
    // The client generates a stable UUID before sending. A repeated create
    // cannot overwrite edits, and a stale edit cannot resurrect a deletion.
    let changed = sql_query(include_str!("save_bookmark.sql"))
        .bind::<Text, _>(&mark.id)
        .bind::<Text, _>(&mark.item_id)
        .bind::<Double, _>(mark.start)
        .bind::<Double, _>(mark.end)
        .bind::<Text, _>(&mark.name)
        .bind::<Text, _>(&mark.note)
        .bind::<Integer, _>(mark.revision as i32)
        .bind::<Bool, _>(remove)
        .get_result::<TextRow>(&mut *conn)
        .await
        .map_err(offline)?;
    reply.affected = match changed.data.as_str() {
        "changed" => 1,
        "replay" => 0,
        "missing" => return Err(invalid("视频不存在")),
        _ => {
            return Err(ConnectError::failed_precondition(
                "书签已更改，请刷新后重试",
            ));
        }
    };
    Ok(reply)
}
