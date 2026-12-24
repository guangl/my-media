import Foundation
import Observation
import SwiftData
import SwiftUI

@MainActor @Observable public final class PhoneActions {
  public static let shared = PhoneActions()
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
    public let progress: Double
    public let paused: Bool

    init(_ title: String, detail: String, position: Double, total: Double, paused: Bool = false) {
      self.title = String(title.prefix(60))
      self.detail = detail
      self.progress = total > 0 && position.isFinite ? min(1, max(0, position / total)) : 0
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
    guard let info = player.info, player.ready, !player.finished, player.reviewAt == nil else {
      return
    }
    self.player = player
    publish?(
      false,
      Status(
        clip.display, detail: historyTime(player.current) + " / " + historyTime(info.duration),
        position: player.current, total: info.duration, paused: player.paused))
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
    let rate = active.reduce(0.0) { $0 + store.speed($1) }
    let speed =
      rate > 0
      ? " · " + ByteCountFormatter.string(fromByteCount: Int64(rate), countStyle: .file) + "/s" : ""
    publish?(
      true,
      Status(
        row.title, detail: "待完成 \(pending.count) 项" + speed,
        position: Double(row.received), total: Double(row.size)))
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
        ContentUnavailableView("下载目录不可用", systemImage: "internaldrive")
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
          ProgressView().task(id: id) {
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
          Text(problem)
        }
      }.id(id)
    case .resume:
      if let clip {
        DirectPlayback(client: client, clip: clip)
      } else if !problem.isEmpty {
        VStack {
          Text(problem)
          Button("关闭") { dismiss() }
        }
      } else {
        ProgressView().task {
          var request = ShelfCall()
          request.action = "home"
          do {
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
