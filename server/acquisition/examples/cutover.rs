//! Compatibility entry point. Only the host can open the acquisition database.
use std::{env, ffi::OsString, os::unix::process::CommandExt, path::Path, process::Command};

#[cfg(test)]
#[path = "../tests/unit/examples/cutover/tests.rs"]
mod tests;

fn command(args: impl Iterator<Item = OsString>) -> Command {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Cargo.toml");
    let mut cmd = Command::new("cargo");
    cmd.args(["run", "--locked", "--manifest-path"])
        .arg(manifest)
        .args(["-p", "mymedia", "--bin", "mymedia", "--", "--cutover"])
        .args(args);
    cmd
}

fn main() -> std::io::Result<()> {
    Err(command(env::args_os().skip(1)).exec())
}
