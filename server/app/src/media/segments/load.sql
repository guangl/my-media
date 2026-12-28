WITH anchor AS (
 SELECT c.* FROM mymedia.catalog_item c JOIN mymedia.library l ON c.library_id=l.id
 WHERE c.id=$1::uuid AND NOT c.removed AND NOT l.retired AND c.series<>''
 AND l.kind IN ('anime','series','documentary')
)
SELECT c.id, c.fingerprint AS version, c.revision, coalesce(c.probe_duration,0) AS duration,
 c.episode, c.series, c.season,
 c.path,c.root,
   @{segment_ids},
   coalesce(c.meta_group_id,'')<>'' AS custom_order,
 active.status,active.peer,
 coalesce(p.opening,d.opening,'first') AS opening,coalesce(p.ending,d.ending,'first') AS ending,
 coalesce(p.revision,0) AS generation
FROM anchor a JOIN mymedia.catalog_item c ON c.library_id=a.library_id AND c.series=a.series
 AND c.year=a.year AND c.season=a.season AND NOT c.removed
LEFT JOIN mymedia.settings d ON d.singleton
LEFT JOIN mymedia.skip_policy p ON p.library_id=c.library_id AND p.series=c.series AND p.year=c.year
LEFT JOIN LATERAL (
 SELECT s.status,peer.episode AS peer
 FROM mymedia.segment_analysis s JOIN mymedia.catalog_item peer ON peer.id=s.peer_id
 WHERE s.item_id=c.id AND s.version=c.fingerprint AND peer.fingerprint=s.peer_version
 AND NOT peer.removed AND peer.library_id=c.library_id AND peer.series=c.series AND peer.year=c.year
 AND peer.season=c.season AND peer.episode<>c.episode
) active ON true
WHERE c.id=a.id OR ($2 AND a.season<>'' AND c.episode<>'' AND NOT c.held AND c.missing_since IS NULL)
ORDER BY (c.id=a.id) DESC,c.id
