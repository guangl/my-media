-- Persist transitions, not every progress tick. Keep messages within the event retention budget.
CREATE FUNCTION mymedia.capture_background_event() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
  label text := NEW.status;
  issue boolean := NEW.status='failed';
BEGIN
  IF TG_OP='UPDATE' AND OLD.status=NEW.status AND
     (TG_TABLE_NAME<>'subtitle_job' OR
      (to_jsonb(NEW)->>'stage',to_jsonb(NEW)->>'detail') IS NOT DISTINCT FROM
      (to_jsonb(OLD)->>'stage',to_jsonb(OLD)->>'detail')) THEN
    RETURN NULL;
  END IF;
  IF TG_TABLE_NAME='subtitle_job' THEN
    label := concat_ws(' ',label,nullif(NEW.stage,''),nullif(NEW.detail,''));
  ELSIF TG_TABLE_NAME='deep_check' AND NEW.status='done' THEN
    issue := jsonb_array_length(NEW.findings)>0;
    label := label||' '||jsonb_array_length(NEW.findings)||' 项异常';
  END IF;
  INSERT INTO mymedia.event_log(category,subject,message,warning)
    VALUES(TG_ARGV[0],NEW.item_id,left(label,2048),issue);
  RETURN NULL;
END $$;
CREATE TRIGGER log_subtitle AFTER INSERT OR UPDATE OF status,stage,detail ON mymedia.subtitle_job
  FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('subtitle');
CREATE TRIGGER log_deep AFTER INSERT OR UPDATE OF status ON mymedia.deep_check
  FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('deep');
CREATE TRIGGER log_segment AFTER INSERT OR UPDATE OF status ON mymedia.segment_analysis
  FOR EACH ROW EXECUTE FUNCTION mymedia.capture_background_event('segment');
