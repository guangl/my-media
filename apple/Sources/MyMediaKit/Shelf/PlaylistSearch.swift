import MyMediaAPI
import MyMediaUI
import SwiftUI

#if os(macOS)
  struct PlaylistSearch: View {
    let store: ShelfStore
    let included: Set<String>
    let add: (Clip) -> Void
    @State var term = ""
    @State private var pages = CatalogPages()
    @State private var busy = false
    @State private var failed = false
    @FocusState private var focused: Bool

    var body: some View {
      VStack(spacing: 8) {
        HStack {
          Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
          TextField("搜索电影或剧集", text: $term).textFieldStyle(.plain).focused($focused)
          if busy { MediaLoading().controlSize(.small) }
        }.padding(9).mediaFieldSurface(radius: 8)
          .padding(.horizontal, 22).padding(.top, 8)
        List {
          ForEach(pages.items, id: \.id) { clip in
            let added = included.contains(clip.id)
            HStack(spacing: 12) {
              CinemaImage(client: store.client, item: clip, width: 320)
                .frame(width: 74, height: 42).clipShape(.rect(cornerRadius: 6))
              Text(clip.display).lineLimit(2).help(clip.display)
              Spacer()
              Button(added ? "已添加" : "添加", systemImage: added ? "checkmark" : "plus") {
                add(clip)
              }.buttonStyle(MediaButtonStyle(.inline)).disabled(added || included.count >= 5000)
            }.padding(.vertical, 4)
          }
          if failed {
            MediaRetry("加载失败，重试") { Task { await fetch(term, after: pages.next) } }
          } else if !pages.next.isEmpty {
            let cursor = pages.next
            MediaLoading().controlSize(.small).frame(maxWidth: .infinity)
              .task(id: cursor) { await fetch(term, after: cursor) }
          } else if !busy && pages.items.isEmpty
            && !term.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
          {
            MediaInlineState("没有匹配的影片", icon: "magnifyingglass").foregroundStyle(.secondary)
          }
        }.listStyle(.plain).scrollContentBackground(.hidden).padding(.horizontal, 14)
      }
      .onAppear { focused = true }
      .task(id: term) {
        pages = CatalogPages()
        failed = false
        busy = false
        guard !term.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        await fetch(term, after: "")
      }
    }

    private func fetch(_ text: String, after cursor: String) async {
      busy = true
      failed = false
      defer { if term == text && !Task.isCancelled { busy = false } }
      do {
        if cursor.isEmpty { try await Task.sleep(for: .milliseconds(250)) }
        let query = CatalogQuery(
          library: "", search: text.trimmingCharacters(in: .whitespacesAndNewlines), filter: "",
          allLibraries: true)
        let page = try await CatalogClient(store.client.address).fetch(
          query.request(after: cursor)
        )
        guard !Task.isCancelled, term == text else { return }
        if cursor.isEmpty { pages.receive(page) } else { pages.append(page, after: cursor) }
      } catch {
        if !Task.isCancelled && term == text { failed = true }
      }
    }
  }
#endif
