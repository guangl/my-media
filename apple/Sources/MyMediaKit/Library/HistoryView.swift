import MyMediaAPI
import MyMediaUI
import SwiftUI

struct RejectedProgress: View {
  let client: PlaybackClient
  private let journal = ProgressJournal.shared
  @Environment(\.dismiss) private var dismiss
  @State private var discarding: String?
  @State private var snapshot = Data()
  @State private var retrying = false

  var body: some View {
    NavigationStack {
      let address = client.address
      let sessions = journal.rejected[address]?.sorted() ?? []
      List {
        ForEach(sessions, id: \.self) { session in
          if let bytes = journal.pending(address)[session] {
            VStack(alignment: .leading) {
              if let sample = try? WatchRequest(serializedBytes: bytes) {
                if let row = try? DownloadStore.shared?.lookup(address, item: sample.itemID) {
                  Text(row.title).font(.headline)
                } else {
                  Text(sample.itemID.isEmpty ? session : sample.itemID).font(.caption)
                }
                Text("播放到 " + clockText(sample.position))
                if sample.offlineStarted > 0 {
                  Text(Date(timeIntervalSince1970: sample.offlineStarted).formatted())
                }
              } else {
                MediaInlineState("无法读取播放记录", icon: "exclamationmark.circle")
              }
              Button("放弃这条进度", role: .destructive) {
                snapshot = bytes
                discarding = session
              }.buttonStyle(MediaButtonStyle(.inline))
            }
          }
        }
      }.overlay {
        if sessions.isEmpty { MediaEmptyState("没有待同步的播放进度", systemImage: "checkmark.icloud") }
      }.navigationTitle("未同步的播放进度")
        .toolbar {
          Button("重新提交") {
            retrying = true
            Task {
              await journal.retry(client)
              retrying = false
            }
          }.disabled(retrying || sessions.isEmpty)
          Button("完成") { dismiss() }
        }
        .confirmationDialog(
          "放弃本机待提交记录？已同步到服务器的记录不会删除。",
          isPresented: Binding(get: { discarding != nil }, set: { if !$0 { discarding = nil } }),
          titleVisibility: .visible, presenting: discarding
        ) { session in
          Button("放弃这条进度", role: .destructive) {
            journal.discardRejected(address, session: session, matching: snapshot)
          }
        }
    }.frame(minWidth: 310, minHeight: 380)
  }
}

func historyTime(_ seconds: Double) -> String {
  let time = clockText(seconds)
  if time.hasPrefix("0:") { return String(time.dropFirst(2)) }
  return time.count == 7 ? "0" + time : time
}

func recentRecords(_ records: [Mymedia_V1_Viewing]) -> [Mymedia_V1_Viewing] {
  var seen = Set<String>()
  return Array(records.filter { !$0.itemID.isEmpty && seen.insert($0.itemID).inserted }.prefix(3))
}

extension Mymedia_V1_Viewing {
  func resumeMark(back: Int) -> PlaybackPoint {
    var mark = PlaybackPoint()
    mark.itemID = itemID
    mark.title = title
    mark.start = max(0, position - Double(max(0, back)))
    return mark
  }
}
