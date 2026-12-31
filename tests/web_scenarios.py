"""Run the real React views with controlled API responses in isolated Chrome."""

import os
from pathlib import Path

from playwright.sync_api import sync_playwright

from web_views import acquisition, catalog, episodes, files, inventory, library_tools, media
from web_views import overview, setup, subscription_tools, tasks, versions
from web_views import viewing, viewing_bookmarks, viewing_favorites, viewing_history, viewing_playlists
from web_views.harness import Scenario

CASES = (
    catalog.unavailable,
    setup.managed,
    files.file_actions,
    catalog.details,
    catalog.catalog_edit,
    catalog.catalog_detail_actions,
    catalog.catalog_filters,
    inventory.catalog_inventory,
    library_tools.library_search,
    library_tools.inventory,
    catalog.catalog_specials,
    catalog.files_and_reloads,
    files.pending_file_operation,
    files.deletion_checks,
    media.harvest,
    media.video_search,
    acquisition.subscription_pins,
    acquisition.download_filters,
    setup.preferences,
    setup.connection_and_schedule,
    overview.server_states,
    overview.library_artwork,
    overview.event_log,
    overview.log_history,
    media.captions,
    media.probe_and_versions,
    episodes.episode_report,
    versions.compare_versions,
    setup.validation,
    overview.playback,
    subscription_tools.schedule,
    subscription_tools.download_filters,
    tasks.scan_tasks,
    tasks.jobs,
    tasks.queue_paging,
    media.snapshots,
    overview.diagnostics,
    viewing.progress,
    viewing_history.history,
    viewing_bookmarks.bookmarks,
    viewing_favorites.favorites,
    viewing_playlists.playlists,
    setup.component_gallery,
)


def main():
    assets = Path(os.environ["MYMEDIA_WEB_DIR"]).resolve()
    report = Path(os.environ["MYMEDIA_WEB_COVERAGE"]) / "scenarios.json"
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="chrome", headless=True)
        try:
            ui = Scenario(browser.new_context().new_page(), assets)
            for case in CASES:
                case(ui)
                assert not ui.errors, ui.errors
                print(case.__name__, "OK", flush=True)
            ui.write_coverage(report)
        finally:
            browser.close()


if __name__ == "__main__":
    main()
