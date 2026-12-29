WITH criteria(key,value) AS (VALUES ($11::text, $12::text)), actress_hits AS (
        SELECT i.item_id FROM mymedia.av_actress_item i
        JOIN mymedia.av_actress_alias a ON a.actress_id=i.actress_id
        WHERE $3<>'' AND lower(a.name)=lower($3)
    ), items AS NOT MATERIALIZED (
        SELECT c.*,sub.caption_state,ratings.selected_score,ratings.selected_votes,l.kind,l.name AS library_name,CASE WHEN c.root=ANY(l.unavailable) THEN 'offline'
          WHEN c.held THEN 'held' WHEN c.missing_since IS NOT NULL THEN 'missing'
          WHEN c.problem<>'' THEN 'error' WHEN c.claim IS NOT NULL THEN 'running'
          WHEN c.refresh_at<=now() THEN 'queued'
          WHEN l.kind IN ('music','novel','comic') THEN 'indexed'
          WHEN c.external_id='' THEN 'review' ELSE 'ready' END AS state
        FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
        CROSS JOIN LATERAL (SELECT @{caption} AS caption_state) sub
        -- The primary metadata provider and the rating source are independent.
        -- Older primary records may only have the generic score/vote pair.
        CROSS JOIN LATERAL (SELECT (SELECT value FROM criteria WHERE key='ratingSource') AS source) requested
        -- Keep the primary-key lookup conditional. A plain join can scan all
        -- ratings once per episode even when the requested source is NULL.
        LEFT JOIN LATERAL (
          SELECT score,votes FROM mymedia.catalog_rating
          WHERE requested.source IS NOT NULL AND item_id=c.id AND provider=requested.source
          LIMIT 1
        ) rating ON true
        CROSS JOIN LATERAL (SELECT
          @{rating_score} AS selected_score,@{rating_votes} AS selected_votes
        ) ratings
        WHERE NOT removed AND ($1='' OR library_id=NULLIF($1,'')::uuid)
        AND ((SELECT value FROM criteria WHERE key='watch') IS NULL OR COALESCE(
          (SELECT CASE WHEN r.watched THEN 'watched' WHEN r.position>0 THEN 'progress' ELSE 'new' END
            FROM mymedia.resume r WHERE r.watch_key=mymedia.cut_key(c.library_id,c.path,c.manual_cut)), 'new')=(SELECT value FROM criteria WHERE key='watch'))
        AND ((SELECT value FROM criteria WHERE key='workKey') IS NULL OR
          @{id:c}=(SELECT value FROM criteria WHERE key='workKey'))
        AND ((SELECT value FROM criteria WHERE key='season') IS NULL OR c.season=(SELECT value FROM criteria WHERE key='season'))
        AND (NOT EXISTS (SELECT FROM criteria) OR NOT EXISTS (
          SELECT 1 FROM criteria f WHERE key NOT IN ('workKey','season') AND (CASE f.key
            WHEN 'actressId' THEN EXISTS (SELECT FROM mymedia.av_actress_item ai
                WHERE ai.item_id=c.id AND ai.actress_id=CASE WHEN f.key='actressId' THEN f.value::uuid END)
            WHEN 'watch' THEN true
            WHEN 'gaps' THEN (f.value='yes')=((c.library_id::text||'/'||length(c.series)::text||'/'||c.series||c.year)
                =ANY(/* gap keys */ARRAY[]::text[]))
            WHEN 'sidecar' THEN (f.value='yes')=(c.probe_sidecar IS NOT NULL)
            WHEN 'versions' THEN (f.value='yes')=EXISTS (
              SELECT 1 FROM mymedia.catalog_item other WHERE NOT other.removed
              AND other.library_id=c.library_id AND other.id<>c.id
              AND mymedia.cut_key(other.library_id,other.path,other.manual_cut)=mymedia.cut_key(c.library_id,c.path,c.manual_cut))
            WHEN 'range' THEN CASE f.value
              WHEN 'dolbyVision' THEN c.probe_range='Dolby Vision'
              WHEN 'hdr10plus' THEN c.probe_range='HDR10+'
              WHEN 'hlg' THEN c.probe_range='HLG'
              WHEN 'pq' THEN c.probe_range='PQ' END
            WHEN 'audio' THEN CASE WHEN lower(f.value)='atmos' THEN c.probe_atmos='yes'
              ELSE lower(f.value)=ANY(c.probe_audio) END
            WHEN 'video' THEN c.probe_video=lower(f.value)
            WHEN 'resolution' THEN c.probe_resolution=f.value
            WHEN 'hdr' THEN c.probe_hdr=f.value
            WHEN 'chinese' THEN CASE f.value
                WHEN 'yes' THEN sub.caption_state IN (@{available})
                WHEN 'no' THEN sub.caption_state=@{missing}
                ELSE sub.caption_state=f.value END
            WHEN 'mandarin' THEN c.probe_mandarin=f.value
            WHEN 'favorite' THEN (f.value='yes')=EXISTS (SELECT 1 FROM mymedia.favorite fav
              WHERE fav.kind='work' AND fav.identity=mymedia.work_key(c.library_id,c.series,c.year,c.id))
            WHEN 'year' THEN coalesce(nullif(c.year,''),left(c.meta_date,4))=f.value
            WHEN 'decade' THEN left(coalesce(nullif(c.year,''),c.meta_date),3)=left(f.value,3)
            WHEN 'provider' THEN c.provider=f.value
            WHEN 'technical' THEN strpos(lower(c.technical),lower(f.value))>0
            WHEN 'status' THEN CASE f.value
              WHEN 'ended' THEN lower(coalesce((SELECT source_text FROM mymedia.catalog_translation WHERE item_id=c.id AND field='status'),c.meta_status)) IN (@{ended})
              ELSE lower(coalesce((SELECT source_text FROM mymedia.catalog_translation WHERE item_id=c.id AND field='status'),c.meta_status)) IN (@{ongoing}) END
            WHEN 'ratingSource' THEN CASE WHEN ratings.selected_score ~ '^[0-9]{1,2}([.][0-9]{1,16})?$'
              THEN ratings.selected_score::float8 BETWEEN 0 AND 10 END
            WHEN 'minRating' THEN CASE WHEN ratings.selected_score ~ '^[0-9]{1,2}([.][0-9]{1,16})?$'
              THEN ratings.selected_score::float8 BETWEEN f.value::float8 AND 10 END
            WHEN 'maxRating' THEN CASE WHEN ratings.selected_score ~ '^[0-9]{1,2}([.][0-9]{1,16})?$'
              THEN ratings.selected_score::float8<=f.value::float8 END
            ELSE strpos(lower(CASE f.key
                WHEN 'genres' THEN c.meta_genres WHEN 'tags' THEN c.meta_tags
                WHEN 'companies' THEN c.meta_companies WHEN 'distributors' THEN c.meta_distributors
                WHEN 'actors' THEN c.meta_actors WHEN 'directors' THEN c.meta_directors
                WHEN 'voices' THEN c.meta_voices WHEN 'country' THEN c.meta_country
                WHEN 'language' THEN c.meta_language END),lower(f.value))>0 END) IS NOT TRUE))
        AND ($5='' OR c.series=$5)
        AND ($7::text[] IS NULL OR c.id=ANY($7::text[]::uuid[]))
        -- A Han/kana/digit literal cannot cross a space between columns.
        -- Avoid lowercasing and joining every row while the index catches up.
        AND ($7::text[] IS NOT NULL OR c.id IN (SELECT item_id FROM actress_hits) OR $3='' OR $3=$5 OR
          CASE WHEN $3 COLLATE "C" ~ '^[0-9ぁ-ヿ㐀-䶿一-鿿]+$' THEN
            strpos(c.path,$3)>0 OR strpos(c.series,$3)>0
            OR strpos(c.external_id,$3)>0
            -- Search only public metadata and related records.
            -- A literal containing Han or kana must occur in a stored value.
            -- Check the attribute values only for possible matches, so
            -- unrelated columns (e.g. a private note) cannot produce a hit.
            OR CASE WHEN $3 COLLATE "C" ~ '^[0-9]+$' OR strpos(c::text,$3)>0
                 OR c.id IN (
                   SELECT item_id FROM mymedia.catalog_credit v WHERE strpos(v::text,$3)>0
                   UNION ALL SELECT item_id FROM mymedia.catalog_property WHERE strpos(string_value,$3)>0
                   UNION ALL SELECT item_id FROM mymedia.credit_property WHERE strpos(string_value,$3)>0
                   UNION ALL SELECT item_id FROM mymedia.catalog_identifier v WHERE strpos(v::text,$3)>0
                   UNION ALL SELECT item_id FROM mymedia.catalog_rating v WHERE strpos(v::text,$3)>0
                   UNION ALL SELECT item_id FROM mymedia.catalog_translation v WHERE strpos(v::text,$3)>0
                 ) THEN strpos(mymedia.search_terms(c.id),$3)>0 ELSE false END
          ELSE strpos(lower(c.path||' '||c.series||' '||mymedia.search_terms(c.id)||' '||c.external_id),lower($3))>0 END)
    ), filtered AS NOT MATERIALIZED (
        SELECT *, array_position($7,id::text) AS relevance FROM items
        WHERE ($4='' OR $4=state)
          AND CASE $8
            WHEN 'episode' THEN episode<>''
            WHEN 'person' THEN id IN (SELECT item_id FROM actress_hits) OR EXISTS (SELECT 1 FROM (VALUES (meta_actors),(meta_directors),(meta_voices)) people(k)
              WHERE strpos(lower(k),lower($3))>0 OR strpos(lower(k),$9)>0)
            WHEN 'character' THEN strpos(lower(meta_characters),lower($3))>0
              OR strpos(lower(meta_characters),$9)>0
            ELSE true END
    ) /* filtered end */, results AS NOT MATERIALIZED (
        SELECT * FROM filtered WHERE $8<>'work' OR id IN
        (SELECT DISTINCT ON (library_id,coalesce(nullif(series,''),id::text),year) id
         FROM filtered
         ORDER BY library_id,coalesce(nullif(series,''),id::text),year,relevance,
           CASE WHEN $6='added_desc' THEN added_at END DESC,id)
    ) /* custom order */ SELECT library_id AS "libraryId", library_name AS "libraryName", kind AS "libraryKind", id, path,
        COALESCE(NULLIF(meta_title,''),series) AS title, state,
        CASE WHEN state='offline' THEN '文件暂不可用' WHEN held THEN '路径不可用或已被扫描规则排除' WHEN problem<>'' THEN problem ELSE note END AS reason,
        provider, external_id AS "externalId",
        refresh_failures>0 AND NOT held AND problem='' AND state NOT IN ('offline','missing') AS "refreshFailed",
        probe_container AS container, probe_video AS "videoCodec", probe_audio AS "audioCodecs",
        probe_range AS "dynamicRange", probe_duration AS "measuredSeconds",
        probe_width AS "videoWidth", probe_height AS "videoHeight",
        probe_resolution AS "videoResolution", locked, COALESCE(refresh_at::text,'') AS "nextRefresh",
        revision::text AS revision, caption_state AS "chineseSubtitles",
        kind NOT IN ('music','novel','comic') AND problem='' AND missing_since IS NULL AND state<>'offline' AS playable,
        CASE WHEN probe_resolution IN ('4k','1080p','720p','sd')
            THEN concat_ws(' · ',nullif(technical,''),probe_resolution)
            ELSE technical END AS technical,
        mymedia.work_key(results.library_id,results.series,results.year,results.id) AS "workKey",
        EXISTS(SELECT 1 FROM mymedia.favorite fav WHERE fav.kind='work'
          AND fav.identity=mymedia.work_key(results.library_id,results.series,results.year,results.id)) AS favorite,
        progress.resume_id,progress.resume_position,progress.resume_watched,progress.resume_duration,
        series, season, episode, thumbnail FROM results
        LEFT JOIN LATERAL (
           SELECT r.item_id AS resume_id,r.position AS resume_position,r.watched AS resume_watched,
                  coalesce(s.duration,0) AS resume_duration
           FROM mymedia.resume r LEFT JOIN mymedia.play_session s ON s.id=r.session
           WHERE $10 AND r.watch_key=mymedia.cut_key(results.library_id,results.path,results.manual_cut)
        ) progress ON true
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
