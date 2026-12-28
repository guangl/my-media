import MyMediaUI
import SwiftUI

struct MirrorResults: View {
  let client: PlaybackClient
  let mirror: LibraryMirror
  let term: String
  let reconnect: (() -> Void)?
  var library: String?
  var group = ""
  @State private var items: [Clip] = []
  @State private var page = 0
  @State private var more = false
  @State private var loading = true
  @State private var failed = false

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Label("本机片库", systemImage: "internaldrive").font(.headline)
        Spacer()
        if let reconnect {
          MediaRetry("重新连接", action: reconnect)
        } else {
          MediaLoading().controlSize(.small).accessibilityLabel("正在连接服务器")
        }
      }.padding(.horizontal)
      if items.isEmpty {
        if loading {
          HomePlaceholder(banner: false)
        } else if failed {
          MediaEmptyState("本机资料读取失败", systemImage: "exclamationmark.triangle")
        } else {
          MediaEmptyState("本机没有匹配的资料", systemImage: "magnifyingglass")
        }
      } else {
        List {
          ForEach(items, id: \.id) { CachedEntry(client: client, clip: $0) }
          if more {
            Button("加载更多") { page += 1 }.buttonStyle(MediaButtonStyle(.inline)).disabled(loading)
          }
          if failed { MediaRetry { page = 0 } }
        }.listStyle(.plain)
      }
    }.padding(.top)
      .task(priority: .utility) { await mirror.prepareIndex(client.address) }
      .task(id: Request(term: term, page: page)) {
        let query = term.trimmingCharacters(in: .whitespacesAndNewlines)
        loading = true
        failed = false
        do {
          if page == 0 { try await Task.sleep(for: .milliseconds(65)) }
          let rows = try await mirror.searchPage(
            client.address, query: query, library: library, group: group, offset: page * 50)
          try Task.checkCancellation()
          var seen = Set(page == 0 ? [] : items.map(\.id))
          if page == 0 { items = [] }
          items += rows.prefix(50).filter { seen.insert($0.id).inserted }
          more = rows.count > 50
        } catch {
          guard !Task.isCancelled else { return }
          failed = true
          more = false
        }
        loading = false
      }.onChange(of: term) { page = 0 }
  }
  private struct Request: Equatable {
    let term: String
    let page: Int
  }
}
