use super::{Checked, Key, Name};
use crate::db::{self, offline};
use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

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

// Catalog filters only need identifiers. Work on reconciled episodes so translated
// titles and conflicting guide rows have exactly the same precedence as the report.
pub(super) fn missing(checked: BTreeMap<Key, Checked>, include: bool) -> Value {
    let mut grouped: BTreeMap<Name, Vec<String>> = BTreeMap::new();
    for ((name, season, episode), row) in checked {
        if row.state == "missing" && season >= 0 && episode >= 0 {
            grouped
                .entry(name)
                .or_default()
                .push(format!("S{season:02}E{episode:02}"));
        }
    }
    let mut works: Vec<_> = grouped.into_iter().collect();
    works.sort_by_key(|(_, episodes)| std::cmp::Reverse(episodes.len()));
    let works: Vec<_> = works.into_iter().map(|((series,year), episodes)|
        json!({"series": series, "year": year, "episodes": episodes.join("、")})
    ).collect();
    json!({"include":include,"works":works})
}

pub(super) async fn full(
    c: &mut AsyncPgConnection,
    lib: &str,
    checked: BTreeMap<Key, Checked>,
    alias: impl Fn(Name) -> Name,
    actions: &HashMap<Key, String>,
) -> db::Result<Value> {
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
    for r in sql_query(include_str!("../report.sql"))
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
    Ok(json!(out))
}
