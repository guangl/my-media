import Foundation
import ImageIO
import MediaArtworkCore
import MyMediaUI
import Observation
import SwiftData
import SwiftUI

public struct LivePoster: Equatable, Sendable {
  let local: Data?
  let url: URL?
  let jacket: Bool

  init?(clip: Clip?, server: String, local: Data?) {
    self.local = local
    jacket = clip?.usesJacket == true
    if let clip, !clip.thumbnail.isEmpty, let base = URL(string: server),
      ["http", "https"].contains(base.scheme)
    {
      url = base.appending(path: clip.artwork(width: 240))
    } else {
      url = nil
    }
    if local == nil && url == nil { return nil }
  }

  public func thumbnail() async -> Data? {
    guard let cover = await cover() else { return nil }
    return encode(cover)
  }

  func cover() async -> CGImage? {
    if let local, let image = crop(local) { return image }
    guard let url, let source = try? await ArtworkBytes.shared.load(url) else { return nil }
    return crop(source)
  }

  private func crop(_ source: Data) -> CGImage? {
    guard let image = try? ArtworkDecoder.decode(source, pixels: 240) else { return nil }
    let width = min(image.width, image.height * 2 / 3)
    let height = min(image.height, image.width * 3 / 2)
    let crop = CGRect(
      x: (image.width - width) / (jacket ? 1 : 2), y: (image.height - height) / 2,
      width: width, height: height)
    return image.cropping(to: crop)
  }

  // Leave room for base64 expansion and the activity's text fields.
  private func encode(_ cover: CGImage) -> Data? {
    for size in [80, 64, 48, 36] {
      let format = size == 36 ? "public.jpeg" : "public.heic"
      guard !Task.isCancelled,
        let context = CGContext(
          data: nil, width: size, height: size * 3 / 2, bitsPerComponent: 8, bytesPerRow: 0,
          space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
      else { return nil }
      context.interpolationQuality = .high
      context.draw(cover, in: CGRect(x: 0, y: 0, width: size, height: size * 3 / 2))
      let data = NSMutableData()
      guard let result = context.makeImage(),
        let output = CGImageDestinationCreateWithData(data, format as CFString, 1, nil)
      else { continue }
      CGImageDestinationAddImage(
        output, result, [kCGImageDestinationLossyCompressionQuality: 0.32] as CFDictionary)
      if CGImageDestinationFinalize(output), data.length <= 2250 { return data as Data }
    }
    return nil
  }
}

@MainActor @Observable public final class PhoneActions {
  public static let shared = PhoneActions()

  public static func activityEnabled(downloading: Bool, defaults: UserDefaults = .standard) -> Bool
  {
    downloading
      ? defaults.object(forKey: "liveActivities") as? Bool != false
      : defaults.bool(forKey: "playbackLiveActivity")
  }

  public enum Destination: Equatable, Identifiable {
    case downloads, resume
    case search(String)
    case item(String)
    public var id: String {
      switch self {
      case .downloads: "downloads"
      case .resume: "resume"
      case .item(let id): "item:" + id
      case .search(let term): "search:" + term
      }
    }
  }
  public struct Status: Equatable, Sendable {
    public let title: String
    public let detail: String
    public let progress: Double?
    public let phase: String
    public let metric: String
    public let summary: String
    public let paused: Bool
    public let poster: LivePoster?

    init(
      _ title: String, phase: String, metric: String, detail: String, summary: String,
      position: Double, total: Double, poster: LivePoster?, paused: Bool = false
    ) {
      self.poster = poster
      self.phase = phase
      self.metric = metric
      self.summary = summary
      self.title = String(title.prefix(60))
      self.detail = detail
      self.progress =
        total.isFinite && total > 0 && position.isFinite
        ? min(1, max(0, position / total)) : nil
      self.paused = paused
    }
  }

  var destination: Destination?
  @ObservationIgnored weak var player: PlayerModel?
  @ObservationIgnored public var publish: ((_ downloading: Bool, _ status: Status?) -> Void)?

  func presentation(playback: Bool) -> Binding<Destination?> {
    Binding {
      (self.destination == .resume) == playback ? self.destination : nil
    } set: { value in
      if (self.destination == .resume) == playback { self.destination = value }
    }
  }

  public func open(_ target: Destination) { destination = target }

  public func togglePlayback() {
    guard let player, !player.finished, !player.ended else { return }
    player.pause(!player.paused, remote: true)
  }

  func playback(_ player: PlayerModel, clip: Clip) {
    guard player.error.isEmpty, !player.finished, !player.ended else {
      stop(player)
      return
    }
    guard let info = player.info, player.ready, player.reviewAt == nil else {
      return
    }
    self.player = player
    let duration = info.duration
    let known = duration.isFinite && duration > 0
    let position = player.current.isFinite ? max(0, player.current) : 0
    let elapsed = historyTime(known ? min(position, duration) : position)
    let rate = player.actualSpeed
    let speed = rate.isFinite && rate > 0 ? rate : 1
    let remaining = historyTime(((duration - position) / speed).rounded(.up))
    publish?(
      false,
      Status(
        clip.display, phase: player.paused ? "已暂停" : (player.waiting ? "缓冲中" : "正在播放"),
        metric: speed.formatted(.number.precision(.fractionLength(0...2))) + "×",
        detail: known ? elapsed + " / " + historyTime(duration) : "已播放 " + elapsed,
        summary: known ? "剩余 " + remaining : "时长未知",
        position: position, total: duration,
        poster: LivePoster(
          clip: clip, server: player.client.address, local: player.offline?.copy.poster),
        paused: player.paused))
  }

  func stop(_ model: PlayerModel) {
    guard model === player else { return }
    player = nil
    publish?(false, nil)
  }

  func downloads(_ store: DownloadStore) {
    guard publish != nil, store === DownloadStore.shared else { return }
    let server = UserDefaults.standard.string(forKey: "server") ?? ""
    publishDownloads(store, server: server)
  }

  func publishDownloads(_ store: DownloadStore, server: String) {
    let request = FetchDescriptor<OfflineCopy>(
      predicate: #Predicate { $0.server == server && $0.queued == true })
    guard let pending = try? store.context.fetch(request), !pending.isEmpty else {
      publish?(true, nil)
      return
    }
    let active = pending.filter { store.running($0) }
    guard let row = (active.isEmpty ? pending : active).min(by: { $0.item < $1.item }) else {
      return
    }
    func bytes(_ count: Int64) -> String {
      ByteCountFormatter.string(fromByteCount: max(0, count), countStyle: .file)
    }
    let rate = store.speed(row)
    let speed =
      !active.isEmpty && rate.isFinite && rate >= 1 && rate < Double(Int64.max)
      ? bytes(Int64(rate)) + "/s" : ""
    let phase = store.phase(row)
    let received = store.displayedBytes(row)
    let detail = row.size > 0 ? bytes(received) + " / " + bytes(row.size) : "正在准备离线副本"
    publish?(
      true,
      Status(
        row.title, phase: phase.rawValue, metric: phase == .downloading ? speed : "",
        detail: row.problem.isEmpty ? detail : row.problem,
        summary: "待完成 \(pending.count) 项",
        position: Double(received), total: Double(row.size),
        poster: LivePoster(clip: row.clip, server: server, local: row.poster)))
  }
}

struct PhoneDestination: View {
  let client: PlaybackClient
  let target: PhoneActions.Destination
  @State private var clip: Clip?
  @State private var local = false
  @State private var problem = ""
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    switch target {
    case .search(let term): MediaHome(address: client.address, searching: true, term: term)
    case .downloads:
      if let store = DownloadStore.shared {
        DownloadsView(client: client, store: store)
      } else {
        MediaEmptyState("下载目录不可用", systemImage: "internaldrive")
      }
    case .item(let id):
      NavigationStack {
        if let clip {
          if local {
            CachedEntry(client: client, clip: clip).detail
          } else {
            ClipDetail(client: client, library: clip.libraryID, clip: clip)
          }
        } else if problem.isEmpty {
          MediaLoading().task(id: id) {
            if let match = try? await client.clips([id]).first {
              clip = match
            } else if let cached = try? await LibraryMirror.shared?.cachedItem(
              client.address, id: id)
            {
              local = true
              clip = cached
            } else {
              problem = "本机没有这部作品，请连接家庭媒体库后重试。"
            }
          }
        } else {
          MediaEmptyState(problem, systemImage: "film.stack")
        }
      }.id(id)
    case .resume:
      if let clip {
        DirectPlayback(client: client, clip: clip)
      } else if !problem.isEmpty {
        MediaEmptyState(problem, systemImage: "play.circle") {
          Button("关闭") { dismiss() }
        }
      } else {
        MediaLoading().task {
          var request = ShelfCall()
          request.action = "home"
          do {
            await ProgressJournal.shared.flush(client)
            let shelf = try await client.shelf(request)
            guard let item = shelf.continuing.first ?? shelf.nextUp.first,
              let result = try await client.clips([item]).first
            else {
              problem = "暂无可继续观看的影片"
              return
            }
            clip = result
          } catch { problem = "无法连接家庭媒体库" }
        }
      }
    }
  }
}
