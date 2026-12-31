import Foundation
import MyMediaUI
import SwiftUI

private struct EpisodeTransfer: Decodable {
  struct Check: Decodable {
    let stage: String
    let reason: String
    let ready: Bool
  }

  enum CodingKeys: String, CodingKey {
    case key, state, readiness, playableId
    case number = "n"
  }

  let key: String?
  let number: Int?
  let state: String?
  let readiness: Check?
  let playableId: String?
}

struct SubscriptionProgress: Decodable, Sendable {
  struct Listing: Decodable {
    let key: String
    let episodes: [Episode]
    let specials: [String]
    let retryAt: Double?
    let checkedAt: Double?
    let canBackfill: Bool?
    let matches: Int?
    let accepted: Int?
    let acquired: Int?
    let discoveryDelay: Int?
  }

  struct Episode: Decodable, Identifiable {
    let number: Int
    let status: String
    let reason: String
    let tag: String?
    var id: Int { number }
  }

  struct Display {
    let label: String
    let reason: String
    let item: String?
  }

  let detail: Listing?
  private let jobs: [String: EpisodeTransfer]

  func display(_ row: Episode) -> Display {
    guard let tag = row.tag, let job = jobs[tag], job.key == detail?.key,
      (job.number ?? 1) == row.number,
      job.state == "完成", let check = job.readiness
    else { return Display(label: row.status, reason: row.reason, item: nil) }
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
    return Display(label: label, reason: check.reason, item: item)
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
  @State private var submitting = false

  private func request(_ action: String, tag: String? = nil) {
    guard !submitting else { return }
    submitting = true
    Task {
      defer { submitting = false }
      do {
        _ = try await service.send(action, .init(key: key, tag: tag))
        attempt += 1
      } catch { self.error = error.localizedDescription }
    }
  }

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
        if let matches = detail.matches, let accepted = detail.accepted,
          let acquired = detail.acquired
        {
          Text("最近检索命中 \(matches) 条，合格 \(accepted) 条 · 已交付 \(acquired) 项")
            .font(.footnote).foregroundStyle(Color.subscriptionDetail)
        }
        if let seconds = detail.discoveryDelay, seconds >= 0 {
          Text("最近合格资源发布后 \(max(1, seconds / 60 + (seconds % 60 == 0 ? 0 : 1))) 分钟内检出")
            .font(.footnote).foregroundStyle(Color.subscriptionDetail)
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
                if row.label == "待字幕", row.reason.contains("失败"), let tag = episode.tag {
                  Button("重试字幕") { request("retrySubtitle", tag: tag) }
                    .buttonStyle(MediaButtonStyle(.inline)).disabled(submitting)
                }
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
      if progress?.detail?.canBackfill == true {
        Button("补齐缺集", systemImage: "arrow.down.circle") { request("backfill") }
          .buttonStyle(MediaButtonStyle(.primary)).disabled(submitting)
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
          do {
            let items = try await CatalogClient(service.address).clips(ids)
            try Task.checkCancellation()
            clips = Dictionary(items.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            error = ""
          } catch {
            if Task.isCancelled { return }
            clips = [:]
            self.error = "暂时无法载入播放信息，稍后重试。"
          }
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
