//! Check both LLVM exports against the files on disk and the checked-in scenario list.
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const METRICS: [(&str, &str, &str); 3] = [
    ("lines", "LF", "LH"),
    ("functions", "FNF", "FNH"),
    ("branches", "BRF", "BRH"),
];

fn collect_sources(dir: &Path, sources: &mut BTreeSet<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_sources(&path, sources);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            sources.insert(path.canonicalize().unwrap());
        }
    }
}

fn complete(metric: &Value) -> bool {
    metric["count"].is_u64() && metric["covered"] == metric["count"]
}

fn lcov_counts(record: &str) -> BTreeMap<&str, u64> {
    let mut counts = BTreeMap::new();
    for line in record.lines() {
        let (key, value) = line.split_once(':').unwrap();
        let mut fields = value.split(',');
        let hits = match key {
            "DA" => fields.nth(1).unwrap(),
            "FNDA" => fields.next().unwrap(),
            "BRDA" => fields.nth(3).unwrap(),
            "LF" | "LH" | "FNF" | "FNH" | "BRF" | "BRH" => {
                assert!(counts.insert(key, value.parse().unwrap()).is_none());
                continue;
            }
            _ => continue,
        };
        assert!(hits.parse::<u64>().is_ok_and(|n| n > 0), "uncovered {line}");
    }
    for (_, found, hit) in METRICS {
        assert_eq!(counts[found], counts[hit], "{record}");
    }
    counts
}

fn inventory(files: impl Iterator<Item = PathBuf>, expected: &BTreeSet<PathBuf>) {
    let mut seen = BTreeSet::new();
    for path in files {
        assert!(seen.insert(path.clone()), "duplicate file {path:?}");
    }
    assert!(!expected.is_empty());
    assert_eq!(&seen, expected);
}

fn check_reports() {
    let mut sources = BTreeSet::new();
    for dir in ["src", "examples", "../subscriptions/src"] {
        collect_sources(Path::new(dir), &mut sources);
    }
    let json: Value =
        serde_json::from_slice(&fs::read("coverage/subscriptions.json").unwrap()).unwrap();
    let report = &json["data"][0];
    let files = report["files"].as_array().unwrap();
    inventory(
        files.iter().map(|file| {
            Path::new(file["filename"].as_str().unwrap())
                .canonicalize()
                .unwrap()
        }),
        &sources,
    );
    let lcov = fs::read_to_string("coverage/subscriptions.lcov").unwrap();
    let mut records = BTreeMap::new();
    for record in lcov
        .split_terminator("end_of_record")
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        let (file, data) = record.split_once('\n').unwrap();
        let path = Path::new(file.strip_prefix("SF:").unwrap())
            .canonicalize()
            .unwrap();
        assert!(
            records.insert(path, lcov_counts(data)).is_none(),
            "duplicate {file}"
        );
    }
    inventory(records.keys().cloned(), &sources);
    for (key, found, _) in METRICS {
        let total = &report["totals"][key];
        let mut count = 0;
        for file in files {
            let path = Path::new(file["filename"].as_str().unwrap())
                .canonicalize()
                .unwrap();
            let metric = &file["summary"][key];
            assert!(complete(metric), "{path:?} {key} {metric}");
            let reported = metric["count"].as_u64().unwrap();
            assert_eq!(records[&path][found], reported, "{path:?} {key}");
            count += reported;
        }
        assert!(count > 0 && complete(total), "{key} {total}");
        assert_eq!(total["count"], count);
        println!("Rust {key} {count}/{count}");
    }
}

fn scenarios(names: &[Value], log: &str) -> usize {
    let registered: BTreeSet<_> = names.iter().map(|name| name.as_str().unwrap()).collect();
    assert!(!registered.is_empty());
    assert_eq!(registered.len(), names.len());
    let mut passed = BTreeSet::new();
    for line in log.lines() {
        if let Some(name) = line
            .strip_prefix("test ")
            .and_then(|line| line.strip_suffix(" ... ok"))
        {
            assert!(passed.insert(name), "duplicate test {name}");
        }
    }
    assert_eq!(passed, registered);
    assert!(log.contains(&format!(
        "test result: ok. {} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",
        names.len()
    )));
    passed.len()
}

#[test]
#[ignore = "requires the logs and both LLVM reports from ci/coverage.sh"]
fn verify_coverage() {
    check_reports();
    let registry: Value = serde_json::from_str(include_str!("../ci/scenarios.json")).unwrap();
    let suites = [
        "service",
        "providers",
        "cutover",
        "runtime",
        "compatibility",
        "metadata",
    ];
    assert_eq!(registry.as_object().unwrap().len(), suites.len());
    let mut total = 0;
    for suite in suites {
        let names = registry[suite].as_array().unwrap();
        let log = fs::read_to_string(format!("coverage/{suite}.log")).unwrap();
        total += scenarios(names, &log);
    }
    scenarios(
        registry["runtime"].as_array().unwrap(),
        &fs::read_to_string("coverage/instrumented.log").unwrap(),
    );
    println!("Rust scenarios {total}/{total}");
}

#[test]
fn rejects_rounded_percentages() {
    assert!(!complete(
        &json!({"count":100000,"covered":99999,"percent":100})
    ));
    assert!(!complete(&json!({})));
}

#[test]
#[should_panic(expected = "uncovered BRDA")]
fn rejects_unexecuted_branches() {
    lcov_counts("BRDA:4,0,0,-");
}

#[test]
#[should_panic(expected = "assertion")]
fn rejects_missing_source() {
    inventory(
        [PathBuf::from("a.rs")].into_iter(),
        &["a.rs".into(), "b.rs".into()].into(),
    );
}

#[test]
#[should_panic(expected = "assertion")]
fn rejects_missing_scenario() {
    scenarios(&[json!("one"), json!("two")], "test one ... ok\n");
}
