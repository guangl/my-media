-- Retain the raw findings for the one-off upgrade pass. Japanese is a valid
-- fallback after checking Chinese sources, not a reason to reject the episode.
ALTER VIEW mymedia.metadata_quality RENAME TO metadata_checks;
CREATE VIEW mymedia.metadata_quality AS
WITH classified AS (
 SELECT q.id,q.series,q.season,q.episode,q.revision,q.bangumi_episode,q.targets,
   CASE WHEN c.fields->>'_episodeFallback' IN ('zh','ja') AND l.kind='anime' AND l.language LIKE 'zh%'
        THEN array_to_string(array_remove(string_to_array(q.issues,'、'),'非中文'),'、')
        ELSE q.issues END AS issues
 FROM mymedia.metadata_checks q JOIN mymedia.catalog c ON c.id=q.id
 JOIN mymedia.library l ON l.id=c.library_id
)
SELECT * FROM classified WHERE issues<>'';

-- Existing eligible files enter the ordinary durable queue once. Never reset
-- an active lease, user hold, manual match, or manual field.
WITH review AS MATERIALIZED (
 SELECT id FROM mymedia.metadata_checks WHERE issues ~ '映射冲突|非中文|缺标题|缺简介|缺剧照'
)
UPDATE mymedia.catalog c SET refresh_at=now()
FROM review r,mymedia.library l
WHERE c.id=r.id AND l.id=c.library_id AND l.kind='anime' AND l.provider='auto'
 AND c.fields->>'_automatic'='true' AND coalesce(c.fields->>'groupId','')=''
 AND NOT c.removed AND NOT c.held AND c.missing_since IS NULL AND c.problem=''
 AND c.claim IS NULL AND c.refresh_hold IS NULL AND c.refresh_failures=0
 AND cardinality(c.locked)=0 AND c.root=ANY(l.roots) AND NOT c.root=ANY(l.unavailable)
 AND (c.refresh_at IS NULL OR c.refresh_at>now());
