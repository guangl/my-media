use super::{SeasonRow, location, mapped_season, prefix};
use media_organizer_core::intake::Work;
use mymedia_acquisition::Acquisition;
use serde_json::json;
use std::path::Path;

#[test]
fn keeps_one_owner_and_reopens_existing_state() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("state.json");
    assert!(location(Some(path.clone()), true, true).is_err());
    assert!(location(Some("relative".into()), false, false).is_err());
    assert!(location(None, true, true).is_err());
    assert!(location(None, true, false).is_err());
    assert!(location(None, false, false).unwrap().is_none());
    assert!(location(None, false, true).unwrap().is_some());
    let path = location(Some(path), false, false).unwrap().unwrap();
    let (service, _) = Acquisition::hosted(path.clone(), |_| Ok(false)).unwrap();
    assert!(Acquisition::hosted(path.clone(), |_| Ok(false)).is_err());
    service.command("interval", &json!({"minutes":23})).unwrap();
    assert!(service.poll().unwrap().is_none());
    drop(service);
    let (reopened, _) = Acquisition::hosted(path, |_| Ok(false)).unwrap();
    assert_eq!(reopened.snapshot(&json!({"compact":true}))["interval"], 23);
}

#[test]
fn sends_download_path_and_episode_to_organizer() {
    let tmp = tempfile::tempdir().unwrap();
    let show = Work {
        kind: "series",
        title: "Example",
        season: 2,
    };
    let plan = show
        .organize(
            tmp.path(),
            3,
            Path::new("/stage/job/Example.S02E03.mkv"),
            vec![],
        )
        .unwrap();
    assert!(plan.video.starts_with(tmp.path()));
    assert!(plan.video.to_string_lossy().contains("S02E03"));
}

#[test]
fn stable_receipt_ignores_ctime_changes_and_requires_all_four_fields() {
    assert_eq!(
        prefix(&json!({"device":12,"identity":[13,14,15000000016_i64]})).as_deref(),
        Some("12:13:14:15:16:")
    );
    assert!(prefix(&json!({"identity":[13,14,15]})).is_none());
}

// Loopback browser and Apple fixtures run the real main service in the test executable.
#[test]
fn preview_server() {
    if std::env::var("MYMEDIA_TEST_GATEWAY").as_deref() == Ok("1") {
        assert!(
            std::env::var("MYMEDIA_BIND")
                .unwrap()
                .starts_with("127.0.0.1:")
        );
        assert!(std::env::var("QB_URL").unwrap_or_default().is_empty());
        crate::main().unwrap();
    }
}

#[test]
fn mapped_anime_requires_one_consistent_season_and_all_air_dates() {
    let show = json!({"title":"Show [tmdbid=216467]", "season":2});
    let row = || SeasonRow {
        tmdb_id: 216467,
        season: 2,
        first: 13,
        archive_first: 40,
        total: 24,
        aired: true,
    };
    assert!(mapped_season(&show, &[]).unwrap().is_none());
    let guide = mapped_season(&show, &[row()]).unwrap().unwrap();
    assert_eq!((guide.first, guide.total, guide.aired), (13, 24, true));
    assert!(
        !mapped_season(
            &show,
            &[
                row(),
                SeasonRow {
                    aired: false,
                    ..row()
                }
            ]
        )
        .unwrap()
        .unwrap()
        .aired
    );
    assert!(mapped_season(&show, &[row(), SeasonRow { total: 23, ..row() }]).is_err());
    for invalid in [
        SeasonRow {
            tmdb_id: 0,
            ..row()
        },
        SeasonRow {
            tmdb_id: 123,
            ..row()
        },
        SeasonRow { season: 1, ..row() },
        SeasonRow { total: 0, ..row() },
        SeasonRow { first: 0, ..row() },
    ] {
        assert!(mapped_season(&show, &[invalid]).is_err());
    }
}
