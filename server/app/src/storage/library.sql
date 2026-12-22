SELECT json_build_object('id',l.id,'name',l.name,'kind',l.kind,'language',l.language,
 'provider',l.provider,'naming',l.naming,'rootCount',cardinality(l.roots),
 'change',(SELECT bit_xor(hashtextextended(c.id::text||':'||c.revision::text||':'||c.path,0))
           FROM mymedia.catalog c WHERE c.library_id=l.id AND NOT c.removed),
 'private',l.provider='av' OR EXISTS(SELECT FROM unnest(l.roots) r WHERE r LIKE '%/.private-video' OR r LIKE '%/.private-video/%')
 OR EXISTS(SELECT FROM mymedia.catalog c WHERE c.library_id=l.id AND c.provider='av'))::text data
FROM mymedia.library l WHERE NOT l.retired ORDER BY l.id
