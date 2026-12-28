use super::identify;
use std::path::Path;

#[test]
fn parse_names() {
    for (path, t, s, e) in [
        ("/m/湖！/Season 1/湖! S01E12.mkv", "湖！", "1", "12"),
        ("/m/湖！/Season 1/海 S01E12.mkv", "海", "1", "12"),
        ("/m/Show/Specials/第04话.mp4", "Show", "0", "4"),
        ("/m/番剧/特别篇/第05话.mp4", "番剧", "0", "5"),
        ("/m/Show [tmdbid=73].S00E03.mkv", "Show", "0", "3"),
        ("/m/[Group] Show.2x03.1080p.mkv", "Show", "2", "3"),
        ("/m/Show.S02E03.mkv", "Show", "2", "3"),
        ("/m/番剧/Season 2/第03话.mp4", "番剧", "2", "3"),
        ("/m/[组] 动画 - 01 [1080p].mkv", "动画", "1", "1"),
        (
            "/m/【繁星字幕组】[Blue Planet S02][03v2][1080p].mkv",
            "Blue Planet",
            "2",
            "3",
        ),
        (
            "/m/[Group] Blue.Planet.S02E04.1080p.mkv",
            "Blue Planet",
            "2",
            "4",
        ),
        (
            "/m/[字幕组][星际牛仔][Cowboy Bebop][05][1080p].mkv",
            "星际牛仔",
            "1",
            "5",
        ),
        (
            "/m/[Group] My Show Season 2 - 07v2 [1080p].mkv",
            "My Show",
            "2",
            "7",
        ),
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
