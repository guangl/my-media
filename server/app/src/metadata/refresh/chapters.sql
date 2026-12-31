-- Return a single snapshot of the local guide, explicit assignments and
-- reachable subjects. The metadata module verifies and selects a chain.
WITH RECURSIVE anchors AS MATERIALIZED (
 SELECT DISTINCT meta_bangumi_id::int subject, season::int s, episode::int n
 FROM mymedia.catalog_item WHERE library_id=$5::uuid AND NOT removed AND NOT held AND missing_since IS NULL
 AND external_id=$1::text AND @{anchor}
), linked AS MATERIALIZED (
 SELECT a.subject,a.premiere FROM mymedia.anime_quarters a JOIN mymedia.subject_target t ON t.bangumi=a.subject AND @{target:subject}
 WHERE t.kind=@{guide_kind} AND t.tmdb_id=$1
), seeds AS (
 SELECT subject FROM anchors UNION SELECT subject FROM linked
), reachable(subject,depth) AS (
 SELECT subject,0 FROM seeds
 UNION
 SELECT sequel.subject,r.depth+1 FROM reachable r JOIN mymedia.anime_sequel a USING(subject)
 JOIN mymedia.anime_catalog sequel ON sequel.subject=a.sequel
 WHERE r.depth<$3
)
SELECT 'guide' AS fact, g.episode AS number, g.air, NULL::int AS subject, NULL::int AS season,
 NULL::int AS expected, NULL::int AS sequel, NULL::int AS position, NULL::int AS id, NULL::boolean AS mapped
 FROM mymedia.guide_episode g WHERE g.provider=@{guide} AND g.external_id=$1::text
 AND g.language=$4 AND g.mapping=@{default_mapping} AND g.season=$2 AND g.episode>0
UNION ALL
SELECT 'anchor',n,NULL,subject,s,NULL,NULL,NULL,NULL,NULL FROM anchors
UNION ALL
SELECT 'linked',NULL,premiere,subject,NULL,NULL,NULL,NULL,NULL,NULL FROM linked
UNION ALL
SELECT 'subject',NULL,NULL,a.subject,NULL,a.expected,s.sequel,s.position,NULL,NULL
 FROM mymedia.anime_catalog a LEFT JOIN mymedia.anime_sequel s USING(subject) WHERE a.subject IN (SELECT subject FROM reachable)
UNION ALL
SELECT 'broadcast',b.number,b.air,b.subject,NULL,NULL,NULL,b.position,b.id,x.bangumi_episode IS NOT NULL
 FROM mymedia.anime_broadcast b LEFT JOIN mymedia.anime_episode x ON x.bangumi_episode=b.id
 WHERE b.subject IN (SELECT subject FROM reachable)
ORDER BY fact,subject,position
