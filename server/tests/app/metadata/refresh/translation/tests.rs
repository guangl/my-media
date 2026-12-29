use super::{Candidates, Preview, TranslationIo, translate_fields};
use metadata_providers::{av::credits::CreditNames, localization::Texts, refresh::Job};
use serde_json::json;

struct Translator;
impl TranslationIo for Translator {
    type Permit = ();
    async fn lock(&self, _: &Job, id: &str) {
        assert_eq!(id, "37");
    }
    async fn previous(&self, _: &Job, _: &str, _: &Texts, rows: &mut Candidates<'_>) {
        for (text, locked, current) in [
            ("编辑锁定", true, "编辑锁定"),
            ("其他译文", false, "手动替换"),
            ("第3集", false, "第3集"),
            ("<invalid>", false, "<invalid>"),
            ("有效标题", false, "有效标题"),
            ("更早标题", false, "更早标题"),
        ] {
            rows.consider("title", text, Some(current), locked);
        }
        rows.consider("episodeTitle", "另一集", Some("另一集"), false);
    }
    async fn cached(&self, _: &Job, key: &str, _: &str) -> Option<String> {
        match key {
            "title" => panic!("title already resolved"),
            "episodeTitle" => Some("第1集".into()),
            "summary" => Some("有效简介".into()),
            "genres" => Some("invalid".into()),
            _ => None,
        }
    }
    async fn translate(&self, job: &Job, texts: &Texts, standby: bool) -> Option<Texts> {
        if job.provider == "av" {
            assert!(!standby);
            return None;
        }
        assert!(standby && !texts.contains_key("title") && !texts.contains_key("summary"));
        Some(Texts::from([
            ("episodeTitle".into(), "开端".into()),
            ("title".into(), "多余字段".into()),
        ]))
    }
}

#[tokio::test]
async fn rejected_recent_translation_does_not_hide_accepted_older_results() {
    let source =
        json!({"title":"Moon","summary":"Night sky","episodeTitle":"The Beginning","tags":"New"});
    let mut job = Job::new("series", "Moon", "zh-CN");
    job.provider = "tmdb".into();
    job.locked.push("tags".into());
    job.fields = source.clone();
    assert_eq!(
        translate_fields(
            &Translator,
            &mut job,
            "37",
            &source,
            &CreditNames::default()
        )
        .await,
        (None, false)
    );
    assert_eq!(job.fields["title"], "有效标题");
    assert_eq!(job.fields["summary"], "有效简介");
    assert_eq!(job.fields["episodeTitle"], "开端");
    assert_eq!(job.fields["tags"], "New");
    job.fields = json!({"title":"Moon","summary":"Night sky"});
    assert_eq!(
        translate_fields(
            &Translator,
            &mut job,
            "37",
            &source,
            &CreditNames::default()
        )
        .await,
        (None, false)
    );
    job.fields = json!({"genres":"Drama","episodeSummary":"The Night"});
    let raw = job.fields.clone();
    assert_eq!(
        translate_fields(&Translator, &mut job, "37", &raw, &CreditNames::default()).await,
        (Some(()), true)
    );
    job.provider = "av".into();
    job.automatic = false;
    assert_eq!(
        translate_fields(&Translator, &mut job, "37", &raw, &CreditNames::default()).await,
        (None, true)
    );
}

#[test]
fn preview_only_publishes_accepted_translations() {
    let source = json!({"title":"Moon","summary":"Night sky"});
    let preview = || Preview::new(source.clone(), "zh-CN");
    let mut values = Texts::from([
        ("title".into(), "月亮".into()),
        ("summary".into(), "第1集".into()),
    ]);
    let (fields, done, accepted) = preview().finish(Some(values.clone()));
    assert_eq!(
        accepted,
        vec![("title".into(), "Moon".into(), "月亮".into())]
    );
    assert!(!done && fields["summary"] == "Night sky");
    values.insert("summary".into(), "夜空".into());
    assert!(preview().finish(Some(values)).1);
    assert!(!preview().finish(None).1);
    assert!(Preview::new(json!({}), "zh").finish(None).1);
}

#[tokio::test]
async fn missing_optional_field_alone_keeps_the_job_pending() {
    let mut job = Job::new("movie", "Moon", "zh-CN");
    job.provider = "tmdb".into();
    job.fields = json!({"actors":"演员みらい"});
    let source = job.fields.clone();
    assert!(
        translate_fields(
            &Translator,
            &mut job,
            "37",
            &source,
            &CreditNames::default()
        )
        .await
        .1
    );
    assert_eq!(job.fields["actors"], "演员みらい");
    assert!(
        translate_fields(
            &Translator,
            &mut job,
            "37",
            &json!({}),
            &CreditNames::default()
        )
        .await
        .1
    );
    job.locked.push("actors".into());
    assert!(
        !translate_fields(
            &Translator,
            &mut job,
            "37",
            &source,
            &CreditNames::default()
        )
        .await
        .1
    );
}

#[tokio::test]
async fn verified_credit_survives_missing_private_translator_and_sibling_retries() {
    let names = CreditNames::parse("cast\t林晴\t林はる\thttps://example.org/person");
    let mut job = Job::new("movie", "sample", "zh-CN");
    job.provider = "av".into();
    job.automatic = false;
    let source = json!({"actors":"林はる","actresses":"林はる","summary":"未翻訳です"});
    job.fields = source.clone();
    assert!(
        translate_fields(&Translator, &mut job, "37", &source, &names)
            .await
            .1
    );
    assert_eq!(job.fields["actors"], "林晴");
    assert_eq!(job.fields["actresses"], "林晴");
    assert_eq!(job.fields["_machineSource"]["summary"], source["summary"]);
    job.locked.push("summary".into());
    assert!(
        !translate_fields(&Translator, &mut job, "37", &source, &names)
            .await
            .1
    );
}
