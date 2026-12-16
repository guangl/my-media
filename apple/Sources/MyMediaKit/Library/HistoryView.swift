import SwiftUI

struct HistoryDay: Equatable {
  var enabled = false
  var date = Date()
  func bounds(calendar: Calendar = .current) -> DateInterval? {
    guard enabled else { return nil }
    return calendar.dateInterval(of: .day, for: date)
  }

  static func time(_ unix: Double, fallback: String) -> String {
    guard unix > 0 else { return String(fallback.prefix(19)) }
    return Date(timeIntervalSince1970: unix).formatted(date: .numeric, time: .standard)
  }
}

struct HistorySelection {
  private(set) var sessions = Set<String>()

  mutating func toggle(_ id: String) {
    if !sessions.insert(id).inserted { sessions.remove(id) }
  }

  var removal: WatchRequest? {
    guard (1...100).contains(sessions.count) else { return nil }
    var request = WatchRequest()
    request.action = "remove"
    request.sessions = sessions.sorted()
    return request
  }
}

struct HistoryRecordRow: View {
  let client: PlaybackClient
  let row: Mymedia_V1_Viewing
  @Binding var selection: HistorySelection

  var body: some View {
    HStack {
      Button {
        selection.toggle(row.session)
      } label: {
        Image(
          systemName: selection.sessions.contains(row.session) ? "checkmark.circle.fill" : "circle"
        )
        .frame(width: 36, height: 44)
      }.buttonStyle(.borderless).accessibilityLabel(
        selection.sessions.contains(row.session) ? "取消选择" : "选择")
      NavigationLink {
        HistoryPlayback(client: client, record: row)
      } label: {
        VStack(alignment: .leading) {
          Text(row.title)
          Text(HistoryDay.time(row.startedUnix, fallback: row.started) + " · " + row.device)
            .font(.caption)
          Text("进度 " + historyTime(row.position) + " · 已看 " + historyTime(row.elapsed))
            .font(.caption).foregroundStyle(.secondary)
        }
      }
    }
  }
}

struct HistoryView: View {
  let client: PlaybackClient
  var item = ""
  var embedded = false
  @Environment(\.dismiss) private var dismiss
  @State private var result = WatchReply()
  @State var day = HistoryDay()
  @State private var loadedDay: HistoryDay?
  @State private var loading = false
  @State private var requestID = UUID()
  @State private var selection = HistorySelection()
  @State private var confirm = false
  @State private var error = ""
  var body: some View {
    NavigationStack {
      List {
        Toggle("按日期筛选", isOn: $day.enabled)
        if day.enabled {
          DatePicker(
            "观看日期", selection: $day.date, in: Date(timeIntervalSince1970: 86400)...Date(),
            displayedComponents: .date)
        }
        Text("\(result.count) 次观看 · 累计 " + clockText(result.elapsed))
        if !result.first.isEmpty {
          Text(
            "首次 " + HistoryDay.time(result.firstUnix, fallback: result.first) + "\n最近 "
              + HistoryDay.time(result.latestUnix, fallback: result.latest)
          ).font(.caption)
        }
        if !error.isEmpty { Text(error) }
        ForEach(result.records, id: \.session) { row in
          HistoryRecordRow(client: client, row: row, selection: $selection)
        }
        if loading {
          ProgressView()
        } else if !result.next.isEmpty {
          Button("加载更多") { Task { await load(result.next) } }
        }
      }.navigationTitle("观看历史")
        .toolbar {
          Button("删除所选") { confirm = true }.disabled(selection.removal == nil)
          if !embedded { Button("完成") { dismiss() } }
        }
        .confirmationDialog("删除所选观看记录？续播位置会保留。", isPresented: $confirm) {
          Button("删除", role: .destructive) {
            Task {
              guard let req = selection.removal else { return }
              do {
                _ = try await client.watch(req)
                selection = HistorySelection()
                await load("")
              } catch { self.error = "删除失败" }
            }
          }
        }
        .task(id: day) {
          if loadedDay == day { return }
          selection = HistorySelection()
          loadedDay = nil
          result = WatchReply()
          await load("")
        }
    }.frame(minWidth: 300, minHeight: 360)
  }
  func load(_ after: String) async {
    let token = UUID()
    requestID = token
    loading = true
    error = ""
    defer { if requestID == token { loading = false } }
    do {
      var page = try await client.records(
        "history", item: item, after: after, interval: day.bounds())
      guard requestID == token, !Task.isCancelled else { return }
      if !after.isEmpty { page.records = result.records + page.records }
      result = page
      loadedDay = day
    } catch { if requestID == token && !Task.isCancelled { self.error = "无法读取观看历史" } }
  }
}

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
        if sessions.isEmpty { Text("当前没有被拒绝的进度。") }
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
                Text("无法读取播放记录")
              }
              Button("放弃这条进度", role: .destructive) {
                snapshot = bytes
                discarding = session
              }.buttonStyle(.borderless)
            }
          }
        }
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

struct HistoryPlayback: View {
  let client: PlaybackClient
  let record: Mymedia_V1_Viewing
  var clip: Clip?
  @AppStorage("resumeBack") private var back = 0

  var body: some View {
    RecordedPlayback(client: client, mark: record.resumeMark(back: back), clip: clip)
  }
}

struct RecordedPlayback: View {
  let client: PlaybackClient
  let mark: PlaybackPoint
  var clip: Clip?
  @State private var resolved: Clip?
  @State private var failed = false

  var body: some View {
    Group {
      if let item = clip ?? resolved {
        DirectPlayback(client: client, clip: item, initialMark: mark)
      } else if failed {
        ContentUnavailableView("此记录对应的版本暂不可用", systemImage: "film.stack")
      } else {
        ProgressView()
      }
    }.task {
      guard clip == nil, resolved == nil else { return }
      let rows = await ShelfStore.shared(client).available([mark.itemID])
      guard !Task.isCancelled else { return }
      resolved = rows.first
      failed = resolved == nil
    }
  }
}
