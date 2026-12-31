"""Optimistic concurrency and resume for the real, disposable media fixtures."""

import json
from concurrent.futures import ThreadPoolExecutor
from threading import Barrier
from urllib.error import HTTPError
from urllib.request import Request, urlopen


EMPTY = {"version": 0, "index": 0, "positionMs": 0, "fraction": 0}


def _request(api, row, change=None, headers=None):
    url = f"{api.base}/api/local-media/{row['id']}/{row['revision']}/progress"
    request = Request(
        url,
        data=json.dumps(change).encode() if change is not None else None,
        method="PUT" if change is not None else "GET",
        headers={"Content-Type": "application/json", **(headers or {})},
    )
    try:
        response = urlopen(request, timeout=10)
    except HTTPError as error:
        response = error
    with response:
        if response.status not in (200, 409):
            assert str(row["path"]).encode() not in response.read()
            return response.status, None
        assert "no-store" in response.headers["Cache-Control"]
        assert response.headers.get_content_type() == "application/json"
        return response.status, json.load(response)


def check_unavailable(api, row, expected=404):
    for change in (None, EMPTY):
        result = _request(api, row, change)
        assert result == (expected, None), result


def check_progress(api, kind, row):
    if kind == "movie":
        check_unavailable(api, row)
        return None
    assert _request(api, row) == (200, EMPTY)
    assert _request(api, row, dict(EMPTY, version=1)) == (409, EMPTY)
    for headers in ({"Origin": "https://elsewhere.invalid"}, {"Sec-Fetch-Site": "same-site"}):
        assert _request(api, row, EMPTY, headers) == (403, None)
    invalid = [
        {}, [0, 0, 0, 0], dict(EMPTY, version=-1), dict(EMPTY, index=-1), dict(EMPTY, index=2147483647),
        dict(EMPTY, fraction=1.01), dict(EMPTY, fraction=-0.01), dict(EMPTY, positionMs=-1),
        dict(EMPTY, positionMs="123"), dict(EMPTY, path="a"),
    ]
    if kind == "music":
        invalid.extend([
            dict(EMPTY, index=1, positionMs=999), dict(EMPTY, positionMs=1000),
            dict(EMPTY, index=11, positionMs=12001), dict(EMPTY, index=12, positionMs=12000),
            dict(EMPTY, fraction=0.5),
        ])
        choices = [dict(EMPTY, index=i, positionMs=i * 1000 + 250) for i in (3, 11)]
    elif kind == "novel":
        invalid.extend([dict(EMPTY, index=2), dict(EMPTY, positionMs=1)])
        choices = [dict(EMPTY, fraction=1), dict(EMPTY, index=1, fraction=0.375)]
    else:
        invalid.extend([dict(EMPTY, index=108), dict(EMPTY, fraction=1), dict(EMPTY, positionMs=1)])
        choices = [dict(EMPTY, index=99), dict(EMPTY, index=107)]
    for change in invalid:
        assert _request(api, row, change) == (400, None), change
    assert _request(api, row) == (200, EMPTY)

    # Race two devices first on INSERT, then on UPDATE. A rejected writer must
    # see the committed winner, even if it began with an earlier snapshot.
    def race(change):
        barrier.wait(timeout=5)
        return _request(api, row, dict(change, version=version))

    with ThreadPoolExecutor(max_workers=2) as pool:
        for version in (0, 1):
            barrier = Barrier(2)
            responses = list(pool.map(race, choices))
            assert sorted(code for code, _ in responses) == [200, 409], responses
            winner = next(i for i, (code, _) in enumerate(responses) if code == 200)
            saved = dict(choices[winner], version=version + 1)
            assert all(body == saved for _, body in responses), responses
            assert _request(api, row) == (200, saved)
    final = dict(choices[-1], version=3)
    assert _request(api, row, dict(choices[-1], version=2)) == (200, final)
    assert _request(api, row, EMPTY) == (409, final)
    return final


def check_moved(api, original, moved, saved):
    check_unavailable(api, original)
    assert _request(api, moved) == (200, saved)


def check_shorter_disc(api, row, saved):
    # Rescan removed the saved CUE track. Restart without reusing version zero.
    restored = dict(EMPTY, version=saved["version"])
    assert _request(api, row) == (200, restored)
    assert _request(api, row, EMPTY) == (409, restored)
