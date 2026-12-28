UPDATE mymedia.catalog_item c SET
    provider=v.provider, external_id=v.external_id, revision=c.revision+1,
    claim=NULL, claimed_until=NULL, force_refresh=false, refresh_failures=0,
    refreshed_at=now(), refresh_at=now()+make_interval(days=>v.refresh_days),
    note=@{applied}
FROM (VALUES ($1::uuid, $2::text, $3::text, $4::integer)) v(id,provider,external_id,refresh_days)
WHERE c.id=v.id
