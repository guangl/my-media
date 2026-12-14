WITH valid AS (
    SELECT s.id,l.provider,l.kind FROM mymedia.scan s JOIN mymedia.library l ON l.id=s.library_id
    WHERE s.id=$1::uuid AND s.lease=$2::uuid AND s.status='running' AND s.expires>now()
    AND l.rules_version=$6 AND s.library_id=$3::uuid FOR UPDATE OF s FOR SHARE OF l
)
INSERT INTO mymedia.catalog AS c(library_id,root,path,fingerprint,series,season,episode,year,technical,problem,provider,refresh_at,contents)
SELECT $3::uuid,$4,x.path,x.fp,x.title,x.season,x.episode,x.year,x.info,x.problem,v.provider,
    CASE WHEN x.problem='' AND v.kind NOT IN ('music','novel','comic') THEN now() END,x.contents
FROM valid v CROSS JOIN jsonb_to_recordset($5::jsonb) AS x(path text,fp text,title text,season text,episode text,year text,info text,problem text,contents jsonb)
ON CONFLICT(library_id,path) DO UPDATE SET contents=excluded.contents,fingerprint=excluded.fingerprint,technical=excluded.technical,
    root=excluded.root,problem=excluded.problem,claim=NULL,refresh_at=excluded.refresh_at,
    removed=false,missing_since=NULL,held=false,note='',thumbnail='',revision=c.revision+1
