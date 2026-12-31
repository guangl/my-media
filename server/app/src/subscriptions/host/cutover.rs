//! Host-only migration tool. The subscription service never needs the Docker socket.
use super::store;
use crate::infrastructure::db::{self, Database};
use mymedia_acquisition::Acquisition;
use serde_json::{Value, json};
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
use tokio::runtime::Handle;

#[cfg(test)]
#[path = "../../../../tests/app/subscriptions/host/cutover/tests.rs"]
mod tests;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const USAGE: &str =
    "用法  mymedia --cutover PATH [--apply]\n默认仅预检，--apply 将停用旧服务并切换。";
const RUNNING: &[&str] = &["inspect", "-f", "{{.State.Running}}", "ani-rss"];

trait Host {
    fn docker(&mut self, args: &[&str]) -> Result<String>;
    fn request(&mut self, action: &str, body: &Value) -> Result<Value>;
}

struct DockerHost {
    command: PathBuf,
    database: Database,
    path: Option<PathBuf>,
    owner: Option<Arc<Acquisition>>,
}

impl Host for DockerHost {
    fn docker(&mut self, args: &[&str]) -> Result<String> {
        let output = Command::new(&self.command).args(args).output()?;
        if !output.status.success() {
            return Err(format!(
                "docker {} 失败，{}",
                args[0],
                String::from_utf8_lossy(&output.stderr).trim()
            )
            .into());
        }
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }

    fn request(&mut self, action: &str, body: &Value) -> Result<Value> {
        if self.owner.is_none() {
            let path = self
                .path
                .clone()
                .unwrap_or_else(|| db::data().join("subscriptions/state.json"));
            if self.path.is_some() && !path.is_absolute() {
                return Err("旧状态文件需要绝对路径".into());
            }
            let runtime = Handle::try_current()?;
            let (stored, save, _lease) =
                runtime.block_on(store::open(&self.database, runtime.clone(), false))?;
            let (owner, _) = Acquisition::persistent(path, stored, save, |_| Ok(false), true)?;
            self.owner = Some(owner);
        }
        let owner = self.owner.as_ref().unwrap();
        if owner.stopping() {
            return Err("无法确认订阅事务，请核查 PostgreSQL 后再恢复调度".into());
        }
        Ok(owner.command(action, body)?)
    }
}

fn payload(path: &Path) -> Result<Value> {
    let rows: Value = serde_json::from_slice(&fs::read(path.join("ani.v2.json"))?)?;
    let config: Value = serde_json::from_slice(&fs::read(path.join("config.v2.json"))?)?;
    let config = config.as_object().ok_or("config.v2.json 应为 JSON 对象")?;
    Ok(json!({
        "rows": rows,
        "exclude": config.get("exclude"),
        "interval": config.get("rssSleepMinutes").unwrap_or(&json!(15))
    }))
}

fn stop_and_switch(host: &mut dyn Host, path: &Path, mut data: Value) -> Result<()> {
    host.docker(&["stop", "ani-rss"])?;
    if host.docker(RUNNING)? != "false" {
        return Err("旧服务仍在运行".into());
    }
    if payload(path)? != data {
        return Err("配置已变更，请重新执行".into());
    }
    data["stopped"] = json!(true);
    host.request("cutover", &data)?;
    Ok(())
}

fn run(args: Vec<OsString>, host: &mut dyn Host, out: &mut dyn Write) -> Result<()> {
    let mut path = None;
    let mut apply = false;
    let mut options = true;
    for arg in args {
        if options && arg == "--" {
            options = false;
        } else if options && arg == "--apply" {
            apply = true;
        } else if options && (arg == "-h" || arg == "--help") {
            writeln!(out, "{USAGE}")?;
            return Ok(());
        } else if options && arg.as_encoded_bytes().starts_with(b"-") || path.is_some() {
            return Err(USAGE.into());
        } else {
            path = Some(PathBuf::from(arg));
        }
    }
    let path = path.ok_or(USAGE)?;
    if host.docker(RUNNING)? != "true" {
        return Err("ANI-RSS 未运行".into());
    }
    let data = payload(&path)?;
    let plan = host.request("preflight", &data)?;
    writeln!(out, "{}", serde_json::to_string_pretty(&plan)?)?;
    if !apply {
        return Ok(());
    }
    let restart = host.docker(&[
        "inspect",
        "-f",
        "{{.HostConfig.RestartPolicy.Name}}",
        "ani-rss",
    ])?;
    host.docker(&["update", "--restart=no", "ani-rss"])?;
    if let Err(error) = stop_and_switch(host, &path, data) {
        // A timeout can mean cutover succeeded. Never start two schedulers.
        if host.request("state", &json!({}))?["live"].as_bool() == Some(false) {
            host.docker(&["update", &format!("--restart={restart}"), "ani-rss"])?;
            host.docker(&["start", "ani-rss"])?;
        }
        return Err(error);
    }
    writeln!(
        out,
        "已导入。请从旧 Compose 启动列表排除 ani-rss，随后启动片屿主服务。"
    )?;
    Ok(())
}

pub(crate) fn execute(database: Database) -> io::Result<()> {
    cli(database).map_err(|e| io::Error::other(e.to_string()))
}
fn cli(database: Database) -> Result<()> {
    let mut host = DockerHost {
        database,
        command: "docker".into(),
        path: env::var_os("MYMEDIA_SUBSCRIPTIONS_STATE")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from),
        owner: None,
    };
    run(
        env::args_os().skip(2).collect(),
        &mut host,
        &mut io::stdout().lock(),
    )
}
