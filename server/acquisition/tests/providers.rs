//! Exercise the provider library linked into the host. Its standalone unit tests
//! use the same cases. Keeping one instrumented instance avoids duplicate LLVM symbols.
macro_rules! provider_cases {
    ($module:ident, $($case:ident),+ $(,)?) => {
        mod $module {
            mod tests {
                $(#[test]
                fn $case(){mymedia_subscriptions::$module::tests::$case()})+
            }
        }
    };
}
provider_cases!(
    catalog,
    search_terms_preserve_cjk_numbers_and_reject_ambiguous_decimal_prefixes,
    wikidata_validates_classes_original_titles_year_and_english_match,
    wiki_search_filters_bad_references_and_handles_people_and_credits,
    direct_search_maps_tvmaze_wikidata_and_tmdb_excluding_adult_titles,
    anime_calendar_filters_bad_entries_and_handles_season_and_id_queries,
    anime_fallback_preserves_explicit_empty_seasons_and_encodes_search_path,
    discover_enforces_limits_and_private_media_and_supports_gateway_fixtures,
    discover_normalizes_queries_and_filters_decimal_series_by_exact_name,
    season_numbers_require_consistent_ids_and_exclude_specials,
    episode_lookup_rejects_wrong_identity_or_duplicate_numbers,
    tmdb_season_combines_fallback_detail_and_only_counts_closed_or_finale_seasons,
    tvmaze_season_uses_air_timestamp_before_date_and_obeys_series_end_date,
    tmdb_search_propagates_provider_outages,
    only_an_exact_unambiguous_original_can_create_a_subscription,
);
provider_cases!(
    anime,
    weekly_slots_keep_original_names_and_specific_episodes,
    weekly_slots_reject_invalid_ids_days_and_ratings,
    calendar_uses_current_response_without_reusing_previous_requests,
);
provider_cases!(
    network,
    rejects_private_reserved_and_mixed_dns_answers,
    rejects_rate_limits_redirects_oversized_and_invalid_content,
    tmdb_authorization_uses_the_configured_key_format,
    surfaces_client_configuration_and_transport_errors,
    public_reads_retry_transient_failures_once_and_stop_at_redirects,
    public_reads_distinguish_status_and_manifest_errors,
    runtime_translates_local_transport_failures,
);
provider_cases!(
    releases,
    season_zero_requires_one_explicit_special_and_its_own_subject_feed,
    special_keeps_subject_number_and_never_searches_the_main_series,
    special_markers_do_not_bypass_other_episode_filters,
    requires_one_complete_identified_episode_or_movie,
    filters_ranges_specials_links_and_automatic_resolution,
    applies_group_version_soft_preferences_and_subtitle_weights,
    rejects_sensitive_search_terms_and_malformed_index_responses,
    movies_and_series_use_the_same_public_torrents_index,
    retains_only_safe_unique_public_magnets_and_matching_provider_ids,
    retries_with_verified_wikidata_english_alias_only_when_empty,
    feed_requires_one_valid_magnet_and_consistent_display_name,
    private_detail_requires_matching_link_page_and_release_codes,
    private_source_modes_check_mount_and_reject_invalid_results,
    private_sources_retry_cold_results_and_skip_excluded_or_unsafe_rows,
    treats_special_markers_as_part_of_an_identified_movie_only,
    quality_aliases_are_bound_to_the_correct_subject_and_season,
    explicit_season_singles_never_trigger_pack_lookups,
    mikan_counts_only_distinct_valid_candidates,
    mikan_distinguishes_season_from_range_start,
    filters_aliases_and_bounds_the_number_of_queries,
    verified_alias_selects_just_the_requested_file_and_limits_pack_lookups,
    translates_pack_and_index_failures_without_leaking_transport_details,
    split_season_preserves_verified_feed_episode,
);
mod manifest {
    mod tests {
        #[test]
        fn generic_packs_require_explicit_seasons_even_when_anime_ranges_are_valid() {
            mymedia_subscriptions::season_packs::manifest::tests::generic_packs_require_explicit_seasons_even_when_anime_ranges_are_valid()
        }
        #[test]
        fn rejects_unbounded_or_unrelated_episode_ranges() {
            mymedia_subscriptions::season_packs::manifest::tests::rejects_unbounded_or_unrelated_episode_ranges()
        }
    }
}
mod support {
    #[test]
    fn isolates_nested_configuration_and_replies() {
        mymedia_subscriptions::support::isolates_nested_configuration_and_replies()
    }
}
