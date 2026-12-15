import Foundation
import SwiftUI

struct DeepFinding: Decodable {
  let kind: String
  let seconds: Double
  enum CodingKeys: String, CodingKey {
    case kind, offsetMs
    case seconds = "at"
  }
  let offsetMs: Int?
}

struct DeepResult: Decodable {
  let id: String
  let path: String
  let status: String
  let stale: Bool
  let findings: [DeepFinding]

  func reviewPoints(for clip: Clip) -> [DeepFinding] {
    guard clip.id == id, clip.path == path, !stale, status == "done" else { return [] }
    return findings.filter { $0.seconds.isFinite && $0.seconds >= 0 }.sorted {
      $0.seconds < $1.seconds
    }
  }
}

extension PlaybackClient {
  func deepResult(for clip: Clip) async throws -> DeepResult? {
    _ = try StatusClient.client(address)
    guard UUID(uuidString: clip.libraryID) != nil, let base = URL(string: address) else {
      throw URLError(.badURL)
    }
    let request = URLRequest(
      url: base.appending(path: "manage/deep/\(clip.libraryID)"),
      cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
    let (data, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode([DeepResult].self, from: data).first { $0.id == clip.id }
  }
}

extension PlayerModel {
  static func review(_ client: PlaybackClient, at point: Double) -> PlayerModel {
    let model = PlayerModel(client: client, downloads: nil)
    model.reviewAt = point
    return model
  }
}

struct DeepReview: View {
  let client: PlaybackClient
  let clip: Clip
  let mode: String
  @State private var message = ""
  @State private var findings: [DeepFinding] = []
  @State private var retry = 0
  @State private var position: Double?

  var body: some View {
    List {
      Section {
        Text(URL(fileURLWithPath: clip.path).lastPathComponent)
        Text("从服务器播放当前版本。复核时不更新观看进度。").foregroundStyle(.secondary)
        if message.isEmpty && findings.isEmpty {
          ProgressView()
        } else {
          if !message.isEmpty { Text(message) }
          Button("刷新深检结果") { retry += 1 }
        }
      }
      ForEach(Array(findings.enumerated()), id: \.offset) { _, finding in
        Button {
          position = finding.seconds
        } label: {
          HStack {
            Text(clockText(finding.seconds)).monospacedDigit()
            Text(finding.kind)
            if let offset = finding.offsetMs { Text("\(offset) 毫秒") }
          }
        }.disabled(!clip.playable)
      }
    }
    .navigationTitle("复核深检结果")
    .navigationDestination(item: $position) { point in
      PlayerScreen(
        client: client, clip: clip, episodes: [], mode: mode,
        model: .review(client, at: point), fromStart: true)
    }
    .task(id: retry) {
      findings = []
      message = ""
      do {
        let result = try await client.deepResult(for: clip)
        guard !Task.isCancelled else { return }
        guard let result else {
          message = "该库最近 100 条深检记录中没有当前版本。可在管理端提交全片深检。"
          return
        }
        if result.stale || result.path != clip.path {
          message = "文件已变化，请重新扫描并检查。"
        } else if result.status != "done" {
          message = "深检尚未成功完成，请在管理端查看任务。"
        } else {
          findings = result.reviewPoints(for: clip)
          if findings.isEmpty { message = "本次深检未标记异常。" }
        }
      } catch {
        if !Task.isCancelled { message = "无法读取深检结果，请检查服务器连接。" }
      }
    }
  }
}
