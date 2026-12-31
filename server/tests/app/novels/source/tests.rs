use super::{address, parse, plain, valid};
use crate::novels::Input;

#[test]
fn text_skips_duplicate_heading_and_keeps_narrative_references() {
    let url = address("https://books.example/1.txt").unwrap();
    let raw = "书名\n第一卷\n第四十五回 春\n-----\n第四十五回 春\n正文从这里开始。\n第四回中，众人已至。\n第四十六回\n春风又绿江南岸";
    let (rows, done) = parse(&Input::default(), &url, raw).unwrap();
    assert!(!done);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "第一卷 第四十五回 春");
    assert_eq!(
        rows[0].body,
        "书名\n正文从这里开始。\n第四回中，众人已至。\n"
    );
    assert!(valid(&rows[0].body));
    assert!(!valid("请登录后阅读本章节"));
    assert!(!valid("Coming soon"));
}

#[test]
fn directory_checks_origin_and_deduplicates_resolved_links() {
    let url = address("https://books.example/index").unwrap();
    let input = Input {
        reverse: true,
        ..Input::default()
    };
    let raw = "<div id=list><a href=/1>一</a><a href=1>一</a><a href=2>二</a></div>";
    let (rows, _) = parse(&input, &url, raw).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].link.as_ref().unwrap().as_str(),
        "https://books.example/2"
    );
    for raw in [
        "<div id=list><a href=/index>一</a>",
        "<div id=list><a href=//evil.test/2>二</a>",
        "<rss>",
        "暂无目录",
        "<a>空</a>",
    ] {
        assert!(parse(&input, &url, raw).is_err());
    }
}

#[test]
fn atom_plain_content_and_same_origin_links_are_read_in_order() {
    let url = address("https://books.example/feed").unwrap();
    let feed = r#"<feed xmlns="http://www.w3.org/2005/Atom">
        <entry><id>b</id><title>二</title><link href="/two"/></entry>
        <entry><id>a</id><title>一</title><content type="html">&lt;p&gt;开头&amp;amp;结尾&lt;/p&gt;</content></entry></feed>"#;
    let (rows, _) = parse(&Input::default(), &url, feed).unwrap();
    assert_eq!(rows[0].body, "开头&结尾");
    assert_eq!(rows[1].link.as_ref().unwrap().path(), "/two");
    assert_eq!(
        plain("<nav>目录</nav><p>上</p><p>下</p><script>bad</script><style>bad</style>"),
        "上\n下"
    );
}
