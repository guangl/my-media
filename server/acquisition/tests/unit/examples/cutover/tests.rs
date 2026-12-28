use super::{DockerHost, Host, Result, USAGE, main, payload, run};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use tempfile::{TempDir, tempdir};

const INSPECT: &str = "inspect -f {{.State.Running}} ani-rss";
const POLICY: &str = "inspect -f {{.HostConfig.RestartPolicy.Name}} ani-rss";
const DISABLE: &str = "update --restart=no ani-rss";
const RESTORE: &str = "update --restart=unless-stopped ani-rss";
const STOP: &str = "stop ani-rss";
const START: &str = "start ani-rss";

struct Fixture {
    dir: TempDir,
    running: bool,
    fail: &'static str,
    live: Value,
    events: Vec<String>,
    output: Vec<u8>,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("ani.v2.json"), r#"[{"title":"示例"}]"#).unwrap();
        fs::write(
            dir.path().join("config.v2.json"),
            r#"{"exclude":["样片"],"rssSleepMinutes":20}"#,
        )
        .unwrap();
        Self {
            dir,
            running: true,
            fail: "",
            live: json!(false),
            events: vec![],
            output: vec![],
        }
    }

    fn execute(&mut self, apply: bool) -> Result<()> {
        let mut args = vec![self.dir.path().as_os_str().to_owned()];
        if apply {
            args.push("--apply".into());
        }
        let mut output = vec![];
        let result = run(args, self, &mut output);
        self.output = output;
        result
    }
}
impl Host for Fixture {
    fn docker(&mut self, args: &[&str]) -> Result<String> {
        let command = args.join(" ");
        self.events.push(command.clone());
        if self.fail == command {
            return Err("docker failed".into());
        }
        match command.as_str() {
            INSPECT => return Ok(self.running.to_string()),
            POLICY => return Ok("unless-stopped".into()),
            DISABLE | RESTORE => {}
            STOP => {
                self.running = self.fail == "still running";
                if self.fail == "modified" {
                    fs::write(self.dir.path().join("ani.v2.json"), "[]")?;
                }
            }
            START => self.running = true,
            _ => panic!("unexpected {command}"),
        }
        Ok(String::new())
    }
    fn request(&mut self, action: &str, body: &Value) -> Result<Value> {
        self.events.push(action.to_owned());
        let mut expected = json!({"rows":[{"title":"示例"}],"exclude":["样片"],"interval":20});
        match action {
            "preflight" => {
                assert_eq!(body, &expected);
                if self.fail == "preflight" {
                    return Err("invalid import".into());
                }
                Ok(json!({"计划":1}))
            }
            "cutover" => {
                expected["stopped"] = json!(true);
                assert_eq!(body, &expected);
                assert!(!self.running);
                if matches!(self.fail, "cutover" | "state") {
                    return Err("timeout".into());
                }
                Ok(json!({}))
            }
            "state" => {
                assert_eq!(body, &json!({}));
                if self.fail == "state" {
                    return Err("unreachable".into());
                }
                Ok(json!({"live":self.live}))
            }
            _ => panic!("unexpected {action}"),
        }
    }
}

#[test]
fn default_preflight_prints_the_plan_without_mutating_docker() {
    let mut fixture = Fixture::new();
    fixture.execute(false).unwrap();
    assert_eq!(fixture.events, [INSPECT, "preflight"]);
    assert_eq!(fixture.output, "{\n  \"计划\": 1\n}\n".as_bytes());
    assert!(fixture.running);
    let config = fixture.dir.path().join("config.v2.json");
    fs::write(&config, "{}").unwrap();
    assert_eq!(
        payload(fixture.dir.path()).unwrap(),
        json!({"rows":[{"title":"示例"}],"exclude":null,"interval":15})
    );
    fs::write(&config, r#"{"rssSleepMinutes":null}"#).unwrap();
    assert_eq!(
        payload(fixture.dir.path()).unwrap()["interval"],
        Value::Null
    );
    for bad in ["[]", "invalid"] {
        fs::write(&config, bad).unwrap();
        assert!(payload(fixture.dir.path()).is_err());
    }
    fs::remove_file(fixture.dir.path().join("ani.v2.json")).unwrap();
    assert!(payload(fixture.dir.path()).is_err());
}

#[test]
fn invalid_arguments_and_help_never_invoke_docker() {
    let mut host = Fixture::new();
    for args in [vec![], vec!["--apply"], vec!["--unknown"], vec!["a", "b"]] {
        let err = run(
            args.into_iter().map(Into::into).collect(),
            &mut host,
            &mut vec![],
        )
        .unwrap_err();
        assert_eq!(err.to_string(), USAGE);
    }
    for flag in ["-h", "--help"] {
        let mut out = vec![];
        run(vec![flag.into()], &mut host, &mut out).unwrap();
        assert_eq!(out, format!("{USAGE}\n").as_bytes());
    }
    assert!(host.events.is_empty());
    host.running = false;
    let err = run(vec!["--".into(), "--help".into()], &mut host, &mut vec![]).unwrap_err();
    assert_eq!(err.to_string(), "ANI-RSS 未运行");
    assert_eq!(host.events, [INSPECT]);
}

#[test]
fn only_explicit_apply_stops_the_existing_scheduler() {
    let mut fixture = Fixture::new();
    fixture.execute(true).unwrap();
    assert_eq!(
        fixture.events,
        [
            INSPECT,
            "preflight",
            POLICY,
            DISABLE,
            STOP,
            INSPECT,
            "cutover"
        ]
    );
    assert!(!fixture.running);
    assert!(
        String::from_utf8(fixture.output)
            .unwrap()
            .ends_with("已切换。请从旧 Compose 启动列表排除 ani-rss，防止手工启动。\n")
    );
}

#[test]
fn output_error_after_cutover_never_restarts_the_old_service() {
    let mut fixture = Fixture::new();
    let args = vec!["--apply".into(), fixture.dir.path().as_os_str().to_owned()];
    let mut bytes = vec![0; "{\n  \"计划\": 1\n}\n".len()];
    let error = run(args, &mut fixture, &mut bytes.as_mut_slice()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::WriteZero
    );
    assert_eq!(fixture.events.last().unwrap(), "cutover");
    assert!(!fixture.running);
}

#[test]
fn failed_preflight_or_policy_update_does_not_stop_the_scheduler() {
    for (fault, events) in [
        ("preflight", vec![INSPECT, "preflight"]),
        (POLICY, vec![INSPECT, "preflight", POLICY]),
        (DISABLE, vec![INSPECT, "preflight", POLICY, DISABLE]),
    ] {
        let mut fixture = Fixture::new();
        fixture.fail = fault;
        assert!(fixture.execute(true).is_err());
        assert_eq!(fixture.events, events);
        assert!(fixture.running);
    }
}

#[test]
fn restores_policy_and_restarts_only_after_confirming_inactive_state() {
    for (fault, error) in [
        (STOP, "docker failed"),
        ("still running", "旧服务仍在运行"),
        ("modified", "配置已变更，请重新执行"),
        ("cutover", "timeout"),
    ] {
        let mut fixture = Fixture::new();
        fixture.fail = fault;
        assert_eq!(fixture.execute(true).unwrap_err().to_string(), error);
        let mut events = vec![INSPECT, "preflight", POLICY, DISABLE, STOP];
        if fault != STOP {
            events.push(INSPECT);
        }
        if fault == "cutover" {
            events.push("cutover");
        }
        events.extend(["state", RESTORE, START]);
        assert_eq!(fixture.events, events);
        assert!(fixture.running);
    }
}

#[test]
fn ambiguous_timeout_never_leaves_two_live_schedulers() {
    for (fault, live) in [
        ("cutover", json!(true)),
        ("cutover", Value::Null),
        ("cutover", json!("false")),
        ("state", json!(false)),
    ] {
        let mut fixture = Fixture::new();
        fixture.fail = fault;
        fixture.live = live;
        let error = fixture.execute(true).unwrap_err();
        assert_eq!(
            error.to_string(),
            if fault == "state" {
                "unreachable"
            } else {
                "timeout"
            }
        );
        assert_eq!(
            fixture.events,
            [
                INSPECT,
                "preflight",
                POLICY,
                DISABLE,
                STOP,
                INSPECT,
                "cutover",
                "state"
            ]
        );
        assert!(!fixture.running);
    }
}

fn local_host() -> DockerHost {
    DockerHost {
        command: env::current_exe().unwrap(),
        url: String::new(),
        token: Some("unit-test".into()),
    }
}

#[test]
fn command_adapter_captures_stdout_and_rejects_nonzero_exit() {
    // The test executable stands in for the Docker CLI. No daemon is required.
    let mut host = local_host();
    let output = host.docker(&["--list"]).unwrap();
    assert!(output.contains("command_adapter_captures_stdout_and_rejects_nonzero_exit"));
    assert_eq!(output.trim(), output);
    assert!(
        host.docker(&["--invalid-option"])
            .unwrap_err()
            .to_string()
            .contains("docker --invalid-option 失败")
    );
    host.command = tempdir().unwrap().path().join("missing");
    assert!(host.docker(&["inspect"]).is_err());
}

#[test]
fn request_adapter_posts_authenticated_json_and_rejects_bad_responses() {
    let mut host = local_host();
    host.token = None;
    assert_eq!(
        host.request("state", &json!({})).unwrap_err().to_string(),
        "缺少 TOKEN"
    );
    host.token = Some("unit-test".into());
    assert!(host.request("state", &json!({})).is_err());
    let socket = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    host.url = format!("http://{}/", socket.local_addr().unwrap());
    let server = thread::spawn(move || {
        for (status, body) in [
            ("200 OK", r#"{"resultJson":"{\"live\":true}"}"#),
            ("500 Error", "{}"),
            ("200 OK", "bad"),
            ("200 OK", "{}"),
            ("200 OK", r#"{"resultJson":"invalid"}"#),
        ] {
            let (mut stream, _) = socket.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(
                line,
                "POST /mymedia.subscriptions.v1.SubscriptionsService/Execute HTTP/1.1\r\n"
            );
            let mut headers = String::new();
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                assert!(!line.is_empty());
                headers.push_str(&line.to_lowercase());
            }
            assert!(headers.contains("authorization: bearer unit-test\r\n"));
            assert!(headers.contains("content-type: application/json\r\n"));
            assert!(headers.contains("connect-protocol-version: 1\r\n"));
            let expected = json!({"action":"state","parametersJson":"{}"}).to_string();
            let mut request = vec![0; expected.len()];
            reader.read_exact(&mut request).unwrap();
            assert_eq!(request, expected.as_bytes());
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    assert_eq!(
        host.request("state", &json!({})).unwrap(),
        json!({"live":true})
    );
    for _ in 0..4 {
        assert!(host.request("state", &json!({})).is_err());
    }
    server.join().unwrap();
}

#[test]
fn cli_rejects_unknown_options_before_any_docker_call() {
    // Run the actual entry point with the harness's --exact argument.
    if env::args().nth(1).as_deref() == Some("--exact") {
        assert_eq!(main().unwrap_err().to_string(), USAGE);
        return;
    }
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::cli_rejects_unknown_options_before_any_docker_call",
        ])
        .env("PATH", "")
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}
