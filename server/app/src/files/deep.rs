use super::periodic;
use crate::media::bandwidth::Input;
use crate::{
    background,
    db::Database,
    db::TextRow,
    db::{self, Result, invalid, offline},
    library, media, resources,
};
use diesel::{
    sql_query,
    sql_types::{BigInt, Bool, Integer, Text},
};
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{path::Path, process::Stdio, sync::Arc, time::Duration};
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
 ON CONFLICT(item_id) DO UPDATE SET fingerprint=excluded.fingerprint,due=excluded.due,status='queued',findings='[]',updated=now(),automatic=false
 WHERE mymedia.deep_check.status NOT IN ('running','queued','paused')")
 .bind::<Text,_>(id).bind::<Text,_>(r.item).bind::<BigInt,_>(r.revision).bind::<Integer,_>(r.delay)
 .execute(c).await.map_err(offline)?;
    if n != 1 {
        return Err(invalid("文件已变化、不可读取或正在排队"));
    }
    Ok(json!({"queued":true}))
}
pub(crate) async fn list(c: &mut db::Conn, id: &str) -> Result<Value> {
    let row=sql_query("SELECT coalesce(json_agg(r),'[]')::text data FROM (
 SELECT c.id,c.path,d.status,d.automatic,d.due,d.findings,d.fingerprint<>c.fingerprint AS stale FROM mymedia.deep_check d JOIN mymedia.catalog c ON c.id=d.item_id
 WHERE c.library_id=$1::uuid AND NOT c.removed ORDER BY d.updated DESC LIMIT 100) r")
 .bind::<Text,_>(id).get_result::<TextRow>(c).await.map_err(offline)?;
    serde_json::from_str(&row.data).map_err(offline)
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
fn seconds(line: &str, key: &str) -> Option<f64> {
    line.split_once(key)?
        .1
        .split_whitespace()
        .next()?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}
// Compare the same primary streams that FFmpeg decodes. Ignore ordinary codec preroll.
pub(super) fn offset(data: &Value) -> Option<i64> {
    let tracks = data["streams"].as_array()?;
    let start = |kind: &str| {
        tracks.iter().find(|v| v["codec_type"]==kind && v["disposition"]["attached_pic"]!=1)?["start_time"].as_str()?.parse::<f64>().ok()
    };
    let delta = start("audio")? - start("video")?;
    (delta.is_finite() && delta.abs() >= 0.25).then(|| (delta * 1000.).round() as i64)
}
// FFmpeg may report the same damaged element twice while resynchronizing.
// Keep the byte position, never the original log line or a private file name.
fn ebml_position(line: &str) -> Option<u64> {
    if !(line.contains("[error]") || line.contains("[fatal]"))
        || !line.contains("invalid as first byte of an EBML number")
    {
        return None;
    }
    line.split_once(" at pos ")?
        .1
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

pub(super) fn record_ebml(line: &str, position: f64, found: &mut Vec<Value>) -> bool {
    let Some(byte) = ebml_position(line) else {
        return false;
    };
    if !found.iter().any(|issue| issue["byteOffset"] == byte) {
        found.push(json!({"kind":"EBML 封装异常","at":position.max(0.),"byteOffset":byte}));
    }
    true
}

pub(super) fn outcome(success: bool, mut found: Vec<Value>) -> (&'static str, Value) {
    if success {
        return ("done", Value::Array(found));
    }
    // A fatal header error aborts decoding. Preserve specific container
    // diagnostics without presenting incomplete filter results as a full scan.
    found.retain(|issue| issue["byteOffset"].is_u64());
    ("failed", Value::Array(found))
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
    if media::hls::manifest(&t.path) {
        return Err(std::io::Error::other("不支持清单深度检查"));
    }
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
    let path = limited.as_ref().map_or(t.path.as_str(), |i| i.url.as_str());
    let mut found = Vec::new();
    if let Some(output) = media::probe::inspect(path).await
        && output.status.success()
        && let Ok(data) = serde_json::from_slice::<Value>(&output.stdout)
        && let Some(ms) = offset(&data)
    {
        found.push(json!({"kind":"疑似音画不同步","at":0,"offsetMs":ms}));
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
        if let Some(us) = seconds(&line, "out_time_us=") {
            position = us / 1e6;
            elapsed.store(us as u64, Relaxed);
        }
        if found.len() >= 500 {
            continue;
        }
        if record_ebml(&line, position, &mut found) {
            continue;
        }
        let issue = if line.contains("blackdetect") {
            seconds(&line, "black_start:").map(|v| ("黑屏", v))
        } else if line.contains("freezedetect") {
            seconds(&line, "freeze_start:").map(|v| ("冻结", v))
        } else if line.contains("silencedetect") {
            seconds(&line, "silence_start:").map(|v| ("静音", v))
        } else if line.contains("non monoton")
            || line.contains("Non-monoton")
            || line.contains("invalid DTS")
        {
            Some(("时间戳异常", position))
        } else if line.contains("[error]") || line.contains("[fatal]") {
            Some(("解码异常", position))
        } else {
            None
        };
        if let Some((kind, at)) = issue {
            found.push(json!({"kind":kind,"at":at.max(0.)}));
        }
    }
    Ok(outcome(child.wait().await?.success(), found))
}

async fn tick(pool: &db::Db, schedule: bool) -> Result<()> {
    if schedule {
        periodic::enqueue(pool).await?;
        // Playback can return a running auto check to the queue after its plan was disabled.
        sql_query("DELETE FROM mymedia.deep_check d USING mymedia.catalog c, mymedia.deep_schedule s
     WHERE d.automatic AND d.status='queued' AND d.item_id=c.id AND s.library_id=c.library_id AND s.days=0 AND s.cron=''")
     .execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    }
    let rows=sql_query("WITH gate AS MATERIALIZED(SELECT mymedia.work_claim('deep',$1) locked), pick AS (
 SELECT d.item_id FROM mymedia.deep_check d,gate WHERE gate.locked AND mymedia.dependencies_ready(d.item_id,'deep')
 AND NOT EXISTS (SELECT FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
                 WHERE c.id=d.item_id AND NOT c.removed AND c.root=ANY(l.unavailable))
 AND d.due<=now() AND ((d.status='queued' AND (d.retry_at IS NULL OR d.retry_at<=now())) OR (d.status='running' AND d.updated<now()-interval '1 minute'))
 ORDER BY d.priority DESC,(d.status='running') DESC,d.due,d.item_id LIMIT 1 FOR UPDATE OF d SKIP LOCKED)
 UPDATE mymedia.deep_check d SET status='running',updated=now(),lease=gen_random_uuid()
 FROM pick,mymedia.catalog c,mymedia.library l WHERE d.item_id=pick.item_id AND c.id=d.item_id AND l.id=c.library_id
 RETURNING json_build_object('id',c.id,'fingerprint',d.fingerprint,'path',c.path,'lease',d.lease,
 'library',l.id,'cpu',coalesce((SELECT cpu_percent FROM mymedia.deep_schedule WHERE library_id=l.id),100),'mib',coalesce((SELECT mib_per_second FROM mymedia.deep_schedule WHERE library_id=l.id),0),
 'rate',coalesce((SELECT rate FROM mymedia.deep_schedule WHERE library_id=l.id),3),
 'root',CASE WHEN NOT c.removed AND NOT c.held AND NOT l.retired AND c.root=ANY(l.roots) AND c.fingerprint=d.fingerprint THEN c.root ELSE '' END)::text data")
 .bind::<Bool,_>(resources::playback_active()).load::<TextRow>(&mut db::connection(pool).await?).await.map_err(offline)?;
    let Some(row) = rows.into_iter().next() else {
        return background::analysis::tick(pool).await;
    };
    let task: Task = serde_json::from_str(&row.data).map_err(offline)?;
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
            match background::heartbeat(pool,"deep",&task.lease,AtomicU64::load(&elapsed,Relaxed) as f64/1e6).await? {
                    None=>return Ok(()),
                    Some(false)=>break ("queued",json!([])),
                    Some(true)=>{}
                }
            }
            }
        }
    } else {
        ("failed", json!([]))
    };
    sql_query("UPDATE mymedia.deep_check SET updated=now(),status=$2,findings=$3::jsonb,lease=NULL WHERE lease=$1::uuid AND item_id=$4::uuid")
 .bind::<Text,_>(task.lease).bind::<Text,_>(state).bind::<Text,_>(issues.to_string()).bind::<Text,_>(task.id).execute(&mut db::connection(pool).await?).await.map_err(offline)?;
    Ok(())
}

pub(crate) async fn worker(database: Arc<Database>) {
    let mut workers = tokio::task::JoinSet::new();
    for lane in 0..4 {
        let database = database.clone();
        workers.spawn(async move {
            sleep(Duration::from_millis(lane * 400)).await;
            loop {
                sleep(Duration::from_secs(5)).await;
                if let Ok(pool) = database.ready().await
                    && tick(pool, lane == 0).await.is_err()
                {
                    tracing::warn!("deep queue unavailable");
                }
            }
        });
    }
    while workers.join_next().await.is_some() {}
}
