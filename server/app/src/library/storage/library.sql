SELECT l.id, l.name, l.kind, l.language, l.provider, l.naming, cardinality(l.roots) AS "rootCount",
 (SELECT bit_xor(hashtextextended(c.id::text||':'||c.revision::text||':'||c.path,0))
           FROM mymedia.catalog_item c WHERE c.library_id=l.id AND NOT c.removed) AS change
FROM mymedia.library l WHERE NOT l.retired ORDER BY l.id
