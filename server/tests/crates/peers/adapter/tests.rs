use super::{BAD, LIMIT, TIMEOUT, decode, qb_session, send, send_blocking, send_limited};
use http::{HeaderMap, header};
use reqwest::{Client, blocking, redirect::Policy};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread::{self, JoinHandle},
    time::Duration,
};

fn fixture(status: u16, reply: &'static str) -> (String, JoinHandle<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/qb/api/v2/torrents/info?filter=all",
        listener.local_addr().unwrap()
    );
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut input = BufReader::new(&stream);
        let mut line = String::new();
        input.read_line(&mut line).unwrap();
        assert_eq!(line, format!("POST {} HTTP/1.1\r\n", super::RPC));
        let mut n = 0;
        loop {
            line.clear();
            assert_ne!(input.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some(size) = line.strip_prefix("content-length: ") {
                n = size.trim().parse().unwrap();
            }
            assert!(!line.starts_with("x-ignore:"));
        }
        let mut bytes = vec![0; n];
        input.read_exact(&mut bytes).unwrap();
        let body = serde_json::from_slice(&bytes).unwrap();
        if status == 0 {
            thread::sleep(Duration::from_millis(450));
            return body;
        }
        let size = reply.len() + usize::from(reply == "partial");
        write!(stream,"HTTP/1.1 {status} Reply\r\nContent-Length: {size}\r\nConnection: close\r\nSet-Cookie: SID=from-peer; HttpOnly\r\n\r\n{reply}").unwrap();
        body
    });
    (url, task)
}
const OK: &str = r#"{"status":201,"mediaType":"text/plain","payload":"aGk="}"#;

#[tokio::test]
async fn forwards_typed_request_and_limits_the_reply() {
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .unwrap();
    let (url, task) = fixture(200, OK);
    let response = send(
        client
            .post(url)
            .timeout(Duration::from_secs(5))
            .header("cookie", "SID=before")
            .header("x-ignore", "private")
            .bearer_auth("internal")
            .header("content-type", "text/plain")
            .body("hi"),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), 201);
    assert_eq!(response.headers()["content-type"], "text/plain");
    assert_eq!(qb_session(response.headers()), Some("SID=from-peer"));
    assert_eq!(response.bytes().await.unwrap(), "hi");
    assert_eq!(
        task.join().unwrap(),
        json!({"verb":"POST","operation":"qb/api/v2/torrents/info","mediaType":"text/plain","query":"filter=all","payload":"aGk="})
    );
    assert!(send(client.get("invalid")).await.is_err());
    let stream = reqwest::Body::wrap(reqwest::Body::from("stream"));
    assert_eq!(
        send(client.post("http://localhost/").body(stream))
            .await
            .unwrap_err(),
        BAD
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    assert_eq!(send(client.get(url)).await.unwrap_err(), BAD);
    assert!(send(client.get("https://example.org")).await.is_err());
    for (status, body, limit) in [
        (302, OK, LIMIT),
        (200, OK, 3),
        (200, "partial", LIMIT),
        (200, "invalid", LIMIT),
    ] {
        let (url, task) = fixture(status, body);
        assert_eq!(send_limited(client.get(url), limit).await.unwrap_err(), BAD);
        task.join().unwrap();
    }
}

struct Broken;
impl Read for Broken {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("interrupted"))
    }
}

#[test]
fn blocking_transfer_preserves_timeout_body_and_transport_errors() {
    let client = blocking::Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .unwrap();
    let (url, task) = fixture(200, r#"{"status":204}"#);
    let response =
        send_blocking(client.post(url).body("hi").timeout(Duration::from_secs(5))).unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(task.join().unwrap()["payload"], "aGk=");
    assert!(send_blocking(client.get("invalid")).is_err());
    assert!(
        send_blocking(
            client
                .post("http://localhost")
                .body(blocking::Body::new(Broken))
        )
        .is_err()
    );
    for (status, reply, expected) in [
        (200, "partial", BAD),
        (200, "invalid", BAD),
        (0, "", TIMEOUT),
    ] {
        let (url, task) = fixture(status, reply);
        assert_eq!(
            send_blocking(client.get(url).timeout(Duration::from_millis(250))).unwrap_err(),
            expected
        );
        task.join().unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    assert_eq!(send_blocking(client.get(url)).unwrap_err(), BAD);
}

#[test]
fn accepts_only_nonempty_session_cookies_and_well_formed_replies() {
    let mut headers = HeaderMap::new();
    headers.append(
        header::SET_COOKIE,
        header::HeaderValue::from_bytes(b"SID=\xff").unwrap(),
    );
    for pair in [
        "other=test",
        "SID= ",
        "malformed",
        "QBT_SID_v2=token; path=/",
    ] {
        headers.append(header::SET_COOKIE, pair.parse().unwrap());
    }
    assert_eq!(qb_session(&headers), Some("QBT_SID_v2=token"));
    for body in [
        br#"{"status":200,"payload":"*"}"#.to_vec(),
        br#"{"status":0}"#.to_vec(),
        vec![0; LIMIT + 1],
    ] {
        assert_eq!(decode(&body, &headers).unwrap_err(), BAD);
    }
}
