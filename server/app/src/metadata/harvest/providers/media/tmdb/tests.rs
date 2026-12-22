// Adapted for MyMedia from guangl/collect-metadata 4552833 (Apache-2.0).
use super::{candidate, fields};
use crate::metadata::harvest::providers::media::MediaKind;
use serde_json::json;
#[test]
fn separates_localized_landscape_from_clean_background_and_keeps_png_logos() {
    let data = json!({"original_language":"ja","images":{
        "backdrops":[
            {"file_path":"/background.jpg","width":1920,"aspect_ratio":1.78,"iso_639_1":null},
            {"file_path":"/landscape.jpg","width":1920,"aspect_ratio":1.78,"iso_639_1":"ja"}],
        "logos":[{"file_path":"/text.svg","width":800,"iso_639_1":"zh"},
            {"file_path":"/text.png","width":800,"iso_639_1":"ja"}]
    }});
    let result = fields(MediaKind::Series, 100, &data, "zh-CN");
    assert_eq!(
        result["backdrop_url"],
        "https://image.tmdb.org/t/p/w1280/background.jpg"
    );
    assert_eq!(
        result["landscape_url"],
        "https://image.tmdb.org/t/p/w1280/landscape.jpg"
    );
    assert_eq!(
        result["logo_url"],
        "https://image.tmdb.org/t/p/w500/text.png"
    );
}

#[test]
fn maps_tmdb_movies_and_series_without_confusing_localized_and_original_fields() {
    let movie = json!({
        "id": 496243, "title": "寄生虫", "original_title": "기생충", "original_language": "ko",
        "release_date": "2019-05-30", "poster_path": "/test.jpg",
        "credits": {"crew": [{"job": "Director", "name": "Bong Joon Ho"}]},
        "external_ids": {"imdb_id": "tt6751668"}, "vote_average": 8.5, "vote_count": 10,
        "translations": {"translations": [{"iso_639_1":"ko","data":{"overview":"원문"}}]},
        "release_dates": {"results": [{"iso_3166_1":"CN","release_dates":[{"certification":"R"}]}]},
        "videos":{"results":[
            {"type":"Trailer","key":"unofficial","site":"YouTube","official":false},
            {"type":"Trailer","key":"official","site":"YouTube","official":true},
            {"type":"Behind the Scenes","key":"12345","site":"Vimeo"},
            {"type":"Trailer","key":"x?y","site":"YouTube"}
        ]}
    });
    let hit = candidate(MediaKind::Movie, &movie).unwrap();
    assert_eq!(hit.match_titles, ["寄生虫", "기생충"]);
    assert_eq!(hit.original_languages, ["ko"]);
    assert_eq!(hit.year, Some(2019));
    let movie_fields = fields(MediaKind::Movie, 496243, &movie, "zh-CN");
    assert_eq!(movie_fields["imdb_id"], "tt6751668");
    assert_eq!(movie_fields["description_original"], "원문");
    assert_eq!(movie_fields["official_rating"], "R");
    assert_eq!(
        movie_fields["trailer_url"],
        "https://www.youtube.com/watch?v=official"
    );
    assert_eq!(movie_fields["videos"].as_array().unwrap().len(), 3);
    assert_eq!(movie_fields["directors"][0], "Bong Joon Ho");
    assert_eq!(
        movie_fields["cover_url"],
        "https://image.tmdb.org/t/p/original/test.jpg"
    );

    let show = json!({
        "name": "暗黑", "original_language": "de", "number_of_seasons": 3,
        "first_air_date": "2017-12-01", "in_production": false, "last_air_date": "2020-06-27",
        "season_details": [{"season_number": 0, "episodes": [{"season_number":0,"episode_number":1,"name":"Special"}]}]
    });
    let show_fields = fields(MediaKind::Series, 70523, &show, "zh-CN");
    assert_eq!(show_fields["original_languages"][0], "de");
    assert_eq!(show_fields["end_date"], "2020-06-27");
    assert_eq!(show_fields["episodes"][0]["season"], 0);
    assert_eq!(
        show_fields["episodes"][0]["url"],
        "https://www.themoviedb.org/tv/70523/season/0/episode/1"
    );
}

#[test]
fn skips_unrelated_english_logo() {
    let data = json!({"original_language":"ja","images":{"logos":[{"file_path":"/en.png","width":800,"iso_639_1":"en"}]}});
    assert!(!fields(MediaKind::Movie, 100, &data, "zh-CN").contains_key("logo_url"));
}
