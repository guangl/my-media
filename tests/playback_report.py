"""Validate final playback_load.py JSON lines without replaying a workload."""

import argparse
import json
import math
import sys
from decimal import Decimal
from pathlib import Path

MINIMUM = {"baseline": (120, 180), "mixed": (1200, 1800)}
LIMITS = {"start_ms": 1500, "seek_ms": 800}
TIMINGS = (
    "session_ms",
    "start_ms",
    "position_ms",
    "read_decode_ms",
    "seek_ms",
    "progress_ms",
)


def number(value):
    return (
        type(value) in (int, float)
        and 0 <= value <= sys.float_info.max
        and math.isfinite(value)
    )


def count(value):
    return type(value) is int and value > 0


def validate(row, smoke):
    phase = row["phase"]
    errors = []

    def check(ok, message):
        if not ok:
            errors.append(f"{phase}: {message}")

    samples, seconds = MINIMUM[phase]
    check(
        count(row.get("samples")) and row["samples"] >= (1 if smoke else samples),
        "invalid or insufficient samples",
    )
    for field in ("elapsed", "total_s", "rss_mib", "cleanup_s", "worst_ms"):
        check(number(row.get(field)), f"invalid {field}")
    if number(row.get("elapsed")) and number(row.get("total_s")):
        check(0 < row["elapsed"] <= row["total_s"], "inconsistent elapsed or total_s")
        if not smoke:
            check(row["elapsed"] >= seconds, "insufficient elapsed time")
    check(count(row.get("frames")), "missing frames")
    late = row.get("late250ms")
    check(
        type(late) is int
        and 0 <= late <= (row["frames"] if count(row.get("frames")) else 0),
        "invalid late250ms",
    )
    if not smoke and (late or (number(row.get("worst_ms")) and row["worst_ms"] > 250)):
        errors.append(f"{phase}: frames more than 250ms late")
    if phase == "mixed":
        for field in ("hashes", "scans", "download_bytes"):
            check(count(row.get(field)), f"missing activity in {field}")
        for field in ("yield_s", "resume_s", "finish_s"):
            check(number(row.get(field)), f"invalid {field}")
    for field in TIMINGS:
        stats = row.get(field)
        if not isinstance(stats, dict):
            errors.append(f"{phase}: missing {field}")
            continue
        values = [stats.get(key) for key in ("p50", "p95", "p99", "max")]
        check(
            all(map(number, values)) and values == sorted(values),
            f"invalid {field} distribution",
        )
    for name, metric in (("slowest_start", "start_ms"), ("slowest_seek", "seek_ms")):
        point = row.get(name)
        if not isinstance(point, dict):
            errors.append(f"{phase}: missing {name}")
            continue
        check(
            count(point.get("sample"))
            and count(row.get("samples"))
            and point["sample"] <= row["samples"],
            f"invalid {name} sample",
        )
        check(
            all(number(point.get(k)) for k in (*TIMINGS, "target_s")),
            f"invalid {name} timing",
        )
        if isinstance(row.get(metric), dict):
            check(point.get(metric) == row[metric].get("max"), f"inconsistent {name}")
    if "delta" in row:
        check(
            isinstance(row["delta"], dict) and all(map(number, row["delta"].values())),
            "invalid delta",
        )
    return errors


def evaluate(phases, *, smoke=False):
    """Return validation failures. Smoke checks evidence only, never performance."""
    rows = {}
    errors = []
    for row in phases:
        phase = row.get("phase") if isinstance(row, dict) else None
        if not isinstance(phase, str) or phase not in MINIMUM:
            errors.append("Unknown playback phase")
        elif phase in rows:
            errors.append(f"Duplicate {phase} phase")
        else:
            rows[phase] = row
            errors.extend(validate(row, smoke))
    for phase in MINIMUM:
        if phase not in rows:
            errors.append(f"Missing {phase} phase")
    if not errors and not smoke:
        for metric, limit in LIMITS.items():
            idle = rows["baseline"][metric]["p95"]
            loaded = rows["mixed"][metric]["p95"]
            if max(idle, loaded) > limit or Decimal(str(loaded)) > Decimal(
                str(idle)
            ) * Decimal("1.2"):
                errors.append(f"{metric} P95 {idle} -> {loaded} ms exceeds budget")
    return errors


def unique_keys(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError("duplicate JSON keys")
    return obj


def records(path, selected=None):
    seen = set()
    with path.open(encoding="utf-8") as log:
        for line in log:
            # Progress lines and 'raw {...}' precede worker completion.
            if not line.lstrip().startswith("{"):
                continue
            try:
                row = json.loads(line, object_pairs_hook=unique_keys)
            except ValueError:
                if '"phase"' in line:
                    raise
                continue
            if "phase" not in row:
                continue
            phase = row["phase"]
            if not isinstance(phase, str) or phase not in MINIMUM or phase in seen:
                raise ValueError("ambiguous phase")
            seen.add(phase)
            if selected is None or phase == selected:
                yield row


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", nargs="?", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--mixed", type=Path)
    parser.add_argument("--smoke", action="store_true", help="Check integrity only")
    args = parser.parse_args(argv)
    if args.log and not (args.baseline or args.mixed):
        sources = [(args.log, None)]
    elif not args.log and args.baseline and args.mixed:
        sources = [(args.baseline, "baseline"), (args.mixed, "mixed")]
    else:
        parser.error("Supply one log or both --baseline and --mixed")
    try:
        rows = [row for path, phase in sources for row in records(path, phase)]
    except (OSError, ValueError, RecursionError):
        # Paths, raw data and exception messages may contain private information.
        print("Unreadable, malformed or ambiguous playback log", file=sys.stderr)
        return 1
    failures = evaluate(rows, smoke=args.smoke)
    if failures:
        print(*failures, sep="\n", file=sys.stderr)
        return 1
    print(
        "Smoke integrity passed (no budget check)"
        if args.smoke
        else "Playback budget passed"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
