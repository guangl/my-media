WITH merged AS (SELECT id, (
 SELECT coalesce(jsonb_object_agg(key,value),'{}') FROM jsonb_each(fields)
 WHERE NOT $5 OR key=ANY(locked)
) || (
 SELECT coalesce(jsonb_object_agg(key,value),'{}') FROM jsonb_each($2::jsonb)
 WHERE key<>ALL(locked) AND ($6 OR $5 OR coalesce(fields->>key,'')='')
) AS result FROM mymedia.catalog WHERE id=$1::uuid)
UPDATE mymedia.catalog c SET fields=merged.result,
provider=$3,external_id=$4,revision=revision+1,claim=NULL,claimed_until=NULL,
force_refresh=false,refresh_failures=0,refreshed_at=now(),
refresh_at=CASE WHEN $3='local' THEN NULL
 WHEN c.episode<>'' AND mymedia.complete_episode(merged.result)
 AND (merged.result->>'_episodeFallback' IS DISTINCT FROM 'ja'
      OR coalesce((l.rules->>'refreshDays')::int,0)>0)
 THEN now()+make_interval(days=>coalesce(nullif((l.rules->>'refreshDays')::int,0),365))
 ELSE now()+interval '1 day' END,
note='已应用采集结果'
FROM merged,mymedia.library l WHERE c.id=merged.id AND l.id=c.library_id
