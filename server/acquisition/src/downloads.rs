//! qBittorrent API. Never act on a hash until tag, expected hash and save path agree.
use crate::{
    Acquisition, Result, delivery, entries, id, merge,
    model::{self, active},
    network::{self, bytes, read},
    now, num, remove, s, var,
};
pub(crate) use mymedia_subscriptions::torrent::{digest, hex, magnet, torrent_hash};
#[cfg(test)]
pub(crate) use mymedia_subscriptions::torrent::{info_bytes, skip};
use reqwest::{
    Url,
    blocking::{
        Client, ClientBuilder, RequestBuilder,
        multipart::{Form, Part},
    },
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) mod selection;

pub(crate) fn engine(job: &Value) -> &'static str {
    if job["_xl"].is_object() {
        "迅雷"
    } else {
        "qBittorrent"
    }
}

pub(crate) fn collides(jobs: &Value, job: &Value) -> bool {
    let hash = &job["_expected"];
    hash.is_string()
        && entries(jobs).any(|(_, other)| {
            active(other)
                && (other["_expected"] == *hash
                    || other["_swap"]["next"]["_expected"] == *hash
                    || job["url"].is_string() && job["url"] == other["url"])
        })
}

// Xunlei NAS has five execution slots. Count our reservations before
// resolving a new upgrade, including requests with an uncertain receipt.
pub(crate) const XUNLEI_SLOTS: usize = 5;
pub(crate) fn xunlei_load(st: &Value) -> usize {
    ["jobs", "_upgrades"]
        .into_iter()
        .flat_map(|section| entries(&st[section]))
        .filter(|(_, j)| {
            j["_xl"].is_object()
                && j["_parkedUntil"].is_null()
                && active(j)
                && !matches!(s(&j["state"]), "待核验" | "已暂停" | "暂停")
        })
        .count()
}

pub(crate) const IN_FLIGHT: &str = "同一资源正在升级其他条目";
pub(crate) const DUPLICATE: &str = "下载器已有此版本或种子无效，请选择其他版本";
const INVALID: &str = "无法核实下载任务";
pub(crate) fn remote(tag: &str) -> String {
    let stage =
        crate::config("QB_STAGE").unwrap_or_else(|_| "/downloads/media-subscriptions".into());
    format!("{}/{tag}", stage.trim_end_matches('/'))
}
fn tags(t: &Value) -> impl Iterator<Item = &str> {
    s(&t["tags"])
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
}
pub fn task<'a>(tasks: &'a [Value], job: &Value) -> Result<Option<&'a Value>> {
    let tag = s(&job["tag"]);
    let mut matches = tasks.iter().filter(|x| tags(x).any(|t| t == tag));
    let Some(t) = matches.next() else {
        return Ok(None);
    };
    let hash = digest(s(&t["hash"])).ok_or(INVALID)?;
    if matches.next().is_some()
        || s(&t["save_path"]).trim_end_matches('/') != remote(tag)
        || !model::matches(r"^[a-zA-Z0-9][a-zA-Z0-9._-]*$", tag)
    {
        return Err(INVALID);
    }
    let expected = digest(s(&job["_expected"]))
        .or_else(|| magnet(s(&job["url"])))
        .or_else(|| digest(s(&job["hash"])));
    if expected.as_ref() != Some(&hash)
        || job.get("hash").is_some() && digest(s(&job["hash"])).as_ref() != Some(&hash)
    {
        return Err(INVALID);
    }
    Ok(Some(t))
}
pub(crate) fn contains_hash(tasks: &[Value], hash: &str) -> bool {
    tasks
        .iter()
        .any(|t| digest(s(&t["hash"])).as_deref() == Some(hash))
}

// Task responses can also contain paths, URLs and credentials. Only show
// short diagnostics from error fields, never the response or a raw log line.
pub(crate) fn error_message<'a>(fields: &[&'a Value]) -> Option<&'a str> {
    fields.iter().map(|v|s(v).trim()).find(|msg|
        model::matches(r"^(?:[\p{Han}，。！？、（）： ]{2,100}(?:[0-9]{1,8}）?)?|No space left on device|Permission denied|Read-only file system|Input/output error|No such file or directory|Connection timed out)$",msg))
}

pub(crate) fn observe_error(job: &mut Value, t: &Value) {
    let detail = match s(&t["state"]) {
        "missingFiles" => "qBittorrent · 下载文件缺失（missingFiles）",
        "error" if job["_xl"].is_object() => s(&t["detail"]),
        "error" => {
            let message = error_message(&[&t["error_string"], &t["error_message"], &t["error"]])
                .unwrap_or("任务报错（error），未收到可显示的具体原因");
            job["transferDetail"] = json!(format!("qBittorrent · {message}"));
            return;
        }
        _ if job["_stopping"] == true => return,
        _ => {
            remove(job, "transferDetail");
            return;
        }
    };
    job["transferDetail"] = json!(detail);
}

pub fn completed(t: &Value) -> bool {
    t["progress"].as_f64() == Some(1.0)
        && matches!(
            s(&t["state"]),
            "uploading" | "stalledUP" | "pausedUP" | "stoppedUP" | "forcedUP" | "queuedUP"
        )
}
pub(crate) fn rejected(st: &Value, key: &str, n: i64, url: &str, hash: Option<&str>) -> bool {
    entries(&st["jobs"]).any(|(_, j)| {
        j["key"] == key
            && num(&j["n"]) == n
            && (j["_rejected"] == true
                && (j["url"] == url || hash.is_some_and(|h| j["_expected"] == h))
                || hash.is_some_and(|h| crate::rows(&j["_tried"]).iter().any(|x| x == h)))
    })
}

pub(crate) fn reject(st: &mut Value, tag: &str, reason: &str) {
    let job = &mut st["jobs"][tag];
    let key = s(&job["key"]).to_owned();
    let n = num(&job["n"]);
    merge(
        job,
        json!({"state":"取消","error":reason,"_rejected":true,"speed":0}),
    );
    st["status"][&key]["retryAt"] = json!(now());
    crate::commands::event(
        st,
        &key,
        &format!("第 {n} 集资源不可用，重新选源 · {reason}"),
        false,
    );
}

/// Single-use downloader capability. A timeout consumes the capability.
/// Only a confirmed refusal can give the host a second submission path.
struct Transfer<'a> {
    save: &'a mut dyn FnMut(&mut Value) -> Result<()>,
    qb: &'a Qb,
    state: &'a mut Value,
    section: &'a str,
    index: &'a str,
    payload: Option<Vec<u8>>,
}

impl Transfer<'_> {
    fn dispatch(self) -> Result<()> {
        if let Some(request) = self.try_xunlei()? {
            request.qbittorrent()?;
        }
        Ok(())
    }
    pub fn try_xunlei(self) -> Result<Option<Self>> {
        let job = &mut self.state[self.section][self.index];
        if !job["_xl"].is_object() {
            return Ok(Some(self));
        }
        if crate::xunlei::create(job)? {
            return Ok(None);
        }
        if !self.qb.can_take_over(job) {
            remove(&mut self.state[self.section], self.index);
            (self.save)(self.state)?;
            return Err("迅雷拒绝任务，等待可用下载器");
        }
        job["previousTransfer"] = json!(crate::xunlei::FAILED);
        remove(job, "_xl");
        (self.save)(self.state)?;
        Ok(Some(self))
    }
    pub fn qbittorrent(self) -> Result<()> {
        let job = &self.state[self.section][self.index];
        if job["_xl"].is_object() {
            return Err("迅雷任务尚未确认");
        }
        self.qb.add(job, self.payload, false)
    }
}

pub struct Qb {
    http: Client,
    base: String,
    cookie: String,
}
pub(crate) fn enabled() -> bool {
    #[cfg(test)]
    {
        !var("QB_URL").is_empty()
    }
    #[cfg(not(test))]
    {
        mymedia_peers::enabled("MYMEDIA_QB_ENABLED")
    }
}

impl Qb {
    pub(crate) fn available(&self) -> bool {
        !self.base.is_empty()
    }

    pub(crate) fn can_take_over(&self, job: &Value) -> bool {
        self.available()
            && delivery::guard("stage").is_ok()
            && !(job["movieId"].is_string()
                && job["version"]["size"].as_u64().is_some_and(|size| {
                    size > 0
                        && delivery::root("stage")
                            .and_then(|p| crate::quality::check_space(&p, size))
                            .is_err()
                }))
    }

    pub(crate) fn poll() -> (Self, Vec<Value>) {
        if let Ok(qb) = Self::connect(10)
            && let Ok(tasks) = qb.tasks()
        {
            return (qb, tasks);
        }
        (Self::disconnected(), vec![])
    }

    pub(crate) fn disconnected() -> Self {
        Self {
            http: network::client().clone(),
            base: String::new(),
            cookie: String::new(),
        }
    }

    pub fn connect(timeout: u64) -> Result<Self> {
        Self::connect_with(network::builder(timeout))
    }
    fn connect_with(builder: ClientBuilder) -> Result<Self> {
        if !enabled() {
            return Err("下载器未配置");
        }
        #[cfg(test)]
        let base = var("QB_URL");
        #[cfg(not(test))]
        let (base, _) = mymedia_peers::integration("qb")?;
        let mut qb = Self {
            base: format!("{}/api/v2/", base.trim_end_matches('/')),
            http: builder.build().map_err(|_| "下载器连接失败")?,
            cookie: String::new(),
        };
        #[cfg(test)]
        let login = (!var("QB_USER").is_empty()).then(|| {
            qb.post("auth/login").form(&[
                ("username", var("QB_USER")),
                ("password", var("QB_PASSWORD")),
            ])
        });
        #[cfg(not(test))]
        let login = Some(qb.post("auth/login"));
        if let Some(req) = login {
            let err = "下载器登录失败";
            let res = network::send(req).map_err(|_| err)?;
            qb.cookie = mymedia_peers::adapter::qb_session(res.headers())
                .unwrap_or_default()
                .into();
            if !(res.status() == 204 && !qb.cookie.is_empty()
                || res.status() == 200 && res.text().is_ok_and(|x| x.trim() == "Ok."))
            {
                return Err(err);
            }
        }
        Ok(qb)
    }
    pub fn post(&self, path: &str) -> RequestBuilder {
        self.http
            .post(format!("{}{path}", self.base))
            .bearer_auth(var("MYMEDIA_INTEGRATIONS_TOKEN"))
            .header("Cookie", &self.cookie)
    }
    pub fn get(&self, path: &str) -> RequestBuilder {
        self.http
            .get(format!("{}{path}", self.base))
            .bearer_auth(var("MYMEDIA_INTEGRATIONS_TOKEN"))
            .header("Cookie", &self.cookie)
    }
    pub fn tasks(&self) -> Result<Vec<Value>> {
        let v = read(self.get("torrents/info"))?;
        v.as_array()
            .filter(|xs| xs.iter().all(Value::is_object))
            .cloned()
            .ok_or(INVALID)
    }
    pub fn action(&self, action: &str, t: &Value) -> Result<()> {
        let hash = digest(s(&t["hash"])).ok_or(INVALID)?;
        bytes(
            self.post(&format!("torrents/{action}"))
                .form(&[("hashes", hash.as_str()), ("deleteFiles", "false")]),
        )?;
        Ok(())
    }
    pub fn online(&self) -> bool {
        read(self.get("transfer/info"))
            .is_ok_and(|v| matches!(s(&v["connection_status"]), "connected" | "firewalled"))
    }
    pub fn add(&self, job: &Value, payload: Option<Vec<u8>>, standby: bool) -> Result<()> {
        if !self.available() {
            return Err("qBittorrent 不可用");
        }
        delivery::guard("stage")?;
        let tag = s(&job["tag"]);
        let select = job["_selectFeature"].is_object();
        let stopped = if standby || job["_file"].is_object() || select && payload.is_some() {
            "true"
        } else {
            "false"
        };
        let mut fields = vec![
            ("savepath", remote(tag)),
            ("tags", tag.into()),
            ("autoTMM", "false".into()),
            ("useDownloadPath", "false".into()),
            ("stopped", stopped.into()),
            ("paused", stopped.into()),
        ];
        if select && payload.is_none() {
            fields.push(("stopCondition", "MetadataReceived".into()));
        }
        let req = self.post("torrents/add");
        let req = if let Some(data) = payload {
            let mut form =
                Form::new().part("torrents", Part::bytes(data).file_name("episode.torrent"));
            for (k, v) in fields {
                form = form.text(k, v)
            }
            req.multipart(form)
        } else {
            let mut data = fields;
            data.push(("urls", submission_url(job, &var("VIDEO_PUBLIC_TRACKERS"))?));
            req.form(&data)
        };
        let result = network::text(req)?;
        if result.trim() == "Fails." {
            return Err("下载器拒绝任务");
        }
        Ok(())
    }
    pub fn submit(
        &self,
        service: &Acquisition,
        st: &mut Value,
        key: &str,
        job: Value,
        tasks: &[Value],
    ) -> Result<()> {
        if job.get("movieId").is_some() {
            return Err("画质任务需要独立提交");
        }
        self.submit_with(
            &mut |state| service.save_subscriptions(state),
            st,
            key,
            job,
            tasks,
        )
    }

    pub(crate) fn submit_with(
        &self,
        save: &mut dyn FnMut(&mut Value) -> Result<()>,
        st: &mut Value,
        key: &str,
        job: Value,
        tasks: &[Value],
    ) -> Result<()> {
        self.submit_checked(save, st, key, job, tasks, |_| Ok(()))
    }

    pub(crate) fn submit_checked(
        &self,
        save: &mut dyn FnMut(&mut Value) -> Result<()>,
        st: &mut Value,
        key: &str,
        mut job: Value,
        tasks: &[Value],
        reserve: impl FnOnce(&Value) -> Result<()>,
    ) -> Result<()> {
        let url = s(&job["url"]);
        let (hash, payload) = if let Some(hash) = magnet(url) {
            (hash, None)
        } else {
            let data = if job["_file"].is_object() {
                crate::archive::torrent(&job)?
            } else {
                crate::discovery::payload(url)?
            };
            (torrent_hash(&data).ok_or("种子内容无效")?, Some(data))
        };
        // A torrent URL can alias a failed release even if the provider
        // changed both the label and advertised size. Check before any add.
        if job.get("movieId").is_some()
            && crate::quality::failover::excluded(
                &st["_quality"]["rejected"][key],
                &job["original"],
                &job["ref"],
                s(&job["version"]["title"]),
                &hash,
            )
        {
            return Err(DUPLICATE);
        }
        if job.get("movieId").is_some() && crate::quality::failover::cooling(st, &hash, now()) {
            return Err(crate::quality::failover::COOLING);
        }
        if job.get("movieId").is_none() && rejected(st, key, num(&job["n"]), url, Some(&hash)) {
            return Err(DUPLICATE);
        }
        if let Some((owner, _)) =
            entries(&st["_quality"]["standby"]).find(|(_, old)| old["_expected"] == hash)
        {
            return Err(if job["movieId"].is_string() && owner != key {
                IN_FLIGHT
            } else {
                DUPLICATE
            });
        }
        let selected = &job["_selectFeature"]["episodeFile"];
        if selected.is_object() && selected["digest"] != hash {
            return Err(DUPLICATE);
        }
        crate::season_packs::check_submission(&job, &hash)?;
        if job["_disc"] == true {
            crate::archive::space(&job)?
        }
        // Episodes from one pack share the same torrent. A temporary
        // collision is not a failed version for the next episode.
        if job.get("movieId").is_some()
            && entries(&st["_upgrades"]).any(|(_, other)| {
                active(other) && (other["_expected"] == hash || other["url"] == url)
            })
        {
            return Err(IN_FLIGHT);
        }
        if contains_hash(tasks, &hash)
            || ["jobs", "_upgrades"].iter().any(|k| {
                entries(&st[*k])
                    .any(|(_, x)| active(x) && (x["_expected"] == hash || x["url"] == url))
            })
        {
            return Err(DUPLICATE);
        }
        if job["_file"].is_object() {
            job["_selecting"] = json!(true);
        }
        let upgrade = job.get("movieId").is_some();
        let tag = format!("{}-{}", if upgrade { "upgrade" } else { "af" }, id());
        merge(
            &mut job,
            json!({"tag":tag,"at":now(),"progress":0,"speed":0,"state":"提交中","_expected":hash}),
        );
        let (section, index) = if upgrade {
            ("_upgrades", key)
        } else {
            selection::bind(&mut job, &st["shows"][key]);
            job["key"] = json!(key);
            if st["shows"][key]["kind"] != "anime" {
                job["kind"] = st["shows"][key]["kind"].clone()
            }
            ("jobs", tag.as_str())
        };
        let overflow = upgrade && xunlei_load(st) >= XUNLEI_SLOTS && self.can_take_over(&job);
        if upgrade
            && !overflow
            && let Some(data) = payload.as_deref()
            && let Some(url) = crate::xunlei::upgrade_magnet(&job, data)
        {
            // Keep the original payload for a confirmed qB fallback.
            job["url"] = json!(url);
        }
        if !overflow && let Some(xl) = crate::xunlei::prepare(&job) {
            job["_xl"] = xl;
        }
        if !job["_xl"].is_object() {
            if !self.available() {
                return Err("等待可用下载器");
            }
            delivery::guard("stage")?;
        }
        if upgrade && let Some(size) = job["version"]["size"].as_u64().filter(|n| *n > 0) {
            let kind = if job["_xl"].is_object() {
                "xunlei"
            } else {
                "stage"
            };
            crate::quality::reserve_space(&delivery::root(kind)?, &st["_upgrades"], size)?;
        }
        // Only a usable, distinct release may displace an ongoing transfer.
        reserve(&job)?;
        if let Some(fields) = job.as_object_mut().and_then(|m| m.remove("_metadata")) {
            st["_metadata"][key] = fields;
        }
        st[section][index] = job.clone();
        // Reserve the digest durably before any request. A competing lane
        // can have claimed the same release while we resolved the manifest.
        if let Err(error) = save(st) {
            remove(&mut st[section], index);
            return Err(error);
        }
        let result = Transfer {
            save,
            qb: self,
            state: st,
            section,
            index,
            payload,
        }
        .dispatch();
        if st[section][index].is_null() {
            return result;
        }
        st[section][index]["state"] = json!(if result.is_ok() {
            "等待下载器确认"
        } else {
            "异常"
        });
        if result == Err("下载器拒绝任务") && !upgrade && num(&job["n"]) > 0 {
            reject(st, index, "下载器拒绝任务");
        } else if result == Err("下载器拒绝任务") {
            st[section][index]["transferDetail"] = json!("qBittorrent 拒绝任务");
            st[section][index]["error"] = json!("qBittorrent 拒绝任务");
        } else if result.is_err() {
            st[section][index]["error"] = json!("任务提交结果未知，请核实下载器")
        }
        save(st)?;
        result
    }
}
fn report() -> Result<Value> {
    let qb = Qb::connect(2)?;
    let version = network::text(qb.get("app/version"))?;
    if !model::matches(r"^v?[0-9]+(?:\.[0-9]+)*$", version.trim()) {
        return Err(INVALID);
    }
    let tasks = qb.tasks()?;
    Ok(
        json!({"connected":true,"version":version.trim(),"total":tasks.len(),"downloading":tasks.iter().filter(|x|matches!(s(&x["state"]),"downloading"|"forcedDL")).count()}),
    )
}
pub fn status(service: &Acquisition) -> Value {
    if !enabled() {
        return Value::Null;
    }
    service.downloader.lock().unwrap().1.clone()
}

impl Acquisition {
    /// A single host worker probes the downloader. A read never waits for its network I/O.
    pub fn refresh_downloader(&self) {
        if !enabled() || now() - self.downloader.lock().unwrap().0 < 10 {
            return;
        }
        let result = report().unwrap_or_else(|_| json!({"connected":false}));
        *self.downloader.lock().unwrap() = (now(), result);
    }
}
pub fn guard_start(st: &Value) -> Result<()> {
    let own: BTreeSet<_> = entries(&st["jobs"]).map(|(tag, _)| tag.as_str()).collect();
    let tasks = match Qb::connect(15).and_then(|qb| qb.tasks()) {
        Ok(tasks) => tasks,
        Err(_)
            if var("XUNLEI_PRIMARY") == "1"
                && !entries(&st["shows"])
                    .any(|(_, v)| v["kind"] == "anime" && v["enabled"] == true) =>
        {
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    for t in tasks {
        if !tags(&t).any(|k| own.contains(k))
            && format!("{}/", s(&t["save_path"])).contains("/番剧/")
            && t["progress"].as_f64() != Some(1.0)
        {
            let archived = t["category"] == "ani-rss"
                && t["state"] == "missingFiles"
                && t["progress"].as_f64() == Some(0.)
                && num(&t["added_on"]) > 0
                && (num(&t["added_on"])..=now()).contains(&num(&t["completion_on"]))
                && num(&t["downloaded"]) >= num(&t["size"])
                && num(&t["size"]) > 0
                && ["completed", "dlspeed", "upspeed"]
                    .iter()
                    .all(|k| t[*k] == 0);
            if !archived {
                return Err("番剧目录仍有外部未完成任务");
            }
        }
    }
    Ok(())
}
pub fn control(st: &mut Value, action: &str, tag: &str) -> Result<()> {
    let j = &mut st["jobs"][tag];
    if !j.is_object() || !active(j) {
        return Err("任务已结束");
    }
    if j["_selecting"] == true || j["_selectionFailed"] == true {
        return Err("请先重新核对下载文件");
    }
    if j["_xl"].is_object() {
        if j["_swap"].is_object() {
            let qb = Qb::connect(15)?;
            crate::recovery::cancel(st, &qb, tag, &qb.tasks()?)?;
        }
        crate::xunlei::control(&mut st["jobs"][tag], action)?;
    } else {
        let qb = Qb::connect(15)?;
        let tasks = qb.tasks()?;
        if j["_swap"].is_object() {
            crate::recovery::cancel(st, &qb, tag, &tasks)?;
        }
        let j = &mut st["jobs"][tag];
        let t = task(&tasks, j)?;
        if action == "retry" && t.is_none() {
            return Err("未找到任务，请核实下载器后取消并重新检查");
        }
        if let Some(t) = t
            && action != "retry"
        {
            // A user resume must pass the same checks as the scheduler.
            // An empty magnet may fetch metadata under its original stop condition.
            if action == "startTask"
                && j["_selectFeature"].is_object()
                && !selection::prepare(&qb, j)?
                && !(t["size"] == 0 && magnet(s(&j["url"])).is_some())
            {
                return Err(selection::INVALID);
            }
            qb.action(
                match action {
                    "deleteTask" => "delete",
                    "stop" => "stop",
                    _ => "start",
                },
                t,
            )?
        }
    }
    let j = &mut st["jobs"][tag];
    remove(j, "_watch");
    remove(j, "_switchRequested");
    remove(j, "_starting");
    match action {
        "stop" => j["_manual"] = json!(true),
        "startTask" => remove(j, "_manual"),
        "retry" => {
            for k in [
                "_deliveryRetries",
                "_unusable",
                "_downloadFailed",
                "_stageWaitSince",
            ] {
                remove(j, k)
            }
            merge(j, json!({"state":"等待下载器","error":""}))
        }
        _ => {
            j["state"] = json!("取消");
            let key = s(&j["key"]).to_owned();
            let n = j["n"].clone();
            if let Some(a) = st["shows"][key]["skip"].as_array_mut()
                && !a.contains(&n)
            {
                a.push(n)
            }
        }
    }
    Ok(())
}

pub fn submission_url(j: &Value, config: &str) -> Result<String> {
    let raw = s(&j["url"]);
    if !matches!(s(&j["kind"]), "movie" | "series") || config.trim().is_empty() {
        return Ok(raw.to_string());
    }
    let err = "请检查 VIDEO_PUBLIC_TRACKERS，仅支持公开 UDP 或 HTTPS announce 地址";
    if config.len() > 2048 || !model::matches(r"^magnet:\?xt=urn:btih:[0-9a-f]{40}$", raw) {
        return Err(err);
    }
    let mut link = Url::parse(raw).map_err(|_| err)?;
    let mut seen = BTreeSet::new();
    for tr in config.split_whitespace() {
        if !seen.insert(tr) {
            continue;
        }
        let u = Url::parse(tr).map_err(|_| err)?;
        let host = u.host_str().ok_or(err)?;
        if seen.len() > 8
            || !model::matches(
                r"(?i)^(udp|https)://([a-z0-9-]+\.)+[a-z]{2,63}(:[1-9][0-9]{0,4})?/announce$",
                tr,
            )
            || u.scheme() == "udp" && u.port().is_none()
            || [".local", ".localhost", ".internal"]
                .iter()
                .any(|x| host.to_lowercase().ends_with(x))
        {
            return Err(err);
        }
        link.query_pairs_mut().append_pair("tr", tr);
    }
    Ok(link.to_string())
}

#[cfg(test)]
#[path = "../tests/unit/downloads/tests.rs"]
pub(crate) mod tests;
