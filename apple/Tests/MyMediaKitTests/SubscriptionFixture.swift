#if os(macOS)
  import Foundation
  import Testing

  @testable import MyMediaKit

  /// The UI uses its real POST encoder, in-flight read sharing and decoder.
  /// Each mounted window owns its own state, without global URL interception.
  @MainActor final class SubscriptionFixture {
    typealias Object = [String: Any]
    private(set) var calls = [(String, Object)]()
    private(set) var interval = 20
    private(set) var connected = true
    var failNext: String?
    var disconnectNext: String?
    var onDisconnect: (() -> Void)?
    var canPrepare = false
    var details: Object = ["title": "灯塔", "summary": "海岸往事", "date": "2026-01-22"]
    var stateDelay: Duration?
    var downloader = true
    var calendarCount: Int?
    var saved: [String: Object] = [:]

    lazy var service = SubscriptionService(
      address: "https://subscriptions.invalid/local",
      transport: SubscriptionTransport { [weak self] request in
        guard let self else { throw CancellationError() }
        let response = try await self.respond(request)
        if request.url?.lastPathComponent == "state", let delay = await self.stateDelay {
          try await Task.sleep(for: delay)
        }
        return response
      })

    init() {
      saved["current"] = anime(7, title: "群岛", enabled: false)
    }

    func requests(_ action: String) -> [Object] {
      calls.compactMap { $0.0 == action ? $0.1 : nil }
    }

    private func anime(_ id: Int, title: String, enabled: Bool) -> Object {
      let day = AirSchedule(now: Date()).weekday(0)
      return [
        "bgm": id, "title": title, "kind": "anime", "enabled": enabled,
        "total": 12, "day": day, "airTime": id == 7 ? "00:00" : "23:59",
      ]
    }

    private func discovery(_ body: Object) -> [Object] {
      let query = body["q"] as? String ?? ""
      let kind = body["kind"] as? String ?? ""
      if query == "空结果" { return [] }
      if kind == "anime" {
        if let calendarCount, query.isEmpty {
          return (0..<calendarCount).map { anime(100 + $0, title: "放送作品第\($0)季", enabled: true) }
        }
        let first = anime(7, title: "群岛", enabled: false)
        let second = anime(8, title: "北斗", enabled: true)
        return query.isEmpty ? [second, first] : [first, second]
      }
      return [
        [
          "kind": kind, "title": query, "ref": kind + ":123", "enabled": true,
          "source": kind == "av" ? "JavDB" : "TMDB", "season": body["season"] as? Int ?? 1,
          "bgm": 0, "day": 0, "total": 1, "year": kind == "av" ? 0 : 2026,
        ]
      ]
    }

    private var state: Object {
      let items: [Object] = saved.keys.sorted().compactMap { key in
        guard let show = saved[key], let raw = show["kind"] as? String,
          let kind = SubscriptionKind(rawValue: raw), let title = show["title"] as? String
        else { return nil }
        return [
          "id": key, "title": title, "kind": raw, "typeName": kind.label, "progress": "1/12",
          "hint": "已播 4 集，待补第 2、4 集",
          "updated": 1_700_000_000, "status": show["enabled"] as? Bool == true ? "订阅中" : "已暂停",
        ]
      }
      let job: Object = [
        "title": "本机测试任务", "progress": 0.25, "tag": "one", "at": 1234, "state": "下载中",
      ]
      let feed: Object = [
        "connected": connected, "matched": 4, "added": 2, "error": "链接更新提示",
      ]
      return [
        "kinds": ["anime", "movie", "series", "av"], "items": items, "shows": saved,
        "jobs": [
          "first": job,
          "last": job.merging(["tag": "two", "at": 1, "state": "完成"]) { _, new in new },
        ],
        "sources": ["av": "番号查询", "series": "剧集来源"], "interval": interval, "anibt": feed,
        "downloader": ["connected": downloader, "version": "v5", "total": 2, "downloading": 1],
        "live": false, "preview": false, "canPrepare": canPrepare,
      ]
    }

    private func saveSeasons(_ body: Object) {
      if let show = body["show"] as? Object, let seasons = body["seasons"] as? [Int] {
        for number in seasons {
          saved["season-\(number)"] = show.merging(["season": number]) { _, value in value }
        }
      }
    }

    private func toggle(_ body: Object) {
      for key in body["keys"] as? [String] ?? [] { saved[key]?["enabled"] = body["enabled"] }
    }

    private func write(_ action: String, body: Object) {
      switch action {
      case "saveSeasons":
        saveSeasons(body)
      case "save":
        if let show = body["show"] as? Object { saved["added"] = show }
      case "delete":
        if let key = body["key"] as? String { saved.removeValue(forKey: key) }
      case "toggle":
        toggle(body)
      case "interval":
        interval = body["minutes"] as? Int ?? interval
      case "anibt":
        connected = body["disconnect"] as? Bool != true
      case "startTask", "stop", "retry", "refresh": break
      default: Issue.record("Unexpected subscription action \(action)")
      }
    }

    private func respond(_ request: URLRequest) throws -> (Data, URLResponse) {
      let url = try #require(request.url)
      #expect(request.httpMethod == "POST")
      #expect(url.host == "subscriptions.invalid" && url.query == nil)
      let data = try #require(request.httpBody)
      let body = try #require(JSONSerialization.jsonObject(with: data) as? Object)
      let action = url.lastPathComponent
      if action == "state" {
        #expect(body as? [String: Bool] == ["compact": true])
      } else {
        #expect(body["compact"] == nil)
      }
      calls.append((action, body))
      if disconnectNext == action {
        disconnectNext = nil
        onDisconnect?()
        throw URLError(.networkConnectionLost)
      }
      let result: Any
      let failed = failNext == action
      if failed {
        failNext = nil
        result = ["detail": "测试服务暂不可用"]
      } else if action == "state" {
        result = state
      } else if action == "novels" {
        result = ["books": []]
      } else if action == "discover" {
        result = discovery(body)
      } else if action == "seasons" {
        result = ["seasons": [1, 3]]
      } else if action == "details" {
        result = details
      } else {
        write(action, body: body)
        result = Object()
      }
      let response = try #require(
        HTTPURLResponse(
          url: url, statusCode: failed ? 503 : 200, httpVersion: nil, headerFields: nil))
      return (try JSONSerialization.data(withJSONObject: result), response)
    }
  }
#endif
