//! Host-only migration tool. The subscription service never needs the Docker socket.
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[cfg(test)]
#[path = "../tests/unit/examples/cutover/tests.rs"]
mod tests;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const USAGE: &str = "用法  cargo run --locked --example cutover -- PATH [--apply]\n默认仅预检，--apply 将停用旧服务并切换。";
const RUNNING: &[&str] = &["inspect", "-f", "{{.State.Running}}", "ani-rss"];

trait Host {
    fn docker(&mut self, args: &[&str]) -> Result<String>;
    fn request(&mut self, action: &str, body: &Value) -> Result<Value>;
}

struct DockerHost {
    command: PathBuf,
    url: String,
    token: Option<String>,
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
        let token = self
            .token
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or("缺少 TOKEN")?;
        let response = Client::builder()
            .timeout(Duration::from_secs(600))
            .redirect(Policy::none())
            .no_proxy()
            .build()?
            .post(format!(
                "{}/mymedia.subscriptions.v1.SubscriptionsService/Execute",
                self.url.trim_end_matches('/')
            ))
            .bearer_auth(token)
            .header("connect-protocol-version", "1")
            .json(&json!({"action":action,"parametersJson":body.to_string()}))
            .send()?
            .error_for_status()?;
        let result: Value = response.json()?;
        Ok(serde_json::from_str(
            result["resultJson"].as_str().ok_or("订阅响应无效")?,
        )?)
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
        "已切换。请从旧 Compose 启动列表排除 ani-rss，防止手工启动。"
    )?;
    Ok(())
}

fn main() -> Result<()> {
    let mut host = DockerHost {
        command: "docker".into(),
        url: env::var("FOLLOW_URL").unwrap_or("http://127.0.0.1:8879".into()),
        token: env::var("TOKEN").ok(),
    };
    run(
        env::args_os().skip(1).collect(),
        &mut host,
        &mut io::stdout().lock(),
    )
}
