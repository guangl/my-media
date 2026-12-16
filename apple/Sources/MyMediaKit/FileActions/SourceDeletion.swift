import Foundation
import Observation
import SwiftUI

struct DeletePlan: Decodable {
  struct Entry: Decodable {
    let path: String
    let links: UInt64
    let bytes: Int64
  }
  struct Selection: Encodable {
    let id: String
    let revision: Int64
  }
  struct Intent: Encodable {
    let action = "delete"
    let scope: String
    let items: [Selection]
  }
  struct Confirmation: Encodable {
    let token: String
    let confirm: String
  }
  struct Receipt: Decodable { let completed: Int }
  let token: String
  let files: [Entry]
  let action: String
  let reclaimable: Int64
  var exclusive: Bool?
  static let phrase = "确认永久删除"

  static func intent(_ clips: [Clip], library: String, scope: String) throws -> Intent {
    guard UUID(uuidString: library) != nil, (1...100).contains(clips.count),
      Set(clips.map(\.id)).count == clips.count, ["episode", "version", "work"].contains(scope)
    else { throw URLError(.badURL) }
    return try Intent(
      scope: scope,
      items: clips.map { clip in
        guard clip.libraryID == library, UUID(uuidString: clip.id) != nil,
          let revision = Int64(clip.revision), revision >= 0
        else { throw URLError(.badURL) }
        return Selection(id: clip.id, revision: revision)
      })
  }

  func confirmation(_ input: String) throws -> Confirmation {
    guard input == Self.phrase, action == "delete", !files.isEmpty,
      UUID(uuidString: token) != nil
    else { throw URLError(.badServerResponse) }
    return Confirmation(token: token, confirm: input)
  }
}

extension PlaybackClient {
  func fileAction<T: Decodable>(_ body: some Encodable, library: String, execute: Bool = false)
    async throws -> T
  {
    _ = try StatusClient.client(address)
    guard UUID(uuidString: library) != nil, let base = URL(string: address) else {
      throw URLError(.badURL)
    }
    let url = base.appending(path: "manage/files/\(library)")
    var request = URLRequest(url: execute ? url.appending(path: "execute") : url)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try JSONEncoder().encode(body)
    let (data, response) = try await URLSession.shared.data(for: request)
    guard (response as? HTTPURLResponse)?.statusCode == 200 else {
      throw URLError(.badServerResponse)
    }
    return try JSONDecoder().decode(T.self, from: data)
  }
}

@MainActor @Observable final class DeletionFlow {
  var shown = false
  var busy = false
  var plan: DeletePlan?
  var scope = "version"
  var selected = Set<String>()
  var phrase = ""
  var message = ""

  func begin(_ clip: Clip) {
    plan = nil
    message = ""
    phrase = ""
    selected = [clip.id]
    scope = "version"
    shown = true
  }

  func perform(client: PlaybackClient, clip: Clip, episodes: [Clip], finished: () -> Void) async {
    let preview = plan
    guard !busy else { return }
    busy = true
    message = ""
    defer { busy = false }
    do {
      if let preview {
        let body = try preview.confirmation(phrase)
        let receipt: DeletePlan.Receipt = try await client.fileAction(
          body, library: clip.libraryID, execute: true)
        guard receipt.completed == preview.files.count else { throw URLError(.badServerResponse) }
        plan = nil
        phrase = ""
        shown = false
        finished()
      } else {
        let batch = scope == "batch"
        let clips = batch ? episodes.filter { selected.contains($0.id) } : [clip]
        let intent = try DeletePlan.intent(
          clips, library: clip.libraryID, scope: batch ? "version" : scope)
        plan = try await client.fileAction(intent, library: clip.libraryID)
      }
    } catch {
      plan = nil
      phrase = ""
      message = preview == nil ? "无法预览，请检查连接和文件状态。" : "未能确认执行结果。请先检查管理端的操作记录和文件状态。"
    }
  }
}

struct SourceDeletion: View {
  let client: PlaybackClient
  let clip: Clip
  let episodes: [Clip]
  let finished: () -> Void
  @State var model = DeletionFlow()
  var body: some View {
    @Bindable var flow = model
    Button("删除源文件…", systemImage: "trash", role: .destructive) {
      model.begin(clip)
    }.sheet(isPresented: $flow.shown) { panel }
  }
  func perform() {
    Task {
      await model.perform(client: client, clip: clip, episodes: episodes, finished: finished)
    }
  }

  var panel: some View {
    @Bindable var flow = model
    return NavigationStack {
      Form {
        if let plan = model.plan {
          Section("将永久删除 \(plan.files.count) 个文件，预计释放 \(size(plan.reclaimable))") {
            Text(plan.exclusive == true ? "已扣除报告的共享数据块。" : "未核实共享数据块，实际释放空间可能更少。").font(.caption)
            ForEach(plan.files, id: \.path) { file in
              VStack(alignment: .leading) {
                Text(verbatim: file.path).textSelection(.enabled)
                Text("\(size(file.bytes)) · \(file.links) 个硬链接").foregroundStyle(.secondary)
              }
            }
          }
          Text("硬链接已有扣除。快照、压缩或共享数据块可能使实际释放空间更少。")
            .font(.caption).foregroundStyle(.secondary)
          TextField("输入“确认永久删除”", text: $flow.phrase)
          Button("永久删除", role: .destructive) { perform() }
            .disabled(model.phrase != DeletePlan.phrase)
        } else {
          selection
        }
        if model.busy { ProgressView() }
        if !model.message.isEmpty { Text(model.message).foregroundStyle(.red) }
      }.formStyle(.grouped).disabled(model.busy)
        .navigationTitle("删除服务器源文件")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("取消") { model.shown = false }.disabled(model.busy)
          }
        }
    }.interactiveDismissDisabled(model.busy)
      #if os(macOS)
        .frame(minWidth: 520, minHeight: 460)
      #endif
  }

  private var selection: some View {
    @Bindable var flow = model
    return Section("将同时删除匹配的外挂字幕和元数据，无法撤销。") {
      Picker("范围", selection: $flow.scope) {
        Text("当前版本").tag("version")
        Text("同一集或影片的所有版本").tag("episode")
        if !clip.series.isEmpty { Text("整部作品").tag("work") }
        if episodes.count > 1 { Text("批量选择版本").tag("batch") }
      }
      if model.scope == "batch" {
        ForEach(episodes, id: \.id) { item in
          Toggle(
            URL(fileURLWithPath: item.path).lastPathComponent,
            isOn: Binding(
              get: { model.selected.contains(item.id) },
              set: {
                if $0 { model.selected.insert(item.id) } else { model.selected.remove(item.id) }
              }
            ))
        }
      }
      Button("预览删除清单") { perform() }
        .disabled(model.scope == "batch" && !(1...100).contains(model.selected.count))
    }
  }

  private func size(_ bytes: Int64) -> String {
    ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
  }

}
