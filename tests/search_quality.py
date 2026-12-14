"""Fixed relevance judgments for the Catalog API. Use a fresh mymedia_test database."""

import json
import os
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.request import urlopen
from uuid import NAMESPACE_DNS, NAMESPACE_URL, uuid5

import psycopg
from harness import repo, server, url, wait_for

# One target per query. Keep judgments independent of the index and its converters.
CHINESE = [
    # title, fragment, traditional, pinyin prefix, initials, typo, misspelled pinyin
    ("千与千寻", "千寻", "千與千尋", "qianyu", "qyqx", "千与千巡", "qianyqianxun"),
    ("风之谷", "之谷", "風之谷", "fengzh", "fzg", "风之古", "fengzhiguo"),
    ("星际穿越", "穿越", "星際穿越", "xingji", "xjcy", "星际越穿", "xingjichuanya"),
    ("哈尔的移动城堡", "城堡", "哈爾的移動城堡", "haerde", "hedydcb", "哈尔的移城堡", "haerdeyidongchengbo"),
    ("萤火虫之墓", "火虫", "螢火蟲之墓", "yinghu", "yhczm", "萤火虫之幕", "yinghuochongzhim"),
    ("侧耳倾听", "倾听", "側耳傾聽", "ceerq", "ceqt", "侧耳顷听", "ceerqinting"),
    (
        "穿越时空的少女",
        "时空",
        "穿越時空的少女",
        "chuany",
        "cyskdsn",
        "穿越时空的的少女",
        "chuanyueshikongdeshaonuq",
    ),
    ("夏日大作战", "作战", "夏日大作戰", "xiari", "xrdzz", "夏日大做战", "xiaridazuozahn"),
    ("言叶之庭", "叶之", "言葉之庭", "yanyez", "yyzt", "言叶之亭", "yanyezhitign"),
    ("天气之子", "天气", "天氣之子", "tianqi", "tqzz", "天气之仔", "tianqizihzi"),
    ("寻梦环游记", "环游", "尋夢環遊記", "xunmen", "xmhyj", "寻梦环游纪", "xunmenghuanyuoji"),
    ("铃芽之旅", "芽之", "鈴芽之旅", "lingya", "lyzl", "铃芽之吕", "lingyazhilvx"),
]
JAPANESE = [
    ("ナルト", "なると", "naruto", "narutp"),
    ("けいおん", "ケイオン", "keion", "kioen"),
    ("ポケモン", "ぽけもん", "pokemon", "pokmon"),
    ("となりのトトロ", "トナリノトトロ", "tonarinototoro", "tonarinototro"),
    ("ハイキュー", "はいきゅー", "haikyuu", "haikyu"),
    ("すずめ", "スズメ", "suzume", "suzuem"),
    ("バケモノの子", "ばけものの子", "bakemono", "bakemno"),
    ("ひぐらし", "ヒグラシ", "higurashi", "higurasi"),
    ("モノノ怪", "ものの怪", "monono", "monno"),
    ("あずまんが", "アズマンガ", "azumanga", "azumagna"),
    ("カウボーイ", "かうぼーい", "kaubooi", "kauboio"),
    ("ひまわり", "ヒマワリ", "himawari", "himawrai"),
]
DISTRACTORS = [
    "千寻的夏天",
    "风之谷外传",
    "星际迷航",
    "星际穿越幕后",
    "天空之城堡",
    "无名之谷",
    "哈尔的日记",
    "萤火虫之森",
    "穿越火线",
    "穿越时空",
    "穿越时空的信",
    "夏日重现",
    "言叶之庭前传",
    "天气预报",
    "你的名字前传",
    "铃芽之旅花絮",
    "ナルト外伝",
    "すずめの戸締まり",
    "千与千寻续篇",
    "侧耳倾听特辑",
    "星际旅行",
    "星际宝贝",
    "星际传奇",
    "星际探索",
]


# Separately scored titles, including ambiguous prefixes and explicit extras.
SHORT_QUERIES = [
    # target, two-character query, pinyin prefix, competing titles
    ("流浪地球", "地球", "liulang", ["流浪地球幕后花絮", "流浪地球2", "地球最后的夜晚"]),
    ("大话西游", "西游", "dahua", ["大话西游之月光宝盒", "西游记", "大话西游预告片"]),
    ("无间道", "无间", "wujian", ["无间道风云", "无间道前传", "无间双龙"]),
    ("海上钢琴师", "钢琴", "haishang", ["海上钢琴师 特辑", "海上繁花", "钢琴之森"]),
    ("白日梦想家", "梦想", "bairi", ["白日焰火", "梦想合伙人"]),
    ("银河护卫队", "银河", "yinhe", ["银河护卫队花絮", "银河护卫队2", "银河系漫游指南"]),
    ("一代宗师", "宗师", "yidai", ["一代宗师纪录片", "一代宗师加长版"]),
    ("疯狂动物城", "动物", "fengkuang", ["疯狂的石头", "疯狂动物城外传", "动物世界"]),
    ("红海行动", "红海", "honghai", ["红海行动特别篇", "红海潜水俱乐部"]),
    ("长安三万里", "三万", "changan", ["长安十二时辰", "长安三万里预告"]),
    ("海底总动员", "海底", "haidi", ["海底两万里", "海底总动员续集"]),
    ("霸王别姬", "别姬", "bawang", ["霸王别姬修复版", "霸王别姬访谈"]),
    ("明日边缘", "边缘", "mingri", ["明日世界", "边缘行者"]),
    ("黑客帝国", "黑客", "heike", ["黑客帝国动画版", "黑客军团"]),
    ("飞驰人生", "飞驰", "feichi", ["飞驰人生2", "飞驰人生热爱篇"]),
    ("少年派的奇幻漂流", "漂流", "shaonian", ["少年时代", "漂流少年", "少年派"]),
]


# Separate synthetic library, fixed before measuring alternate pronunciations.
# Include lookalikes whose indexed reading starts with the same letters, and
# two controls with the ambiguous syllable inside the title.
READINGS = [
    ("长城往事", "changcheng", "张成往事"),
    ("长夜难明", "changye", "张野难明"),
    ("重返花园", "chongfan", "中饭时间"),
    ("重生之门", "chongsheng", "钟声响起"),
    ("乐器之王", "yueqi", "乐趣之源"),
    ("乐队夏天", "yuedui", "乐园夏天"),
    ("行业风云", "hangye", "星夜风云"),
    ("行家本色", "hangjia", "星甲战士"),
    ("曾国藩传", "zengguo", "层国旧梦"),
    ("单雄信", "shanxiong", "丹熊出没"),
    ("朝阳初升", "zhaoyang", "超洋之旅"),
    ("藏族歌谣", "zangzu", "仓卒之间"),
    ("银行风暴", "yinhang", "银杏风暴"),
    ("音乐之声", "yinyue", "音浪之声"),
]


# Held out from ranking changes. Preserve the original IDs because ties use ID order.
HOLDOUT = [
    ("长津湖", "津湖", "changjin", "长津湖之水门桥"),
    ("重庆谈判", "谈判", "chongqingta", "谈判专家"),
    ("音乐人生", "音乐", "yinyuer", "音乐之声"),
    ("小小银行家", "银行", "xiaoxiaoyinhang", "银行大劫案"),
    ("白蛇缘起", "白蛇", "baishe", "白蛇传说"),
    ("红海行动", "红海", "honghai", "红海潜水俱乐部"),
    ("宇宙探索编辑部", "宇宙", "yuzhoutan", "宇宙追缉令"),
    ("大鱼海棠", "海棠", "dayuh", "鬓边不是海棠红"),
    ("无名之辈", "无名", "wumingz", "无名之火"),
    ("一直游到海水变蓝", "海水", "yizhiyou", "一半海水一半火焰"),
    ("罗小黑战记", "小黑", "luoxiao", "小黑猫"),
    ("你的名字", "名字", "nidem", "名字之歌"),
    ("流浪地球", "流浪", "liulangd", "流浪地球幕后花絮"),
    ("平原上的夏洛克", "平原", "pingyuans", "平原上的摩西"),
    ("深海异兽", "深海", "shenhaiy", "深海浩劫"),
    ("疯狂动物城", "动物", "fengkuangd", "动物世界"),
]


# Frozen after the title-ending and subtitle rules. No titles from the
# previous four datasets are reused as targets or distractors.
UNSEEN = [
    ("八角笼中", "笼中", "bajiaol", "困在笼中的鸟"),
    ("唐人街探案", "探案", "tangren", "唐人街探案之谜"),
    ("我不是药神", "药神", "wobushiy", "药神归来"),
    ("消失的她", "消失", "xiaoshi", "消失的爱人"),
    ("花样年华", "年华", "huayangn", "似水年华"),
    ("让子弹飞", "子弹", "rangzid", "子弹列车"),
    ("飞屋环游记", "飞屋", "feiwu", "飞屋历险记"),
    ("功夫熊猫", "熊猫", "gongfu", "功夫足球"),
    ("横空出世", "横空", "hengkong", "横空出世之谜"),
    ("白昼焰火", "焰火", "baizhouy", "人间焰火晚会"),
    ("天若有情", "有情", "tianruo", "天若有情之天长地久"),
    ("阳光灿烂的日子", "日子", "yangguangc", "那些日子里"),
]


def holdout_samples(dataset=HOLDOUT, label="独立"):

    records, judgments = [], []
    for title, term, pinyin, other in dataset:
        for name in (title, other):
            uid = str(uuid5(NAMESPACE_DNS, name))
            records.append((uid, name, f"tt{9100000 + len(records)}"))
            if name == title:
                judgments.extend([(label+"双字", term, uid), (label+"拼音", pinyin, uid)])
    assert len({record[0] for record in records}) == len(records)
    return records, judgments


def samples(short=False, readings=False):
    records = []
    judgments = []

    def add(title):
        number = len(records) + (201 if readings else 101 if short else 1)
        uid = str(uuid5(NAMESPACE_URL, title))
        external = f"tt{8200000 + number}"
        records.append((uid, title, external))
        return uid, external

    if readings:
        for title, query, other in READINGS:
            uid, _ = add(title)
            judgments.append(("多音字", query, uid))
            add(other)
        return records, judgments

    if short:
        for title, fragment, prefix, others in SHORT_QUERIES:
            uid, _ = add(title)
            judgments.extend([("新双字", fragment, uid), ("新拼音前缀", prefix, uid)])
            for other in others:
                add(other)
        return records, judgments

    for title in DISTRACTORS:
        add(title)
    for rows, groups in [
        (CHINESE, ["双字", "繁体", "拼音前缀", "首字母", "中文错字", "拼音错拼"]),
        (JAPANESE, ["假名", "罗马音", "罗马音错拼"]),
    ]:
        for title, *terms in rows:
            uid, external = add(title)
            judgments.append(("外部 ID", external.upper(), uid))
            for group, term in zip(groups, terms, strict=True):
                judgments.append((group, term, uid))
    return records, judgments


def evaluate(api, library, judgments):
    pages = []
    scores = {}
    for group, term, target in judgments:
        result = api("Catalog", {"libraryId": library, "skipStats": True, "query": term})
        assert not result.get("literalSearch"), term
        ids = [item["id"] for item in result.get("items", [])]
        pages.append(ids)
        assert len(ids) == len(set(ids)), term
        rank = ids.index(target) + 1 if target in ids else 0
        if rank != 1:
            print(group, term, "rank", rank or "miss", [r.get("title") for r in result.get("items", [])[:5]])
        scores.setdefault(group, []).append(rank)
    scores["合计"] = [rank for ranks in scores.values() for rank in ranks]
    for group, ranks in scores.items():
        first = ranks.count(1)
        five = sum(0 < rank <= 5 for rank in ranks)
        print(
            f"{group}: n={len(ranks)} Top1={first} ({first / len(ranks):.1%}) Top5={five} ({five / len(ranks):.1%})"
        )
    if not os.getenv("MYMEDIA_REPORT_ONLY"):
        # Catch regressions within each group even if the overall score improves.
        floors = {
            "独立双字": (5, 16),
            "独立拼音": (13, 16),
            "盲测双字": (8, 12),
            "盲测拼音": (10, 12),
            "多音字": (14, 14),
            "双字": (9, 12),
            "拼音前缀": (9, 12),
            "新双字": (12, 16),
            "新拼音前缀": (13, 16),
            "拼音错拼": (9, 9),
            "罗马音错拼": (9, 9),
        }
        for group, ranks in scores.items():
            if group == "合计":
                continue
            first, five = floors.get(group, (len(ranks), len(ranks)))
            assert ranks.count(1) >= first, (group, ranks)
            assert sum(0 < rank <= 5 for rank in ranks) >= five, (group, ranks)

    return pages


def compare_index(root, library, judgments, pages):
    terms = [term for _, term, _ in judgments]
    (root / "queries.json").write_text(json.dumps([library, terms]))
    subprocess.run(
        ["cargo", "test", "--locked", "-p", "mymedia", "compare_catalog_ranking", "--", "--ignored"],
        cwd=repo / "server",
        env=dict(os.environ, MYMEDIA_QUALITY_FIXTURE=str(root)),
        check=True,
    )
    hits = json.loads((root / "hits.json").read_text())
    for (_, term, _), before, after in zip(judgments, hits, pages, strict=True):
        assert before[:5] == after[:5], (term, before[:5], after[:5])
    print(f"Index vs Catalog: identical first five IDs on {len(pages)} queries")


def run(db, root, name, dataset):
    media = root / "media/shows"
    media.mkdir(parents=True)
    records, judgments = dataset
    with server(root, 1) as api:
        api("Configure", {"serverName": "Quality", "cacheGib": 1, "apply": True})
        library = api(
            "CreateLibrary",
            {
                "name": name,
                "kind": "series",
                "roots": [str(media)],
                "language": "zh-CN",
                "provider": "local",
            },
        )["id"]
        wait_for(api, "completed")
        with db.cursor() as cur:
            cur.executemany(
                """INSERT INTO mymedia.catalog
                (id,library_id,root,path,fingerprint,series,season,episode,year,
                technical,problem,provider,external_id,fields)
                VALUES (%s,%s,%s,%s,'fixture','','1','1','2026','','','local',%s,
                        jsonb_build_object('title',%s::text))""",
                [(uid, library, str(media), uid, external, title) for uid, title, external in records],
            )
        for _ in range(150):
            mark = db.execute(
                "SELECT watermark FROM mymedia.publish_state WHERE NOT EXISTS "
                "(SELECT FROM mymedia.outbox WHERE published IS NULL)"
            ).fetchone()
            with urlopen(api.base + "/metrics", timeout=3) as response:
                lines = response.read().decode().splitlines()
            if mark and mark[0] and f"mymedia_search_position {mark[0]}" in lines:
                break
            time.sleep(0.1)
        else:
            raise AssertionError("search index not current")
        pages = evaluate(api, library, judgments)
    compare_index(root, library, judgments, pages)


if __name__ == "__main__":
    with psycopg.connect(url, autocommit=True) as db, tempfile.TemporaryDirectory() as tmp:
        if (
            not __debug__
            or not db.info.dbname.startswith("mymedia_test")
            or db.execute("SELECT to_regclass('mymedia.library')").fetchone()[0]
        ):
            raise RuntimeError("Requires a new mymedia_test database")
        root = Path(tmp).resolve()
        run(db, root, "样本", samples())
        run(db, root / "short", "短词样本", samples(short=True))
        run(db, root / "readings", "多音字样本", samples(readings=True))
        run(db, root / "holdout", "独立样本", holdout_samples())
        run(db, root / "unseen", "盲测样本", holdout_samples(UNSEEN, "盲测"))
