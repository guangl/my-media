use super::{chapter, page};
use axum::http::StatusCode;
use std::{
    fs::File,
    io::{Seek, Write},
};
use tempfile::tempfile;
use zip::{ZipWriter, write::SimpleFileOptions};

fn plain(data: &[u8]) -> File {
    let mut file = tempfile().unwrap();
    file.write_all(data).unwrap();
    file.rewind().unwrap();
    file
}

fn archive(entries: &[(&str, &[u8])]) -> File {
    let mut zip = ZipWriter::new(tempfile().unwrap());
    for &(name, bytes) in entries {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    let mut file = zip.finish().unwrap();
    file.rewind().unwrap();
    file
}

#[test]
fn txt_preserves_preamble_and_exact_index_boundaries() {
    let book = "\u{feff}序言\r\n第一章 雨\r\n江边\r\n\r\n第二章 晴\r\n码头".as_bytes();
    let first = chapter(plain(book), "txt", "第一章 雨", true, Some(2), Some(5)).unwrap();
    assert_eq!(first, "序言\r\n第一章 雨\r\n江边\r\n\r\n");
    let last = chapter(plain(book), "txt", "第二章 晴", false, Some(5), None).unwrap();
    assert_eq!(last, "第二章 晴\r\n码头");
    for (line, next) in [
        (None, None),
        (Some(0), None),
        (Some(2), Some(2)),
        (Some(2), Some(7)),
        (Some(7), None),
    ] {
        assert_eq!(
            chapter(plain(book), "txt", "", true, line, next),
            Err(StatusCode::UNPROCESSABLE_ENTITY)
        );
    }
}

#[test]
fn txt_keeps_volume_prefaces_with_their_first_chapter_without_losing_text() {
    let first = "序\r\n第一卷 南岸\r\n第一章 夜\r\n夜雨未停。\r\n\r\n";
    let second = " 第二部 归航\r\n第二卷 北岸\r\n卷首题记。\r\n第一章 昼\r\n天晴。\r\n";
    let last = "第二章 港口\r\n到了。";
    let book = format!("{first}{second}{last}");
    for (heading, next, expected) in [(3, Some(9), first), (9, Some(11), second), (11, None, last)]
    {
        let output = chapter(
            plain(book.as_bytes()),
            "txt",
            "",
            heading == 3,
            Some(heading),
            next,
        )
        .unwrap();
        assert_eq!(output, expected);
    }
}

#[test]
fn txt_uses_scanner_encoding_and_size_limits() {
    for data in [
        &[0xd6, 0xd0, 0xce, 0xc4][..],
        &[0xff, 0xfe, 0x2d, 0x4e, 0x87, 0x65],
    ] {
        assert_eq!(
            chapter(plain(data), "txt", "全文", true, Some(1), None).unwrap(),
            "中文"
        );
    }
    let file = tempfile().unwrap();
    file.set_len((64 << 20) + 1).unwrap();
    assert_eq!(
        chapter(file, "txt", "全文", true, Some(1), None),
        Err(StatusCode::PAYLOAD_TOO_LARGE)
    );
}

#[test]
fn epub_reads_only_the_indexed_xhtml_as_text() {
    let xhtml = r#"<?xml version="1.0"?>
        <!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.1//EN" "http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd">
        <html xmlns="http://www.w3.org/1999/xhtml">
        <head><title>Metadata</title></head>
        <body><h1>第一章</h1>
            <p>月下<em>江边</em> &amp; 码头<br/>小船</p>
            <script>alert(1)</script><style>body { color: red }</style>
            <span hidden="hidden">Invisible</span>
            <div>One <b>short</b> line.</div>
        </body></html>"#;
    let file = archive(&[
        ("OPS/other.xhtml", b"<p>Other</p>"),
        ("OPS/c.xhtml", xhtml.as_bytes()),
    ]);
    let output = chapter(file, "epub", "OPS/c.xhtml", false, None, None).unwrap();
    assert_eq!(output, "第一章\n月下江边 & 码头\n小船\nOne short line.");
}

#[test]
fn epub_rejects_unknown_entries_unsafe_markup_and_expansion() {
    for xhtml in [
        "<html/>",
        "<html><script>script</script></html>",
        "<html><p>Unclosed",
        r#"<!DOCTYPE html [<!ENTITY text "injected">]><html>&text;</html>"#,
    ] {
        let file = archive(&[("c.xhtml", xhtml.as_bytes())]);
        assert_eq!(
            chapter(file, "epub", "c.xhtml", false, None, None),
            Err(StatusCode::UNPROCESSABLE_ENTITY)
        );
    }
    let file = archive(&[("other.xhtml", b"<p>Other</p>")]);
    assert_eq!(
        chapter(file, "epub", "c.xhtml", false, None, None),
        Err(StatusCode::UNPROCESSABLE_ENTITY)
    );
    let file = archive(&[("c.xhtml", &vec![b' '; (4 << 20) + 1])]);
    assert_eq!(
        chapter(file, "epub", "c.xhtml", true, None, None),
        Err(StatusCode::PAYLOAD_TOO_LARGE)
    );
}

#[test]
fn comic_uses_indexed_name_and_whitelisted_payload_mime() {
    let png = b"\x89PNG\r\n\x1a\n";
    let file = archive(&[("10.jpg", b"not a picture"), ("1/2.PNG", png)]);
    assert_eq!(page(file, "1/2.PNG").unwrap(), ("image/png", png.to_vec()));
    for (name, bytes) in [
        ("10.jpg", &b"<svg><script/></svg>"[..]),
        ("__MACOSX/a.png", png),
        (".hidden/image.jpg", png),
        ("file.txt", png),
    ] {
        assert_eq!(
            page(archive(&[(name, bytes)]), name),
            Err(StatusCode::UNPROCESSABLE_ENTITY)
        );
    }
    assert_eq!(
        page(archive(&[("a.png", png)]), "b.png"),
        Err(StatusCode::UNPROCESSABLE_ENTITY)
    );
}
