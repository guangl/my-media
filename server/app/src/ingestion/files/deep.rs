use super::periodic;
use crate::media::bandwidth::{Input, Source};
use crate::{
    infrastructure::db::ValueRow,
    infrastructure::db::{self, Result, invalid, offline},
    infrastructure::leases,
    infrastructure::resources,
    library, media,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Integer, Text},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use media_probe_core::diagnostics::{check_source, elapsed_us, outcome, record, sync_finding};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::{sleep, timeout},
};

#[derive(Deserialize)]
pub(crate) struct Request {
    item: String,
    revision: i64,
    delay: i32,
}

pub(crate) async fn submit(c: &mut db::Conn, id: &str, r: Request) -> Result<Value> {
    if !(0..=10080).contains(&r.delay) {
        return Err(invalid("仅支持七天内的任务"));
    }
    let n=sql_query("INSERT INTO mymedia.deep_check(item_id,fingerprint,due)
 SELECT id,fingerprint,now()+make_interval(mins=>$4) FROM mymedia.review_file
 WHERE library_id=$1::uuid AND id=$2::uuid AND revision=$3
 ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,due=excluded.due,status='queued',finding_count=0,updated=now(),automatic=false
 WHERE mymedia.deep_check.status NOT IN ('running','queued','paused')")
 .bind::<Text,_>(id).bind::<Text,_>(r.item).bind::<BigInt,_>(r.revision).bind::<Integer,_>(r.delay)
 .execute(c).await.map_err(offline)?;
    if n != 1 {
        return Err(invalid("文件已变化、不可读取或正在排队"));
    }
    Ok(json!({"queued":true}))
}
pub(crate) async fn list(c: &mut db::Conn, id: &str) -> Result<Value> {
    let findings=sql_query("WITH page AS (
        SELECT c.id,c.path,d.status,d.automatic,d.due,d.updated,d.fingerprint<>c.fingerprint AS stale
        FROM mymedia.deep_check d JOIN mymedia.catalog_item c ON c.id=d.item_id
        WHERE c.library_id=$1::uuid AND NOT c.removed ORDER BY d.updated DESC,c.id LIMIT 100)
        SELECT p.id,p.path,p.status,p.automatic,p.due,p.stale,f.kind,f.at_seconds AS at,
        f.offset_ms AS \"offsetMs\",f.byte_offset AS \"byteOffset\"
        FROM page p LEFT JOIN mymedia.deep_finding f ON f.item_id=p.id ORDER BY p.updated DESC,p.id,f.position")
        .bind::<Text,_>(id).load::<ValueRow>(c).await.map_err(offline)?;
    let mut rows: Vec<ValueRow> = Vec::new();
    let mut issues = Vec::new();
    for mut row in findings {
        let mut finding = json!({});
        for k in ["kind", "at", "offsetMs", "byteOffset"] {
            let value = row
                .data
                .as_object_mut()
                .unwrap()
                .remove(k)
                .unwrap_or_default();
            if !value.is_null() {
                finding[k] = value;
            }
        }
        if rows
            .last()
            .is_none_or(|last| last.data["id"] != row.data["id"])
        {
            if let Some(last) = rows.last_mut() {
                last.data["findings"] = Value::Array(std::mem::take(&mut issues));
            }
            rows.push(row);
        }
        if !finding["kind"].is_null() {
            issues.push(finding);
        }
    }
    if let Some(last) = rows.last_mut() {
        last.data["findings"] = Value::Array(issues);
    }
    Ok(ValueRow::list(rows))
}
#[derive(Deserialize)]
struct Task {
    id: String,
    path: String,
    root: String,
    fingerprint: String,
    lease: String,
    rate: i32,
    mib: u32,
    cpu: u64,
    library: String,
}

fn valid(t: &Task) -> bool {
    library::check_root(&t.root).is_some_and(|p| Path::new(&t.path).starts_with(p))
        && media::same(&t.path, &t.fingerprint)
}
// Account for all FFmpeg threads. Keep the child unreaped until the final
// SIGCONT so its PID cannot be reused. Dropping inspect kills even a stopped child.
#[cfg(target_os = "linux")]
async fn cpu_time(pid: i32) -> Option<f64> {
    let stat = tokio::fs::read_to_string(format!("/proc/{pid}/stat"))
        .await
        .ok()?;
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    let user = fields.nth(11)?.parse::<u64>().ok()?;
    let system = fields.next()?.parse::<u64>().ok()?;
    // SAFETY: sysconf takes a constant, no pointers.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    (hz > 0).then(|| (user + system) as f64 / hz as f64)
}
#[cfg(target_os = "macos")]
#[allow(deprecated)] // libc exports the system timebase conversion on Darwin.
async fn cpu_time(pid: i32) -> Option<f64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v2>::uninit();
    // SAFETY: the buffer matches RUSAGE_INFO_V2 and is read only on success.
    unsafe {
        if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, usage.as_mut_ptr().cast()) != 0 {
            return None;
        }
        let data = usage.assume_init();
        let mut scale = std::mem::zeroed();
        if libc::mach_timebase_info(&mut scale) != 0 || scale.denom == 0 {
            return None;
        }
        Some(
            (data.ri_user_time + data.ri_system_time) as f64 * scale.numer as f64
                / scale.denom as f64
                / 1e9,
        )
    }
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn cpu_time(_: i32) -> Option<f64> {
    None
}

pub(super) fn cpu_pause(used: f64, wall: f64, percent: u64) -> Duration {
    Duration::from_secs_f64((used * 100. / percent as f64 - wall).max(0.))
}

async fn inspect(t: &Task, elapsed: &AtomicU64) -> std::io::Result<(&'static str, Value)> {
    check_source(media::hls::manifest(&t.path)).map_err(std::io::Error::other)?;
    let limited = if t.mib > 0 || media::discs::image(&t.path) {
        Some(
            Input::start(
                &t.library,
                &t.lease,
                t.path.clone(),
                t.fingerprint.clone(),
                t.mib,
            )
            .await?,
        )
    } else {
        None
    };
    let source = limited
        .as_ref()
        .map_or(Source::File(&t.path), Source::Reader);
    let path = source.path();
    let mut found = Vec::new();
    if let Some(output) = media::probe::inspect_source(source).await
        && output.status.success()
        && let Ok(data) = serde_json::from_slice::<Value>(&output.stdout)
        && let Some(finding) = sync_finding(&data)
    {
        found.push(finding);
    }
    let _guard = resources::background_child(true).await;
    let mut cmd = Command::new("ffmpeg");
    if limited.is_some() {
        media::probe::limit_network_input(&mut cmd);
    }
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-nostats",
        "-loglevel",
        "level+info",
        "-protocol_whitelist",
        if limited.is_some() {
            "http,tcp"
        } else {
            "file"
        },
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-readrate",
        &t.rate.to_string(),
        "-i",
        path,
        "-map",
        "0:V:0",
        "-map",
        "0:a?",
        "-vf",
        "blackdetect=d=2:pix_th=0.10,freezedetect=n=-55dB:d=3",
        "-af",
        "silencedetect=noise=-50dB:d=3",
        "-progress",
        "pipe:2",
        "-f",
        "null",
        "-",
    ])
    .env("no_proxy", "127.0.0.1")
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .kill_on_drop(true);
    let mut child = cmd.spawn()?;
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let mut position: f64 = 0.;
    let pid = child
        .id()
        .ok_or_else(|| std::io::Error::other("missing child"))? as i32;
    let mut last = tokio::time::Instant::now();
    let mut previous = 0.;
    loop {
        let line = tokio::select! {
            line=lines.next_line()=>match line? {Some(line)=>line,None=>break},
            _=tokio::time::sleep_until(last+Duration::from_millis(150)), if t.cpu<100=>{
                let reading=cpu_time(pid).await;
                let wall=last.elapsed().as_secs_f64();
                let used=reading.map_or(wall,|total|(total-previous).max(0.));
                previous=reading.unwrap_or(previous+wall);
                // The outer lease heartbeat remains live during long pauses at low quotas.
                let pause=cpu_pause(used,wall,t.cpu);
                if !pause.is_zero(){
                    // SAFETY: pid belongs to the live, unreaped child above.
                    if unsafe{libc::kill(pid,libc::SIGSTOP)}==0 {
                        sleep(pause).await;
                        // SAFETY: this task still owns the same child.
                        if unsafe{libc::kill(pid,libc::SIGCONT)}!=0{return Err(std::io::Error::last_os_error());}
                    }
                }
                last=tokio::time::Instant::now();
                continue;
            }
        };
        if let Some(us) = elapsed_us(&line) {
            position = us / 1e6;
            elapsed.store(us as u64, Relaxed);
        }
        record(&line, position, &mut found);
    }
    Ok(outcome(child.wait().await?.success(), found))
}

pub(crate) async fn tick(pool: &db::Db, schedule: bool) -> Result<bool> {
    if schedule {
        periodic::enqueue(pool).await?;
        // Playback can return a running auto check to the queue after its plan was disabled.
        sql_query("DELETE FROM mymedia.deep_check d USING mymedia.catalog_item c, mymedia.deep_schedule s
     WHERE d.automatic AND d.status='queued' AND d.item_id=c.id AND s.library_id=c.library_id AND s.days=0 AND s.cron=''")
     .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    }
    let rows=sql_query("WITH gate AS MATERIALIZED(SELECT mymedia.work_claim('deep',$1) locked), pick AS (
 SELECT d.item_id FROM mymedia.deep_check d,gate WHERE gate.locked AND mymedia.dependencies_ready(d.item_id,'deep')
 AND NOT EXISTS (SELECT FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
                 WHERE c.id=d.item_id AND NOT c.removed AND c.root=ANY(l.unavailable))
 AND d.due<=now() AND ((d.status='queued' AND (d.retry_at IS NULL OR d.retry_at<=now())) OR (d.status='running' AND d.updated<now()-interval '1 minute'))
 ORDER BY d.priority DESC,(d.status='running') DESC,d.due,d.item_id LIMIT 1 FOR UPDATE OF d SKIP LOCKED)
 UPDATE mymedia.deep_check d SET status='running',updated=now(),lease=gen_random_uuid()
 FROM pick,mymedia.catalog_item c,mymedia.library l WHERE d.item_id=pick.item_id AND c.id=d.item_id AND l.id=c.library_id
 RETURNING c.id, d.fingerprint, c.path, d.lease, l.id AS library,
    coalesce((SELECT cpu_percent FROM mymedia.deep_schedule WHERE library_id=l.id),100) AS cpu,
    coalesce((SELECT mib_per_second FROM mymedia.deep_schedule WHERE library_id=l.id),0) AS mib,
    coalesce((SELECT rate FROM mymedia.deep_schedule WHERE library_id=l.id),3) AS rate,
    CASE WHEN NOT c.removed AND NOT c.held AND NOT l.retired AND c.root=ANY(l.roots) AND c.fingerprint=d.fingerprint THEN c.root ELSE '' END AS root")
 .bind::<Bool,_>(resources::playback_active()).load::<ValueRow>(&mut *db::connection(pool).await?).await.map_err(offline)?;
    let Some(row) = rows.into_iter().next() else {
        return Ok(false);
    };
    let task: Task = serde_json::from_value(row.data).map_err(offline)?;
    let (state, issues) = if valid(&task) {
        let elapsed = AtomicU64::new(0);
        let work = timeout(Duration::from_secs(43200), inspect(&task, &elapsed));
        tokio::pin!(work);
        loop {
            tokio::select! {
            result=&mut work =>break match result{
            Ok(Ok(f)) if valid(&task)=>f,
            _=>("failed",json!([]))},
            _=sleep(Duration::from_secs(3))=>{
            match leases::heartbeat(pool,"deep",&task.lease,AtomicU64::load(&elapsed,Relaxed) as f64/1e6).await? {
                    None=>return Ok(true),
                    Some(false)=>break ("queued",json!([])),
                    Some(true)=>{}
                }
            }
            }
        }
    } else {
        ("failed", json!([]))
    };
    db::connection(pool).await?.transaction::<_,diesel::result::Error,_>(async |conn|{
        let saved=sql_query("UPDATE mymedia.deep_check SET updated=now(),status=$2,finding_count=$4,lease=NULL WHERE lease=$1::uuid AND item_id=$3::uuid RETURNING status,finding_count")
            .bind::<Text,_>(task.lease).bind::<Text,_>(state).bind::<Text,_>(&task.id).bind::<Integer,_>(issues.as_array().unwrap().len() as i32).load::<ValueRow>(conn).await?;
        if let [result]=saved.as_slice(){
            if let Some((category,message))=media_probe_core::diagnostics::notice(result.data["status"].as_str().unwrap_or_default(),result.data["finding_count"].as_i64().unwrap_or_default()){
                db::item_notice(conn,&task.id,category,message).await?;
            }
            let rows=issues.as_array().unwrap().iter().enumerate().map(|(i,v)|json!([task.id,i+1,v["kind"],v["at"],v["offsetMs"],v["byteOffset"]])).collect::<Vec<_>>();
            db::insert(conn,"INSERT INTO mymedia.deep_finding(item_id,position,kind,at_seconds,offset_ms,byte_offset)",
                &["uuid","integer","text","float8","bigint","bigint"],&rows).await?;
        }
        Ok(())
    }).await.map_err(offline)?;
    Ok(true)
}
