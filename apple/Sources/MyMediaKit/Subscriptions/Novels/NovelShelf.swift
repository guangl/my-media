import Foundation
import MyMediaUI
import SwiftUI

struct NovelShelf: View {
  @StateObject var model: NovelShelfModel

  var body: some View {
    let title = model.removal?.title ?? ""
    List {
      if !model.downloads.isEmpty {
        Section("本机书架") {
          ForEach(model.downloads) { local in
            NavigationLink {
              NovelReader(state: NovelReading(store: model.store, local: local))
            } label: {
              Label(local.title, systemImage: "book")
            }
            .contextMenu {
              Button("移除本机副本", role: .destructive, action: model.ask(.download(local)))
            }
            .swipeActions {
              Button("移除", role: .destructive, action: model.ask(.download(local)))
            }
          }
        }
      }
      Section("在线订阅") {
        Button("订阅小说", systemImage: "plus", action: model.add).disabled(model.busy)
        if !model.network.isEmpty {
          Text(model.network).foregroundStyle(.secondary)
        } else if model.remote == nil {
          ProgressView()
        }
        if !model.adding && !model.message.isEmpty { MediaNotice(model.message, .error) }
        if let remote = model.remote {
          if remote.isEmpty { Text("还没有订阅小说").foregroundStyle(.secondary) }
          ForEach(remote) { book in row(book) }
        }
      }
    }
    .refreshable(action: model.refresh)
    .task {
      await model.reloadDownloads()
      while !Task.isCancelled {
        await model.refresh()
        do { try await Task.sleep(for: model.interval) } catch { return }
      }
    }
    .sheet(isPresented: $model.adding) { editor }
    .alert(title, isPresented: model.confirming, presenting: model.removal) { choice in
      Button(choice.title, role: .destructive, action: model.confirm(choice))
      Button("取消", role: .cancel, action: model.dismissRemoval)
    } message: { choice in
      Text(choice.detail)
    }
  }

  private func row(_ book: NovelList.Book) -> some View {
    let revision = model.downloads.first { $0.id == book.id }?.revision ?? 0
    return VStack(alignment: .leading, spacing: 8) {
      Text(verbatim: book.title).font(.headline)
      Text("\(book.status) · \(book.count) 章").foregroundStyle(.secondary)
      if !book.latest.isEmpty { Text(verbatim: book.latest).font(.subheadline) }
      if !book.error.isEmpty { Text(verbatim: book.error).foregroundStyle(.orange) }
      HStack {
        if revision >= book.revision && revision > 0 {
          Label("已下载", systemImage: "checkmark.circle").foregroundStyle(.secondary)
        } else {
          Button(
            revision > 0 ? "更新本机副本" : "下载到本机", systemImage: "arrow.down.circle",
            action: model.action("download", book)
          ).disabled(book.count == 0)
        }
        Spacer()
        Menu("管理") {
          if book.active {
            Button("立即检查", action: model.action("refresh", book)).disabled(book.checking)
            Button("暂停追更", action: model.action("pause", book))
          } else {
            Button("恢复追更", action: model.action("resume", book))
          }
          if !book.finished { Button("标记完结", action: model.action("finish", book)) }
          Button("取消订阅", role: .destructive, action: model.ask(.subscription(book)))
        }
        .fixedSize()
      }
      .buttonStyle(.borderless).disabled(model.busy)
    }.padding(.vertical, 6)
  }

  private var editor: some View {
    NavigationStack {
      Form {
        Section {
          TextField("书名", text: model.field(\.name))
          TextField("在线书源网址", text: model.field(\.link))
            #if os(iOS)
              .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
            #endif
          Button("填入《紅樓夢》示例", action: model.example)
        } footer: {
          Text("支持服务器允许的中文目录、TXT、RSS 或 Atom 链接。每 30 分钟自动检查更新。")
        }
        DisclosureGroup("自定义解析规则") {
          TextField("目录链接 CSS 选择器", text: model.field(\.links))
          TextField("正文 CSS 选择器", text: model.field(\.body))
          Toggle("反转章节顺序", isOn: model.reversed)
        }
        if !model.message.isEmpty { Text(model.message).foregroundStyle(.red) }
      }
      .formStyle(.grouped)
      .navigationTitle("订阅小说")
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消", action: model.cancel).disabled(model.busy)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("开始订阅", action: model.action("subscribe"))
            .disabled(
              model.busy || (model.draft.name ?? "").isEmpty || (model.draft.link ?? "").isEmpty)
        }
      }
    }
    .interactiveDismissDisabled(model.busy)
    #if os(macOS)
      .frame(minWidth: 480, minHeight: 420)
    #endif
  }

}
