use super::command;
use std::{env, ffi::OsString, io::ErrorKind, process::Command};
use tempfile::tempdir;

#[test]
fn forwards_the_directory_and_only_explicit_apply_flags() {
    let args = [OsString::from("/legacy path"), OsString::from("--apply")];
    let cmd = command(args.clone().into_iter());
    let values: Vec<_> = cmd.get_args().collect();
    assert_eq!(cmd.get_program(), "cargo");
    assert_eq!(values[8], "--");
    assert_eq!(values[9], "--cutover");
    assert_eq!(&values[10..], args);
    assert!(
        !command(std::iter::empty())
            .get_args()
            .any(|arg| arg == "--apply")
    );
}

#[test]
fn launcher_reports_missing_cargo() {
    const MARKER: &str = "MYMEDIA_EMPTY_CARGO_PATH";
    if let Some(empty) = env::var_os(MARKER) {
        assert_eq!(env::var_os("PATH"), Some(empty));
        assert_eq!(super::main().unwrap_err().kind(), ErrorKind::NotFound);
        return;
    }
    let empty = tempdir().unwrap();
    let child = Command::new(env::current_exe().unwrap())
        .args(["--exact", "tests::launcher_reports_missing_cargo"])
        .env("PATH", empty.path())
        .env(MARKER, empty.path())
        .output()
        .unwrap();
    assert!(child.status.success(), "{child:?}");
    assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
}
