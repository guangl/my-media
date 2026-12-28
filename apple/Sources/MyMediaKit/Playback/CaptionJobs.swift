import Foundation
import MyMediaUI
import SwiftUI

struct CaptionJobStatus: Decodable {
  struct Job: Decodable {
    let id: String
    let status: String
    let stage: String?
    let detail: String?
    let stale: Bool

    var message: String {
      if stale { return "文件已替换，请重新核实" }
      let names = [
        "queued": "已排队", "running": "处理中", "paused": "已暂停",
        "cancelled": "已取消", "done": "已完成", "failed": "失败",
      ]
      return [names[status] ?? status, stage, detail].compactMap { $0 }.filter { !$0.isEmpty }
        .joined(separator: " · ")
    }
  }
  let jobs: [Job]
  let mirror, inbox, translation, whisper: Bool

  var available: String {
    let sources = [
      mirror ? "在线搜索" : "", inbox ? "本地匹配" : "", translation ? "翻译" : "",
      whisper && translation ? "语音转写" : "",
    ].filter { !$0.isEmpty }
    return sources.isEmpty ? "尚未配置补全来源" : sources.joined(separator: "、")
  }
}

extension PlaybackClient {
  func captionRequest(_ clip: Clip, submit: Bool) throws -> URLRequest {
    guard let base = URL(string: address), ["http", "https"].contains(base.scheme),
      let library = UUID(uuidString: clip.libraryID), UUID(uuidString: clip.id) != nil
    else { throw URLError(.badURL) }
    var request = URLRequest(
      url: base.appending(path: "manage/subtitles/" + library.uuidString.lowercased()),
      timeoutInterval: 8)
    if !submit {
      request.url?.append(queryItems: [URLQueryItem(name: "item", value: clip.id)])
    }
    if submit {
      guard ["unknown", "missing"].contains(clip.chineseSubtitles), Int64(clip.revision) != nil
      else { throw URLError(.badServerResponse) }
      request.httpMethod = "POST"
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
      request.httpBody = try JSONSerialization.data(withJSONObject: [
        "all": false, "review": clip.chineseSubtitles == "unknown",
        "items": [["id": clip.id, "revision": clip.revision]],
      ])
    }
    return request
  }
}

struct CaptionJobs: View {
  let client: PlaybackClient
  let clip: Clip
  @State var expanded = false
  @State private var state: CaptionJobStatus?
  @State private var busy = false
  @State private var message: (text: String, kind: MediaNoticeKind)?
  @State private var current: Clip?

  var body: some View {
    Section {
      DisclosureGroup("在线字幕搜索与翻译", isExpanded: $expanded) {
        if let state {
          Text(state.available)
          if let job = state.jobs.first(where: { $0.id == clip.id }) {
            if job.stale {
              MediaNotice(job.message, .warning)
            } else if job.status == "failed" {
              MediaNotice(job.message, .error)
            } else {
              Text(job.message)
            }
          }
        }
        if let item = current {
          switch item.chineseSubtitles {
          case "unknown":
            Button("核实画面中的中文字幕") { Task { await refresh(submit: true) } }
          case "missing":
            Button("搜索并下载中文字幕，找不到时尝试翻译") { Task { await refresh(submit: true) } }
          case "track": MediaNotice("已有可切换中文字幕", .success)
          case "hard": MediaNotice("已确认有中文硬字幕", .success)
          default: MediaNotice("请在管理后台核实字幕状态", .warning)
          }
        }
        if busy { MediaLoading() }
        if let message { MediaNotice(message.text, message.kind) }
        Button("刷新任务状态") { Task { await refresh(submit: false) } }
        Text("服务端会优先匹配现成字幕，再尝试翻译或转写。生成的字幕另存为外挂，重新打开影片后可选。")
          .font(.caption).foregroundStyle(.secondary)
      }.buttonStyle(MediaButtonStyle(.inline)).disabled(busy).task(id: expanded) {
        if expanded { await refresh(submit: false) }
      }
    }
  }

  private func refresh(submit: Bool) async {
    guard !busy else { return }
    busy = true
    defer { busy = false }
    message = nil
    do {
      if submit, let current {
        let request = try client.captionRequest(current, submit: true)
        let (_, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else {
          message = ("任务未提交，请刷新状态并检查后台配置。", .error)
          return
        }
        message = ("字幕任务已提交。", .success)
      }
      current = try await client.clips([clip.id]).first
      let request = try client.captionRequest(clip, submit: false)
      let (data, response) = try await URLSession.shared.data(for: request)
      guard (response as? HTTPURLResponse)?.statusCode == 200 else {
        throw URLError(.badServerResponse)
      }
      state = try JSONDecoder().decode(CaptionJobStatus.self, from: data)
    } catch {
      if !Task.isCancelled { message = ((message?.text ?? "") + "无法读取字幕任务，请检查服务器连接。", .error) }
    }
  }
}
