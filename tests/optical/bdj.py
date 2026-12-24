"""Create a standalone synthetic BD-J title with one autostart Xlet."""
import os
import struct
import subprocess
from pathlib import Path


def section(data):
    return struct.pack(">I", len(data)) + data


def string(s):
    return bytes([len(s)]) + s + bytes((len(s) + 1) % 2)


def playlist(bdmv):
    packets = (bdmv / "STREAM/00001.m2ts").stat().st_size // 192
    item = b"00001M2TS" + struct.pack(">HBII12xH14x", 1, 0, 0, 225000, 14)
    play = section(struct.pack(">2xH2xH", 1, len(item)) + item)
    header = b"MPLS0200" + struct.pack(">II24x", 64, 64+len(play))
    marks = section(struct.pack(">HBBHIHI", 1, 0, 1, 0, 0, 0xffff, 0))
    (bdmv / "PLAYLIST/00001.mpls").write_bytes(header + section(bytes(20)) + play + marks)
    clip = section(struct.pack(">2xBB4xII132x", 1, 1, 6000000, packets))
    seq = section(struct.pack(">xBIBxHIII", 1, 0, 1, 0x1001, 0, 0, 225000))
    start = 40 + len(clip)
    header = b"HDMV0200" + struct.pack(">III20x", start, start+len(seq), start+len(seq)+6)
    points = struct.pack(">HHH", 1, 1, 0x1011) + ((1 << 34) | (1 << 18) | 1).to_bytes(6, "big")
    points += struct.pack(">IIIII", 14, 12, 0, 0, 0)
    (bdmv / "CLIPINF/00001.clpi").write_bytes(header + clip + seq + section(bytes(2)) + section(points))


def author(root):
    bdmv = root / "BDMV"
    for folder in ("JAR", "BDJO", "STREAM", "PLAYLIST", "CLIPINF"):
        (bdmv / folder).mkdir(parents=True)
    # An untrusted disc must be refused before loading its application.
    # Only the trusted playback case needs a compiled Xlet.
    if os.getenv("MYMEDIA_TEST_BDJ") == "1":
        tools = Path(os.environ["JAVA_HOME"]) / "bin"
        subprocess.run([tools / "javac", "--release", "8", "-cp", os.environ["LIBBLURAY_CP"],
                        "-d", root.parent, Path(__file__).with_name("Probe.java")], check=True)
        subprocess.run([tools / "jar", "cf", bdmv / "JAR/00001.jar", "-C", root.parent, "Probe.class"], check=True)
    obj = struct.pack(">IH5sx", 2 << 30, 3 << 14, b"00001")
    index = b"INDX0200" + struct.pack(">I28x", 78) + section(bytes(34))
    (bdmv / "index.bdmv").write_bytes(index + section(obj + obj + b"\0\1" + obj))
    terminal = section(b"*****" + bytes([0x30]) + bytes(4))
    cache = section(b"\1\0\1" + b"00001eng" + bytes(3))
    access = section(bytes.fromhex("00100000"))
    profile = struct.pack(">HHBBBB", 1 << 12, 0, 1, 0, 0, 0)
    desc = profile + bytes([1, 0x30, 0, 0]) + string(b"") + bytes(2)
    desc += string(b"00001") + string(b"") + string(b"Probe") + bytes(2)
    app = struct.pack(">BBIH6xI", 1, 16, 1, 1, len(desc)) + desc
    table = section(b"\1\0" + app)
    parts = [terminal, cache, access, table, bytes(4), bytes(2)]
    offsets = [48 + sum(map(len, parts[:i])) for i in range(len(parts))]
    header = b"BDJO0200" + struct.pack(">6I16x", *offsets)
    (bdmv / "BDJO/00001.bdjo").write_bytes(header + b"".join(parts))
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=640x360:d=5",
                    "-f", "lavfi", "-i", "sine=duration=5", "-c:v", "libx264", "-c:a", "ac3",
                    "-mpegts_m2ts_mode", "1", bdmv / "STREAM/00001.m2ts"], check=True)
    playlist(bdmv)


if __name__ == "__main__":
    author(Path.cwd() / "disc")
