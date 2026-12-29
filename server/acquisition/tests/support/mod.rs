//! Run an isolated service process on a kernel-assigned loopback port.
use buffa::Message;
use mymedia::subscriptions::v1::{ExecuteRequest, ExecuteResponse};
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    io::{BufRead, BufReader},
    net::SocketAddr,
    process::{Child, Command, Stdio},
    sync::{LazyLock, mpsc},
    thread,
    time::{Duration, Instant},
};

connectrpc::include_generated!();

// Only the unit-test harness contains the loopback adapter.
pub fn fixture() -> Command {
    static BINARY: LazyLock<String> = LazyLock::new(|| {
        if let Ok(binary) = env::var("MYMEDIA_TEST_INSTRUMENTED_BIN") {
            return binary;
        }
        let build = Command::new(env!("CARGO"))
            .args([
                "test",
                "--locked",
                "--lib",
                "--no-run",
                "--message-format=json-render-diagnostics",
            ])
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        String::from_utf8(build.stdout)
            .unwrap()
            .lines()
            .filter_map(|s| serde_json::from_str::<Value>(s).ok())
            .find_map(|row| row["executable"].as_str().map(str::to_owned))
            .expect("unit test executable")
    });
    let mut cmd = Command::new(&*BINARY);
    cmd.args(["--exact", "tests::runtime_fixture", "--nocapture"])
        .env_clear()
        .env("MYMEDIA_TEST_RUNTIME", "1");
    cmd
}

pub struct Service {
    process: Child,
    http: Client,
    token: String,
    base: String,
}

impl Service {
    pub fn start(vars: &BTreeMap<String, String>) -> Self {
        assert!(vars.contains_key("STATE"));
        let token = vars["TOKEN"].clone();
        let mut cmd = fixture();
        if let Some(profile) = env::var_os("LLVM_PROFILE_FILE") {
            cmd.env("LLVM_PROFILE_FILE", profile);
        }
        let http = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let mut service = Self {
            http,
            token,
            base: String::new(),
            process: cmd
                .env("PATH", env::var_os("PATH").unwrap())
                .envs(vars)
                .env("MYMEDIA_BIND", "127.0.0.1:0")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap(),
        };
        let stderr = service.process.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut lines = BufReader::new(stderr).lines();
            let _ = tx.send(lines.next());
            for line in lines.map_while(Result::ok) {
                eprintln!("{line}");
            }
        });
        let line = rx
            .recv_timeout(Duration::from_secs(12))
            .expect("service startup timed out")
            .expect("service exited before binding")
            .unwrap();
        let address: SocketAddr = line
            .strip_prefix("订阅服务正在监听 ")
            .unwrap_or_else(|| panic!("startup: {line}"))
            .parse()
            .unwrap();
        assert!(address.ip().is_loopback() && address.port() > 0);
        service.base =
            format!("http://{address}/mymedia.subscriptions.v1.SubscriptionsService/Execute");
        service
    }

    pub fn post(&self, action: &str, body: Value) -> Value {
        let request = ExecuteRequest {
            action: action.to_owned(),
            parameters_json: body.to_string(),
            ..Default::default()
        };
        let response = self
            .http
            .post(&self.base)
            .bearer_auth(&self.token)
            .header("connect-protocol-version", "1")
            .header("content-type", "application/proto")
            .body(request.encode_to_vec())
            .send()
            .unwrap();
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(response.status(), 200, "{action}: {response:?}");
        assert_eq!(response.headers()["content-type"], "application/proto");
        let result = ExecuteResponse::decode_from_slice(&response.bytes().unwrap()).unwrap();
        serde_json::from_str(&result.result_json).unwrap()
    }

    pub fn expect(&self, action: &str, body: Value, status: u16) -> Value {
        self.auth(action, body, status, &self.token)
    }

    pub fn auth(&self, action: &str, body: Value, status: u16, token: &str) -> Value {
        let response = self
            .http
            .post(&self.base)
            .bearer_auth(token)
            .header("connect-protocol-version", "1")
            .json(&json!({"action":action,"parametersJson":body.to_string()}))
            .send()
            .unwrap();
        let actual = response.status().as_u16();
        assert_eq!(response.headers()["cache-control"], "no-store");
        let result: Value = response.json().unwrap();
        assert_eq!(actual, status, "{action}: {result}");
        if status == 200 {
            serde_json::from_str(result["resultJson"].as_str().unwrap()).unwrap()
        } else {
            json!({"detail":result["message"]})
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let process = &mut self.process;
        let early = process.try_wait().unwrap().is_some();
        if !early {
            let _ = Command::new("/bin/kill")
                .arg("-TERM")
                .arg(process.id().to_string())
                .status();
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        while matches!(process.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = process.kill();
        let status = process.wait().unwrap();
        if !thread::panicking() {
            assert!(
                !early && status.success(),
                "process did not shut down cleanly: {status}"
            );
        }
    }
}
