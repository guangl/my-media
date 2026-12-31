"""Make the two M4 cuts on macOS. All dialogue is synthetic unless a speech fixture is supplied."""

import argparse
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-nostdin", "-n", "-v", "error", *args], check=True)


def timestamp(t):
    return f"00:{t // 60:02}:{t % 60:02},000"


def generate(output, recording):
    lines = [
        (12, "清晨的港口很安静。"),
        (385, "这些是海边的录音。"),
        (432, "你能听见那艘船的声音吗？"),
        (451, "沿着海边一直走就到了。"),
        (
            750,
            "欢迎大家来体验达摩院推出的语音识别模型。"
            if recording
            else "你还记得那座灯塔吗？",
        ),
    ]
    output.mkdir()
    with TemporaryDirectory(dir=output) as tmp:
        base = Path(tmp)
        inputs = [
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=color=pink:amplitude=0.09:d=900:r=48000:s=587",
        ]
        filters = []
        for i, (start, text) in enumerate(lines, 1):
            delay = start * 1000
            if start == 750 and recording:
                source = recording
                # The FunASR example has 900 ms of leading silence.
                delay -= 900
            else:
                source = base / f"phrase{i}.aiff"
                subprocess.run(
                    ["say", "-v", "Tingting", "-o", source, text], check=True
                )
            inputs.extend(["-i", source])
            filters.append(f"[{i}:a]aresample=48000,adelay={delay}:all=1[v{i}]")
        filters.append(
            "[0:a][v1][v2][v3][v4][v5]amix=inputs=6:duration=first:normalize=0"
        )
        ffmpeg(
            *inputs,
            "-filter_complex",
            ";".join(filters),
            "-ac",
            "1",
            base / "original.wav",
        )
        ffmpeg(
            "-i",
            base / "original.wav",
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=color=pink:amplitude=0.09:d=90:r=48000:s=19",
            "-filter_complex",
            "[0:a]asplit[a][b];[a]atrim=end=400,asetpts=PTS-STARTPTS[l];"
            "[b]atrim=start=420,asetpts=PTS-STARTPTS[r];[1:a][l][r]concat=n=3:v=0:a=1",
            "-ar",
            "48000",
            base / "alternate.wav",
        )
        for name, height, duration, audio in [
            ("original", 144, 900, ["-c:a", "flac"]),
            ("alternate", 216, 970, ["-c:a", "aac", "-b:a", "160k"]),
        ]:
            track = base / f"{name}.srt"
            with track.open("w", encoding="utf-8") as file:
                for i, (start, text) in enumerate(lines, 1):
                    if name == "alternate":
                        start += 90 if start < 400 else 70
                    file.write(
                        f"{i}\n{timestamp(start)} --> {timestamp(start + 6)}\n{text}\n\n"
                    )
            ffmpeg(
                "-f",
                "lavfi",
                "-i",
                f"color=c=teal:s={height * 16 // 9}x{height}:r=15:d={duration}",
                "-i",
                base / f"{name}.wav",
                "-i",
                track,
                "-metadata:s:s:0",
                "language=zho",
                "-metadata:s:a:0",
                "language=zho",
                "-c:s",
                "srt",
                "-c:v",
                "libx264",
                "-g",
                "30",
                "-bf",
                "0",
                "-preset",
                "ultrafast",
                *audio,
                "-ac",
                "2",
                "-ar",
                "48000",
                output / f"{name}.mkv",
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="New directory for the MKV pair")
    parser.add_argument("--funasr", type=Path, help="Optional local asr_example_zh.wav")
    args = parser.parse_args()
    generate(args.directory, args.funasr)
