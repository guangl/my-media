WITH items AS NOT MATERIALIZED (
        SELECT c.*,sub.caption_state,ratings.selected_score,ratings.selected_votes,l.kind,l.name AS library_name,CASE WHEN c.root=ANY(l.unavailable) THEN 'offline'
          WHEN c.held THEN 'held' WHEN c.missing_since IS NOT NULL THEN 'missing'
          WHEN c.problem<>'' THEN 'error' WHEN c.claim IS NOT NULL THEN 'running'
          WHEN c.refresh_at<=now() THEN 'queued'
          WHEN l.kind IN ('music','novel','comic') THEN 'indexed'
          WHEN c.external_id='' THEN 'review' ELSE 'ready' END AS state
        FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
        CROSS JOIN LATERAL (SELECT CASE
            WHEN l.kind IN ('music','novel','comic') THEN ''
            WHEN c.media_info->>'sidecar'='yes' OR c.media_info->>'chinese'='yes' THEN 'track'
            WHEN c.media_info->>'captionReview' IN ('hard','autoHard') THEN 'hard'
            WHEN c.media_info->>'captionReview'='missing' AND coalesce(c.media_info->>'sidecar','no')='no' THEN 'missing'
            ELSE 'unknown' END AS caption_state) sub
        -- The primary metadata provider and the rating source are independent.
        -- Older primary records may only have the generic score/vote pair.
        CROSS JOIN LATERAL (SELECT $10::jsonb->>'ratingSource' AS source) requested
        CROSS JOIN LATERAL (SELECT
          coalesce(nullif(c.fields->>(requested.source||'Score'),''),
            CASE WHEN requested.source IS NULL OR requested.source=c.provider THEN c.fields->>'rating' END) AS selected_score,
          coalesce(nullif(c.fields->>(requested.source||'Votes'),''),
            CASE WHEN requested.source IS NULL OR requested.source=c.provider THEN c.fields->>'votes' END) AS selected_votes
        ) ratings
        WHERE NOT removed AND ($1='' OR library_id=NULLIF($1,'')::uuid)
        AND (NOT ($10::jsonb ? 'watch') OR COALESCE(
          (SELECT CASE WHEN r.watched THEN 'watched' WHEN r.position>0 THEN 'progress' ELSE 'new' END
            FROM mymedia.resume r WHERE r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)), 'new')=$10::jsonb->>'watch')
        AND (NOT ($10::jsonb ? 'workKey') OR
          coalesce(c.library_id::text||'/tmdb-'||substring(c.path from '(?i)\[tmdbid=([0-9]+)\]'),
                   mymedia.work_key(c.library_id,c.series,c.year,c.id))=$10::jsonb->>'workKey')
        AND (NOT ($10::jsonb ? 'season') OR c.season=$10::jsonb->>'season')
        AND (($10::jsonb-'workKey'-'season')='{}' OR NOT EXISTS (
          SELECT 1 FROM jsonb_each_text($10::jsonb-'workKey'-'season') f WHERE (CASE f.key
            WHEN 'watch' THEN true
            WHEN 'gaps' THEN (f.value='yes')=((c.library_id,c.series,c.year) IN (
                SELECT g.library_id,g.series,g.year FROM mymedia.episode_inventory g
                WHERE ($1='' OR g.library_id=nullif($1,'')::uuid) AND g.season > 0 AND g.state='missing'))
            WHEN 'sidecar' THEN (f.value='yes')=coalesce(c.media_info ? 'sidecar',false)
            WHEN 'versions' THEN (f.value='yes')=EXISTS (
              SELECT 1 FROM mymedia.catalog other WHERE NOT other.removed
              AND other.library_id=c.library_id AND other.id<>c.id
              AND mymedia.cut_key(other.library_id,other.path,other.manual_cut)=mymedia.cut_key(c.library_id,c.path,c.manual_cut))
            WHEN 'range' THEN CASE f.value
              WHEN 'dolbyVision' THEN c.media_info->>'range'='Dolby Vision'
              WHEN 'hdr10plus' THEN c.media_info->>'range'='HDR10+'
              WHEN 'hlg' THEN c.media_info->>'range'='HLG'
              WHEN 'pq' THEN c.media_info->>'range'='PQ' END
            WHEN 'audio' THEN CASE WHEN lower(f.value)='atmos' THEN c.media_info->>'atmos'='yes'
              ELSE (c.media_info->'audio') ? lower(f.value) END
            WHEN 'video' THEN c.media_info->>'video'=lower(f.value)
            WHEN 'resolution' THEN c.media_info->>'resolution'=f.value
            WHEN 'hdr' THEN c.media_info->>'hdr'=f.value
            WHEN 'chinese' THEN CASE f.value
                WHEN 'yes' THEN sub.caption_state IN ('hard','track')
                WHEN 'no' THEN sub.caption_state='missing'
                ELSE sub.caption_state=f.value END
            WHEN 'mandarin' THEN c.media_info->>'mandarin'=f.value
            WHEN 'favorite' THEN (f.value='yes')=EXISTS (SELECT 1 FROM mymedia.favorite fav
              WHERE fav.kind='work' AND fav.identity=mymedia.work_key(c.library_id,c.series,c.year,c.id))
            WHEN 'year' THEN coalesce(nullif(c.year,''),left(c.fields->>'date',4))=f.value
            WHEN 'decade' THEN left(coalesce(nullif(c.year,''),c.fields->>'date'),3)=left(f.value,3)
            WHEN 'provider' THEN c.provider=f.value
            WHEN 'technical' THEN strpos(lower(c.technical),lower(f.value))>0
            WHEN 'status' THEN CASE f.value
              WHEN 'ended' THEN lower(coalesce(c.fields->'_machineSource'->>'status',c.fields->>'status')) IN ('ended','已完结','完结','finished')
              ELSE lower(coalesce(c.fields->'_machineSource'->>'status',c.fields->>'status')) IN ('returning series','running','in production','连载中','播出中') END
            WHEN 'ratingSource' THEN CASE WHEN ratings.selected_score ~ '^[0-9]{1,2}([.][0-9]{1,16})?$'
              THEN ratings.selected_score::float8 BETWEEN 0 AND 10 END
            WHEN 'minRating' THEN CASE WHEN ratings.selected_score ~ '^[0-9]{1,2}([.][0-9]{1,16})?$'
              THEN ratings.selected_score::float8 BETWEEN f.value::float8 AND 10 END
            WHEN 'maxRating' THEN CASE WHEN ratings.selected_score ~ '^[0-9]{1,2}([.][0-9]{1,16})?$'
              THEN ratings.selected_score::float8<=f.value::float8 END
            ELSE strpos(lower(c.fields->>f.key),lower(f.value))>0 END) IS NOT TRUE))
        AND ($5='' OR c.series=$5)
        AND ($7::text[] IS NULL OR c.id=ANY($7::text[]::uuid[]))
        -- A Han/kana/digit literal cannot cross a space between columns.
        -- Avoid lowercasing and joining every row while the index catches up.
        AND ($7::text[] IS NOT NULL OR $3='' OR $3=$5 OR
          CASE WHEN $3 COLLATE "C" ~ '^[0-9ぁ-ヿ㐀-䶿一-鿿]+$' THEN
            strpos(c.path,$3)>0 OR strpos(c.series,$3)>0
            OR strpos(c.fields::text,$3)>0 OR strpos(c.external_id,$3)>0
          ELSE strpos(lower(c.path||' '||c.series||' '||c.fields::text||' '||c.external_id),lower($3))>0 END)
    ), filtered AS NOT MATERIALIZED (
        SELECT *, array_position($7,id::text) AS relevance FROM items
        WHERE ($4='' OR $4=state)
          AND CASE $8
            WHEN 'episode' THEN episode<>''
            WHEN 'person' THEN EXISTS (SELECT 1 FROM unnest(ARRAY['actors','directors','voices']) k
              WHERE strpos(lower(fields->>k),lower($3))>0 OR strpos(lower(fields->>k),$9)>0)
            WHEN 'character' THEN strpos(lower(fields->>'characters'),lower($3))>0
              OR strpos(lower(fields->>'characters'),$9)>0
            ELSE true END
    ) /* filtered end */, results AS NOT MATERIALIZED (
        SELECT * FROM filtered WHERE $8<>'work' OR id IN
        (SELECT DISTINCT ON (library_id,coalesce(nullif(series,''),id::text),year) id
         FROM filtered
         ORDER BY library_id,coalesce(nullif(series,''),id::text),year,relevance,
           CASE WHEN $6='added_desc' THEN added_at END DESC,id)
    ) /* custom order */ SELECT json_build_object('libraryId',library_id,'libraryName',library_name,'libraryKind',kind,'id',id,'path',path,'title',COALESCE(NULLIF(fields->>'title',''),series),
        'state',state,'reason',CASE WHEN state='offline' THEN '文件暂不可用' WHEN held THEN '路径不可用或已被扫描规则排除' WHEN problem<>'' THEN problem ELSE replace(replace(note,'无唯一匹配，请确认','未找到唯一匹配'),'，请手动重试','') END,
        'provider',provider,'externalId',external_id,'fields',COALESCE((SELECT json_agg(json_build_object('key',key,'value',value)) FROM jsonb_each_text(fields)
          WHERE CASE
            WHEN $12 AND $13 THEN key IN ('episodeTitle','episodeAirDate','still','duration','runtime','year','resolution')
            WHEN $12 THEN key IN ('episodeTitle','episodeAirDate','episodeSummary','_episodeSummarySource','still','duration','runtime','year','resolution')
            WHEN $13 THEN key IN ('title','original','date','country','genres','rating','status','poster','year','resolution',
                'episodeTitle','episodeAirDate','still','duration','runtime','backdrop','logo','episodeCount','seasonCount')
            -- Translation and verification state is internal. Attribution stays visible.
            ELSE key NOT IN ('_machine','_machineSource','_machineTarget','_verifiedTitle','_verifiedOriginal') END),'[]'),
        'refreshFailed',refresh_failures>0 AND NOT held AND problem='' AND state NOT IN ('offline','missing'),
        'container',media_info->>'container','videoCodec',media_info->>'video',
        'audioCodecs',media_info->'audio','dynamicRange',media_info->>'range',
        'measuredSeconds',media_info->'duration','videoWidth',media_info->'width',
        'videoHeight',media_info->'height','videoResolution',media_info->>'resolution',
        'locked',locked,'nextRefresh',COALESCE(refresh_at::text,''),'revision',revision::text,
        'chineseSubtitles',caption_state,'playable',kind NOT IN ('music','novel','comic') AND problem='' AND missing_since IS NULL AND state<>'offline','technical',
          CASE WHEN media_info->>'resolution' IN ('4k','1080p','720p','sd')
            THEN concat_ws(' · ',nullif(technical,''),media_info->>'resolution')
            ELSE technical END,
        'workKey',mymedia.work_key(results.library_id,results.series,results.year,results.id),
        'favorite',EXISTS(SELECT 1 FROM mymedia.favorite fav WHERE fav.kind='work'
          AND fav.identity=mymedia.work_key(results.library_id,results.series,results.year,results.id)),
        'progress',CASE WHEN $11 THEN (
           SELECT json_build_object('itemId',r.item_id,'position',r.position,'watched',r.watched,
                                     'duration',coalesce(s.duration,0))
           -- Evaluate path normalization once per result, even for a small resume table.
           FROM (SELECT mymedia.cut_key(results.library_id,results.path,results.manual_cut) AS key OFFSET 0) k
           JOIN mymedia.resume r ON r.watch_key=k.key
           LEFT JOIN mymedia.play_session s ON s.id=r.session) END,
        'series',series,'season',season,'episode',episode,'thumbnail',thumbnail)::text AS data FROM results
        /* default cursor */ WHERE $2='' OR CASE
          WHEN $6='path_asc' THEN path > $2
          WHEN $6='path_desc' THEN path < $2
          WHEN $7::text[] IS NOT NULL THEN relevance > array_position($7,$2)
          ELSE id > NULLIF($2,'')::uuid END
        ORDER BY
          CASE WHEN $6='path_asc' THEN path END ASC,
          CASE WHEN $6='path_desc' THEN path END DESC,
          CASE WHEN $6='' AND $7::text[] IS NOT NULL THEN relevance END,
          CASE WHEN $6='' AND $7::text[] IS NULL THEN id END ASC
        LIMIT 51
