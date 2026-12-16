import Foundation
import SwiftUI

struct Versions: Decodable {
  struct File: Decodable, Identifiable {
    let id: String
    let revision: String
    let path: String
    let technical: String
    let bytes: Int64?
    let mbps: Double?
    let playable: Bool
    struct Info: Decodable {
      let resolution: String?
      let video: String?
    }
    var info: Info?

    static func properties(_ text: String) -> [String] {
      text.components(separatedBy: "·").map {
        $0.trimmingCharacters(in: .whitespacesAndNewlines)
      }.filter { !$0.isEmpty && !$0.hasSuffix(" 秒") }
    }

    var summary: String {
      var parts = Self.properties(technical)
      for value in [info?.video, info?.resolution].compactMap({ $0 }) where !value.isEmpty {
        if !technical.localizedCaseInsensitiveContains(value) { parts.append(value) }
      }
      if let bytes {
        parts.append(ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file))
      }
      if let mbps { parts.append(String(format: "%.1f Mbps", mbps)) }
      return parts.filter { !$0.isEmpty }.joined(separator: " · ")
    }
  }
  let versions: [File]
  let preferred: String?
  let recommended: String?

  func automaticVersion(isLocal: (String) -> Bool) -> String? {
    versions.first { isLocal($0.id) }?.id ?? recommended
  }

  #if os(iOS)
    static let device = "iPhone"
  #else
    static let device = "Mac"
  #endif

  static func url(_ address: String, library: String, item: String, rate: Int) throws -> URL {
    guard let base = URL(string: address), UUID(uuidString: library) != nil else {
      throw URLError(.badURL)
    }
    let query = [
      URLQueryItem(name: "item", value: item), URLQueryItem(name: "device", value: device),
      URLQueryItem(name: "maxMbps", value: String(max(0, rate))),
    ]
    return base.appending(path: "manage/versions/" + library).appending(queryItems: query)
  }

  static func read(_ address: String, library: String, item: String, rate: Int) async throws -> Self
  {
    let endpoint = try url(address, library: library, item: item, rate: rate)
    let (data, response) = try await URLSession.shared.data(from: endpoint)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode(Self.self, from: data)
  }

  static func prefer(_ file: File, at address: String, library: String, rate: Int, clear: Bool)
    async throws
  {
    var request = URLRequest(
      url: try url(address, library: library, item: file.id, rate: rate))
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try JSONSerialization.data(withJSONObject: [
      "action": clear ? "clear" : "prefer", "device": Versions.device,
      "items": [["id": file.id, "revision": file.revision]],
    ])
    let (_, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
  }
}

struct VersionChoices: View {
  let report: Versions
  let currentID: String
  @Binding var rate: Int
  let automaticLimit: Int?
  let select: @MainActor (String) async -> Void
  let prefer: @MainActor (Versions.File, Bool) async -> Void

  var body: some View {
    Picker("本机局域网码率上限", selection: $rate) {
      Text("自动测速").tag(-1)
      Text("不限").tag(0)
      ForEach([10, 25, 50, 100], id: \.self) { Text("\($0) Mbps").tag($0) }
    }
    if rate == -1 {
      if let limit = automaticLimit {
        Text("按近期测速留出余量，推荐上限 \(limit) Mbps").font(.caption)
      } else {
        Text("暂无测速结果，按设备能力推荐").font(.caption)
      }
    }
    ForEach(report.versions) { file in
      VStack(alignment: .leading) {
        Text(URL(fileURLWithPath: file.path).lastPathComponent)
        Text(file.summary).font(.caption).foregroundStyle(.secondary)
        HStack {
          if file.id == currentID { Text("当前") }
          if file.id == report.recommended { Text("推荐") }
          if file.id == report.preferred { Text("本机首选") }
          Button("切换") { Task { await select(file.id) } }.disabled(
            !file.playable || file.id == currentID)
          let preferred = file.id == report.preferred
          Button(preferred ? "取消首选" : "设为首选") {
            Task { await prefer(file, preferred) }
          }
        }.font(.caption)
      }
    }
  }
}

struct VersionSelector: View {
  let client: PlaybackClient
  let library: String
  let clip: Clip
  @Binding var selected: Clip?
  var onManual: ((Clip) -> Void)?
  @AppStorage("versionRate") private var rate = -1
  @State private var automaticLimit: Int?
  @State private var report: Versions?
  @State private var actions = VersionActions()

  var body: some View {
    #if os(macOS)
      if let report, report.versions.count > 1 {
        DisclosureGroup("同剪辑版本 · \(report.versions.count)") {
          VersionChoices(
            report: report, currentID: clip.id, rate: $rate, automaticLimit: automaticLimit,
            select: { await select($0, manual: true) },
            prefer: { await prefer($0, clear: $1) })
        }.disabled(actions.busy)
      }
      if actions.failed { Button("版本读取或保存失败，重试") { actions.revision += 1 } }
      if !clip.path.isEmpty {
        let file = report?.versions.first { $0.id == clip.id }
        let summary =
          file?.summary ?? Versions.File.properties(clip.technical).joined(separator: " · ")
        VStack(alignment: .leading, spacing: 6) {
          Divider().padding(.bottom, 8)
          if !clip.libraryName.isEmpty { Label(clip.libraryName, systemImage: "externaldrive") }
          ViewThatFits(in: .horizontal) {
            HStack(spacing: 24) {
              Text(verbatim: URL(fileURLWithPath: clip.path).lastPathComponent).fixedSize()
              Spacer(minLength: 0)
              Text(summary).fixedSize()
            }
            VStack(alignment: .leading, spacing: 6) {
              Text(verbatim: URL(fileURLWithPath: clip.path).lastPathComponent)
              if !summary.isEmpty { Text(summary) }
            }
          }.textSelection(.enabled)
        }.font(.footnote).foregroundStyle(.secondary)
      }
    #endif
    Color.clear.frame(height: 0).task(id: [clip.id, String(rate), String(actions.revision)]) {
      await load()
    }
  }

  private func load() async {
    actions.failed = false
    report = nil
    let anchor = clip.id
    do {
      var value = try await Versions.read(
        client.address, library: library, item: anchor, rate: rate)
      try Task.checkCancellation()
      automaticLimit = nil
      if rate == -1, value.versions.filter(\.playable).count > 1,
        let limit = await NetworkSample.shared.limit(client.address)
      {
        try Task.checkCancellation()
        if let measured = try? await Versions.read(
          client.address, library: library, item: anchor, rate: limit)
        {
          automaticLimit = limit
          value = measured
        }
      }
      try Task.checkCancellation()
      report = value
      if selected == nil {
        let automatic = value.automaticVersion {
          DownloadStore.shared?.isDownloaded(client.address, item: $0) == true
        }
        if let id = automatic, id != anchor { await select(id) }
      }
    } catch { actions.failed = !Task.isCancelled }
  }

  private func select(_ id: String, manual: Bool = false) async {
    if let item = await actions.select(id, fetch: { try await client.clips([$0]).first }) {
      if manual { onManual?(item) }
      selected = item
    }
  }

  private func prefer(_ file: Versions.File, clear: Bool) async {
    await actions.prefer {
      try await Versions.prefer(
        file, at: client.address, library: library, rate: rate, clear: clear)
    }
  }
}

@MainActor @Observable final class VersionActions {
  private(set) var busy = false
  var failed = false
  var revision = 0

  func select(_ id: String, fetch: (String) async throws -> Clip?) async -> Clip? {
    busy = true
    defer { busy = false }
    guard let item = try? await fetch(id), !Task.isCancelled, item.id == id, item.playable else {
      if !Task.isCancelled { failed = true }
      return nil
    }
    return item
  }

  func prefer(save: () async throws -> Void) async {
    busy = true
    defer { busy = false }
    do {
      try await save()
      revision += 1
    } catch { failed = true }
  }
}

struct WorkResources: View {
  let client: PlaybackClient
  let clip: Clip
  var body: some View {
    EpisodeSummary(client: client, clip: clip)
    if let url = clip.providerLink { Link("查看来源资料", destination: url) }
    Text(clip.path).font(.caption).textSelection(.enabled)
    if let state = ["track": "可切换", "hard": "硬字幕", "missing": "缺失", "unknown": "待核实"][
      clip.chineseSubtitles]
    {
      Text("中文字幕 · " + state).font(.caption)
    }
  }
}

extension Clip {
  var providerLink: URL? {
    guard !externalID.isEmpty else { return nil }
    let prefix: String
    switch provider.lowercased() {
    case "bangumi": prefix = "https://bgm.tv/subject/"
    case "tmdb": prefix = "https://www.themoviedb.org/" + (series.isEmpty ? "movie/" : "tv/")
    case "imdb": prefix = "https://www.imdb.com/title/"
    case "tvmaze": prefix = "https://www.tvmaze.com/shows/"
    case "wikidata": prefix = "https://www.wikidata.org/wiki/"
    default: return nil
    }
    return URL(string: prefix)?.appending(component: externalID)
  }
}
