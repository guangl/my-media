-- A work survives its last file. The matching key is never used as its public ID.
CREATE TABLE mymedia.work (
 id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
 match_key text NOT NULL UNIQUE,
 title text NOT NULL,
 renamed boolean NOT NULL DEFAULT false,
 saved boolean NOT NULL DEFAULT false
);
CREATE TABLE mymedia.work_binding (
 member text PRIMARY KEY,
 work_id uuid NOT NULL REFERENCES mymedia.work,
 manual boolean NOT NULL
);
CREATE INDEX work_binding_work ON mymedia.work_binding(work_id);

-- A trusted provider ID can reattach a replacement from a different library.
-- Otherwise keep unrelated local copies independently correctable.
DROP VIEW mymedia.work_members;
CREATE VIEW mymedia.work_files AS
 SELECT c.id,c.added_at,c.library_id,l.kind,l.language,
   mymedia.work_key(c.library_id,c.series,c.year,c.id) identity,
   CASE WHEN c.provider IN ('tmdb','bangumi') AND c.external_id<>''
     THEN concat_ws('/',l.kind,c.provider,c.external_id)
     ELSE 'source/'||mymedia.work_key(c.library_id,c.series,c.year,c.id) END member
 FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE NOT c.removed AND NOT l.retired AND l.kind IN ('movie','series','anime','documentary');

CREATE VIEW mymedia.work_sources AS
 WITH representatives AS (
   SELECT DISTINCT ON (member,identity) *,count(*) OVER (PARTITION BY member,identity) files
   FROM mymedia.work_files ORDER BY member,identity,added_at DESC,id
 ), sources AS (
   SELECT r.*,r.added_at latest,c.year,c.series,c.fields->>'original' original,
     c.fields->>'aliases' aliases,coalesce(nullif(btrim(c.fields->>'title'),''),nullif(c.series,''),c.path) title,
     CASE WHEN r.kind='movie' AND c.provider='tmdb' AND c.external_id=c.fields->>'_setMovie'
       AND c.fields->>'_setId' ~ '^[1-9][0-9]*$' THEN s.external_id END collection_id,
     s.title collection,o.name
   FROM representatives r JOIN mymedia.catalog c USING(id)
   LEFT JOIN mymedia.collection_source s ON s.external_id=c.fields->>'_setId' AND s.language=r.language
   LEFT JOIN mymedia.work_group_override o ON o.identity=r.identity
 )
 SELECT *,CASE WHEN name='' THEN 'single/'||member WHEN name IS NOT NULL THEN 'title/'||lower(name)
    WHEN collection_id IS NOT NULL THEN 'tmdb-set/'||collection_id ELSE 'member/'||member END group_id,
   coalesce(nullif(name,''),CASE WHEN collection_id IS NOT NULL AND name IS NULL THEN nullif(collection,'') END,title) label,
   btrim(regexp_replace(title,'[:：].*$|[2-9]$','')) suggestion
 FROM sources;

-- Preserve the last known association of each file across a corrected source key.
CREATE TABLE mymedia.work_file (
 item uuid PRIMARY KEY REFERENCES mymedia.catalog ON DELETE CASCADE,
 member text NOT NULL
);
CREATE INDEX work_file_member ON mymedia.work_file(member);
CREATE TABLE mymedia.work_changes (transaction_id bigint PRIMARY KEY);
CREATE FUNCTION mymedia.invalidate_works() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 INSERT INTO mymedia.work_changes VALUES(txid_current()) ON CONFLICT DO NOTHING;
 RETURN NULL;
END $$;
CREATE TRIGGER refresh_work_sources AFTER INSERT OR DELETE OR UPDATE OF
 library_id,series,year,provider,external_id,fields,removed,added_at,path ON mymedia.catalog
 FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_works();
CREATE TRIGGER refresh_work_libraries AFTER UPDATE OF kind,language,retired ON mymedia.library
 FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_works();
CREATE TRIGGER refresh_work_collections AFTER INSERT OR UPDATE OR DELETE ON mymedia.collection_source
 FOR EACH STATEMENT EXECUTE FUNCTION mymedia.invalidate_works();
INSERT INTO mymedia.work_changes VALUES(txid_current());

-- Consume only committed changes visible at the start. Concurrent scans leave
-- their own marker for the next refresh. Ordinary reads take no write lock.
CREATE FUNCTION mymedia.sync_works() RETURNS void LANGUAGE plpgsql AS $$
BEGIN
 IF NOT EXISTS (SELECT FROM mymedia.work_changes) THEN RETURN; END IF;
 PERFORM pg_advisory_xact_lock(484917307);
 DELETE FROM mymedia.work_changes;
 IF NOT FOUND THEN RETURN; END IF;

 INSERT INTO mymedia.work(match_key,title)
 SELECT group_id,min(label) FROM mymedia.work_sources GROUP BY group_id
 ON CONFLICT DO NOTHING;

 WITH sources AS MATERIALIZED (SELECT * FROM mymedia.work_sources),
 previous AS (
   SELECT DISTINCT ON (s.member) s.member,b.work_id,b.manual,w.renamed,w.saved,w.match_key
   FROM sources s JOIN mymedia.work_files c USING(member)
   JOIN mymedia.work_file f ON f.item=c.id
   JOIN mymedia.work_binding b ON b.member=f.member
   JOIN mymedia.work w ON w.id=b.work_id
   ORDER BY s.member,b.manual DESC,w.renamed DESC,w.saved DESC,c.id
 ), chosen AS (
   SELECT DISTINCT ON (s.member) s.member,
     CASE WHEN p.manual OR (p.match_key LIKE 'member/source/%' AND s.group_id LIKE 'member/source/%') THEN p.work_id ELSE w.id END target,
     coalesce(p.manual,false) OR s.name IS NOT NULL manual
   FROM sources s JOIN mymedia.work w ON w.match_key=s.group_id
   LEFT JOIN previous p ON p.member=s.member
   ORDER BY s.member,s.name IS NOT NULL DESC,s.latest DESC,s.id
 )
 INSERT INTO mymedia.work_binding AS b(member,work_id,manual)
 SELECT member,target,manual FROM chosen
 ON CONFLICT(member) DO UPDATE SET work_id=excluded.work_id,manual=excluded.manual
 WHERE NOT b.manual AND b.work_id<>excluded.work_id
   AND NOT EXISTS(SELECT FROM mymedia.work w WHERE w.id=b.work_id AND (w.renamed OR w.saved) AND w.match_key LIKE 'member/source/%');

 INSERT INTO mymedia.work_file AS f(item,member)
 SELECT c.id,c.member FROM mymedia.work_files c
 ON CONFLICT(item) DO UPDATE SET member=excluded.member WHERE f.member<>excluded.member;
END $$;

CREATE VIEW mymedia.work_members AS
 SELECT s.id,s.identity,s.kind,s.year,s.title,s.series,s.original,s.aliases,
   CASE WHEN b.manual THEN w.title END name,w.title label,w.id group_id,s.files,s.latest,
   w.saved work_saved,w.renamed,s.member,s.suggestion,w.match_key
 FROM mymedia.work w JOIN mymedia.work_binding b ON b.work_id=w.id
 JOIN mymedia.work_sources s ON s.member=b.member;
