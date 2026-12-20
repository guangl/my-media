use crate::db::{self, offline};
use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Integer, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

type Name = (String, String);
type Key = (Name, i32, i32);

#[derive(QueryableByName)]
pub(crate) struct File {
    #[diesel(sql_type=Text)]
    pub series: String,
    #[diesel(sql_type=Text)]
    pub year: String,
    #[diesel(sql_type=Text)]
    pub season: String,
    #[diesel(sql_type=Text)]
    pub episode: String,
    #[diesel(sql_type=Text)]
    tag: String,
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Text)]
    pub external_id: String,
    #[diesel(sql_type=Text)]
    mapping: String,
    #[diesel(sql_type=Bool)]
    pub unavailable: bool,
    #[diesel(sql_type=Bool)]
    pub broken: bool,
}
#[derive(QueryableByName)]
struct Guide {
    #[diesel(sql_type=Text)]
    provider: String,
    #[diesel(sql_type=Text)]
    external_id: String,
    #[diesel(sql_type=Text)]
    mapping: String,
    #[diesel(sql_type=Text)]
    entries: String,
    #[diesel(sql_type=Text)]
    updated: String,
}
#[derive(QueryableByName)]
struct Edit {
    #[diesel(sql_type=Text)]
    series: String,
    #[diesel(sql_type=Text)]
    year: String,
    #[diesel(sql_type=Integer)]
    season: i32,
    #[diesel(sql_type=Integer)]
    episode: i32,
    #[diesel(sql_type=Text)]
    action: String,
}
#[derive(QueryableByName)]
struct Relation {
    #[diesel(sql_type=Text)]
    series: String,
    #[diesel(sql_type=Text)]
    year: String,
    #[diesel(sql_type=Text)]
    id: String,
    #[diesel(sql_type=Text)]
    title: String,
    #[diesel(sql_type=Text)]
    relation: String,
}
#[derive(Default, Deserialize, Clone)]
struct Episode {
    season: i32,
    episode: i32,
    title: Option<String>,
    summary: Option<String>,
    air: Option<String>,
}
#[derive(Default, Serialize)]
struct Season {
    season: i32,
    present: usize,
    missing: usize,
    unknown: usize,
    upcoming: Option<String>,
    uncertain: bool,
    ignored: bool,
    details: Vec<Value>,
}
#[derive(Default, Serialize)]
struct Work {
    series: String,
    year: String,
    present: usize,
    missing: usize,
    muted: bool,
    upcoming: Option<String>,
    seasons: Vec<Season>,
    related: Vec<Value>,
}
struct Checked {
    ep: Episode,
    action: Option<String>,
    muted: bool,
    ignored: bool,
    uncertain: bool,
    state: &'static str,
}
impl Checked {
    fn order(&self) -> (bool, bool, bool, bool, bool, &Option<String>) {
        (
            !self.muted,
            !self.ignored,
            self.action.is_none(),
            self.state != "present",
            self.uncertain,
            &self.ep.title,
        )
    }
}
fn number(s: &str) -> Option<i32> {
    if s.len() > 5 || !s.bytes().all(|n| n.is_ascii_digit()) {
        None
    } else {
        s.parse().ok()
    }
}
pub(crate) async fn files(c: &mut AsyncPgConnection, lib: &str) -> db::Result<Vec<File>> {
    sql_query(
        "SELECT series,year,season,episode,coalesce(tag,'') tag,provider,external_id,
      CASE WHEN provider='bangumi' THEN season ELSE mapping END AS mapping,
      held OR missing_since IS NOT NULL AS unavailable,broken
      FROM mymedia.inventory_card WHERE library_id=$1::uuid",
    )
    .bind::<Text, _>(lib)
    .load(c)
    .await
    .map_err(offline)
}
pub(crate) async fn compute(
    c: &mut AsyncPgConnection,
    lib: &str,
    files: &[File],
    detail: bool,
) -> db::Result<(usize, Value)> {
    let edits=sql_query("SELECT series,year,season,episode,action FROM mymedia.episode_override WHERE library_id=$1::uuid")
        .bind::<Text,_>(lib).load::<Edit>(c).await.map_err(offline)?;
    let mut actions = HashMap::new();
    let mut plan: BTreeMap<Key, (&str, Episode)> = BTreeMap::new();
    for edit in edits {
        let k = ((edit.series, edit.year), edit.season, edit.episode);
        if edit.action == "expected" {
            plan.insert(
                k.clone(),
                (
                    "",
                    Episode {
                        season: edit.season,
                        episode: edit.episode,
                        ..Default::default()
                    },
                ),
            );
        }
        actions.insert(k, edit.action);
    }
    let mut labels: HashMap<Name, (usize, HashSet<&str>)> = HashMap::new();
    let mut sources: HashMap<_, HashSet<Name>> = HashMap::new();
    let mut present = HashSet::new();
    let mut first = HashMap::new();
    let mut bindings: HashMap<_, HashSet<_>> = HashMap::new();
    for f in files {
        let name = (f.series.clone(), f.year.clone());
        if detail {
            let (n, tags) = labels.entry(name.clone()).or_default();
            *n += 1;
            tags.insert(&f.tag);
        }
        if let Some(season) = number(&f.season) {
            if !f.unavailable
                && let Some(episode) = number(&f.episode)
            {
                present.insert((name.clone(), season, episode));
            }
            if detail && !f.external_id.is_empty() && season > 0 {
                bindings
                    .entry((name.clone(), season))
                    .or_default()
                    .insert((&f.provider, &f.external_id));
                if f.provider == "bangumi" && !f.season.starts_with('0') {
                    let min = first
                        .entry((name.clone(), &f.external_id))
                        .or_insert(season);
                    *min = season.min(*min);
                }
            }
        }
        if !f.series.is_empty() && !f.episode.is_empty() && !f.external_id.is_empty() {
            sources
                .entry((&f.provider, &f.external_id, &f.mapping))
                .or_default()
                .insert(name);
        }
    }
    let mut canonical = HashMap::new();
    for (name, (count, tags)) in &labels {
        if tags.len() == 1
            && let Some(&tag) = tags.iter().next()
            && !tag.is_empty()
        {
            let best = canonical.entry((tag, &name.1)).or_insert((*count, &name.0));
            if *count > best.0 || (*count == best.0 && name.0 < *best.1) {
                *best = (*count, &name.0);
            }
        }
    }
    let alias = |name: Name| {
        if let Some((_, tags)) = labels.get(&name)
            && tags.len() == 1
            && let Some(&tag) = tags.iter().next()
            && let Some((_, series)) = canonical.get(&(tag, &name.1))
        {
            return ((*series).clone(), name.1);
        }
        name
    };
    let providers: Vec<String> = sources.keys().map(|(_, id, _)| (*id).clone()).collect();
    let guides=sql_query("SELECT provider,external_id,mapping,entries::text,updated::text FROM mymedia.guide
        WHERE language=(SELECT language FROM mymedia.library WHERE id=$1::uuid) AND external_id=ANY($2)")
        .bind::<Text,_>(lib).bind::<diesel::sql_types::Array<Text>,_>(providers).load::<Guide>(c).await.map_err(offline)?;
    for g in &guides {
        if let Some(names) = sources.get(&(&g.provider, &g.external_id, &g.mapping)) {
            for ep in serde_json::from_str::<Vec<Episode>>(&g.entries).map_err(offline)? {
                for name in names {
                    let entry = plan
                        .entry((name.clone(), ep.season, ep.episode))
                        .or_default();
                    if entry.0 < g.updated.as_str()
                        || (entry.0 == g.updated && ep.title < entry.1.title)
                    {
                        *entry = (&g.updated, ep.clone());
                    }
                }
            }
        }
    }
    let today = (chrono::Utc::now() + chrono::Duration::hours(8))
        .date_naive()
        .to_string();
    let mut checked: BTreeMap<Key, Checked> = BTreeMap::new();
    let mut gaps = 0;
    for (key, (_, ep)) in plan {
        let (name, s, e) = &key;
        if *s == 0 {
            continue;
        }
        let action = actions.get(&key).cloned();
        let muted = actions.contains_key(&(name.clone(), -1, 0));
        let ignored = actions.contains_key(&(name.clone(), *s, 0));
        let uncertain = bindings.get(&(name.clone(), *s)).is_some_and(|ids| {
            ids.len() == 1
                && ids.iter().any(|(p, id)| {
                    *p == "bangumi" && first.get(&(name.clone(), *id)).is_some_and(|min| min < s)
                })
        });
        let mut state = if muted || ignored || action.as_deref() == Some("ignore") {
            "ignored"
        } else if present.contains(&key) || action.as_deref() == Some("present") {
            "present"
        } else if action.as_deref() == Some("expected") {
            "missing"
        } else if let Some(air) = &ep.air {
            if air > &today { "upcoming" } else { "missing" }
        } else {
            "unknown"
        };
        if state == "missing" {
            gaps += 1;
            if uncertain && action.is_none() {
                state = "unknown";
            }
        }
        if !detail {
            continue;
        }
        let candidate = Checked {
            ep,
            action,
            ignored,
            muted,
            uncertain,
            state,
        };
        let k = (alias(name.clone()), *s, *e);
        if checked
            .get(&k)
            .is_none_or(|old| candidate.order() < old.order())
        {
            checked.insert(k, candidate);
        }
    }
    if !detail {
        return Ok((gaps, Value::Null));
    }
    let mut works: BTreeMap<Name, Work> = BTreeMap::new();
    for ((name, season, episode), row) in checked {
        let w = works.entry(name).or_default();
        w.muted |= row.muted;
        if w.seasons.last().is_none_or(|s| s.season != season) {
            w.seasons.push(Season {
                season,
                ..Default::default()
            });
        }
        let s = w.seasons.last_mut().expect("inserted season");
        s.ignored |= row.ignored;
        s.uncertain |= row.uncertain;
        match row.state {
            "present" => {
                s.present += 1;
                w.present += 1;
            }
            "missing" => {
                s.missing += 1;
                w.missing += 1;
            }
            "unknown" => s.unknown += 1,
            "upcoming" => {
                for target in [&mut s.upcoming, &mut w.upcoming] {
                    if target.is_none() || row.ep.air < *target {
                        *target = row.ep.air.clone();
                    }
                }
            }
            _ => {}
        }
        if row.state == "missing" || row.action.is_some() {
            s.details.push(json!({"episode":episode,"title":row.ep.title,"summary":row.ep.summary,"date":row.ep.air,"state":row.state,"action":row.action}));
        }
    }
    for r in sql_query(include_str!("report.sql"))
        .bind::<Text, _>(lib)
        .load::<Relation>(c)
        .await
        .map_err(offline)?
    {
        let w = works.entry(alias((r.series, r.year))).or_default();
        let related = json!({"id":r.id,"title":r.title,"relation":r.relation});
        if !w.related.contains(&related) {
            w.related.push(related);
        }
    }
    let mut out = Vec::new();
    for (name, mut w) in works {
        w.muted |= actions.contains_key(&(name.clone(), -1, 0));
        (w.series, w.year) = name;
        out.push(w);
    }
    out.sort_by_key(|w| std::cmp::Reverse(w.missing));
    Ok((gaps, json!(out)))
}
