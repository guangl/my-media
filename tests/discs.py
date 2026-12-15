"""Exercise directory ordering and ISO main-feature playback without mounts or disc tools."""
import binascii
import struct
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import psycopg
from harness import server, url, wait_for


def iso(video, dvd):
    """Minimal synthetic ISO 9660 tree, including directory records in both byte orders."""
    def record(name, block, size=2048, folder=True):
        data = bytearray(34 + len(name) - len(name) % 2)
        data[0] = len(data)
        for offset, number in ((2, block), (10, size)):
            struct.pack_into("<I", data, offset, number)
            struct.pack_into(">I", data, offset + 4, number)
        data[25] = 2 if folder else 0
        data[32] = len(name)
        data[33:33 + len(name)] = name
        return data

    image = bytearray(24 * 2048)
    descriptor = memoryview(image)[16 * 2048:17 * 2048]
    descriptor[:7] = b"\x01CD001\x01"
    descriptor[128:132] = b"\x00\x08\x08\x00"
    descriptor[156:190] = record(b"\0", 19)
    entries = [record(b"VIDEO_TS" if dvd else b"BDMV", 20)]
    if dvd:
        middle = (len(video) // 4096) * 2048
        entries.append(record(b"VTS_01_1.VOB;1", 24, middle, False)
                       + record(b"VTS_01_2.VOB;1", 24 + middle // 2048, len(video)-middle, False))
    else:
        entries.append(record(b"STREAM", 21))
        entries.append(record(b"00000.M2TS;1", 23, 2048, False)
                       + record(b"00001.M2TS;1", 24, len(video), False))
    for block, data in enumerate(entries, 19):
        image[block*2048:block*2048 + len(data)] = data
    return image + video + b"unrelated tail"


def udf(video, dvd, *, next_block=21):
    """Pure UDF with embedded directories and two contiguous video extents."""
    image = bytearray(280 * 2048)
    partition = 260

    def tagged(data, kind, index):
        crc = binascii.crc_hqx(data[16:], 0)
        struct.pack_into("<HHBBHHHI", data, 0, kind, 3, 0, 0, 1, crc, len(data)-16, index)
        data[4] = sum(data[:16]) % 256
        return data

    def put(data, kind, block, base=0):
        offset = (block + base) * 2048
        image[offset:offset+len(data)] = tagged(data, kind, block)

    def reference(index):
        return struct.pack("<IIH6x", 2048, index, 0)

    anchor = bytearray(512)
    struct.pack_into("<II", anchor, 16, 3 * 2048, 20)
    put(anchor, 2, 256)
    physical = bytearray(512)
    struct.pack_into("<II", physical, 188, partition, 21 + len(video)//2048)
    put(physical, 5, 20)
    volume = bytearray(446)
    struct.pack_into("<I", volume, 212, 2048)
    volume[248:264] = reference(0)
    struct.pack_into("<II", volume, 264, 6, 1)
    volume[440:] = bytes([1, 6, 1, 0, 0, 0])
    put(volume, 6, 21)
    put(bytearray(512), 8, 22)
    root = bytearray(512)
    root[400:416] = reference(1)
    put(root, 256, 0, partition)
    parts = ["VIDEO_TS", "VTS_01_1.VOB"] if dvd else ["BDMV", "STREAM", "00001.M2TS"]
    for index, name in enumerate(parts, 1):
        encoded = b"\x10" + name.encode("utf-16-be")
        entry = bytearray((38 + len(encoded) + 3) // 4 * 4)
        entry[18] = 2 if index < len(parts) else 0
        entry[19] = len(encoded)
        entry[20:36] = reference(index+1)
        entry[38:38+len(encoded)] = encoded
        folder = bytearray(216)
        folder[27] = 4
        folder[34] = 3
        struct.pack_into("<Q", folder, 56, len(entry))
        struct.pack_into("<I", folder, 212, len(entry))
        put(folder + tagged(entry, 257, index), 266, index, partition)
    file = bytearray(216)
    file[27] = 5
    file[34] = 1
    struct.pack_into("<Q", file, 56, len(video))
    struct.pack_into("<I", file, 212, 32)
    file += reference(20) + struct.pack("<IIH6x", len(video)-2048, next_block, 0)
    put(file, 266, len(parts)+1, partition)
    return image + video + bytes(2048)


with psycopg.connect(url, autocommit=True) as db, TemporaryDirectory() as tmp:
    if not __debug__ or not db.info.dbname.startswith("mymedia_test") or db.execute(
        "SELECT to_regclass('mymedia.library')"
    ).fetchone()[0]:
        raise RuntimeError("Expected an empty disposable database")
    root = Path(tmp).resolve()
    area = root / "media" / "movies"
    bluray = area / "Feature" / "BDMV" / "STREAM"
    dvd = area / "Cinema" / "VIDEO_TS"
    bluray.mkdir(parents=True)
    dvd.mkdir(parents=True)
    fixtures = {}
    for directory, first, second, options in [
        (bluray, "00000.m2ts", "00001.m2ts", ["-c:v", "libx264", "-c:a", "aac", "-mpegts_m2ts_mode", "1"]),
        (dvd, "VTS_01_1.VOB", "VTS_01_2.VOB", ["-c:v", "mpeg2video", "-c:a", "ac3", "-f", "vob"]),
    ]:
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:d=4",
            "-f", "lavfi", "-i", "sine=duration=4", *options, str(directory / first),
        ], check=True)
        video = (directory / first).read_bytes()
        (directory / second).write_bytes(video)
        image = area / (directory.parent.name + ".iso" if directory == dvd else "BluRay.iso")
        image.write_bytes(iso(video, directory == dvd))
        fixtures[image] = video
        pure = area / ("MovieUDF.iso" if directory == dvd else "BluRayUDF.iso")
        pure.write_bytes(udf(video, directory == dvd))
        fixtures[pure] = video
    (area / "overlap.iso").write_bytes(udf(video, True, next_block=20))
    (area / "outside.iso").write_bytes(udf(video, True, next_block=0xffffffff))
    (area / "broken.iso").write_bytes(b"not a disc")
    with server(root, 1) as api:
        api("Configure", dict(apply=True, serverName="原盘", cacheGib=1))
        library = api("CreateLibrary", dict(name="原盘", kind="movie", roots=[str(area)],
                                            provider="local", language="zh-CN"))["id"]
        wait_for(api, "completed")
        rows = {Path(path): (identifier, series, episode, problem) for path, identifier, series, episode, problem in
                db.execute("SELECT path,id::text,series,episode,problem FROM mymedia.catalog WHERE library_id=%s", (library,))}
        for invalid in ["broken.iso", "overlap.iso", "outside.iso"]:
            assert rows[area / invalid][3], rows
        for directory, name in [(bluray, "Feature"), (dvd, "Cinema")]:
            assert sorted((v[1], v[2]) for p,v in rows.items() if p.parent == directory) == [(name, "1"), (name, "2")], rows
        for image, video in fixtures.items():
            identifier, _, _, problem = rows[image]
            assert not problem, (image, problem)
            session = api("Playback", dict(itemId=identifier, player="mpv"))
            source = api.base + session["url"]
            assert urlopen(source).read() == video
            assert urlopen(Request(source, headers={"Range": "bytes=100-149"})).read() == video[100:150]
            assert urlopen(Request(source, headers={"Range": "bytes=-32"})).read() == video[-32:]
            if image.name in ("BluRay.iso", "BluRayUDF.iso"):
                apple = api("Playback", dict(itemId=identifier, player="apple"))
                assert apple["mode"] == "remux"
                playlist = api.base + apple["url"]
                assert b"#EXTINF" in urlopen(playlist).read()
                assert urlopen(playlist.rsplit("/", 1)[0] + "/0.ts").read(1) == b"G"
            image.write_bytes(b"replaced")
            try:
                urlopen(source)
                raise AssertionError("stale session")
            except HTTPError as error:
                assert error.code == 410
        print("Disc ordering, ISO and UDF direct ranges, HLS remux and replacement checks passed")
