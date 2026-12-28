"""Semantic regressions that matter both in source and in installed database objects."""

import re

# Old migrations are immutable. Check their effective definitions in PostgreSQL
# after applying *all* upgrades, as well as new SQL and Rust before deployment.
RETIRED = {
    "episode_inventory", "inventory_card", "metadata_quality", "metadata_checks",
    "subject_mapping", "episode_mapping", "anime_links", "catalog_subject",
    "subtitle_failure_notice", "queue_notice", "prior_work", "remember_work",
    "subtitle_needed", "subtitle_timing", "subtitle_chinese", "subtitle_identity",
    "catalog_bangumi", "catalog_work_identity", "episode_reverse",
}
POLICIES = {
    "provider selection": r"""\b(?:provider|request_provider)\b\s*(?:(?:==?|<>|!=)\s*|(?:not\s+)?in\s*\(\s*)['"](?:imdb|tmdb|tvdb|tvmaze|bangumi|av|wikidata)['"]""",
    "identifier extraction": r"""(?:tmdbid|bangumiid)\s*=""",
    "metadata maintenance": r"映射冲突|跨季重复|非中文|日文原文|未找到唯一匹配|缺剧照|缺标题|缺简介",
    "collection aliases": r"newfaceno\.1style|新人no\.1style|av:series:",
    "mapping targets": r"\b[nt]\.position\s*(?:=|>)\s*1\s+AND NOT EXISTS\s*\(SELECT FROM (?:mymedia\.)?(?:new_)?episode_target",
    "organizer intake": r"等待入库整理",
    "harvest outcome": r"已应用采集结果",
    "subtitle stage": r"已有目标字幕|字幕或媒体库语言已变化|翻译服务暂不可用，等待自动重试|影片、目标语言或外挂已变化|stage\s*=\s*'写入独立外挂'",
    "metadata editing": r"评分人数应为非负整数|分集组 ID 无效|Bangumi ID 应为正整数",
    "inventory": r"""\b(?:state|action)\s*(?:=|==)\s*['"](?:expected|upcoming)['"]|then\s+'upcoming'""",
    "subtitle selection": r"\bfn\s+(?:bitmap_matches|checked_subrip|import_name)\b|字幕处理失败|转写片段时间超出范围",
    "translation fallback": r"""(?:code\s*==\s*"unexpected_translation_count"|retryable\s*\|\|\s*\w+\.code\s*==\s*"connect")""",
    "subscription decisions": r"旧订阅已保留待迁移|(?:l|w)\.kind\s*!=\s*\"av\"",
    "duplicate grouping": r"GROUP\s+BY\s+series\s*,\s*year\s*,\s*season\s*,\s*episode\s*,\s*manual_cut",
    "media diagnostics": r"疑似音画不同步|不支持清单深度检查",
}
RULES = [(name, re.compile(pattern, re.I)) for name, pattern in POLICIES.items()]


def check_policy(label, source):
    for name, rule in RULES:
        match = rule.search(source)
        if match:
            line = source.count("\n", 0, match.start()) + 1
            raise AssertionError(f"{label}:{line} contains {name}: {match.group()}")


def check_schema(db):
    rows = db.execute("""
        SELECT c.relname, pg_get_viewdef(c.oid) FROM pg_class c
        WHERE c.relnamespace='mymedia'::regnamespace AND c.relkind IN ('v','m')
        UNION ALL
        SELECT indexname,indexdef FROM pg_indexes WHERE schemaname='mymedia'
        UNION ALL
        SELECT p.proname,pg_get_functiondef(p.oid) FROM pg_proc p
        WHERE p.pronamespace='mymedia'::regnamespace AND p.prokind IN ('f','p')
        UNION ALL
        SELECT t.tgname,pg_get_triggerdef(t.oid) FROM pg_trigger t
        JOIN pg_class c ON c.oid=t.tgrelid
        WHERE c.relnamespace='mymedia'::regnamespace AND NOT t.tgisinternal
    """).fetchall()
    assert rows
    for name, sql in rows:
        assert name not in RETIRED, f"Installed business policy object {name}"
        check_policy(name, sql)
