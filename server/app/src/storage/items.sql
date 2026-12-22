SELECT json_build_object('id',c.id,'revision',c.revision,'identity',card.identity,
 'series',c.series,'year',c.year,'season',c.season,'episode',c.episode,
 'fields',c.fields,'locked',c.locked,'provider',c.provider,'externalId',c.external_id,
 'thumbnail',c.thumbnail,'addedAt',c.added_at,
 'file',json_build_object('id',f.id,'edition',e.id,'item',c.id,'root',array_position(l.roots,c.root),
 'path',CASE WHEN starts_with(c.path,c.root||'/') THEN substr(c.path,length(c.root)+2) END,
 'fingerprint',c.fingerprint,'bytes',split_part(c.fingerprint,':',3),'digest',d.digest,
 'mediaInfo',c.media_info,'contents',c.contents))::text data
FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
JOIN mymedia.catalog_card card ON card.id=c.id
JOIN mymedia.edition e ON e.media_id=c.id
JOIN mymedia.media_file f ON f.edition_id=e.id AND f.path=c.path
LEFT JOIN mymedia.file_digest d ON d.item_id=c.id AND d.fingerprint=c.fingerprint
WHERE c.library_id=$1::uuid AND NOT c.removed AND NOT l.retired ORDER BY c.id,f.id
