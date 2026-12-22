-- Keep names and provider output from private libraries out of external notifications.
CREATE FUNCTION mymedia.subtitle_failure_notice() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE lib text; film text; private_item boolean; msg text;
BEGIN
 SELECT l.name,regexp_replace(c.path,'^.*/',''),c.root LIKE '%/.private-video' OR c.provider='av'
 INTO lib,film,private_item FROM mymedia.catalog c JOIN mymedia.library l ON l.id=c.library_id
 WHERE c.id=NEW.item_id;
 IF lib IS NULL THEN RETURN NULL; END IF;
 msg:=CASE WHEN private_item THEN '私密影片' ELSE left(regexp_replace(film,'[[:cntrl:]]',' ','g'),120) END
   ||E'\n'||coalesce(nullif(NEW.stage,''),'字幕处理')
   ||' · '||CASE WHEN private_item THEN '请在后台查看失败原因'
      ELSE coalesce(nullif(left(NEW.detail,240),''),'未返回错误信息') END;
 INSERT INTO mymedia.notice(category,library,reason,due)
 VALUES('字幕处理失败',lib,msg,now()+interval '15 seconds');
 RETURN NULL;
END $$;
CREATE OR REPLACE TRIGGER subtitle_notice AFTER UPDATE OF status ON mymedia.subtitle_job FOR EACH ROW
 WHEN (OLD.status<>NEW.status AND NEW.status='failed') EXECUTE FUNCTION mymedia.subtitle_failure_notice();
