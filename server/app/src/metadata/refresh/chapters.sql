-- An official season can span several Bangumi subjects, each restarting at episode one.
-- Anchor a chain on the preceding season's last confirmed episode, or this season's first.
WITH RECURSIVE guide AS MATERIALIZED (
 SELECT (e->>'episode')::int n,(e->>'air')::date air
 FROM mymedia.guide g CROSS JOIN LATERAL jsonb_array_elements(g.entries) e
 WHERE g.provider='tmdb' AND g.external_id=$1::text AND language=$4 AND mapping=''
 AND e->>'season'=$2::text AND (e->>'episode')::int>0
), anchors AS (
 SELECT DISTINCT (fields->>'bangumiId')::int subject, season::int s, episode::int n
 FROM mymedia.catalog WHERE library_id=$5::uuid AND NOT removed AND NOT held AND missing_since IS NULL
 AND provider='tmdb' AND external_id=$1::text AND fields->>'bangumiId' ~ '^[1-9][0-9]{0,8}$'
 AND season IN (($2-1)::text,$2::text) AND episode ~ '^[1-9][0-9]{0,4}$'
 AND coalesce(fields->>'groupId','')='' AND NOT (fields ? '_inferredChapter')
), first_subject AS (
 SELECT subject FROM anchors WHERE s=$2 AND n=1
 UNION
 SELECT unnest(a.sequels) FROM anchors h JOIN mymedia.anime_catalog a USING(subject)
 WHERE s=$2-1 AND n=(SELECT max(n) FROM anchors WHERE s=$2-1)
 AND NOT EXISTS(SELECT FROM anchors WHERE s=$2 AND n=1)
 UNION
 -- A unique show link and the first broadcast are an independent anchor for an empty library.
 SELECT a.subject FROM guide g JOIN mymedia.anime_quarters a
 ON a.premiere BETWEEN g.air-1 AND g.air+1
 WHERE g.n=1 AND jsonb_array_length(a.targets)=1 AND a.targets->0->>'type'='tv'
 AND a.targets->0->>'id'=$1::text
 AND NOT EXISTS(SELECT FROM anchors WHERE s=$2 AND n=1)
), chain AS (
 SELECT a.subject,a.sequels,a.episodes,a.expected,0 base,ARRAY[a.subject] path
 FROM first_subject f JOIN mymedia.anime_catalog a USING(subject)
 UNION ALL
 SELECT a.subject,a.sequels,a.episodes,a.expected,p.base+p.expected,p.path||a.subject
 FROM chain p JOIN mymedia.anime_catalog a ON a.subject=ANY(p.sequels)
 WHERE cardinality(p.path)<6 AND NOT a.subject=ANY(p.path)
 AND p.expected=jsonb_array_length(p.episodes) AND p.base+p.expected<(SELECT max(n) FROM guide)
), verified AS (
 SELECT c.* FROM chain c WHERE c.expected=jsonb_array_length(c.episodes) AND c.expected>0
 AND NOT EXISTS(SELECT FROM jsonb_array_elements(c.episodes) WITH ORDINALITY ep(v,i)
    LEFT JOIN guide g ON g.n=c.base+i
    WHERE (v->>'number')::int<>i OR g.air IS NULL OR v->>'air' IS NULL
       OR abs(g.air-(v->>'air')::date)>1
       OR EXISTS(SELECT FROM anchors h WHERE h.s=$2 AND h.n=c.base+i AND h.subject<>c.subject))
), complete AS (
 SELECT path FROM verified v WHERE base+expected=(SELECT count(*) FROM guide)
 AND (SELECT count(DISTINCT air) FROM guide)>=3 AND (SELECT count(DISTINCT n)=count(*) FROM guide)
 AND (SELECT count(*) FROM verified p WHERE p.path=v.path[1:cardinality(p.path)])=cardinality(v.path)
)
SELECT json_build_array(subject,(episodes->($3-base-1)->>'id')::int)::text AS data
FROM verified v JOIN complete c ON v.path=c.path[1:cardinality(v.path)]
WHERE $3>base AND $3<=base+expected AND NOT EXISTS(
 SELECT FROM mymedia.anime_episode x WHERE x.bangumi_episode=(episodes->($3-base-1)->>'id')::int
) LIMIT 2
