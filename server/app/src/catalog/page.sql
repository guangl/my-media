WITH items AS (
        SELECT c.*,l.kind,CASE WHEN c.root=ANY(l.unavailable) THEN 'offline'
          WHEN c.held THEN 'held' WHEN c.missing_since IS NOT NULL THEN 'missing'
          WHEN c.problem<>'' THEN 'error' WHEN c.claim IS NOT NULL THEN 'running'
          WHEN c.refresh_at<=now() THEN 'queued'
          WHEN l.kind IN ('music','novel','comic') THEN 'indexed'
          WHEN c.external_id='' THEN 'review' ELSE 'ready' END AS state
        FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id WHERE NOT removed AND library_id=$1::uuid
        AND ($2='' OR CASE $6
          WHEN 'path_asc' THEN c.path > $2
          WHEN 'path_desc' THEN c.path < $2
          ELSE c.id > NULLIF($2,'')::uuid END)
        AND ($5='' OR c.series=$5)
        AND ($7::text[] IS NULL OR c.id=ANY($7::text[]::uuid[]))
        AND ($7::text[] IS NOT NULL OR $3='' OR $3=$5 OR strpos(lower(c.path||' '||c.series||' '||c.fields::text||' '||c.external_id),lower($3))>0)
    ) SELECT jsonb_build_object('id',id,'path',path,'title',COALESCE(NULLIF(fields->>'title',''),series),
        'state',state,'reason',CASE WHEN state='offline' THEN '文件暂不可用' WHEN held THEN '批量缺失或已被排除，请核对' WHEN problem<>'' THEN problem ELSE note END,
        'provider',provider,'externalId',external_id,'fields',COALESCE((SELECT jsonb_agg(jsonb_build_object('key',key,'value',value)) FROM jsonb_each_text(fields)),'[]'),
        'locked',locked,'nextRefresh',COALESCE(refresh_at::text,''),'revision',revision::text,
        'playable',kind NOT IN ('music','novel','comic') AND problem='' AND missing_since IS NULL AND state<>'offline','technical',technical,
        'series',series,'season',season,'episode',episode,'thumbnail',thumbnail)::text AS data FROM items
        WHERE $4='' OR $4=state ORDER BY
          CASE WHEN $6='path_asc' THEN path END ASC,
          CASE WHEN $6='path_desc' THEN path END DESC,
          CASE WHEN $6='' AND $7::text[] IS NOT NULL THEN array_position($7,id::text) END,
          CASE WHEN $6='' AND $7::text[] IS NULL THEN id END ASC
        LIMIT 51
