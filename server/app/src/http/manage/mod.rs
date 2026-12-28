use crate::{monitoring::metrics, system::System};
use axum::{Json, Router, http::StatusCode, routing::get};
use events::{diagnose, export, read_events, release, retention, summary};
use library::{
    catalog_filters, collections_list, correct, cover, edit_collection, episodes, library, modify,
    prioritize,
};
use playback::{
    edit_segment, network_sample, playing, save_skip_defaults, segment_list, skip_defaults, stop,
};
use settings::{
    appearance_read, appearance_write, background_tasks, connections, directories, read_apprise,
    update_limit, write_apprise,
};
use std::sync::Arc;

mod events;
mod library;
mod playback;
mod settings;

pub(super) fn routes(system: Arc<System>) -> Router {
    Router::new()
        .route(
            "/manage/maintenance",
            get(super::maintenance::read).post(super::maintenance::write),
        )
        .route("/manage/apprise", get(read_apprise).post(write_apprise))
        .route(
            "/manage/background",
            get(background_tasks).post(update_limit),
        )
        .route(
            "/api/appearance",
            get(appearance_read).post(appearance_write),
        )
        .route(
            "/manage/segments/{id}",
            get(segment_list).post(edit_segment),
        )
        .route(
            "/manage/collections/{lib}",
            get(collections_list).post(edit_collection),
        )
        .route("/api/network-sample", get(network_sample))
        .route("/manage/connections", get(connections))
        .route("/manage/prioritize/{lib}", axum::routing::post(prioritize))
        .route("/manage/directories", get(directories))
        .route("/manage/playback", get(playing))
        .route("/manage/playback/{session}/stop", axum::routing::post(stop))
        .route("/manage/library/{library}", get(library).post(modify))
        .route("/manage/cover/{library}", get(cover))
        .route("/manage/events", get(read_events).post(retention))
        .route("/manage/events/export", get(export))
        .route("/manage/diagnostics", axum::routing::post(diagnose))
        .route("/manage/release", get(release))
        .route(
            "/manage/runtime",
            get(async || Json(metrics::runtime().await)),
        )
        .route("/manage/summary", get(summary))
        .route(
            "/manage/skip-defaults",
            get(skip_defaults).post(save_skip_defaults),
        )
        .route("/manage/catalog-filters/{library}", get(catalog_filters))
        .route("/manage/episodes/{library}", get(episodes).post(correct))
        .with_state(system)
}

fn bad_request(e: connectrpc::ConnectError) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, e.to_string())
}
