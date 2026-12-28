"""Independent catalog fixtures with zero, three and six earlier synopsis hits."""



def check_quality(db, library, synced, query):
    titles = ["風之谷", "龙猫传奇", "千與千尋", "サクラ", "ひかり", "キツネ"]
    groups = {
        "双字": [("之谷", 0), ("传奇", 1), ("千尋", 2)],
        "简繁": [("风之谷", 0), ("龍貓傳奇", 1), ("千与千寻", 2)],
        "拼音前缀": [("fengzh", 0), ("longma", 1), ("qianyu", 2)],
        "首字母": [("fzg", 0), ("lmcq", 1), ("qyqx", 2)],
        "假名": [("さくら", 3), ("ヒカリ", 4), ("きつね", 5)],
        "罗马音": [("sakura", 3), ("hikari", 4), ("kitsune", 5)],
        "错拼": [("sakrua", 3), ("hikri", 4), ("kitsunee", 5)],
        "外部 ID": [("QA-81", 0), ("qa-82", 1), ("qa-83", 2)],
    }
    # Misspellings must have no literal hits to exercise the fallback.
    with db.transaction():
        for i, title in enumerate(titles):
            mentions = [
                term
                for group, cases in groups.items()
                if group != "错拼"
                for term, index in cases
                if i < 3 * (index % 3)
            ]
            for row, fields in [
                (61 + i, {"summary": " ".join(mentions)}),
                (71 + i, {"title": title}),
            ]:
                db.execute(
                    """UPDATE mymedia.catalog SET meta_title=%s,meta_summary=%s,external_id=%s,
                       revision=revision+1 WHERE library_id=%s AND path=%s""",
                    (fields.get("title"),fields.get("summary"), f"qa-{row + 10}", library, f"episode-{row:06}"),
                )
    synced()
    for group, cases in groups.items():
        literal, before, after = [], [], []
        for term, index in cases:
            response = query(term)
            assert not response.get("literalSearch") and not response.get("next")
            rows = response.get("items", [])
            paths = [row["path"] for row in rows]
            target = f"episode-{71 + index:06}"
            # Restore the default database ID order on the same verified candidates.
            original = [row["path"] for row in sorted(rows, key=lambda r: r["id"])]
            assert target in paths, (term, paths)
            raw = db.execute(
                """SELECT path FROM mymedia.catalog_item
                   WHERE library_id=%s AND NOT removed
                   AND strpos(lower(path||' '||series||' '||mymedia.search_terms(id)||' '||external_id),
                              lower(%s))>0 ORDER BY id LIMIT 5""",
                (library, term),
            ).fetchall()
            literal.append(raw.index((target,)) if (target,) in raw else 5)
            before.append(original.index(target))
            after.append(paths.index(target))
        for k in (1, 5):
            print(
                group,
                f"Hit@{k} literal / ID / ranked",
                *(sum(r < k for r in ranks) for ranks in (literal, before, after)),
            )
        assert after == [0, 0, 0], (group, after)
    assert query("saku").get("items")
    for miss in ["saxyna", "qa-89", "sakur00", "sakr"]:
        assert not query(miss).get("items"), miss
