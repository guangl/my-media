"""Build synthetic HEVC dynamic metadata and check each frame after HLS remux."""
import json
import re
import subprocess
from pathlib import Path
from urllib.request import urlopen

from harness import wait_for

# A single generated Profile 8.1 CM v4.0 RPU with default mapping, no film data.
RPU = bytes.fromhex(
    "7c0119080908406136506f003ff801ffc00fffd0000008000006800000400000340000030200000301"
    "a2566000035ea2566f9fceb1c256644ca00000100000030080000003008000000301c36224301860a5"
    "e308e0514000001a63e5affff0000003000003000003000602000003001520100a000003000003000003"
    "0050301c004004000209007fc000450b010000030036f9c1f680"
)
START = bytes.fromhex("00000001")


def plus(peak):
    # Single ST 2094-40 window, varying MaxSCL and no optional grids.
    bits = "01" + format(10000000, "027b") + "0" + format(peak, "017b") * 3
    bits += format(500, "017b") + "0" * 17
    bits += "0" * (-len(bits) % 8)
    payload = bytes.fromhex("b5003c00010401") + int(bits, 2).to_bytes(len(bits) // 8, "big")
    escaped = bytearray()
    for value in bytes([4, len(payload)]) + payload + b"\x80":
        if value <= 3 and escaped.endswith(bytes(2)):
            escaped.append(3)
        escaped.append(value)
    return START + b"\x4e\x01" + escaped


def vision_record(path):
    # The fixture muxer writes moov after mdat so sample offsets stay unchanged.
    data = bytearray(path.read_bytes())
    end = data.index(b"hvcC") - 4
    atom = (32).to_bytes(4, "big") + b"dvvC" + bytes.fromhex("0100103510") + bytes(19)
    assert data.index(b"mdat") < data.index(b"moov")
    for box in [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd", b"hvc1"]:
        pos = data.rindex(box, 0, end) - 4
        size = int.from_bytes(data[pos:pos+4], "big")
        data[pos:pos+4] = (size + len(atom)).to_bytes(4, "big")
    end += int.from_bytes(data[end:end+4], "big")
    path.write_bytes(data[:end] + atom + data[end:])


def check_dynamic_hdr(api, root, media):
    area = root / "media" / "dynamic"
    area.mkdir()
    raw = media(["-f", "lavfi", "-i", "testsrc2=s=160x96:r=24:d=4",
                 "-pix_fmt", "yuv420p10le", "-c:v", "libx265", "-x265-params",
                 "aud=1:bframes=0:keyint=24:log-level=error:pools=2:colorprim=9:transfer=16:colormatrix=9",
                 "-f", "hevc", "-"])
    frames = re.split(b"(?=\\x00\\x00\\x00\\x01\\x46\\x01)", raw)
    assert len(frames) == 97
    for name in ["Plus", "Vision"]:
        source = root / (name + ".hevc")
        source.write_bytes(frames[0] + b"".join(
            frame[:7] + plus(i+10000) + frame[7:] if name == "Plus" else frame + START + RPU
            for i, frame in enumerate(frames[1:])))
        output = area / (name + ".mp4")
        media(["-r", "24", "-i", str(source), "-f", "lavfi", "-i", "sine=d=4",
               "-c:v", "copy", "-tag:v", "hvc1", "-c:a", "aac", str(output)])
        if name == "Vision":
            vision_record(output)
    library = api("CreateLibrary", dict(kind="movie", name="动态 HDR", language="zh-CN",
                                        roots=[str(area)]))["id"]
    wait_for(api, "completed", api("ManageTask", dict(action="scan", id=library))["id"])
    rows = api("Catalog", dict(libraryId=library))["items"]
    assert len(rows) == 2
    for item in rows:
        path = Path(item["path"])
        vision = path.stem == "Vision"
        assert ("Dolby Vision" if vision else "HDR10+") in item["technical"], item
        for mode in ["direct", "remux", "audio"]:
            reply = api("Playback", dict(player="apple", itemId=item["id"], mode=mode))
            url = api.base + reply["url"]
            content = urlopen(url, timeout=10).read()
            if mode == "direct":
                assert content == path.read_bytes()
                api("WatchState", dict(action="close", session=reply["session"]))
                continue
            parts = [s for s in content.decode().splitlines() if s.endswith(".m4s")]
            base = url.rsplit("/", 1)[0] + "/"
            stream = b"".join(urlopen(base + part, timeout=10).read() for part in ["init.mp4", *parts])
            result = json.loads(subprocess.check_output([
                "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                "stream_side_data=dv_profile:frame_side_data=side_data_type,maxscl",
                "-of", "json", "-"], input=stream, timeout=15))
            assert len(result["frames"]) == 96
            if vision:
                assert result["streams"][0]["side_data_list"][0]["dv_profile"] == 8, result["streams"]
            for index, frame in enumerate(result["frames"]):
                meta = frame.get("side_data_list", [])
                if vision:
                    assert any("Dolby Vision" in d["side_data_type"] for d in meta), index
                else:
                    assert any(d.get("maxscl") == f"{10000+index}/100000" for d in meta), (index, meta)
            api("WatchState", dict(action="close", session=reply["session"]))
    print("Dynamic HDR: original bytes, HDR10+ MaxSCL and Dolby Vision profile/RPUs preserved")
