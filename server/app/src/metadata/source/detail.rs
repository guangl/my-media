use super::super::string;
use super::{Source, collector, fail, first, people, tmdb_image, wikidata};
use crate::db::Result;
use crate::metadata::harvest::providers::media::tvmaze::plain_summary;
use crate::providers::valid_id;
use connectrpc::ConnectError;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

pub(super) fn names(v: &Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i["name"].as_str().or_else(|| i.as_str()))
        .take(32)
        .collect::<Vec<_>>()
        .join("、")
}

impl Source {
    // Extended work responses can fail independently of the base endpoint.
    // Retry once with the same service, credentials, language and established ID.
    pub(super) async fn work_response(&self, path: &str, id: &str) -> Result<Arc<Value>> {
        // Some legacy primary responses omit their ID. An explicit conflicting
        // one must never be persisted, even if the next refresh would reject it.
        let consistent = |data: &Value| {
            let item = if self.name == "wikidata" {
                &data["entities"][id]
            } else {
                data
            };
            item.is_object()
                && item.get("missing").is_none()
                && item.get("id").is_none_or(|value| string(value) == id)
        };
        let error = match self.shared_checked(self.get(path), &consistent).await {
            Err(error) if Self::transient(&error) => error,
            result => return result,
        };
        let request = match self.name.as_str() {
            "tmdb" => self.get(&format!("/{}/{id}", self.kind)),
            "tvmaze" => self.get(&format!("/shows/{id}")),
            "wikidata" => self.wikidata_entities(id),
            _ => return Err(error),
        };
        let same_work = |data: &Value| {
            if self.name == "wikidata" {
                return wikidata::identified(data, id);
            }
            let key = if self.name == "tmdb" && self.kind == "movie" {
                "title"
            } else {
                "name"
            };
            string(&data["id"]) == id && data[key].as_str().is_some_and(|s| !s.trim().is_empty())
        };
        tokio::time::timeout(
            Duration::from_secs(5),
            self.shared_checked(request, &same_work),
        )
        .await
        .unwrap_or(Err(error))
    }

    pub(in crate::metadata) async fn detail(
        &self,
        id: &str,
        season: &str,
        episode: &str,
        group: &str,
    ) -> Result<Value> {
        if !valid_id(&self.name, id) {
            return Err(fail());
        }
        let path = match self.name.as_str() {
            "tmdb" => format!(
                "/{}/{id}?append_to_response=credits,external_ids,images,translations,alternative_titles,{}&include_image_language=null,en,zh,ja,ko",
                self.kind,
                if self.kind == "movie" {
                    "release_dates"
                } else {
                    "content_ratings"
                }
            ),
            "bangumi" => format!("/subjects/{id}"),
            "tvmaze" => format!("/shows/{id}?embed=cast"),
            _ => format!("/wiki/Special:EntityData/{id}.json"),
        };
        let v = self.work_response(&path, id).await?;
        if self.name == "wikidata" {
            let entity = &v["entities"][id];
            return wikidata::fields(entity, id, &self.lang);
        }
        let c = self.candidate(&v);
        let poster = match self.name.as_str() {
            "tmdb" => c.poster.replacen("/t/p/w500/", "/t/p/original/", 1),
            "bangumi" => first(&v["images"], &["large", "common", "medium"]),
            "tvmaze" => first(&v["image"], &["original", "medium"]),
            _ => c.poster,
        };
        let mut fields = json!({"title":c.title,"original":c.original,"date":first(&v,&["release_date","first_air_date","date","premiered"]),"summary":c.summary,"poster":poster,"genres":names(&v["genres"]),"status":v["status"],"ended":first(&v,&["last_air_date","ended"]),"mediaType":self.kind});
        match self.name.as_str() {
            "tmdb" => {
                collector::tmdb_work(&v, &mut fields, &self.lang, self.kind == "movie");
                if self.kind == "movie" && v.get("belongs_to_collection").is_some() {
                    fields["_setId"] = json!(string(&v["belongs_to_collection"]["id"]));
                    fields["_setMovie"] = json!(id);
                }
                fields["rating"] = v["vote_average"].clone();
                fields["votes"] = v["vote_count"].clone();
                fields["tmdbScore"] = fields["rating"].clone();
                fields["tmdbVotes"] = fields["votes"].clone();
                fields["gallery"] = json!(
                    v["images"]["backdrops"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|i| tmdb_image(&i["file_path"]))
                        .filter(|s| !s.is_empty() && s.len() <= 512)
                        .take(12)
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                let category = if self.kind == "movie" {
                    "release_dates"
                } else {
                    "content_ratings"
                };
                let ratings = v[category]["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|row| {
                        let region = string(&row["iso_3166_1"]);
                        let label = if self.kind == "movie" {
                            row["release_dates"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|d| string(&d["certification"]))
                                .find(|s| !s.is_empty())
                                .unwrap_or_default()
                        } else {
                            string(&row["rating"])
                        };
                        (!region.is_empty() && !label.is_empty())
                            .then(|| format!("{region} {label}"))
                    })
                    .take(12)
                    .collect::<Vec<_>>();
                fields["classification"] = json!(ratings.join(" · "));
                fields["_seasons"] = v["seasons"].clone();
                if group.is_empty()
                    && let Ok(n) = season.parse::<u32>()
                    && let Some(row) = v["seasons"]
                        .as_array()
                        .and_then(|rows| rows.iter().find(|s| s["season_number"] == n))
                {
                    fields["seasonPoster"] = json!(tmdb_image(&row["poster_path"]));
                    fields["seasonTitle"] = row["name"].clone();
                }
                let art = super::super::harvest::providers::media::tmdb::artwork;
                fields["landscape"] = json!(art(&v, "backdrops", &self.lang, true, "w1280"));
                if string(&fields["poster"]).is_empty() {
                    let posters = v["images"]["posters"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|p| p["file_path"].as_str().is_some_and(|s| s.starts_with('/')));
                    if let Some(best) = posters.max_by_key(|p| {
                        (
                            p["iso_639_1"] == self.lang.split('-').next().unwrap_or(""),
                            p["width"].as_u64().unwrap_or(0),
                        )
                    }) {
                        fields["poster"] =
                            json!(tmdb_image(&best["file_path"]).replace("/w500/", "/original/"));
                    } else if !string(&fields["seasonPoster"]).is_empty() {
                        fields["poster"] = fields["seasonPoster"].clone();
                    }
                }
                let country = names(&v["production_countries"]);
                fields["country"] = json!(if country.is_empty() {
                    names(&v["origin_country"])
                } else {
                    country
                });
                fields["language"] = v["original_language"].clone();
                fields["backdrop"] = json!(tmdb_image(&v["backdrop_path"]));
                if string(&fields["backdrop"]).is_empty() {
                    fields["backdrop"] = json!(
                        art(&v, "backdrops", &self.lang, false, "w1280").or_else(|| string(
                            &fields["gallery"]
                        )
                        .lines()
                        .next()
                        .map(str::to_owned))
                    );
                }
                fields["logo"] = json!(super::super::harvest::providers::media::tmdb::artwork(
                    &v, "logos", &self.lang, false, "w500"
                ));
                fields["companies"] = json!(names(&v["production_companies"]));
                fields["_credits"] = people::credits(&v["credits"]);
                fields["actors"] = json!(names(&v["credits"]["cast"]));
                fields["characters"] = json!(
                    v["credits"]["cast"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|i| i["character"].as_str())
                        .take(32)
                        .collect::<Vec<_>>()
                        .join("、")
                );
                fields["directors"] = json!(
                    v["credits"]["crew"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|i| i["job"] == "Director")
                        .filter_map(|i| i["name"].as_str())
                        .collect::<Vec<_>>()
                        .join("、")
                );
                fields["imdb"] = v["external_ids"]["imdb_id"].clone();
                fields["wikidata"] = v["external_ids"]["wikidata_id"].clone();
            }
            "bangumi" => {
                fields["rating"] = v["rating"]["score"].clone();
                fields["votes"] = v["rating"]["total"].clone();
                fields["bangumiScore"] = fields["rating"].clone();
                fields["bangumiVotes"] = fields["votes"].clone();
                fields["tags"] = json!(names(&v["tags"]));
                if let Ok(characters) = self.cast(id).await {
                    fields["characters"] = json!(names(&characters));
                    let voices = characters
                        .as_array()
                        .into_iter()
                        .flatten()
                        .flat_map(|c| c["actors"].as_array().into_iter().flatten())
                        .map(|a| string(&a["name"]))
                        .take(48)
                        .collect::<Vec<_>>();
                    fields["voices"] = json!(voices.join("、"));
                    fields["_credits"] = characters;
                }
            }
            _ => {
                fields["rating"] = v["rating"]["average"].clone();
                fields["country"] = v["network"]["country"]["name"].clone();
                fields["language"] = v["language"].clone();
                fields["imdb"] = v["externals"]["imdb"].clone();
                fields["actors"] = json!(
                    v["_embedded"]["cast"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|i| i["person"]["name"].as_str())
                        .take(32)
                        .collect::<Vec<_>>()
                        .join("、")
                );
            }
        }
        if string(&fields["title"]).is_empty() {
            return Err(fail());
        }
        if self.kind == "tv"
            && let (Ok(s), Ok(e)) = (season.parse::<u32>(), episode.parse::<u32>())
        {
            let ep = match self.name.as_str() {
                "tmdb" if !group.is_empty() => {
                    let groups = self
                        .shared(self.get(&format!("/tv/episode_group/{group}")))
                        .await?;
                    fields["_groups"] = groups["groups"].clone();
                    let season = groups["groups"]
                        .as_array()
                        .and_then(|a| a.iter().find(|g| g["order"] == s))
                        .ok_or_else(fail)?;
                    fields["seasonTitle"] = season["name"].clone();
                    season["episodes"]
                        .as_array()
                        .and_then(|a| {
                            a.iter()
                                .find(|v| v["order"].as_u64() == e.checked_sub(1).map(u64::from))
                        })
                        .cloned()
                        .ok_or_else(fail)?
                }
                "bangumi" => self.bangumi_episode(id, s, e).await?,
                _ => match self.batch_episode(id, s, e).await {
                    Some(row) => row,
                    None => {
                        let path = if self.name == "tmdb" {
                            format!(
                                "/tv/{id}/season/{s}/episode/{e}?append_to_response=translations"
                            )
                        } else {
                            format!("/shows/{id}/episodebynumber?season={s}&number={e}")
                        };
                        self.shared(self.get(&path))
                            .await
                            .map(|ep| (*ep).clone())
                            .map_err(|error| {
                                if error.code == connectrpc::ErrorCode::NotFound {
                                    ConnectError::not_found(format!(
                                        "未找到 S{s:02}E{e:02}（HTTP 404），请核对分季和集号"
                                    ))
                                } else {
                                    error
                                }
                            })?
                    }
                },
            };
            if self.name == "tmdb"
                && group.is_empty()
                && (ep.get("season_number").is_some_and(|n| n != s)
                    || ep.get("episode_number").is_some_and(|n| n != e))
            {
                return Err(fail());
            }
            fields["episodeAirDate"] = json!(first(&ep, &["air_date", "airdate"]));
            fields["episodeTitle"] = json!(if self.lang.starts_with("zh") {
                first(&ep, &["name_cn", "name"])
            } else {
                first(&ep, &["name", "name_cn"])
            });
            fields["episodeSummary"] = json!(first(&ep, &["overview", "desc", "summary"]));
            if self.name == "tmdb" {
                collector::tmdb_episode(&ep, &mut fields, &self.lang);
            } else if self.name == "tvmaze" {
                fields["episodeSummary"] = json!(plain_summary(&string(&fields["episodeSummary"])));
                if string(&v["id"]) == id
                    && ep["season"] == s
                    && ep["number"] == e
                    && ep["type"] == "regular"
                    && ep["_links"]["show"]
                        .get("href")
                        .is_none_or(|url| url == &format!("https://api.tvmaze.com/shows/{id}"))
                {
                    fields["_tvmazeEpisode"] = json!(true);
                }
            }
            fields["still"] = json!(tmdb_image(&ep["still_path"]));
        }
        Ok(fields)
    }
}
