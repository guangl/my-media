use super::{Change, Engine, Error, Fields, MAX_HITS, Snapshot};
use std::{env, fs, path::PathBuf};
use tantivy::Index;

#[test]
#[ignore = "tests/search_quality.py provides a disposable index and relevance judgments"]
fn compare_catalog_ranking() -> Result<(), Error> {
    let root = PathBuf::from(env::var("MYMEDIA_QUALITY_FIXTURE")?);
    let (library, terms): (String, Vec<String>) =
        serde_json::from_slice(&fs::read(root.join("queries.json"))?)?;
    let index = Index::open_in_dir(
        root.join("1/indexes/search-v3")
            .read_dir()?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| p.join("meta.json").is_file())
            .ok_or("missing quality index")?,
    )?;
    let reader = index.reader()?;
    let snapshot = Snapshot {
        searcher: reader.searcher(),
        fields: Fields::build().1,
        cursor: 0,
    };
    let mut results = Vec::new();
    for term in terms {
        results.push(
            snapshot
                .find(&library, &term)?
                .ok_or("unexpected fallback")?,
        );
    }
    fs::write(root.join("hits.json"), serde_json::to_vec(&results)?)?;
    Ok(())
}

fn item(id: usize, library: &str, title: &str, other: &str) -> Change {
    Change {
        seq: id as i64,
        id: id.to_string(),
        library: library.to_owned(),
        title: title.to_owned(),
        series: String::new(),
        external: format!("tt{id:06}"),
        other: other.to_owned(),
    }
}

#[test]
fn fuzzy_names_respect_library_priority_and_deletion() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let mut show = item(4, "a", "Arrival", "arirval");
    show.series = "First Contact".into();
    let engine = Engine::open(dir.path())?.apply(vec![
        item(1, "a", "Planet", "arirval"),
        item(2, "b", "Arrival", ""),
        item(3, "a", "Arrived", ""),
        show,
    ])?;
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.find("a", "arirval")?.unwrap(), ["4", "1"]);
    assert_eq!(snapshot.find("b", "arirval")?.unwrap(), ["2"]);
    assert_eq!(snapshot.find("a", "first contct")?.unwrap(), ["4"]);
    assert_eq!(snapshot.find("a", "arrive")?.unwrap(), ["3"]);
    assert!(snapshot.find("a", "arrxxal")?.unwrap().is_empty());
    assert!(snapshot.find("a", "tt000009")?.unwrap().is_empty());
    let engine = engine.apply(vec![item(4, "", "", "")])?;
    assert_eq!(engine.snapshot().find("a", "arirval")?.unwrap(), ["1"]);
    Ok(())
}

#[test]
fn excessive_fuzzy_matches_preserve_literal_metadata() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let mut changes = vec![item(1, "a", "Planet", "arirval")];
    changes.extend((2..=MAX_HITS + 1).map(|id| item(id, "a", "Arrival", "")));
    let engine = Engine::open(dir.path())?.apply(changes)?;
    assert_eq!(engine.snapshot().find("a", "arirval")?.unwrap(), ["1"]);
    Ok(())
}

#[test]
fn prioritizes_related_titles_without_overriding_literal_queries() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let changes = [
        "星河奇遇",
        "漫游星河：预告片",
        "漫游星河",
        "星河",
        "漫游日志",
        "manyou travel",
    ]
    .into_iter()
    .enumerate()
    .map(|(id, title)| item(id, "a", title, ""))
    .collect();
    let engine = Engine::open(dir.path())?.apply(changes)?;
    let index = engine.snapshot();
    assert_eq!(index.find("a", "星河")?.unwrap(), ["3", "2", "0", "1"]);
    assert_eq!(index.find("a", "漫游星河：预告片")?.unwrap(), ["1"]);
    assert_eq!(index.find("a", "manyou")?.unwrap(), ["5", "2", "4", "1"]);
    Ok(())
}

#[test]
fn pinyin_beats_partial_initials_but_not_exact_initials() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let engine = Engine::open(dir.path())?.apply(vec![
        item(1, "a", "山河安宁故事", ""),
        item(2, "a", "上海滩", ""),
        item(3, "a", "山河安宁歌", ""),
    ])?;
    let index = engine.snapshot();
    assert_eq!(index.find("a", "shang")?.unwrap(), ["3", "2", "1"]);
    Ok(())
}

#[test]
fn alternate_reading_requires_the_actual_leading_character() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let engine = Engine::open(dir.path())?.apply(vec![
        item(1, "a", "张江故事", ""),
        item(2, "a", "长江故事", "changjiang"),
        item(3, "a", "长江故事特辑", ""),
        item(4, "b", "长江之歌", ""),
        item(5, "a", "重庆森林", ""),
        item(6, "a", "钟情", ""),
        item(7, "a", "Changjiang", ""),
        item(8, "a", "大银行家", ""),
        item(9, "a", "大银星家", ""),
        item(10, "a", "新乐器", ""),
    ])?;
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.find("a", "Changjiang")?.unwrap(), ["7", "2", "3"]);
    assert_eq!(snapshot.find("b", "changji")?.unwrap(), ["4"]);
    assert_eq!(snapshot.find("a", "chongqing")?.unwrap(), ["5"]);
    assert_eq!(snapshot.find("a", "dayinhang")?.unwrap(), ["8"]);
    assert_eq!(snapshot.find("a", "xinyueqi")?.unwrap(), ["10"]);
    assert_eq!(snapshot.find("a", "zhangjiang")?.unwrap().len(), 3);
    Ok(())
}
