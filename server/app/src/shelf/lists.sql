jsonb_build_object(
 'playlists',coalesce((SELECT jsonb_agg(jsonb_build_object('id',id,'title',title,'summary',summary,
   'coverId',coalesce(cover_id::text,''),'items',items,'currentId',coalesce(current_id::text,''),
   'revision',revision,'pinned',pinned) ORDER BY pinned DESC,updated DESC,id) FROM mymedia.playlist WHERE NOT deleted),'[]'),
 'favorites',coalesce((SELECT jsonb_agg(jsonb_build_object('kind',kind,'name',name,'itemId',coalesce(item_id::text,''),
    'bangumiCharacterId',CASE WHEN kind='character' AND identity LIKE 'BGM:%' THEN substr(identity,5) ELSE '' END,
    'tmdbPersonId',CASE WHEN kind='person' AND identity LIKE 'TMDB:%' THEN substr(identity,6) ELSE '' END) ORDER BY added DESC,identity) FROM mymedia.favorite),'[]')
)
