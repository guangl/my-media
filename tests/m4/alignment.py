"""Check decoded speech against corresponding SRT cues in the M4 alternate cuts."""

import argparse
import json
import subprocess
from pathlib import Path

import numpy as np

RATE = 8000
SEARCH = RATE // 10


def read(path):
    packets = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "s:0",
            "-show_packets",
            "-show_entries",
            "packet=pts_time,duration_time",
            "-of",
            "json",
            path,
        ]
    )
    info = json.loads(packets)["packets"]
    ffmpeg = ["ffmpeg", "-nostdin", "-v", "error", "-i", path]
    track = subprocess.check_output(
        [*ffmpeg, "-map", "0:s:0", "-c", "copy", "-f", "srt", "-"], text=True
    )
    blocks = track.strip().split("\n\n")
    cues = [
        (
            float(packet["pts_time"]),
            float(packet["duration_time"]),
            block.splitlines()[2:],
        )
        for packet, block in zip(info, blocks, strict=True)
    ]
    samples = subprocess.check_output(
        [*ffmpeg, "-map", "0:a:0", "-ac", "1", "-ar", str(RATE), "-f", "f32le", "-"]
    )
    return cues, np.frombuffer(samples, dtype="<f4")


def compare(before, after):
    if not __debug__:
        raise RuntimeError("Run with assertions enabled")
    old, left = read(before)
    new, right = read(after)
    assert len(old) in (3, 5)
    for (a, duration, text), (b, updated, other) in zip(old, new, strict=True):
        assert text and text == other and duration == updated
        # These fixtures insert 90 s at the start and remove [400, 420).
        assert a + duration <= 400 or a >= 420
        delta = 90 if a < 400 else 70
        assert abs(b - a - delta) <= 0.08
        reference = left[round(a * RATE) : round((a + duration) * RATE)]
        window = right[round(b * RATE) - SEARCH : round((b + updated) * RATE) + SEARCH]
        assert len(reference) > 0 and len(window) >= len(reference) + 2 * SEARCH - 1
        # Only search complete placements within 100 ms of the subtitle onset.
        n = 1 << (len(reference) + len(window)).bit_length()
        values = np.fft.irfft(np.fft.rfft(window, n) * np.fft.rfft(reference[::-1], n))[
            len(reference) - 1 : len(window)
        ]
        index = values.argmax()
        norm = np.linalg.norm(reference) * np.linalg.norm(
            window[index : index + len(reference)]
        )
        assert norm > 0, f"Silent cue at {a}"
        peak = values[index] / norm
        error = (index - SEARCH) * 1000 / RATE
        print(f"{a:.3f} -> {b:.3f}   {error:.3f} ms   r={peak:.4f}")
        assert peak > 0.7 and abs(error) <= 80, f"Unmatched cue at {a}"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("original", type=Path)
    parser.add_argument("alternate", type=Path)
    args = parser.parse_args()
    compare(args.original, args.alternate)
