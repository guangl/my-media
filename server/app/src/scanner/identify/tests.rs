use super::identify;
use std::path::Path;

#[test]
fn parse_names() {
    for (path, t, s, e) in [
        ("/m/Show/Specials/第04话.mp4", "Show", "0", "4"),
        ("/m/番剧/特别篇/第05话.mp4", "番剧", "0", "5"),
        ("/m/Show [tmdbid=73].S00E03.mkv", "Show", "0", "3"),
        ("/m/Show.S02E03.mkv", "Show", "2", "3"),
        ("/m/番剧/Season 2/第03话.mp4", "番剧", "2", "3"),
        ("/m/[组] 动画 - 01 [1080p].mkv", "动画", "1", "1"),
        ("/m/特别 SP01.mkv", "特别", "0", "1"),
    ] {
        let (name, a, b, _) = identify(Path::new(path), Path::new("/m"), "anime");
        assert_eq!((name.as_str(), a.as_str(), b.as_str()), (t, s, e));
    }
    let (title, _, _, year) = identify(
        Path::new("/m/电影 (2021) 1080p.mkv"),
        Path::new("/m"),
        "movie",
    );
    assert_eq!((title, year), ("电影".into(), "2021".into()));
}
