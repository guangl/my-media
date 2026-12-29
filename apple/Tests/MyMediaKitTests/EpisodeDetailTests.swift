import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

@Test func episodeStripKeepsSelectedVersionAndDistinguishesUnnumberedItems() {
  var unavailable = Clip()
  unavailable.id = "old"
  unavailable.season = "1"
  unavailable.episode = "3"
  var available = unavailable
  available.id = "available"
  available.playable = true
  var selected = available
  selected.id = "selected"
  var bonus = available
  bonus.id = "bonus"
  bonus.episode = ""
  var trailer = bonus
  trailer.id = "trailer"
  let group = EpisodeSection(id: "1", items: [unavailable, available, selected, bonus, trailer])
  #expect(group.title == "第 1 季")
  #expect(group.representatives(currentID: "other") == [available, bonus, trailer])
  #expect(group.representatives(currentID: selected.id) == [selected, bonus, trailer])
  #expect(EpisodeSection(id: "0", items: []).title == "特别篇")
  #expect(selected.detailPlayTitle(position: nil) == "播放 第 3 集")
  #expect(selected.detailPlayTitle(position: 823) == "继续播放 第 3 集 · 13:43")
  #expect(bonus.detailPlayTitle(position: 3720) == "继续播放 · 01:02:00")
}

@Test func completedEpisodeDoesNotSkipMissingEpisodesOrInaccessibleFiles() {
  var clip = Clip()
  clip.id = "1"
  clip.season = "1"
  clip.episode = "1"
  clip.playable = true
  clip.technical = "mp4 · H264 / AAC · 1440.0 秒"
  #expect(clip.episodeDuration == "24 分钟")
  var next = clip
  next.id = "2"
  next.episode = "2"
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == clip)
  clip.progress.watched = true
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == next)
  next.playable = false
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == clip)
  next.playable = true
  next.episode = "3"
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == clip)
  next.season = "2"
  next.episode = "1"
  #expect(EpisodeSection.destination(after: clip, in: [clip, next]) == next)
}

private func sampleEpisodes() -> [Clip] {
  let library = UUID().uuidString
  return (1...36).map { number in
    var item = Clip()
    item.id = UUID().uuidString
    item.libraryID = library
    item.series = "潮汐来信"
    item.workKey = "series"
    item.title = item.series
    item.season = number == 36 ? "2" : "1"
    item.episode = number == 36 ? "1" : String(number)
    item.path = "episode-\(number).mkv"
    item.playable = number != 2
    item.reason = item.playable ? "" : "等待入库"
    item.progress.watched = number == 1
    item.progress.position = number == 3 ? 150 : 0
    item.progress.duration = 1500
    item.fields = [
      ("directors", "导演"), ("actors", "演员"), ("rating", "9.1"), ("summary", "剧情简介"),
      ("episodeSummary", "分集简介"), ("episodeTitle", number == 1 ? "灯塔" : ""),
      ("genres", "奇幻"), ("still", "/images/still.jpg"),
    ].map { key, value in
      .with {
        $0.key = key
        $0.value = value
      }
    }
    return item
  }
}

@Test func exactSeriesPreservesRecentVersionAcrossPages() async throws {
  let rows = sampleEpisodes()
  var recent = rows[2]
  recent.progress.itemID = rows[0].id
  var other = rows[3]
  other.workKey = "different year"
  let result = try await EpisodeSection.load(library: recent.libraryID, clip: recent) { request in
    #expect(request.sort == "last_watch_desc" && request.exactSeries == recent.series)
    #expect(request.includeProgress && request.skipStats)
    var response = Mymedia_V1_CatalogResponse()
    if request.after.isEmpty {
      response.items = [recent, other]
      response.next = "second"
    } else {
      #expect(request.after == "second")
      response.items = [recent, rows[35], rows[0]]
    }
    return response
  }
  #expect(result.rows == [rows[0], recent, rows[35]])
  #expect(result.last == rows[0])
}

#if os(macOS)
  @MainActor @Test func detailPanelsAndEpisodeRailsRenderWithoutServer() async throws {
    let rows = sampleEpisodes()
    let client = PlaybackClient(address: "file:///isolated-" + UUID().uuidString)
    for item in [rows[1], rows[2]] {
      try await render(
        NavigationStack {
          ClipDetail(
            client: client, library: item.libraryID, clip: item, episodes: rows)
        })
    }
    try await render(
      DetailHero(
        client: client, item: rows[2], episodes: rows, position: 150, play: { _ in },
        controls: { EmptyView() }))
  }
#endif

@Test func detailUsesNumberedEpisodesAndOnlyAvailableRatings() {
  var episode = sampleEpisodes()[0]
  #expect(episode.episodeCaption == "1. 灯塔")
  #expect(sampleEpisodes()[1].episodeCaption == "第 2 集")
  episode.fields.append(
    .with {
      $0.key = "classification"
      $0.value = "BR 14 · US TV-14"
    })
  #expect(!episode.productionNotes.joined().contains("TV-14"))
  #expect(episode.detailMetadata == "25 分钟")
  episode.provider = "tmdb"
  episode.fields.append(
    .with {
      $0.key = "tmdbScore"
      $0.value = "9.1"
    })
  episode.fields.append(
    .with {
      $0.key = "imdbScore"
      $0.value = "7.3"
    })
  #expect(episode.detailScores.map(\.source) == ["TMDB", "IMDb"])
  #expect(episode.detailScores.map(\.value) == ["9.1", "7.3"])
  #expect(Clip().detailScores.isEmpty)
  #expect(Clip().detailMetadata.isEmpty)
}

@Test func productionNotesSkipMissingAndRepeatedTitles() {
  var episode = sampleEpisodes()[0]
  #expect(episode.productionNotes.isEmpty)
  let title = episode.series
  let fields = [("original", title), ("country", "日本"), ("companies", "工作室")]
  episode.fields += fields.map { key, value in
    .with {
      $0.key = key
      $0.value = value
    }
  }
  #expect(episode.productionNotes == ["日本", "制作  工作室"])
}

@Test func movieDetailsPreferTheEditedTitleAndFormatFileProperties() {
  var clip = Clip()
  clip.provider = "tmdb"
  clip.series = "超辉夜姬!"
  clip.path = "/media/电影/超辉夜姬！.mkv"
  clip.title = "超时空辉夜姬！"
  clip.technical = "matroska,webm · hevc / eac3 · 8523.2 秒 · 4k"
  #expect(clip.detailWorkTitle == "超时空辉夜姬！")
  #expect(clip.series == "超辉夜姬!")
  #expect(clip.technicalSummary == "MKV · HEVC / EAC3 · 2:22:03 · 4K")
  #expect(clip.technical.contains("8523.2 秒"))
  clip.measuredSeconds = 3600
  #expect(clip.technicalSummary == "MKV · HEVC / EAC3 · 1:00:00 · 4K")
  clip.fields = [.with { $0.key = "title"; $0.value = "元数据片名" }]
  #expect(clip.detailWorkTitle == "元数据片名")
  clip.provider = "av"
  #expect(clip.detailWorkTitle == clip.series)
}

@Test func legacyFilePropertiesKeepWarningsAndHandleInvalidDurations() {
  var clip = Clip()
  clip.technical = "mp4 · h264 / aac · 65.9s · hdr10+ · 外挂字幕异常"
  #expect(clip.technicalSummary == "MP4 · H264 / AAC · 0:01:05 · HDR10+ · 外挂字幕异常")
  clip.technical = "flac · nan 秒 · 0 秒"
  #expect(clip.technicalSummary == "FLAC")
  clip.technical = "matroska,webm · av1 / opus"
  #expect(clip.technicalSummary == "MATROSKA,WEBM · AV1 / OPUS")
}

@Test func episodeMetadataUsesAirDateAndScannedQualityBeforePlayback() {
  var clip = Clip()
  clip.technical = "mp4 · h264 / aac · 1435.8 秒 · 1080p"
  clip.fields = [
    ("date", "2026-10-07"), ("episodeAirDate", "2026-12-16"),
    ("genres", "动画、喜剧"), ("tags", "动画,2026年10月,1920×1080,奇幻,1080p"),
  ].map { key, value in
    .with {
      $0.key = key
      $0.value = value
    }
  }
  #expect(clip.detailMetadata == "24 分钟  ·  2026年12月16日  ·  1080p")
  #expect(clip.detailTags == "动画、喜剧、奇幻")
  clip.fields.removeAll { $0.key == "episodeAirDate" }
  clip.technical = "HEVC · 3840 × 2160"
  #expect(clip.detailMetadata == "2026年10月7日  ·  2160p")
}

@Test func detailUsesSelectedEpisodeAndMeasuredRuntime() {
  var item = sampleEpisodes()[0]
  item.technical = "1420.032 秒 · 1080p"
  #expect(item.episodeDuration == "24 分钟")
  #expect(item.detailEpisodeTitle == "第 1 季 · 第 1 集 - 灯塔")
  #expect(sampleEpisodes()[1].detailEpisodeTitle == "第 1 季 · 第 2 集")
  #expect(Clip().detailEpisodeTitle.isEmpty)
  var first = item
  first.id = "a"
  first.title = "甲"
  first.series = first.title
  first.fields.removeAll()
  var second = item
  second.id = "b"
  second.title = "乙"
  second.series = second.title
  #expect(Clip.relatedWorks([first, second, item], excluding: item).map(\.id) == ["b", "a"])
}

@Test func bulkMarkUpdatesWholeSeasonImmediately() {
  let rows = sampleEpisodes()
  let season = DetailPlayback.marking(rows, target: rows[0], scope: "season", watched: true)
  #expect(season[0].progress.watched && season[0].progress.position == 0)
  #expect(season[35] == rows[35])
  let all = DetailPlayback.marking(rows, target: rows[0], scope: "series", watched: true)
  #expect(all.allSatisfy { $0.progress.watched && $0.progress.position == 0 })
  let reset = DetailPlayback.marking(all, target: rows[0], scope: "series", watched: false)
  #expect(!reset.contains { $0.progress.watched })
}

@Test @MainActor func posterReflectsPendingMarkAndRejectsStaleCompletion() {
  let changes = ViewingChanges()
  let rows = sampleEpisodes()
  let clip = rows[0]
  let summary = WorkSummary(
    seasons: 2, episodes: 36, specials: 0, watched: 1, missing: 0, upcoming: nil, fresh: false,
    versions: 1)
  let old = changes.stage("nas", target: clip, rows: rows, scope: "series", watched: true)
  changes.confirm("nas", items: rows, summaries: [clip.id: summary])
  #expect(changes.summary("nas", rows[35], summary)?.watched == 36)
  #expect(changes.summary("other", clip, summary)?.watched == 1)
  let current = changes.stage("nas", target: clip, rows: rows, scope: "series", watched: false)
  changes.finish("nas", target: clip, id: old, success: false)
  #expect(changes.summary("nas", clip, summary)?.watched == 0)
  changes.finish("nas", target: clip, id: current, success: false)
  #expect(changes.summary("nas", clip, summary)?.watched == 1)
}

@Test @MainActor func failedMarkRestoresFeaturedEpisodeProgress() async throws {
  let rows = sampleEpisodes()
  let clip = rows[2]
  let client = PlaybackClient(address: "file:///offline/" + UUID().uuidString)
  let detail = ClipDetail(client: client, library: clip.libraryID, clip: clip, episodes: rows)
  let changes = ViewingChanges.shared
  let other = UUID().uuidString
  let before = changes.revision(client.address)
  detail.mark("series", true)
  #expect(changes.status(client.address, clip, nil) == .finished)
  for _ in 0..<100 where changes.revision(client.address) == before {
    try await Task.sleep(for: .milliseconds(10))
  }
  #expect(changes.revision(client.address) > before)
  #expect(changes.revision(other) == 0)
  #expect(changes.status(client.address, clip, nil) != .finished)
  let restored = RecentEpisodes.shared.read(client, library: clip.libraryID, clip: clip)
  #expect(restored == rows)
}

@Test @MainActor func featuredCacheEvictsOldestAndRejectsOversizedSeries() {
  let cache = RecentEpisodes()
  let client = PlaybackClient(address: "file:///offline")
  var rows = sampleEpisodes()
  for index in rows.indices { rows[index].workKey = rows[index].id }
  for clip in rows.prefix(9) {
    cache.remember([clip], client: client, library: clip.libraryID, clip: clip)
  }
  let first = rows[0]
  let last = rows[8]
  #expect(cache.read(client, library: first.libraryID, clip: first).isEmpty)
  let longSeries = Array(repeating: last, count: 416)
  cache.remember(longSeries, client: client, library: last.libraryID, clip: last)
  #expect(cache.read(client, library: rows[1].libraryID, clip: rows[1]) == [rows[1]])
  cache.remember(
    Array(repeating: last, count: 501), client: client, library: last.libraryID, clip: last)
  #expect(cache.read(client, library: last.libraryID, clip: last) == longSeries)
  for clip in rows.prefix(4) {
    cache.remember(
      Array(repeating: clip, count: 500), client: client, library: clip.libraryID, clip: clip)
  }
  #expect(cache.read(client, library: last.libraryID, clip: last).isEmpty)
  for clip in rows.prefix(4) {
    #expect(cache.read(client, library: clip.libraryID, clip: clip).count == 500)
  }
}

@Test func episodeWindowsPrefetchFourFromEitherEdgeAndRejectStaleResults() {
  let series = sampleEpisodes()
  var rows = Array(series[12..<24])
  let request = EpisodeWindow.request(library: rows[0].libraryID, clip: rows[0], anchor: "recent")
  #expect(request.episodeAnchor == "recent" && request.episodeWork == "series")
  #expect(request.episodeIndex && request.displayOnly && request.includeProgress)
  var window = EpisodeWindow(previous: "start:a", following: "start:c")
  #expect(window.prefetch(rows[3].id, in: rows) == "start:a")
  #expect(window.prefetch(rows[4].id, in: rows).isEmpty)
  #expect(window.prefetch(rows[7].id, in: rows).isEmpty)
  #expect(window.prefetch(rows[8].id, in: rows) == "start:c")
  var alternate = rows[9]
  alternate.id = UUID().uuidString
  var versions = rows
  versions.insert(alternate, at: 9)
  #expect(window.prefetch(rows[8].id, in: versions) == "start:c")
  let next = EpisodeWindow.Page.with { $0.items = Array(series.suffix(12)) }
  window.extend(next, at: "start:c", rows: &rows)
  window.extend(next, at: "start:c", rows: &rows)
  #expect(rows.count == 24 && window.following.isEmpty)
  let earlier = EpisodeWindow.Page.with { $0.items = Array(series.prefix(13)) }
  window.extend(earlier, at: "start:a", rows: &rows)
  #expect(rows == series && window.previous.isEmpty)
  #expect(window.prefetch(series[0].id, in: rows).isEmpty)
  let states = EpisodeWatchStates(
    Array(series[12..<24]), current: series[15], watched: false,
    totals: [
      .with {
        $0.season = "1"
        $0.count = 35
        $0.watched = 1
      },
      .with {
        $0.season = "2"
        $0.count = 1
      },
    ])
  #expect(states.season == [true, false] && states.series == [true, false])
}

@Test func finaleFillsShortSeasonBeforeScrollingWithoutPagingThroughLongSeasons() {
  let rows = Array(sampleEpisodes().prefix(12))
  var page = EpisodeWindow.Page()
  page.items = Array(rows.suffix(5))
  page.episodeRecent = rows[11].id
  page.episodeSeasons = [
    .with {
      $0.season = rows[11].season
      $0.firstID = rows[0].id
      $0.count = 12
    }
  ]
  let start = "start:" + rows[0].id
  #expect(EpisodeWindow.seasonStart(page, anchor: "recent") == start)
  #expect(EpisodeWindow.seasonStart(page, anchor: rows[11].id) == start)
  #expect(EpisodeWindow.seasonStart(page, anchor: start) == nil)
  page.episodeSeasons[0].count = 120
  #expect(EpisodeWindow.seasonStart(page, anchor: "recent") == nil)
  page.episodeSeasons[0].count = 12
  page.items = rows
  #expect(EpisodeWindow.seasonStart(page, anchor: "recent") == nil)
}

@Test @MainActor func seasonChangeRequiresMatchingDetailAndPreservesFreshProgress() async throws {
  let cache = DetailFields()
  var index = Clip()
  index.id = "second-season"
  index.season = "2"
  index.episode = "1"
  index.revision = "10"
  var detail = index
  detail.fields = [
    .with {
      $0.key = "logo"
      $0.value = "poster"
    }
  ]
  let first = try await cache.selection(index, server: "local") { detail }
  #expect(first.detail("logo") == "poster")
  index.progress.position = 497
  let again = try await cache.selection(index, server: "local") { nil }
  #expect(again.detail("logo") == "poster")
  #expect(again.progress.position == 497)
  index.revision = "11"
  await #expect(throws: URLError.self) {
    try await cache.selection(index, server: "local") { detail }
  }
  await #expect(throws: URLError.self) {
    try await cache.selection(index, server: "local") { nil }
  }
}

@Test func catalogAndShelfPreferStructuredMediaOverLegacySummary() {
  var clip = Clip()
  clip.technical = "4K HDR · 60 秒"
  clip.measuredSeconds = 1435
  clip.videoResolution = "1080p"
  clip.videoCodec = "hevc"
  clip.dynamicRange = "Dolby Vision"
  #expect(clip.qualityBadges == ["1080P", "DOLBY VISION"])
  #expect(clip.shelfQuality == "HD DV")
  #expect(clip.detailMetadata == "24 分钟  ·  1080p")
  clip.dynamicRange = ""
  #expect(clip.shelfQuality == "HD")
  clip.technical = ""
  #expect(clip.qualityBadges == ["1080P"])
}
