UPDATE mymedia.catalog SET fields=(
 SELECT coalesce(jsonb_object_agg(key,value),'{}') FROM jsonb_each(fields)
 WHERE NOT $5 OR key=ANY(locked)
) || (
 SELECT coalesce(jsonb_object_agg(key,value),'{}') FROM jsonb_each($2::jsonb)
 WHERE key<>ALL(locked) AND ($6 OR $5 OR coalesce(fields->>key,'')='')
),
provider=$3,external_id=$4,revision=revision+1,claim=NULL,claimed_until=NULL,
force_refresh=false,refresh_failures=0,refreshed_at=now(),
refresh_at=CASE WHEN $3='local' THEN NULL ELSE now()+interval '1 day' END,
note='已应用采集结果' WHERE id=$1::uuid
