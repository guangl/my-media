SELECT c.id, c.revision, @{id:card} AS identity, c.series, c.year, c.season, c.episode,
 c.locked, c.provider, c.external_id AS "externalId",
 c.thumbnail, c.added_at AS "addedAt",
 f.id AS file_id,e.id AS edition,array_position(l.roots,c.root) AS root,
 CASE WHEN starts_with(c.path,c.root||'/') THEN substr(c.path,length(c.root)+2) END AS path,
 c.fingerprint,split_part(c.fingerprint,':',3) AS bytes,d.digest,
 c.has_tracks
FROM mymedia.catalog_item c JOIN mymedia.library l ON l.id=c.library_id
JOIN mymedia.catalog_card card ON card.id=c.id
JOIN mymedia.edition e ON e.media_id=c.id
JOIN mymedia.media_file f ON f.edition_id=e.id AND f.path=c.path
LEFT JOIN mymedia.file_digest d ON d.item_id=c.id AND d.fingerprint=c.fingerprint
WHERE c.library_id=$1::uuid AND NOT c.removed AND NOT l.retired ORDER BY c.id,f.id
