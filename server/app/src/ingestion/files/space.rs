use super::{Action, Plan};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{process::Command, time::timeout};

// btrfs filesystem du --raw reports Total, Exclusive, Set shared, Filename.
// Reject partial or reordered output instead of attributing bytes by position.
pub(super) fn exclusive(output: &str, files: &[(&Path, u64)]) -> Option<u64> {
    let mut lines = output.lines();
    if !lines.next()?.contains("Exclusive") {
        return None;
    }
    let mut sum = 0u64;
    for &(path, cap) in files {
        let fields = lines.next()?.strip_suffix(path.to_str()?)?;
        if !fields.ends_with(char::is_whitespace) {
            return None;
        }
        let mut values = fields.split_whitespace();
        let total = values.next()?.parse::<u64>().ok()?;
        let unique = values.next()?.parse::<u64>().ok()?;
        values.next()?.parse::<u64>().ok()?;
        if values.next().is_some() || unique > total {
            return None;
        }
        sum = sum.saturating_add(unique.min(cap));
    }
    lines.next().is_none().then_some(sum)
}

pub(super) async fn estimate(plan: &Plan) -> (u64, bool) {
    if plan.action != Action::Delete {
        return (0, false);
    }
    let files: Vec<_> = plan
        .files
        .iter()
        .filter(|f| f.links == 1)
        .map(|f| {
            (
                f.path.as_path(),
                f.allocated.unwrap_or(f.bytes).min(f.bytes),
            )
        })
        .collect();
    if files.is_empty() {
        return (0, false);
    }
    let mut command = Command::new("btrfs");
    command
        .args(["filesystem", "du", "--raw", "-s"])
        .args(files.iter().map(|(path, _)| path))
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Ok(Ok(result)) = timeout(Duration::from_secs(3), command.output()).await
        && result.status.success()
        && let Ok(output) = std::str::from_utf8(&result.stdout)
        && let Some(bytes) = exclusive(output, &files)
    {
        return (bytes, true);
    }
    (
        files
            .iter()
            .fold(0u64, |total, (_, size)| total.saturating_add(*size)),
        false,
    )
}
