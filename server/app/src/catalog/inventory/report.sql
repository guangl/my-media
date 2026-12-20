SELECT DISTINCT c.series,c.year,r.id,r.title,r.relation
FROM mymedia.catalog_card c JOIN mymedia.related_anime r ON c.subject=r.subject
WHERE c.library_id=$1::uuid AND c.series<>''
AND NOT EXISTS (SELECT FROM mymedia.catalog_card m JOIN mymedia.library l ON l.id=m.library_id
  WHERE m.subject=r.id AND NOT m.held AND m.missing_since IS NULL AND NOT l.retired)
ORDER BY r.relation,r.title,r.id
