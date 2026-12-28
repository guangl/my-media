import Foundation
import Testing

@testable import MyMediaKit

#if os(macOS)
  import AppKit
  import SwiftUI
#endif

private func mediaSnapshot() throws -> SubscriptionSnapshot {
  let json = """
    {
      "items": [
        {"id":"s2","title":"灯塔 第 2 季","image":"","kind":"series",
         "typeName":"电视剧","status":"已暂停","progress":"3 / 8","updated":0},
        {"id":"code","title":"ZXZ-001","image":"https://lain.bgm.tv/poster.jpg","kind":"av",
         "typeName":"AV 番号","status":"订阅中","progress":"0 / 1","updated":0}
      ],
      "shows": {
        "film":{"kind":"movie","title":"灯塔","ref":"tmdb:31","year":2025,
                "source":"TMDB","season":1,"bgm":0,"day":0,"total":1},
        "s1":{"kind":"series","title":"灯塔","ref":"tmdb:31","year":2024,
              "source":"TMDB","season":1,"bgm":0,"day":0,"total":6},
        "s2":{"kind":"series","title":"灯塔","ref":"tmdb:31","year":2025,
              "source":"TMDB","season":2,"bgm":0,"day":0,"total":8,"enabled":false},
        "code":{"kind":"av","title":"ZXZ-001","ref":"av:ZXZ001","year":0,
                "source":"JavDB","season":1,"bgm":0,"day":0,"total":1,"enabled":true}
      },
      "kinds":["anime","movie","series","av"],"sources":{"series":"按季订阅"},
      "status":{},"jobs":{},"preview":true,"live":false
    }
    """
  return try JSONDecoder().decode(SubscriptionSnapshot.self, from: Data(json.utf8))
}

@Test func subscriptionTypesFollowTheAdvertisedCapabilities() throws {
  let legacy = """
    {"items":[],"shows":{},"kinds":["anime"],"status":{},"jobs":{},"preview":false,"live":true}
    """
  let basic = try JSONDecoder().decode(SubscriptionSnapshot.self, from: Data(legacy.utf8))
  #expect(!basic.choices.contains(.avCode))
  #expect(basic.sources == nil)
  let snapshot = try mediaSnapshot()
  #expect(snapshot.choices.contains(.avCode))
  #expect(snapshot.sources?["series"] == "按季订阅")
  #expect(SubscriptionKind.avCode.label == "AV 番号")
}

@Test func subscriptionProviderReferencesSeparateTypesAndSeasons() throws {
  let snapshot = try mediaSnapshot()
  let library = SubscriptionLibrary(snapshot)
  let first = try #require(snapshot.shows["s1"])
  let second = try #require(snapshot.shows["s2"])
  let movie = try #require(snapshot.shows["film"])
  let number = try #require(snapshot.shows["code"])
  #expect(library.key(for: first, kind: .series) == "s1")
  #expect(library.key(for: second, kind: .series) == "s2")
  #expect(library.key(for: movie, kind: .movie) == "film")
  #expect(library.key(for: number, kind: .avCode) == "code")
  #expect(second.detail == "2025 · 第 2 季 · 共 8 集 · TMDB")
  #expect(second.detail(includingSource: false) == "2025 · 第 2 季 · 共 8 集")
  #expect(movie.detail == "2025 · TMDB")
  #expect(number.detail == "JavDB")
  #expect(library.matching(type: "AV 番号", status: "订阅中", text: "zxz").map(\.id) == ["code"])
  let query = try #require(MediaSubscriptionQuery(kind: .series, text: "灯塔", season: "2"))
  var missing = second
  missing.ref = nil
  let results = query.candidates([first, movie, number, missing, second, second])
  #expect(results.map(\.show.season) == [2])
  #expect(results.first?.show.enabled == false)
}

@Test func subscriptionQueriesRequireTextAndOnlySeriesAcceptSeason() throws {
  for invalid in ["", "0", "1.5", "1000", "-1"] {
    #expect(MediaSubscriptionQuery(kind: .series, text: "灯塔", season: invalid) == nil)
  }
  #expect(MediaSubscriptionQuery(kind: .movie, text: "\n ", season: "2") == nil)
  #expect(MediaSubscriptionQuery(kind: .anime, text: "动画", season: "1") == nil)
  let movie = try #require(MediaSubscriptionQuery(kind: .movie, text: "  灯塔  ", season: "4"))
  #expect(movie.request.kind == "movie")
  #expect(movie.request.query == "灯塔")
  #expect(movie.request.season == nil)
  let series = try #require(MediaSubscriptionQuery(kind: .series, text: "灯塔", season: "999"))
  #expect(series.request.season == 999)
  let encoded = try JSONEncoder().encode(series.request)
  let object = try #require(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
  #expect(object["season"] as? Int == 999)
  #expect(object["q"] as? String == "灯塔")
  #expect(object["kind"] as? String == "series")
}

@Test func subscriptionPrivateLookupKeepsCodesOutOfURLsAndArtworkRequests() throws {
  let service = SubscriptionService(address: "https://server.invalid/media/")
  let query = try #require(MediaSubscriptionQuery(kind: .avCode, text: " ZXZ-001 ", season: "1"))
  let request = try service.makeRequest("discover", query.request)
  #expect(request.url?.absoluteString == "https://server.invalid/media/api/subscriptions/discover")
  #expect(request.httpMethod == "POST")
  #expect(request.cachePolicy == .reloadIgnoringLocalCacheData)
  #expect(request.value(forHTTPHeaderField: "Cache-Control") == "no-store")
  let body = try #require(request.httpBody)
  let object = try JSONDecoder().decode([String: String].self, from: body)
  #expect(object == ["q": "ZXZ-001", "kind": "av"])
  let snapshot = try mediaSnapshot()
  let item = try #require(snapshot.items.first(where: { $0.id == "code" }))
  #expect(item.privateItem)
  #expect(item.thumbnail == nil)
  let poster = "https://image.tmdb.org/t/p/w185/cover.jpg"
  #expect(SubscriptionThumbnail.trustedURL(poster, kind: "av") == nil)
  #expect(SubscriptionThumbnail.trustedURL(poster, kind: "movie")?.host == "image.tmdb.org")
  let tvmaze = "https://static.tvmaze.com/uploads/images/medium_portrait/123/456.jpg"
  #expect(SubscriptionThumbnail.trustedURL(tvmaze, kind: "series")?.host == "static.tvmaze.com")
  #expect(SubscriptionThumbnail.trustedURL(tvmaze, kind: "av") == nil)
  #expect(SubscriptionThumbnail.trustedURL(tvmaze, kind: "movie") == nil)
  let other = "https://static.tvmaze.com/uploads/images/original/123/456.jpg"
  #expect(SubscriptionThumbnail.trustedURL(other, kind: "series") == nil)
  let invalid = "https://image.tmdb.org.invalid/t/p/cover.jpg"
  #expect(SubscriptionThumbnail.trustedURL(invalid, kind: "movie") == nil)
  var invalidCode = try #require(snapshot.shows["code"])
  invalidCode.ref = nil
  invalidCode.bgm = 1
  #expect(query.candidates([invalidCode]).isEmpty)
}

@Test func subscriptionSaveIncludesTheProviderResultAndUsesOpaqueKeysForManagement() throws {
  let snapshot = try mediaSnapshot()
  let service = SubscriptionService(address: "https://server.invalid")
  let show = try #require(snapshot.shows["s2"])
  let request = try service.makeRequest("save", .init(show: show))
  let data = try #require(request.httpBody)
  let body = try JSONDecoder().decode([String: SubscriptionShow].self, from: data)
  let saved = try #require(body["show"])
  #expect(saved.ref == "tmdb:31")
  #expect(saved.kind == "series")
  #expect(saved.season == 2)
  #expect(saved.source == "TMDB")
  #expect(saved.year == 2025)
  #expect(saved.total == 8)
  let key = try #require(SubscriptionLibrary(snapshot).key(for: saved, kind: .series))
  let toggle = try service.makeRequest("toggle", .init(keys: [key], enabled: true))
  let bytes = try #require(toggle.httpBody)
  let payload = try #require(JSONSerialization.jsonObject(with: bytes) as? [String: Any])
  #expect(payload["keys"] as? [String] == ["s2"])
  #expect(payload["enabled"] as? Bool == true)
  let remove = try service.makeRequest("delete", .init(key: key))
  let deletion = try #require(remove.httpBody)
  #expect(try JSONDecoder().decode([String: String].self, from: deletion) == ["key": "s2"])
}

@Test func subscriptionRejectsRedirectsThatForwardCredentialsToAnotherOrigin() async throws {
  let session = URLSession(configuration: .ephemeral)
  defer { session.invalidateAndCancel() }
  let original = try #require(URL(string: "https://server.invalid/media"))
  let task = session.dataTask(with: original)
  let response = try #require(
    HTTPURLResponse(url: original, statusCode: 307, httpVersion: nil, headerFields: nil))
  let delegate = SubscriptionRedirect()
  func allowed(_ target: String) async throws -> Bool {
    let url = try #require(URL(string: target))
    return await delegate.urlSession(
      session, task: task, willPerformHTTPRedirection: response, newRequest: URLRequest(url: url))
      != nil
  }
  #expect(try await allowed("https://server.invalid/media/"))
  #expect(try await !allowed("https://other.invalid/"))
  #expect(try await !allowed("http://server.invalid/"))
  #expect(try await !allowed("https://server.invalid:9443/"))
}

#if os(macOS)
  @Test @MainActor func subscriptionJacketsCropTheFrontWithoutMovingOrdinaryPosters() throws {
    let spread = HStack(spacing: 0) {
      Color.red.frame(width: 420)
      Color.blue.frame(width: 380)
    }.frame(height: 538)
    let artwork = Image(decorative: try #require(ImageRenderer(content: spread).cgImage), scale: 1)
    for (width, height) in [(76, 108), (54, 76), (104, 156)] {
      for jacket in [false, true] {
        let poster = SubscriptionPosterFill(image: artwork, jacket: jacket)
          .frame(width: CGFloat(width), height: CGFloat(height))
        let pixels = NSBitmapImageRep(cgImage: try #require(ImageRenderer(content: poster).cgImage))
        let left = try #require(pixels.colorAt(x: 4, y: height / 2)?.usingColorSpace(.sRGB))
        #expect((left.blueComponent > left.redComponent) == jacket)
        let right = try #require(
          pixels.colorAt(x: width - 4, y: height / 2)?.usingColorSpace(.sRGB))
        #expect(right.blueComponent > right.redComponent)
      }
    }
  }

  @Test @MainActor func subscriptionMediaFieldsAndResultsFitNarrowAndWideLayouts() async throws {
    let snapshot = try mediaSnapshot()
    let movie = try #require(snapshot.shows["film"])
    let series = try #require(snapshot.shows["s2"])
    let number = try #require(snapshot.shows["code"])

    func preview(_ kind: SubscriptionKind, _ show: SubscriptionShow) -> some View {
      VStack(spacing: 12) {
        MediaQueryFields(
          kind: kind, text: .constant(show.displayTitle), season: .constant("2"),
          searching: false, submit: {})
        Divider()
        MediaSubscriptionResult(
          kind: kind, show: show, existing: show.enabled == nil ? nil : show,
          working: false, service: SubscriptionService(address: "https://server.invalid"),
          canPrepare: true, action: {})
      }.padding(14).background(.quaternary.opacity(0.3), in: RoundedRectangle(cornerRadius: 12))
    }
    for width: CGFloat in [280, 320, 680] {
      let screen = VStack {
        preview(.avCode, number)
        preview(.series, series)
        preview(.movie, movie)
      }.frame(width: width).fixedSize(horizontal: false, vertical: true)
      let size = NSHostingView(rootView: screen).fittingSize
      #expect(size.width == width)
      #expect(size.height > 300)
    }
    let screen = VStack(spacing: 24) {
      List {
        AddSubscription(data: snapshot) { _ in }
      }.frame(height: 240)
      HStack(spacing: 24) {
        preview(.series, series)
        preview(.movie, movie)
      }
      preview(.avCode, number).frame(width: 320)
    }.padding(24).background(.background)
    try await render(
      screen, snapshot: ProcessInfo.processInfo.environment["MYMEDIA_MEDIA_SUBSCRIPTION_PROOF"])
  }
#endif

@Test @MainActor func subscriptionLookupDiscardsLateResultsAndDoesNotRepeatSearches() async throws {
  let lookup = MediaSubscriptionLookup()
  let series = try #require(MediaSubscriptionQuery(kind: .series, text: "灯塔", season: "2"))
  let code = try #require(MediaSubscriptionQuery(kind: .avCode, text: "ZXZ-001", season: "1"))
  let snapshot = try mediaSnapshot()
  let first = try #require(snapshot.shows["s2"])
  let second = try #require(snapshot.shows["code"])
  var calls = [String]()
  #expect(lookup.pending == nil)
  lookup.submit(series) { request in
    calls.append(request.kind ?? "")
    #expect(request.season == 2)
    // The user leaves the series search while its response is in flight.
    lookup.reset()
    lookup.submit(code) { next in
      calls.append(next.kind ?? "")
      #expect(next.season == nil)
      return [second]
    }
    return [first]
  }
  let prior = try #require(lookup.pending)
  lookup.submit(series) { _ in
    Issue.record("A second press must not start a duplicate search")
    return []
  }
  await prior.value
  await lookup.pending?.value
  #expect(calls == ["series", "av"])
  #expect(lookup.results.map(\.show.title) == ["ZXZ-001"])
  #expect(lookup.message.isEmpty)
  #expect(lookup.pending == nil)
  lookup.submit(code) { _ in [] }
  await lookup.pending?.value
  #expect(lookup.message == "没有匹配的番号")
  #expect(lookup.results.isEmpty)
  lookup.submit(series) { _ in throw URLError(.notConnectedToInternet) }
  await lookup.pending?.value
  #expect(!lookup.message.isEmpty)
  #expect(lookup.pending == nil)
  lookup.reset()
  #expect(lookup.message.isEmpty && lookup.results.isEmpty)
}

#if os(macOS)
  @Test @MainActor func subscriptionCompactStateReadsAreSharedOnlyUntilComplete() async throws {
    let fixture = SubscriptionFixture()
    fixture.stateDelay = .milliseconds(100)
    let service = fixture.service
    async let snapshot = service.state()
    async let library = service.library()
    let (settings, list) = try await (snapshot, library)
    #expect(settings.interval == 20)
    #expect(list.data.items.first?.id == "current")
    #expect(fixture.requests("state").count == 1)
    #expect(fixture.requests("state").first as? [String: Bool] == ["compact": true])
    fixture.stateDelay = nil
    _ = try await service.send("toggle", .init(keys: ["current"], enabled: true))
    let next = try await service.state()
    #expect(next.shows["current"]?.enabled == true)
    #expect(fixture.requests("state").count == 2)
    #expect(fixture.requests("toggle").first?["compact"] == nil)
  }
#endif

@Test func subscriptionMoviePostersUseConnectedServer() throws {
  let path = "/images/posters/" + String(repeating: "a", count: 64) + "-1440-q90-v1.webp"
  let address = "https://server.invalid/media/"
  for kind in ["movie", "av"] {
    for source in [#""image":"\#(path)""#, #""preparation":{"details":{"poster":"\#(path)"}}"#] {
      let json = """
        {"id":"1","title":"Demo","kind":"\(kind)","typeName":"Demo","status":"已完成",
        "progress":"已入库","updated":0,\(source)}
        """
      let item = try JSONDecoder().decode(SubscriptionSnapshot.Item.self, from: Data(json.utf8))
      #expect(item.localPoster(at: address)?.absoluteString == address + path.dropFirst())
      let invalid = json.replacingOccurrences(of: path, with: "/images/posters/../secret")
      let bad = try JSONDecoder().decode(SubscriptionSnapshot.Item.self, from: Data(invalid.utf8))
      #expect(bad.localPoster(at: address) == nil)
    }
  }
}
