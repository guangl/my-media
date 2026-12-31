import Foundation
import MyMediaUI
import SwiftUI

struct NovelShelf: View {
  let service: SubscriptionService
  @State private var store: NovelStore
  @State private var downloads: [LocalNovel] = []
  @State private var remote: [NovelList.Book]?
  @State private var draft = SubscriptionRequest(operation: "subscribe")
  @State private var adding = false
  @State private var busy = false
  @State private var message = ""
  @State private var network = ""
  @State private var pending: LocalNovel?
  @State private var unsubscribe: NovelList.Book?

  init(service: SubscriptionService) {
    self.service = service
    _store = State(initialValue: NovelStore(address: service.address))
  }

  var body: some View {
    List {
      if !downloads.isEmpty {
        Section("本机书架") {
          ForEach(downloads) { local in
            NavigationLink {
              NovelReader(store: store, local: local)
            } label: {
              Label(local.title, systemImage: "book")
            }
            .contextMenu {
              Button("移除本机副本", role: .destructive) { pending = local }
            }
            .swipeActions {
              Button("移除", role: .destructive) { pending = local }
            }
          }
        }
      }
      Section("在线订阅") {
        Button("订阅小说", systemImage: "plus") {
          message = ""
          adding = true
        }.disabled(busy)
        if !network.isEmpty {
          Text(network).foregroundStyle(.secondary)
        } else if remote == nil {
          ProgressView()
        }
        if !adding && !message.isEmpty { MediaNotice(message, .error) }
        if let remote {
          if remote.isEmpty { Text("还没有订阅小说").foregroundStyle(.secondary) }
          ForEach(remote) { book in row(book) }
        }
      }
    }
    .refreshable { await refresh() }
    .task {
      do { downloads = try await store.list() } catch { message = error.localizedDescription }
      while !Task.isCancelled {
        await refresh()
        let soon = Int(Date().timeIntervalSince1970) + 5
        let syncing = remote?.contains { $0.active && ($0.checking || $0.next <= soon) } == true
        do { try await Task.sleep(for: .seconds(syncing ? 3 : 30)) } catch { return }
      }
    }
    .sheet(isPresented: $adding) { editor }
    .alert("移除本机副本？", isPresented: showing($pending), presenting: pending) { local in
      Button("移除", role: .destructive) {
        Task {
          do {
            try await store.remove(local.id)
            downloads = try await store.list()
          } catch { message = error.localizedDescription }
        }
      }
      Button("取消", role: .cancel) {}
    } message: { local in
      Text("从本机移除《\(local.title)》，服务器上的订阅保持不变。")
    }
    .alert("取消订阅？", isPresented: showing($unsubscribe), presenting: unsubscribe) { book in
      Button("取消订阅", role: .destructive) { run("remove", book) }
      Button("保留", role: .cancel) {}
    } message: { book in
      Text("服务器会删除《\(book.title)》的全部章节，已下载的本机副本会保留。")
    }
  }

  private func showing<T>(_ item: Binding<T?>) -> Binding<Bool> {
    Binding(get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } })
  }

  private func row(_ book: NovelList.Book) -> some View {
    let revision = downloads.first { $0.id == book.id }?.revision ?? 0
    return VStack(alignment: .leading, spacing: 8) {
      Text(verbatim: book.title).font(.headline)
      Text("\(book.status) · \(book.count) 章").foregroundStyle(.secondary)
      if !book.latest.isEmpty { Text(verbatim: book.latest).font(.subheadline) }
      if !book.error.isEmpty { Text(verbatim: book.error).foregroundStyle(.orange) }
      HStack {
        if revision >= book.revision && revision > 0 {
          Label("已下载", systemImage: "checkmark.circle").foregroundStyle(.secondary)
        } else {
          Button(revision > 0 ? "更新本机副本" : "下载到本机", systemImage: "arrow.down.circle") {
            run("download", book)
          }.disabled(book.count == 0)
        }
        Spacer()
        Menu("管理") {
          if book.active {
            Button("立即检查") { run("refresh", book) }.disabled(book.checking)
            Button("暂停追更") { run("pause", book) }
          } else {
            Button("恢复追更") { run("resume", book) }
          }
          if !book.finished { Button("标记完结") { run("finish", book) } }
          Button("取消订阅", role: .destructive) { unsubscribe = book }
        }
        .fixedSize()
      }
      .buttonStyle(.borderless).disabled(busy)
    }.padding(.vertical, 6)
  }

  private var editor: some View {
    NavigationStack {
      Form {
        Section {
          TextField("书名", text: field(\.name))
          TextField("在线书源网址", text: field(\.link))
            #if os(iOS)
              .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
            #endif
          Button("填入《紅樓夢》示例") {
            draft = SubscriptionRequest(
              link: "https://www.gutenberg.org/cache/epub/24264/pg24264.txt",
              operation: "subscribe", name: "紅樓夢")
          }
        } footer: {
          Text("支持服务器允许的中文目录、TXT、RSS 或 Atom 链接。每 30 分钟自动检查更新。")
        }
        DisclosureGroup("自定义解析规则") {
          TextField("目录链接 CSS 选择器", text: field(\.links))
          TextField("正文 CSS 选择器", text: field(\.body))
          Toggle(
            "反转章节顺序",
            isOn: Binding(
              get: { draft.reverse ?? false }, set: { draft.reverse = $0 }))
        }
        if !message.isEmpty { Text(message).foregroundStyle(.red) }
      }
      .formStyle(.grouped)
      .navigationTitle("订阅小说")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") {
            adding = false
            message = ""
          }.disabled(busy)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("开始订阅") { run("subscribe") }
            .disabled(busy || (draft.name ?? "").isEmpty || (draft.link ?? "").isEmpty)
        }
      }
    }
    .interactiveDismissDisabled(busy)
    #if os(macOS)
      .frame(minWidth: 480, minHeight: 420)
    #endif
  }

  private func field(_ key: WritableKeyPath<SubscriptionRequest, String?>) -> Binding<String> {
    Binding(get: { draft[keyPath: key] ?? "" }, set: { draft[keyPath: key] = $0 })
  }

  private func refresh() async {
    do {
      let data = try await service.send("novels", .init(operation: "list"))
      try Task.checkCancellation()
      remote = try JSONDecoder().decode(NovelList.self, from: data).books
      network = ""
    } catch {
      if !Task.isCancelled { network = "无法连接小说服务，已下载的书仍可阅读。" }
    }
  }

  private func run(_ operation: String, _ book: NovelList.Book? = nil) {
    guard !busy else { return }
    busy = true
    message = ""
    let request = book == nil ? draft : SubscriptionRequest(key: book?.id, operation: operation)
    Task {
      defer { busy = false }
      do {
        let data = try await service.send("novels", request)
        if operation == "download", let book {
          try await store.save(data, id: book.id)
          downloads = try await store.list()
        } else {
          adding = false
          draft = SubscriptionRequest(operation: "subscribe")
          await refresh()
        }
      } catch { message = error.localizedDescription }
    }
  }
}
