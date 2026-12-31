"""Sample library, catalog row and portrait cover served without external requests."""

library = dict(
    id="a",
    name="动画",
    kind="anime",
    roots=["/video"],
    language="zh-CN",
    unavailable=["/video"],
    cron="",
    naming="",
    idleOnly=False,
)
item = dict(
    id="a",
    revision="2",
    path="demo.mkv",
    title="demo",
    workKey="a",
    fields=[],
    series="demo",
    externalId="",
    provider="local",
    episode="",
    container="",
    videoCodec="",
    audioCodecs=[],
    measuredSeconds=0,
    videoWidth=0,
    videoHeight=0,
    videoResolution="",
    dynamicRange="",
    technical="",
    thumbnail="",
)
cover = b'<svg xmlns="http://www.w3.org/2000/svg" width="20" height="30"></svg>'
