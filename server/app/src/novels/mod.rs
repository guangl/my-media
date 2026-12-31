//! Work-level serial fiction subscriptions. The video scheduler owns no book state.
use crate::infrastructure::db::{self, Database};
use diesel::{
    QueryableByName, deserialize,
    pg::Pg,
    row::NamedRow,
    sql_query,
    sql_types::{BigInt, Bool, Text},
};
use diesel_async::RunQueryDsl;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Notify, time::sleep};
use uuid::Uuid;

mod source;
mod sync;

#[cfg(test)]
#[path = "../../../tests/app/novels/tests.rs"]
mod tests;

type Result<T> = std::result::Result<T, &'static str>;
const FAILED: &str = "小说订阅暂不可用，请稍后重试";
static WAKE: Notify = Notify::const_new();

const LIST: &str = "SELECT b.id::text,b.title,b.source_url AS url,b.enabled,b.finished,
            coalesce(b.lease_until>now(),false) AS checking,
            coalesce(extract(epoch FROM b.checked_at)::bigint,0) AS checked,
            extract(epoch FROM b.next_check)::bigint AS next,b.last_error AS error,b.revision,
            coalesce(t.position,0) AS count,coalesce(t.title,'') AS latest
            FROM mymedia.novel_subscription b LEFT JOIN LATERAL
            (SELECT position,title FROM mymedia.novel_chapter WHERE book_id=b.id ORDER BY position DESC LIMIT 1) t ON true
            ORDER BY b.created_at DESC,b.id";

const ADD: &str = "INSERT INTO mymedia.novel_subscription(title,source_url,links_selector,body_selector,reverse_order)
            VALUES($1,$2,$3,$4,$5) ON CONFLICT(source_url) DO NOTHING RETURNING id::text AS data";

const METADATA: &str = "SELECT title,revision FROM mymedia.novel_subscription WHERE id=$1::uuid";

const CHAPTERS: &str = "SELECT source_key AS id,title,body FROM mymedia.novel_chapter WHERE book_id=$1::uuid ORDER BY position";

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Input {
    op: String,
    key: String,
    name: String,
    link: String,
    links: String,
    body: String,
    reverse: bool,
}

#[derive(Serialize)]
struct Chapter {
    id: String,
    title: String,
    body: String,
}

impl QueryableByName<Pg> for Chapter {
    fn build<'a>(row: &impl NamedRow<'a, Pg>) -> deserialize::Result<Self> {
        Ok(Self {
            id: NamedRow::get::<Text, _>(row, "id")?,
            title: NamedRow::get::<Text, _>(row, "title")?,
            body: NamedRow::get::<Text, _>(row, "body")?,
        })
    }
}

pub(crate) async fn handle(db: &Database, input: Input) -> Result<Value> {
    let mut c = db.conn().await.or(Err(FAILED))?;
    if input.op == "list" {
        let books = db::ValueRow::all(&mut c, LIST).await.or(Err(FAILED))?;
        return Ok(json!({"books":books}));
    }
    if input.op == "subscribe" {
        let title = input.name.trim();
        if title.is_empty() || title.len() > 300 || title.contains(char::is_control) {
            return Err("请输入有效的小说名称");
        }
        for rule in [&input.links, &input.body] {
            if !rule.is_empty() {
                source::selector(rule)?;
            }
        }
        let url = source::address(&input.link)?;
        let added = sql_query(ADD)
            .bind::<Text, _>(title)
            .bind::<Text, _>(url.as_str())
            .bind::<Text, _>(input.links)
            .bind::<Text, _>(input.body)
            .bind::<Bool, _>(input.reverse)
            .load::<db::TextRow>(&mut c)
            .await
            .or(Err(FAILED))?;
        let row = added.first().ok_or("这本小说已在订阅中")?;
        WAKE.notify_one();
        return Ok(json!({"id":row.data}));
    }
    let id = Uuid::parse_str(&input.key)
        .map_err(|_| "请指定小说")?
        .to_string();
    if input.op == "download" {
        let (book, chapters) = c
            .build_transaction()
            .repeatable_read()
            .read_only()
            .run::<_, diesel::result::Error, _>(async |conn| {
                let book = sql_query(METADATA)
                    .bind::<Text, _>(&id)
                    .get_result::<Metadata>(conn)
                    .await?;
                let chapters = sql_query(CHAPTERS)
                    .bind::<Text, _>(&id)
                    .load::<Chapter>(conn)
                    .await?;
                Ok((book, chapters))
            })
            .await
            .or(Err(FAILED))?;
        if chapters.is_empty() {
            return Err("还没有可下载的章节");
        }
        return Ok(
            json!({"id":id,"title":book.title,"revision":book.revision,"chapters":chapters}),
        );
    }
    let statement = match input.op.as_str() {
        "pause" => {
            "UPDATE mymedia.novel_subscription SET enabled=false,lease=NULL,lease_until=NULL WHERE id=$1::uuid AND enabled AND NOT finished"
        }
        "resume" => {
            "UPDATE mymedia.novel_subscription SET enabled=true,finished=false,next_check=now() WHERE id=$1::uuid AND (NOT enabled OR finished)"
        }
        "refresh" => {
            "UPDATE mymedia.novel_subscription SET next_check=now() WHERE id=$1::uuid AND enabled AND NOT finished AND (lease_until IS NULL OR lease_until<=now())"
        }
        "finish" => {
            "UPDATE mymedia.novel_subscription SET finished=true,lease=NULL,lease_until=NULL WHERE id=$1::uuid AND NOT finished"
        }
        "remove" => "DELETE FROM mymedia.novel_subscription WHERE id=$1::uuid",
        _ => return Err("未知的小说订阅操作"),
    };
    if sql_query(statement)
        .bind::<Text, _>(id)
        .execute(&mut c)
        .await
        .or(Err(FAILED))?
        == 0
    {
        return Err("订阅状态已变化，请刷新后重试");
    }
    WAKE.notify_one();
    Ok(json!({"ok":true}))
}

struct Metadata {
    title: String,
    revision: i64,
}

impl QueryableByName<Pg> for Metadata {
    fn build<'a>(row: &impl NamedRow<'a, Pg>) -> deserialize::Result<Self> {
        Ok(Self {
            title: NamedRow::get::<Text, _>(row, "title")?,
            revision: NamedRow::get::<BigInt, _>(row, "revision")?,
        })
    }
}

pub(crate) async fn monitor(db: Arc<Database>) {
    loop {
        let delay = sync::step(&db).await.unwrap_or(Duration::from_secs(30));
        tokio::select! {_=sleep(delay)=>{},_=WAKE.notified()=>{}}
    }
}
