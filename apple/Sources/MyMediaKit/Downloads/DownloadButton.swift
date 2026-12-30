import Foundation
import MyMediaUI
import SwiftUI

enum DownloadAction: String {
  case start = "开始下载"
  case resume = "继续下载"
  case retry = "重新下载"
  case progress = "查看进度"
  case saved = "查看已下载"

  @MainActor static func resolve(_ store: DownloadStore, server: String, item: String) -> Self {
    _ = store.revision
    guard let row = try? store.lookup(server, item: item) else { return .start }
    if store.isDownloaded(row) { return .saved }
    if row.queued { return .progress }
    return row.problem.isEmpty && !row.ready ? .resume : .retry
  }
}

struct DownloadFlow {
  struct Batch: Identifiable {
    let id = UUID()
    let items: [String]
  }
  var selecting = false
  var presented: Batch?
  private var pending: Batch?

  mutating func open() {
    pending = nil
    selecting = true
  }

  mutating func submit(_ clips: [Clip], enqueue: ([Clip]) -> Void) {
    guard !clips.isEmpty else { return }
    pending = Batch(items: clips.map(\.id))
    enqueue(clips)
  }

  mutating func closeSelection() {
    presented = pending
    pending = nil
  }
}

struct DownloadButton: View {
  let client: PlaybackClient
  let clip: Clip
  let episodes: [Clip]
  var compact = false
  @State private var flow = DownloadFlow()
  var body: some View {
    if let store = DownloadStore.shared {
      let action = DownloadAction.resolve(store, server: client.address, item: clip.id)
      let title = action == .saved ? "已下载" : action == .start ? "下载到本机" : action.rawValue
      let icon = action == .saved ? "checkmark.circle.fill" : "arrow.down.circle"
      Button {
        flow.open()
      } label: {
        if compact {
          CinemaCircle(title: title, icon: action == .start ? "arrow.down.to.line" : icon)
        } else {
          Label(title, systemImage: icon)
        }
      }
      .accessibilityValue(clip.display)
      .disabled(!clip.playable)
      .mediaSheet(
        isPresented: $flow.selecting,
        onDismiss: { flow.closeSelection() },
        content: {
          DownloadSelection(clip: clip, episodes: episodes, client: client) { selected in
            flow.submit(selected) { store.enqueue($0, server: client.address) }
          }
        }
      )
      .mediaSheet(item: $flow.presented) { batch in
        DownloadsView(client: client, store: store, selection: batch.items)
      }
    }
  }
}
