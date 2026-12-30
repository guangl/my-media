use super::{bounded, client, read, text};
use crate::support::with_http;
use axum::http::Response;
use std::io::{self, Read};

#[test]
fn rejects_failed_oversized_or_malformed_adapter_responses() {
    struct Interrupted;
    impl Read for Interrupted {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::UnexpectedEof.into())
        }
    }
    assert_eq!(bounded(&mut Interrupted), Err("集成响应不完整"));
    for (code, data, error) in [
        (302, vec![], "集成请求失败"),
        (200, vec![0; 8388609], "响应超限"),
        (200, vec![255], "无效的集成响应"),
    ] {
        with_http(
            move |_| {
                Ok(Response::builder()
                    .status(code)
                    .body(data.clone())
                    .unwrap()
                    .into())
            },
            || {
                let req = || client().get("http://127.0.0.1/operation");
                assert_eq!(text(req()), Err(error));
                assert_eq!(read(req()), Err(error));
            },
        );
    }
}
