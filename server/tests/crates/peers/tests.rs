use super::{INVALID, adapter, enabled, endpoint, endpoint_with, integration, internal, resolve};
use reqwest::{blocking::Client, redirect::Policy};
use std::{
    env,
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    thread,
};

#[test]
fn refuses_external_operations_before_connecting() {
    let client = Client::builder().no_proxy().build().unwrap();
    assert_eq!(
        adapter::send_blocking(client.post("https://example.org/release")).unwrap_err(),
        INVALID
    );
    let local = endpoint("http://localhost:8794").unwrap();
    assert_eq!(local.as_str(), "http://127.0.0.1:8794/");
}

#[test]
fn rejects_public_targets_even_in_ipv6_and_noncanonical_forms() {
    for address in [
        "broken",
        "http://:password@localhost",
        "http://localhost#bad",
        "http://example.org",
        "https://example.org",
        "http://1.1.1.1",
        "http://0x08080808",
        "http://[::ffff:8.8.8.8]",
        "http://[2606:4700:4700::1111]",
        "http://169.254.169.254",
        "http://10.0.0.1@8.8.8.8",
        "http://user@localhost",
        "http://localhost?url=x",
        "file:///etc/hosts",
        "http://0.0.0.0",
    ] {
        assert!(endpoint(address).is_err(), "{address}");
    }
    for address in [
        "http://127.0.0.1:8789",
        "http://[::1]",
        "http://[fd00::1]",
        "http://192.168.1.2",
        "https://10.0.0.3",
    ] {
        assert!(endpoint(address).is_ok(), "{address}");
    }
}

#[test]
fn rejects_redirects_even_with_a_valid_adapter_envelope() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/operation", listener.local_addr().unwrap());
    let peer = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0; 4096];
        assert!(stream.read(&mut buf).unwrap() > 0);
        let body = r#"{"status":200}"#;
        write!(stream, "HTTP/1.1 302 Found\r\nLocation: /moved\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .unwrap();
    assert_eq!(
        adapter::send_blocking(client.get(url)).unwrap_err(),
        "集成服务响应无效"
    );
    peer.join().unwrap();
}

#[test]
fn pins_one_verified_address_and_rejects_mixed_dns_answers() {
    assert!(resolve("localhost").unwrap().into_iter().any(internal));
    assert!(resolve("invalid\0name").is_err());
    let raw = "http://metadata:8789/catalog";
    let url = endpoint_with(raw, |_| {
        Ok(vec![
            "10.0.0.4".parse().unwrap(),
            "fd00::42".parse().unwrap(),
        ])
    })
    .unwrap();
    assert_eq!(url.as_str(), "http://10.0.0.4:8789/catalog");
    assert!(
        endpoint_with(raw, |_| Ok(vec![
            "10.0.0.4".parse().unwrap(),
            "8.8.8.8".parse().unwrap()
        ]))
        .is_err()
    );
    assert!(endpoint_with(raw, |_| Ok(vec!["8.8.8.8".parse().unwrap()])).is_err());
    assert!(endpoint_with(raw, |_| Ok(Vec::new())).is_err());
    assert!(endpoint_with(raw, |_| Err(std::io::Error::other("unavailable"))).is_err());
}

#[test]
fn integration_requires_internal_root_and_valid_credentials() {
    const CHILD: &str = "MYMEDIA_TEST_PEER_SETTINGS";
    const URL: &str = "MYMEDIA_INTEGRATIONS_URL";
    const TOKEN: &str = "MYMEDIA_INTEGRATIONS_TOKEN";
    const GOOD: &str = "0123456789abcdef";
    const ORIGIN: &str = "http://localhost:8794";
    if env::var_os(CHILD).is_some() {
        let result = integration("notify");
        if enabled(CHILD) {
            assert_eq!(
                result.unwrap(),
                ("http://127.0.0.1:8794/notify".to_owned(), GOOD.to_owned())
            );
        } else {
            assert!(result.is_err());
        }
        return;
    }
    for (url, token, ok) in [
        (None, None, false),
        (Some(ORIGIN), None, false),
        (Some(ORIGIN), Some("short"), false),
        (Some(ORIGIN), Some("0123456789abcdef "), false),
        (Some("http://localhost/path"), Some(GOOD), false),
        (Some("http://example.org"), Some(GOOD), false),
        (Some(ORIGIN), Some(GOOD), true),
    ] {
        let mut child = Command::new(env::current_exe().unwrap());
        child
            .args(["--exact", thread::current().name().unwrap()])
            .env_remove(URL)
            .env_remove(TOKEN)
            .env(CHILD, if ok { "1" } else { "0" });
        if let Some(v) = url {
            child.env(URL, v);
        }
        if let Some(v) = token {
            child.env(TOKEN, v);
        }
        let result = child.output().unwrap();
        assert!(result.status.success(), "{result:?}");
    }
}
