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


def iso(video, dvd, *, playlist=False, trim=None, angles=False):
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

    image = bytearray((26 if trim else 24) * 2048)
    descriptor = memoryview(image)[16 * 2048:17 * 2048]
    descriptor[:7] = b"\x01CD001\x01"
    descriptor[128:132] = b"\x00\x08\x08\x00"
    descriptor[156:190] = record(b"\0", 19)
    entries = [record(b"VIDEO_TS" if dvd else b"BDMV", 20)]
    if dvd and angles:
        assert len(video) % 2048 == 0
        sectors = len(video) // 2048
        entries.append(record(b"VTS_01_0.IFO;1",21,4096,False)
                       + record(b"VTS_01_1.VOB;1",24,len(video),False)
                       + record(b"VTS_01_2.VOB;1",24+sectors,len(video),False)
                       + record(b"VTS_02_1.VOB;1",24+sectors,len(video),False))
        ifo = bytearray(4096)
        ifo[:12]=b"DVDVIDEO-VTS"
        ifo[0xcf]=1
        struct.pack_into(">H2xI4xI",ifo,2048,1,2047,16)
        pgc=2064
        struct.pack_into(">BB",ifo,pgc+2,1,2)
        struct.pack_into(">HH",ifo,pgc+232,236,284)
        for i,flag in enumerate([0x50,0xd0]):
            struct.pack_into(">B7xI8xI",ifo,pgc+236+i*24,flag,i*sectors,(i+1)*sectors-1)
        entries.append(ifo)
        video += bytes([video[0]^1])+video[1:]
    elif dvd:
        middle = (len(video) // 4096) * 2048
        entries.append(record(b"VTS_01_1.VOB;1", 24, middle, False)
                       + record(b"VTS_01_2.VOB;1", 24 + middle // 2048, len(video)-middle, False))
    elif trim:
        # Place 32 unwanted M2TS packets on each side of a decodable feature.
        assert len(video) % 192 == 0
        video = bytes(6144) + video + bytes(6144)
        packets = len(video) // 192
        item = bytearray(32)
        item[:9] = b"00001M2TS"
        start, end = 540123, 720123
        struct.pack_into(">II", item, 12, start, end if trim != "missing" else end + 256)
        section = struct.pack(">2xH2xH", 1, len(item)) + item
        mpls = b"MPLS0200" + struct.pack(">I28xI", 40, len(section)) + section

        info = bytearray(256)
        info[:8] = b"HDMV0200"
        struct.pack_into(">I4xI", info, 8, 128, 160)
        struct.pack_into(">I", info, 56, packets)
        struct.pack_into(">IxB4xB7xII", info, 128, 22, 1, 1, 450000, 810000)
        points = [(start, 32), (end, packets - 32 if trim != "outside" else packets)]
        header = struct.pack(">H", 0x1011) + ((1 << 34) | (1 << 18) | 2).to_bytes(6, "big")
        cpi = struct.pack(">HH", 1, 1) + header + struct.pack(">I", 14)
        cpi += struct.pack(">III", 12, start >> 18, 32)
        for time, packet in points:
            cpi += struct.pack(">I", ((time >> 8 & 2047) << 17) | packet)
        struct.pack_into(">I", info, 160, len(cpi))
        info[164:164 + len(cpi)] = cpi
        entries.append(record(b"STREAM", 21) + record(b"PLAYLIST", 22) + record(b"CLIPINF", 23))
        entries.append(record(b"00001.M2TS;1", 26, len(video), False))
        entries.append(record(b"00001.MPLS;1", 24, len(mpls), False))
        entries.append(record(b"00001.CLPI;1", 25, len(info), False))
        entries.extend((mpls, info))
    elif playlist:
        # Split at an M2TS packet boundary. Store the second angle between
        # the primary clip and the shared ending so range reads cross a gap.
        middle = 3 * 2048
        first = bytearray(44)
        first[:9] = b"00001M2TS"
        first[10] = 16
        first[32] = 2
        first[34:43] = b"00002M2TS"
        second = bytearray(32)
        second[:9] = b"00003M2TS"
        section = bytearray(6)
        section[3] = 2
        for item in (first, second):
            struct.pack_into(">I", item, 16, 90000)
            section += struct.pack(">H", len(item)) + item
        mpls = b"MPLS0200" + struct.pack(">I28xI", 40, len(section)) + section
        entries.append(record(b"STREAM", 21) + record(b"PLAYLIST", 22))
        entries.append(record(b"00001.M2TS;1", 24, middle, False)
                       + record(b"00002.M2TS;1", 27, middle, False)
                       + record(b"00003.M2TS;1", 30, len(video)-middle, False))
        entries.append(record(b"00001.MPLS;1", 23, len(mpls), False)
                       + record(b"00002.MPLS;1", 23, len(mpls), False))
        entries.append(mpls)
        video = video[:middle] + bytes([video[0] ^ 1]) + video[1:]
    else:
        entries.append(record(b"STREAM", 21))
        entries.append(record(b"00000.M2TS;1", 23, 2048, False)
                       + record(b"00001.M2TS;1", 24, len(video), False))
    for block, data in enumerate(entries, 19):
        image[block*2048:block*2048 + len(data)] = data
    return image + video + b"unrelated tail"


def udf(video, dvd, *, next_block=21, metadata=False, many=False):
    """Pure UDF with embedded directories and two video extents."""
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
        return struct.pack("<IIH6x", 2048, index, int(metadata))

    anchor = bytearray(512)
    struct.pack_into("<II", anchor, 16, 3 * 2048, 20)
    put(anchor, 2, 256)
    physical = bytearray(512)
    struct.pack_into("<II", physical, 188, partition, (199 if many else 22) + len(video)//2048)
    put(physical, 5, 20)
    volume = bytearray(446)
    struct.pack_into("<I", volume, 212, 2048)
    volume[248:264] = reference(0)
    struct.pack_into("<II", volume, 264, 6, 1)
    volume[440:] = bytes([1, 6, 1, 0, 0, 0])
    if metadata:
        struct.pack_into("<II", volume, 264, 70, 2)
        mapping = bytearray(64)
        mapping[:2] = bytes([2, 64])
        mapping[5:28] = b"*UDF Metadata Partition"
        struct.pack_into("<II", mapping, 40, 0, 0xffffffff)
        volume += mapping
        meta = bytearray(216)
        meta[27] = 250
        struct.pack_into("<Q", meta, 56, 8 * 2048)
        struct.pack_into("<I", meta, 212, 8)
        put(meta + struct.pack("<II", 8 * 2048, 4), 266, 0, partition)
        partition += 4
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
    file[34] = 0 if many else 1
    struct.pack_into("<Q", file, 56, len(video))
    if many:
        count = 180
        assert len(video) > count * 2048
        ads = b"".join(struct.pack("<II", 2048 if i < count-1 else len(video)-i*2048,
                                   20+2*i) for i in range(count))
        struct.pack_into("<I", file, 212, len(ads))
        put(file + ads, 266, len(parts)+1, partition)
        return image + (b"!"*2048).join(
            video[i*2048:(i+1)*2048] if i < count-1 else video[i*2048:] for i in range(count))
    struct.pack_into("<I", file, 212, 32)
    file += struct.pack("<IIH6x", 2048, 20, 0) + struct.pack("<IIH6x", len(video)-2048, next_block, 0)
    put(file, 266, len(parts)+1, partition)
    gap = b"!" * 2048 if next_block == 22 else b""
    return image + video[:2048] + gap + video[2048:] + bytes(4096)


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
        if directory == dvd:
            dvd_angles=area/"DVD-angles.iso"
            dvd_angles.write_bytes(iso(video,True,angles=True))
            fixtures[dvd_angles]=video
        if directory == bluray:
            trimmed = area / "Trimmed.iso"
            trimmed.write_bytes(iso(video, False, trim="aligned"))
            fixtures[trimmed] = video
            for fault in ("missing", "outside"):
                (area / f"{fault}-point.iso").write_bytes(iso(video, False, trim=fault))
            branch = area / "Angles.iso"
            branch.write_bytes(iso(video, False, playlist=True))
            fixtures[branch] = video
            fragmented = area / "Metadata.iso"
            fragmented.write_bytes(udf(video, False, next_block=22, metadata=True))
            fixtures[fragmented] = video
            large = area / "Many|Parts.iso"
            long_video = video * (1 + 180 * 2048 // len(video))
            large.write_bytes(udf(long_video, False, many=True))
            fixtures[large] = long_video
        else:
            split_dvd = area / "FragmentedDVD.iso"
            split_dvd.write_bytes(udf(video, True, next_block=22))
            fixtures[split_dvd] = video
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
        for invalid in ["missing-point.iso", "outside-point.iso", "broken.iso", "overlap.iso", "outside.iso"]:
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
            for boundary in [2048, 6144]:
                req = Request(source, headers={"Range": f"bytes={boundary-25}-{boundary+24}"})
                assert urlopen(req).read() == video[boundary-25:boundary+25]
            if image in (branch,dvd_angles):
                title="VTS_02" if image==dvd_angles else "00002.MPLS"
                assert session["discTitles"] == [title],session
                choice=dict(itemId=identifier,player="mpv",discTitle=title)
                other=api("Playback",choice)
                assert other["discTitle"]==title
                expected=bytes([video[0]^1])+video[1:] if image==dvd_angles else video
                assert urlopen(api.base+other["url"]).read()==expected
                api("WatchState",dict(action="progress",session=other["session"],sequence=1,position=1.5,elapsed=1.5))
                assert api("Playback",choice)["position"]==1.5
                assert not api("Playback",dict(itemId=identifier,player="mpv")).get("position")
                assert identifier not in api("Shelf",dict(action="home")).get("continuing",[])
                api("Playback",dict(choice,discTitle="VTS_99"),400)
                api("Playback",dict(choice,discTitle="../x"),400)
                assert session["discAngles"] == 2
                alt = api("Playback", dict(itemId=identifier, player="mpv", discAngle=2))
                response = urlopen(api.base + alt["url"])
                assert response.read() == bytes([video[0] ^ 1]) + video[1:]
                assert response.headers["ETag"] != urlopen(Request(source, method="HEAD")).headers["ETag"]
                api("Playback", dict(itemId=identifier, player="mpv", discAngle=3), 400)
            else:
                assert session["discAngles"] == 1
            if image.name in ("Trimmed.iso", "BluRay.iso", "BluRayUDF.iso", "Angles.iso", "Metadata.iso", "Many|Parts.iso"):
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
        print("ISO/UDF ranges, metadata partition, MPLS angles, HLS remux and replacement checks passed")
