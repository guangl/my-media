//! Translate module predicates into atomic read/write filters. Operands are
//! static SQL column names or bind slots, never values supplied by a client.
use super::condition::{Expr, expr};
use super::projection::literal;
use subtitle_core::eligibility::{self, Evidence};

fn one_of(column: &str, values: &[&str]) -> Expr {
    let choices = values
        .iter()
        .map(|s| format!("'{}'", s.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    expr(&format!("{column} IN ({choices})"))
}
fn chinese(locale: &str) -> Expr {
    one_of(
        &format!("lower(split_part(replace(trim({locale}),'_','-'),'-',1))"),
        eligibility::CHINESE,
    )
}
fn evidence(p: &str, l: &str, automatic: &str, review: &str) -> Evidence<Expr> {
    let col = |name: &str| format!("{p}_{name}");
    let is = |name: &str, value: &str| expr(&format!("{} IS NOT DISTINCT FROM {value}", col(name)));
    Evidence {
        present: expr(&format!("{p}_present IS TRUE")),
        chinese: chinese(l),
        explicit: expr(&format!("{} IS NOT NULL", col("subtitle_target"))),
        covered: is("subtitle_target", l),
        embedded: is("chinese", "'yes'"),
        sidecar: is("sidecar", "'yes'"),
        unknown_sidecar: is("sidecar", "'unknown'"),
        unreviewed: is("caption_review", "NULL"),
        hard: is("caption_review", "'autoHard'"),
        missing: is("caption_review", "'missing'"),
        automatic: expr(automatic),
        review: expr(review),
    }
}
fn trusted(field: &str) -> Expr {
    eligibility::trusted(
        expr(&format!("'{field}'=ANY(c.locked)")),
        expr(&format!("c.meta_verified_{field} IS TRUE")),
        expr(&format!("btrim(c.meta_{field})<>''")),
    )
}
// Preserve the exact digest of existing reservations, including the order and
// text representation of their fields. The module decides which fields are trusted.
fn reservation_identity(row: &str) -> Expr {
    assert!(matches!(row, "c" | "f"));
    let blocked = |key: &str| {
        let allowed = eligibility::trusted(
            expr(&format!("'{key}'=ANY({row}.locked)")),
            expr(&format!("{row}.meta_verified_{key} IS TRUE")),
            true.into(),
        );
        (!allowed).0
    };
    expr(&format!(
        "encode(sha256(convert_to(ARRAY[
        l.kind,l.provider,{row}.provider,{row}.external_id,{row}.year,{row}.season,{row}.episode,
        {row}.meta_title,{row}.meta_original,{row}.meta_date,{}::text,{}::text
    ]::text,'UTF8')),'hex')",
        blocked("title"),
        blocked("original")
    ))
}

fn existing(alias: &str, version: &str) -> eligibility::Existing<Expr> {
    let col = |s: &str| expr(&format!("{alias}.{s}"));
    eligibility::Existing {
        automatic: col("auto_fill"),
        inactive: one_of(&format!("{alias}.status"), eligibility::INACTIVE),
        same_version: col(&format!("version={version}")),
        completed: col("status='done'"),
        queued: col("status='queued'"),
        failed: col("status='failed'"),
        reserved: col("digest IS NOT NULL"),
        timing: col("timing_source IS NOT NULL"),
    }
}
fn stage() -> Expr {
    let facts = evidence("f.probe", "l.language", "j.auto_fill", "j.review");
    let rules=eligibility::Stage{
        task_changed:expr("j.version<>$4 OR j.language<>$5 OR j.auto_fill<>$8 OR j.review<>$9 OR j.timing_source IS DISTINCT FROM $14"),
        unavailable:expr(&format!("NOT c.removed AND (c.root=ANY(l.unavailable) OR c.note={})",literal(media_organizer_core::PENDING_INTAKE))),
        stale:expr("f.id IS NULL OR f.problem<>'' OR f.fingerprint<>j.version OR f.path<>$6 OR f.root<>$7 OR NOT $12"),
        permissions_changed:expr(&format!("{}<>$10",private("c").0)),disabled:expr("NOT $11"),
        language_changed:expr("j.language<>l.language"),
        identity_changed:expr(&format!("$15::text IS NOT NULL AND $15<>{}",reservation_identity("c").0)),
        timing:expr("j.timing_source IS NOT NULL"),
        eligible_timing:predicate("timing|j.timing_source|j.auto_fill|j.review|c|f.probe|l.language"),
        needed:facts.needed(false.into()),automatic:facts.automatic,review:facts.review,covered:facts.covered,
    }.transitions();
    let mut sql = String::from("CASE");
    for (condition, state) in rules {
        sql.push_str(&format!(" WHEN {} THEN '{state}'", condition.0));
    }
    sql.push_str(" ELSE 'running' END");
    Expr(sql)
}
fn private(alias: &str) -> Expr {
    eligibility::private(
        one_of("l.provider", eligibility::RESTRICTED),
        one_of(&format!("{alias}.provider"), eligibility::RESTRICTED),
    )
}
fn review_again(alias: &str, version: &str) -> Expr {
    eligibility::review_again(
        expr(&format!("{alias}.review")),
        one_of(&format!("{alias}.status"), eligibility::REVIEWED),
        expr(&format!(
            "{alias}.review_version<{}",
            eligibility::REVIEW_VERSION
        )),
        expr(&format!("{alias}.version={version}")),
    )
}
pub(crate) fn caption_state() -> String {
    let mut sql = String::from("CASE");
    for (flag, state) in eligibility::caption_state(
        one_of("l.kind", eligibility::NO_CAPTIONS),
        expr("c.probe_sidecar='yes'"),
        expr("c.probe_chinese='yes'"),
        one_of("c.probe_caption_review", eligibility::HARD),
        expr("c.probe_caption_review='missing'"),
        expr("coalesce(c.probe_sidecar,'no')='no'"),
    ) {
        sql.push_str(&format!(" WHEN {} THEN '{state}'", flag.0));
    }
    format!("{sql} ELSE '{}' END", eligibility::UNKNOWN)
}
fn predicate(args: &str) -> Expr {
    let values = args.split('|').map(str::trim).collect::<Vec<_>>();
    match values.as_slice() {
        ["reservation", row] => reservation_identity(row),
        ["manual_review"] => eligibility::editable(
            one_of("l.kind", eligibility::NO_CAPTIONS),
            expr("$4='reset'"),
            expr("coalesce(probe_chinese,'')='yes'"),
            expr("coalesce(probe_sidecar,'no')='yes'"),
            expr("$4='missing'"),
            expr("coalesce(probe_sidecar,'no')='no'"),
        ),
        ["private", alias] => private(alias),
        ["backfill"] => eligibility::backfill(
            expr("old.item_id IS NULL"),
            review_again("old", "f.fingerprint"),
            private("c"),
            chinese("l.language"),
        ),
        ["review_again"] => review_again("j", "excluded.version"),
        ["review_version"] => Expr(eligibility::REVIEW_VERSION.to_string()),
        ["reviewed"] => one_of("$2", eligibility::REVIEWED),
        ["chinese", l] => chinese(l),
        ["needed", p, l, a, r] => evidence(p, l, a, r).needed(expr("false")),
        ["needed", p, l, a, r, resume] => evidence(p, l, a, r).needed(expr(resume)),
        ["timing", src, a, r, private, p, l] => evidence(p, l, a, r).timing(
            expr(&format!("coalesce({src} ~ '^[0-9a-f]{{64}}$',false)")),
            match *private {
                "c" | "f" => self::private(private),
                _ => expr(private),
            },
        ),
        ["arrival"] => eligibility::timing_candidate(
            expr("$6::boolean"),
            expr("b.arrival IS TRUE"),
            expr("b.previous_fp IS NOT NULL"),
            expr("old.item_id IS NOT NULL"),
        ),
        ["intake"] => eligibility::intake(
            expr("$6::boolean"),
            expr("b.previous_fp IS NOT NULL"),
            expr("old.auto_fill IS TRUE"),
            expr("b.upgrade_from IS NOT NULL"),
            expr("b.arrival IS TRUE"),
            one_of("sc.trigger_kind", eligibility::AUTOMATIC_TRIGGERS),
        ),
        ["automatic"] => eligibility::enabled(
            expr("intake"),
            expr("private"),
            expr("$5::boolean"),
            expr("$4::boolean"),
        ),
        ["enqueue"] => evidence("probe", "language", "automatic", "true")
            .enqueue(expr("$6::boolean"), expr("private")),
        ["completed"] => eligibility::completed(expr("covered"), expr("timing_source IS NOT NULL")),
        ["review"] => eligibility::review(expr("covered"), chinese("language")),
        ["revisit"] => existing("old", "f.fingerprint").revisit(expr("$6::boolean")),
        ["replace"] => existing("j", "excluded.version").replace(
            expr("$6::boolean"),
            expr("excluded.auto_fill"),
            expr("j.language<>excluded.language"),
            expr("excluded.status='done'"),
        ),
        ["state"] => stage(),
        ["restart"] => eligibility::restart(
            expr("j.auto_fill"),
            expr("j.language<>l.language"),
            expr("j.timing_source IS NOT NULL"),
            expr("c.probe_subtitle_target IS DISTINCT FROM l.language"),
        ),
        ["reset_source"] => eligibility::reset_source(
            expr("j.timing_source IS NOT NULL"),
            expr("j.language<>l.language OR j.version<>c.fingerprint"),
            expr("j.auto_fill"),
            expr("j.review"),
            expr("c.probe_subtitle_target IS DISTINCT FROM l.language"),
        ),
        ["pending_intake"] => Expr(literal(media_organizer_core::PENDING_INTAKE)),
        ["covered_detail"] => Expr(literal(eligibility::COVERED)),
        ["recheck_detail"] => Expr(literal(eligibility::RECHECK)),
        ["verify_stage"] => Expr(literal(eligibility::VERIFY)),
        ["controllable"] => eligibility::controllable(
            expr("status='running'"),
            expr(&format!("stage={}", literal(eligibility::PUBLISH))),
        ),
        ["publish_stage"] => Expr(literal(eligibility::PUBLISH)),
        ["busy_detail"] => Expr(literal(eligibility::BUSY)),
        ["retry_fill"] => eligibility::retry_fill(expr("j.auto_fill"), expr("j.review")),
        ["busy_retry"] => eligibility::busy_retry(
            expr("policy.retries=0"),
            expr(&format!("j.failures<{}", eligibility::BUSY_RETRIES)),
            predicate("retry_fill"),
        ),
        ["stage_detail"] => {
            let mut sql = String::from("CASE checked.state WHEN 'running' THEN j.detail");
            for (status, message) in eligibility::STAGE_DETAILS {
                sql.push_str(&format!(
                    " WHEN {} THEN {}",
                    literal(status),
                    literal(message)
                ));
            }
            Expr(format!(
                "{sql} ELSE {} END",
                literal(eligibility::CANCEL_DETAIL)
            ))
        }
        ["revisit_delay"] => {
            let delays = eligibility::REVISIT_SECONDS;
            let values = delays
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");
            Expr(format!(
                "(ARRAY[{values}])[1+least({},greatest(0,j.failures - CASE WHEN $3 AND policy.retries=0 THEN {} ELSE policy.retries END))]",
                delays.len() - 1,
                eligibility::BUSY_RETRIES
            ))
        }
        ["original"] => trusted("original"),
        ["public_identity"] => eligibility::PublicIdentity {
            public: one_of("c.provider", eligibility::PUBLIC_SOURCES),
            identified: expr("c.external_id<>''"),
            refreshed: expr("c.refreshed_at IS NOT NULL"),
            healthy: expr("c.refresh_failures=0"),
            collected: one_of("c.note", eligibility::COLLECTED),
            trusted_title: trusted("title"),
            explicit_year: expr("c.year ~ '^[0-9]{4}$'"),
            unspecified_year: expr("c.year=''"),
            dated: expr("c.meta_date ~ '^[0-9]{4}(-|$)'"),
            no_date: expr("coalesce(c.meta_date,'')=''"),
            consistent: expr("left(c.meta_date,4)=c.year"),
        }
        .eligible(),
        _ => panic!("invalid subtitle predicate {args}"),
    }
}
pub(crate) fn render(mut template: &str) -> String {
    let mut query = String::with_capacity(template.len());
    while let Some((before, rest)) = template.split_once("{{") {
        let (args, after) = rest.split_once("}}").expect("unclosed subtitle predicate");
        query.push_str(before);
        query.push_str(&predicate(args).0);
        template = after;
    }
    query.push_str(template);
    query
}
