import Foundation
import MyMediaUI
import SwiftUI

struct SubscriptionProgress: Decodable, Sendable {
  struct Listing: Decodable {
    let key: String
    let episodes: [Episode]
    let specials: [String]
    let retryAt: Double?
    let checkedAt: Double?
  }

  struct Episode: Decodable, Identifiable {
    let number: Int
    let status: String
    let reason: String
    let tag: String?
    var id: Int { number }
  }

  struct Transfer: Decodable {
    struct Check: Decodable {
      let stage: String
      let reason: String
      let ready: Bool
    }

    let key: String?
    let n: Int?
    let state: String?
    let readiness: Check?
    let playableId: String?
  }

  let detail: Listing?
  let jobs: [String: Transfer]

  func display(_ row: Episode) -> (label: String, reason: String, item: String?) {
    guard let tag = row.tag, let job = jobs[tag], job.key == detail?.key,
      job.n == row.number || job.n == nil && row.number == 1,
      job.state == "完成", let check = job.readiness
    else { return (row.status, row.reason, nil) }
    let label =
      switch check.stage {
      case "ready" where check.ready: "可观看"
      case "subtitles": "待字幕"
      case "translation": check.reason.contains("字幕") ? "待字幕" : "待翻译"
      case "metadata": "待刮削"
      case "organizing": "待整理"
      case "awaiting_catalog": "已交付"
      default: "待确认"
      }
    let item = ["可观看", "待字幕", "待翻译"].contains(label) ? job.playableId : nil
    return (label, check.reason, item)
  }
}

struct SubscriptionEpisodeList: View {
  let key: String
  let movie: Bool
  let service: SubscriptionService
  @State private var progress: SubscriptionProgress?
  @State private var clips = [String: Clip]()
  @State private var error = ""
  @State private var attempt = 0

  var body: some View {
    VStack(spacing: 12) {
      SubscriptionEditorHeader(removing: false, title: movie ? "影片状态" : "分集进度")
      if !error.isEmpty {
        MediaNotice(error, .warning) { MediaRetry("重新检查") { attempt += 1 } }
      }
      if let progress, let detail = progress.detail {
        if let retry = detail.retryAt, retry > Date.now.timeIntervalSince1970 {
          Text("下次检查 \(Date(timeIntervalSince1970: retry).formatted())").font(.footnote)
        } else if let checked = detail.checkedAt, checked > 0 {
          Text("上次检查 \(Date(timeIntervalSince1970: checked).formatted())").font(.footnote)
        }
        ScrollView {
          LazyVStack(alignment: .leading, spacing: 12) {
            if detail.episodes.isEmpty { MediaNotice("等待确认播出信息") }
            ForEach(detail.episodes) { episode in
              let row = progress.display(episode)
              HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 5) {
                  Text(movie ? row.label : "第 \(episode.number) 集 · \(row.label)").font(.headline)
                  if !row.reason.isEmpty {
                    Text(row.reason).font(.callout).foregroundStyle(Color.subscriptionDetail)
                  }
                }
                Spacer()
                if let id = row.item, let clip = clips[id], clip.playable {
                  ShelfPlayButton(client: PlaybackClient(address: service.address), clip: clip) {
                    Label("播放", systemImage: "play.fill")
                  }.buttonStyle(MediaButtonStyle(.inline))
                }
              }
              Divider()
            }
            if !detail.specials.isEmpty {
              Text("特别篇与待确认资源").font(.headline)
              ForEach(detail.specials.indices, id: \.self) { Text(detail.specials[$0]) }
            }
          }.padding(.vertical, 6)
        }
      } else if error.isEmpty {
        MediaLoading("正在核对媒体库…")
      }
      Button("刷新状态", systemImage: "arrow.clockwise") { attempt += 1 }
        .buttonStyle(MediaButtonStyle(.secondary))
    }
    .padding(20)
    .task(id: attempt) {
      while !Task.isCancelled {
        do {
          let data = try await service.send("state", .init(key: key, compact: true))
          let snapshot = try JSONDecoder().decode(SubscriptionProgress.self, from: data)
          try Task.checkCancellation()
          guard let listing = snapshot.detail, listing.key == key else {
            error = "服务器未返回分集信息，请检查订阅和服务版本。"
            progress = nil
            return
          }
          progress = snapshot
          let ids = listing.episodes.compactMap { snapshot.display($0).item }
          let items = try await CatalogClient(service.address).clips(ids)
          try Task.checkCancellation()
          clips = Dictionary(items.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
          error = ""
        } catch {
          if Task.isCancelled { return }
          clips = [:]
          progress = nil
          self.error = error.localizedDescription
        }
        do { try await Task.sleep(for: .seconds(20)) } catch { return }
      }
    }
    #if os(macOS)
      .frame(width: 480, height: 520).mediaPanelTheme()
    #else
      .presentationDetents([.large])
    #endif
  }
}
