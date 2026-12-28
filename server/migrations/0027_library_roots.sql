-- Directory names do not determine matching or notification policy.
CREATE OR REPLACE FUNCTION mymedia.remember_work(lib uuid, source text, name text, released text, s text, episodic boolean)
RETURNS jsonb LANGUAGE sql STABLE AS $$
 WITH hits AS (
 SELECT provider,external_id,series,year,season,fields,added_at,id
 FROM mymedia.catalog WHERE library_id=lib AND NOT removed AND external_id<>''
 AND provider IN ('tmdb','tvmaze','bangumi') AND source IN ('auto',provider)
 AND NOT held AND missing_since IS NULL AND problem=''
 AND (episode<>'')=episodic AND (released='' OR year=released OR (year='' AND left(fields->>'date',4)=released))
 AND (provider<>'bangumi' OR season=s)
 AND mymedia.work_names(series,fields) @> ARRAY[mymedia.name_key(name)]
 ), chosen AS (
 SELECT * FROM hits ORDER BY added_at,id LIMIT 1
 ), groups AS (
 SELECT min(fields->>'groupId') AS grp,count(DISTINCT fields->>'groupId') AS n FROM hits WHERE season=s
 )
 SELECT jsonb_strip_nulls(jsonb_build_object('series',series,'year',year,'provider',provider,'id',external_id,'group',nullif(grp,'')))
 FROM chosen,groups WHERE n<=1 AND (SELECT count(DISTINCT (provider,external_id)) FROM hits)=1
$$;

CREATE OR REPLACE FUNCTION mymedia.subtitle_failure_notice() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE lib text; film text; numbered boolean; msg text;
BEGIN
 SELECT l.name,regexp_replace(c.path,'^.*/',''),c.provider='av'
 INTO lib,film,numbered FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE c.id=NEW.item_id;
 IF lib IS NULL THEN RETURN NULL; END IF;
 msg:=CASE WHEN numbered THEN '番号影片' ELSE left(regexp_replace(film,'[[:cntrl:]]',' ','g'),120) END
   ||E'\n'||coalesce(nullif(NEW.stage,''),'字幕处理')
   ||' · '||CASE WHEN numbered THEN '请在后台查看失败原因'
      ELSE coalesce(nullif(left(NEW.detail,240),''),'未返回错误信息') END;
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES('字幕处理失败',lib,msg,now()+interval '15 seconds');
 RETURN NULL;
END $$;
