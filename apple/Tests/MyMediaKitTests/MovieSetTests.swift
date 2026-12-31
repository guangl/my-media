import Foundation
import MyMediaAPI
import SwiftUI
import Testing

@testable import MyMediaKit

private func movieReport() throws -> MovieSets {
  let data = """
    {"collapsed":true,"groups":[
      {"id":"tmdb:9","title":"海与天空","poster":"","backdrop":"","summary":"三部曲",
       "hidden":false,"custom":true,"owned":2,"missing":1,"items":[
        {"key":"c","title":"归途","date":"2020","future":false,"versions":[
          {"id":"c","path":"Return.mp4","playable":true},
          {"id":"c2","path":"Return.4K.mp4","playable":true}]},
        {"key":"b","poster":"https://image.tmdb.org/t/p/w500/demo.jpg",
         "title":"远航","date":"2015","future":false,"versions":[]},
        {"key":"a","title":"初见","date":"2010","future":false,"versions":[
          {"id":"a","path":"First.mp4","playable":false},
          {"id":"a2","path":"First.HD.mp4","playable":true}]}
       ]},
      {"id":"manual:1","title":"旧合集","poster":"","backdrop":"","summary":"",
       "hidden":true,"custom":false,"owned":1,"missing":0,"items":[
        {"key":"d","title":"单片","date":"","future":false,"versions":[
          {"id":"d","path":"Solo.mp4","playable":true}]}]}
    ]}
    """
  return try JSONDecoder().decode(MovieSets.self, from: Data(data.utf8))
}

private func movie(_ id: String) -> Clip {
  var clip = Clip()
  clip.id = id
  clip.playable = true
  clip.libraryKind = "movie"
  return clip
}

private func numberedMovie(_ id: String) -> Clip {
  var clip = movie(id)
  clip.provider = "av"
  clip.externalID = "ABC-001"
  clip.fields = [
    .with {
      $0.key = "actors"
      $0.value = "甲、乙、丙、丁"
    },
    .with {
      $0.key = "actresses"
      $0.value = "甲、乙"
    },
    .with {
      $0.key = "directors"
      $0.value = "戊"
    },
    .with {
      $0.key = "date"
      $0.value = "2026-01-01"
    },
  ]
  return clip
}

@Test func movieSetWallPreservesIndependentFilmsAcrossPages() throws {
  let sets = try movieReport()
  #expect(sets.visible.count == 1)
  #expect(sets.visible.first?.coverIDs == ["c", "a2"])
  let clips = ["a", "a2", "c", "c2", "d"].map(movie)
  #expect(sets.wall(clips, merge: false).clips == clips)
  let first = sets.wall(Array(clips.prefix(2)), merge: true)
  let second = sets.wall(Array(clips.suffix(3)), merge: true)
  #expect(first.count == 0)
  #expect(second.count == 2)
  #expect(second.groups.map(\.id) == ["tmdb:9"])
  #expect(second.clips.map(\.id) == ["d"])
  #expect(MovieSet.artwork("https://image.tmdb.org/p.jpg") != nil)
  #expect(MovieSet.artwork("https://image.tmdb.org.example.org/p.jpg") == nil)
}

@Test @MainActor func movieSetPlaysOneVersionPerFilmWithoutChangingPlaylists() throws {
  let sets = try movieReport()
  let group = try #require(sets.visible.first)
  let clips = ["a", "a2", "c", "c2", "d"].map(movie)
  let available = Dictionary(uniqueKeysWithValues: clips.map { ($0.id, $0) })
  let queue = group.queue(available)
  #expect(group.releaseOrder(available).map(\.key) == ["c", "b", "a"])
  #expect(queue.map(\.id) == ["a2", "c"])
  #expect(group.queue(["a2": movie("a2")]).map(\.id) == ["a2"])
  #expect(group.items.map(\.status) == ["已收录", "缺失", "已收录"])
  let screen = PlayerScreen(
    client: PlaybackClient(address: "file:///offline"), clip: queue[0], episodes: queue,
    mode: "auto", movieSet: true)
  #expect(screen.playlistID.isEmpty)
  #expect(screen.neighbor(1)?.id == "c")
  #expect(screen.neighbor(-1) == nil)
}

#if os(macOS)
  @Test @MainActor func movieSetViews() async throws {
    let sets = try movieReport()
    let groups = sets.visible
    let client = PlaybackClient(address: "file:///offline")
    try await render(NavigationStack { MovieSetDirectory(client: client, groups: groups) })
    let group = try #require(groups.first)
    try await render(
      NavigationStack {
        MovieSetMenu(client: client, sets: sets, key: UUID().uuidString, override: .constant(nil))
      })
    try await render(NavigationStack { MovieSetView(client: client, group: group) })
    var watched = numberedMovie("c")
    watched.progress.watched = true
    var watching = movie("a2")
    watching.progress.position = 900
    watching.progress.duration = 3600
    try await render(
      NavigationStack {
        MovieSetContent(
          client: client, group: group, clips: ["c": watched, "a2": watching], failed: false,
          retry: {})
      }.background(Color(nsColor: .windowBackgroundColor)),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_MOVIE_SET_SNAPSHOT"])
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_PEOPLE_URL"] != nil))
  @MainActor func livePersonDirectoryMovieSets() async throws {
    let address = try #require(ProcessInfo.processInfo.environment["MYMEDIA_PEOPLE_URL"])
    let client = PlaybackClient(address: address)
    let response = try await SystemRPC(address).listLibraries(request: .init())
    let library = try #require(response.libraries.first { $0.kind == "movie" })
    let sets = try await client.movieSets(library.id)
    let group = try #require(sets.visible.first)
    #expect(group.libraryId == library.id)
    let subscriptions = try await SubscriptionService(address: address).collection(group)
    #expect(subscriptions.remaining(in: group) == ["tmdb:3"])
    try await render(
      NavigationStack { MovieSetView(client: client, group: group) }
        .background(Color(nsColor: .windowBackgroundColor)),
      snapshot: ProcessInfo.processInfo.environment["MYMEDIA_MOVIE_SET_LIVE_SNAPSHOT"])
    #expect(group.owned == 2 && group.missing == 1)
    #expect(group.summary == "海与天空")
    #expect(group.items.suffix(2).map(\.status) == ["未上映", "日期待定"])
    let ids = group.items.flatMap(\.versions).map(\.id)
    let clips = try await client.clips(ids)
    let queue = group.queue(
      Dictionary(uniqueKeysWithValues: clips.map { ($0.id, $0) }))
    #expect(queue.map(\.externalID) == ["1", "2"])
  }
#endif

@Test @MainActor func movieSetPosterMetadata() throws {
  let group = try #require(try movieReport().visible.first)
  #expect(group.items[1].poster == "https://image.tmdb.org/t/p/w500/demo.jpg")
  let json = #"{"key":"demo","title":"ABC-001 海岸","date":"","future":false,"versions":[]}"#
  let film = try JSONDecoder().decode(MovieSet.Film.self, from: Data(json.utf8))
  var clip = numberedMovie("demo")
  let info = film.caption(clip)
  #expect(info.code == "ABC-001")
  #expect(info.name == "海岸")
  #expect(info.date == "2026-01-01")
  #expect(info.people == "甲、乙")
  #expect(info.help == "ABC-001 海岸\n甲、乙")
  #expect(group.items[0].caption(clip).code == "ABC-001")
  #expect(group.items[0].caption(clip).name == "归途")
  #expect(film.caption(nil).name == "ABC-001 海岸")

  clip.fields.removeAll { $0.key == "actresses" }
  #expect(film.caption(clip).people.isEmpty)
  #expect(film.caption(clip).help == "ABC-001 海岸")
  clip.provider = "tmdb"
  #expect(film.caption(clip).people == "甲、乙、丙、丁")
  clip.fields.removeAll { $0.key == "actors" }
  #expect(film.caption(clip).people == "导演 戊")
  clip.provider = "av"
  #expect(film.caption(clip).people.isEmpty)
}

@Test func movieSetUnknownDatesFollowDatedFilms() throws {
  let json = """
    {"id":"manual:1","title":"合集","poster":"","backdrop":"","summary":"",
     "hidden":false,"custom":true,"owned":1,"missing":3,"items":[
     {"key":"c","title":"丙","date":"","future":false,"versions":[
       {"id":"c","path":"C.mp4","playable":true}]},
     {"key":"x","title":"未知","date":"","future":false,"versions":[]},
     {"key":"b","title":"乙","date":"2026-01-09","future":false,"versions":[]},
     {"key":"a","title":"甲","date":"2026-01-09","future":false,"versions":[]}]}
    """
  let group = try JSONDecoder().decode(MovieSet.self, from: Data(json.utf8))
  let clips = ["c": numberedMovie("c")]
  #expect(group.releaseOrder(clips).map(\.key) == ["a", "b", "c", "x"])
}

@Test func movieSetSubscribesOnlySelectedMissingMovies() async throws {
  var group = try #require(try movieReport().visible.first)
  group.libraryId = "test-library"
  let transport = SubscriptionTransport { request in
    let body = try #require(request.httpBody)
    let payload = try #require(JSONSerialization.jsonObject(with: body) as? [String: Any])
    #expect(request.url?.path == "/api/subscriptions/collection")
    #expect(payload["libraryId"] as? String == "test-library")
    #expect(payload["groupId"] as? String == "tmdb:9")
    #expect(payload["keys"] as? [String] == ["b"])
    #expect(payload["show"] == nil)
    let data = Data(
      #"{"states":{"b":"下载中"},"added":1,"failed":[],"live":true,"preview":false}"#.utf8)
    let url = try #require(request.url)
    let response = try #require(
      HTTPURLResponse(
        url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
    return (data, response)
  }
  let previous = MovieSetSubscriptions(
    states: ["a": "缺失", "b": "缺失", "c": "已暂停"], added: 0, failed: ["b"], live: true, preview: false)
  #expect(previous.remaining(in: group) == ["b"])
  #expect(previous.feedback(in: group).contains("远航"))
  let service = SubscriptionService(address: "http://127.0.0.1", transport: transport)
  let result = try await service.collection(group, keys: previous.remaining(in: group))
  #expect(result.remaining(in: group).isEmpty)
  #expect(result.states["b"] == "下载中")
}

@Test func movieOpenedDirectlyKeepsItsSelectedVersionAndReleasePosition() throws {
  let sets = try movieReport()
  let group = try #require(sets.containing("c2"))
  #expect(sets.containing("d") == nil)
  #expect(sets.containing("unknown") == nil)
  let clips = ["a2": movie("a2"), "c": movie("c")]
  #expect(group.queue(clips, current: movie("c2")).map(\.id) == ["a2", "c2"])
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
  clip.fields = [
    .with {
      $0.key = "title"
      $0.value = "元数据片名"
    }
  ]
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
