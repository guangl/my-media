WITH anchor AS (
 SELECT c.* FROM mymedia.catalog c JOIN mymedia.library l ON c.library_id=l.id
 WHERE c.id=$1::uuid AND NOT c.removed AND NOT l.retired AND c.series<>''
 AND l.kind IN ('anime','series','documentary')
)
SELECT json_build_object('id',c.id,'version',c.fingerprint,'revision',c.revision,
 'duration',coalesce((c.media_info->>'duration')::float8,0),'episode',c.episode,
 'series',c.series,'season',c.season,
 'identity',json_build_object('path',c.path,'root',c.root,
   'imdb',coalesce(CASE WHEN c.provider='imdb' THEN c.external_id ELSE c.fields->>'imdb' END,''),
   'tmdb',coalesce(CASE WHEN c.provider='tmdb' THEN c.external_id ELSE c.fields->>'tmdb' END,''),
   'tvdb',coalesce(CASE WHEN c.provider='tvdb' THEN c.external_id ELSE c.fields->>'tvdb' END,''),
   'custom_order',coalesce(c.fields->>'groupId','')<>''),
 'analysis',(SELECT json_build_object('status',s.status,'peer',p.episode,'candidates',(
     SELECT coalesce(jsonb_agg(v ORDER BY ord),'[]') FROM jsonb_array_elements(s.candidates) WITH ORDINALITY AS parts(v,ord)
     WHERE NOT (v ? 'reference') OR EXISTS (
       SELECT FROM mymedia.catalog ref WHERE ref.id=(v->>'reference')::uuid AND ref.fingerprint=v->>'referenceVersion'
       AND NOT ref.removed AND ref.library_id=c.library_id AND ref.series=c.series AND ref.season=c.season
       AND ref.year=c.year AND ref.episode=v->>'referenceEpisode'
     )))
    FROM mymedia.segment_analysis s JOIN mymedia.catalog p ON p.id=s.peer_id
    WHERE s.item_id=c.id AND s.version=c.fingerprint AND p.fingerprint=s.peer_version
    AND NOT p.removed AND p.library_id=c.library_id AND p.series=c.series AND p.year=c.year
    AND p.season=c.season AND p.episode<>c.episode),
 'detected',coalesce(c.media_info->'segments','{}'),'edits',coalesce(m.marks,'{}'),
 'opening',coalesce(p.opening,d.opening,'first'),'ending',coalesce(p.ending,d.ending,'first'),
 'generation',coalesce(p.revision,0))::text data
FROM anchor a JOIN mymedia.catalog c ON c.library_id=a.library_id AND c.series=a.series
 AND c.year=a.year AND c.season=a.season AND NOT c.removed
LEFT JOIN mymedia.settings d ON d.singleton
LEFT JOIN mymedia.skip_policy p ON p.library_id=c.library_id AND p.series=c.series AND p.year=c.year
LEFT JOIN mymedia.skip_marks m ON m.item_id=c.id AND m.version=c.fingerprint
WHERE c.id=a.id OR ($2 AND a.season<>'' AND c.episode<>'' AND NOT c.held AND c.missing_since IS NULL)
ORDER BY (c.id=a.id) DESC,c.id
