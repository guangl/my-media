SELECT card.series,card.year,coalesce(mapped.s::text,card.season) season,
 coalesce(mapped.e::text,card.episode) episode,coalesce(@{tag:card},'') tag,
 card.provider,card.external_id,@{card_mapping:card} AS mapping,
 card.held OR card.missing_since IS NOT NULL AS unavailable,card.broken
FROM mymedia.catalog_card card LEFT JOIN LATERAL (
 SELECT coalesce(i.verified_season,t.season) s,coalesce(i.verified_episode,t.episode) e
 FROM mymedia.anime_identification i JOIN mymedia.catalog_item c ON c.id=i.item_id AND i.fingerprint=c.fingerprint
 LEFT JOIN mymedia.episode_target t ON t.bangumi_episode=i.bangumi_episode AND @{target:episode}
 WHERE i.item_id=card.id AND @{mapped:card}
) mapped ON true WHERE card.library_id=$1::uuid
