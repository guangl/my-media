import Foundation
import MyMediaAPI
import MyMediaUI
import Observation
import SwiftUI

private struct DeletionError: Error {
  let message: String
}

struct DeletePlan: Decodable {
  struct Entry: Decodable {
    let path: String
    let links: UInt64
    let bytes: Int64
    var item: String?

    func isAttachment(of stems: Set<Data>) -> Bool {
      let url = URL(fileURLWithPath: path)
      let ext = url.pathExtension.lowercased()
      guard
        [
          "nfo", "jpg", "png", "webp", "srt", "vtt", "ass", "ssa", "sup", "idx", "sub", "mks",
          "mka",
        ].contains(ext)
      else { return false }
      let parent = url.deletingLastPathComponent()
      var folders = [parent]
      if ["subs", "sub", "subtitles", "字幕"].contains(parent.lastPathComponent.lowercased()) {
        folders.append(parent.deletingLastPathComponent())
      }
      let name = url.lastPathComponent
      return folders.contains { folder in
        name.indices.contains { index in
          guard name[index] == "." || name[index] == "-" else { return false }
          let stem = folder.appending(path: String(name[..<index])).path
          return stems.contains(Data(stem.utf8))
        }
      }
    }
  }
  struct Selection: Encodable {
    let id: String
    let revision: Int64
  }
  struct Intent: Encodable {
    let action = "delete"
    let scope: String
    let items: [Selection]
    let deleteSubscriptions: Bool?
  }
  struct Confirmation: Encodable {
    let token: String
    let confirm: String
  }
  struct Receipt: Decodable {
    let completed: Int
    let verifiedDelete: String?
    var deletedSubscriptions: Int?
  }
  let token: String
  let files: [Entry]
  let action: String
  let reclaimable: Int64
  var exclusive: Bool?
  var subscriptions: [String]?
  static let phrase = "确认永久删除"

  static func intent(
    _ clips: [Clip], library: String, scope: String, deleteSubscriptions: Bool = true
  ) throws -> Intent {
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
      }, deleteSubscriptions: deleteSubscriptions ? true : nil)
  }

  // Compare raw UTF-8 paths because Swift string equality folds Unicode normalization.
  func matches(_ clips: [Clip]) -> Bool {
    guard action == "delete", UUID(uuidString: token) != nil, !clips.isEmpty else { return false }
    var expected: [String: Data] = [:]
    for clip in clips {
      guard UUID(uuidString: clip.id) != nil, !clip.path.isEmpty, expected[clip.id] == nil else {
        return false
      }
      expected[clip.id] = Data(clip.path.utf8)
    }
    let stems = Set(
      clips.map { Data(URL(fileURLWithPath: $0.path).deletingPathExtension().path.utf8) })
    var paths = Set<Data>()
    for file in files {
      let path = Data(file.path.utf8)
      guard paths.insert(path).inserted else { return false }
      if let id = file.item {
        guard expected.removeValue(forKey: id) == path else { return false }
      } else if !file.isAttachment(of: stems) {
        return false
      }
    }
    return expected.isEmpty
  }

  func verified(by receipt: Receipt) -> Bool {
    receipt.completed == files.count && receipt.verifiedDelete == token
      && (receipt.deletedSubscriptions ?? 0) == (subscriptions?.count ?? 0)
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
    _ = try SystemRPC(address)
    guard UUID(uuidString: library) != nil, let base = URL(string: address) else {
      throw URLError(.badURL)
    }
    let url = base.appending(path: "manage/files/\(library)")
    var request = URLRequest(url: execute ? url.appending(path: "execute") : url)
    request.httpMethod = "POST"
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.httpBody = try JSONEncoder().encode(body)
    let (data, response) = try await URLSession.shared.data(for: request)
    let status = (response as? HTTPURLResponse)?.statusCode
    if status == 422, !execute, (body as? DeletePlan.Intent)?.deleteSubscriptions == true {
      throw DeletionError(message: "服务器不支持联动删除，请更新服务器或取消勾选“同时删除关联订阅”。")
    }
    if status == 400, let reason = String(data: data, encoding: .utf8), !reason.isEmpty {
      throw DeletionError(message: String(reason.prefix(512)))
    }
    guard status == 200 else {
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
  var deleteSubscriptions = true
  var selected = Set<String>()
  var phrase = ""
  var message = ""
  var needsReview = false

  func begin(_ clip: Clip) {
    plan = nil
    needsReview = false
    message = ""
    phrase = ""
    selected = [clip.id]
    scope = "version"
    deleteSubscriptions = true
    shown = true
  }

  func canPreview(_ rows: [Clip]) -> Bool {
    guard scope == "batch" else { return true }
    return (1...100).contains(selected.count) && selected.isSubset(of: rows.map(\.id))
  }

  private func preview(client: PlaybackClient, clip: Clip, episodes: [Clip]) async throws
    -> DeletePlan
  {
    guard canPreview(episodes) else {
      throw DeletionError(message: "所选版本已变化，请重新选择。")
    }
    let batch = scope == "batch"
    let clips = batch ? episodes.filter { selected.contains($0.id) } : [clip]
    let intent = try DeletePlan.intent(
      clips, library: clip.libraryID, scope: batch ? "version" : scope,
      deleteSubscriptions: deleteSubscriptions)
    let expected: [Clip]
    switch intent.scope {
    case "work":
      guard !clip.workKey.isEmpty else {
        throw DeletionError(message: "无法确认作品分组，请刷新媒体库后重试。")
      }
      expected = try await EpisodeSection.load(
        client: client, library: clip.libraryID, clip: clip, compact: true
      ).rows
      guard expected.allSatisfy({ $0.workKey == clip.workKey && $0.libraryID == clip.libraryID })
      else {
        throw DeletionError(message: "分集归属不明确，请按路径逐个选择版本。")
      }
    case "episode":
      let report = try await Versions.read(
        client.address, library: clip.libraryID, item: clip.id, rate: 0)
      expected = report.versions.map { file in
        .with {
          $0.id = file.id
          $0.path = file.path
        }
      }
    default:
      expected = clips
    }
    guard
      batch
        || expected.contains(where: {
          $0.id == clip.id && $0.path.utf8.elementsEqual(clip.path.utf8)
        })
    else {
      throw DeletionError(message: "当前源文件已变化，请刷新媒体库后重新核对。")
    }
    let result: DeletePlan = try await client.fileAction(intent, library: clip.libraryID)
    guard result.matches(expected),
      intent.deleteSubscriptions == true || (result.subscriptions ?? []).isEmpty
    else {
      throw DeletionError(message: "删除清单与所选范围不一致，已停止。请核对分组或按路径逐个选择版本。")
    }
    return result
  }

  func perform(client: PlaybackClient, clip: Clip, episodes: [Clip], finished: () -> Void) async {
    let preview = plan
    guard shown, !busy, !needsReview else { return }
    busy = true
    message = ""
    defer { busy = false }
    do {
      if let preview {
        let body = try preview.confirmation(phrase)
        let receipt: DeletePlan.Receipt = try await client.fileAction(
          body, library: clip.libraryID, execute: true)
        guard preview.verified(by: receipt) else {
          throw DeletionError(message: "未收到与清单匹配的删除回执，请核对磁盘文件和订阅。")
        }
        ViewingChanges.shared.sourcesDeleted(client.address)
        RecentEpisodes.shared.invalidate(client.address, library: clip.libraryID)
        ShelfStore.shared(client).preview = nil
        plan = nil
        phrase = ""
        shown = false
        finished()
      } else {
        plan = try await self.preview(client: client, clip: clip, episodes: episodes)
      }
    } catch {
      plan = nil
      phrase = ""
      let reason = (error as? DeletionError)?.message
      if let preview {
        needsReview = true
        message = (reason ?? "未能确认执行结果。") + "\n请核对磁盘与操作记录，勿直接重试。\n操作编号 \(preview.token)"
      } else {
        message = reason ?? "无法预览，请检查连接和文件状态。"
      }
    }
  }
}

struct SourceDeletion: View {
  let client: PlaybackClient
  let clip: Clip
  let episodes: [Clip]
  let finished: () -> Void
  @Bindable var model: DeletionFlow
  @State private var complete: [Clip]?
  @State private var batchFailed = false
  private var batchRows: [Clip] { clip.supportsEpisodes ? (complete ?? []) : episodes }

  func perform() {
    Task {
      await model.perform(client: client, clip: clip, episodes: batchRows, finished: finished)
    }
  }

  var body: some View {
    NavigationStack {
      Form {
        if let plan = model.plan {
          if let subscriptions = plan.subscriptions, model.deleteSubscriptions {
            if subscriptions.isEmpty {
              Text("未匹配到关联订阅。").foregroundStyle(.secondary)
            } else {
              Section("将同时删除 \(subscriptions.count) 个订阅") {
                ForEach(subscriptions.indices, id: \.self) { index in
                  Text(verbatim: subscriptions[index])
                }
              }
            }
          }
          Section("将永久删除 \(plan.files.count) 个文件，预计释放 \(size(plan.reclaimable))") {
            Text(plan.exclusive == true ? "已扣除报告的共享数据块。" : "未核实共享数据块，实际释放空间可能更少。").font(.caption)
            ForEach(plan.files.indices, id: \.self) { index in
              let file = plan.files[index]
              VStack(alignment: .leading) {
                Text(verbatim: file.path).textSelection(.enabled)
                Text("\(size(file.bytes)) · \(file.links) 个硬链接").foregroundStyle(.secondary)
              }
            }
          }
          Text("已扣除硬链接。快照、压缩或稀疏文件可能影响实际释放空间。")
            .font(.caption).foregroundStyle(.secondary)
          TextField("输入“确认永久删除”", text: $model.phrase).mediaField()
          Button("返回修改范围") {
            model.plan = nil
            model.phrase = ""
          }
          Button("永久删除", role: .destructive) { perform() }
            .buttonStyle(MediaButtonStyle(.primary))
            .disabled(model.phrase != DeletePlan.phrase)
        } else if !model.needsReview {
          selection
        }
        if model.busy { MediaLoading() }
        if !model.message.isEmpty { MediaNotice(model.message, .error).textSelection(.enabled) }
      }.formStyle(.grouped).disabled(model.busy)
        .navigationTitle("删除服务器源文件")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button(model.needsReview ? "关闭" : "取消") { model.shown = false }.disabled(model.busy)
          }
        }
    }.mediaDismissDisabled(model.busy)
      .task(id: model.scope) {
        guard model.scope == "batch", clip.supportsEpisodes, complete == nil else { return }
        batchFailed = false
        do {
          complete = try await EpisodeSection.load(
            client: client, library: clip.libraryID, clip: clip, compact: true
          ).rows
        } catch { if !Task.isCancelled { batchFailed = true } }
      }
      #if os(macOS)
        .mediaPanelSize(520, 460, minimum: 420)
      #endif
  }

  private var selection: some View {
    Section("将同时删除匹配的外挂字幕和元数据，无法撤销。") {
      Picker("范围", selection: $model.scope) {
        Text("当前版本").tag("version")
        Text("同一集或影片的所有版本").tag("episode")
        if !clip.series.isEmpty { Text("整部作品").tag("work") }
        if clip.supportsEpisodes || episodes.count > 1 { Text("批量选择版本").tag("batch") }
      }
      if model.scope == "batch" {
        if clip.supportsEpisodes && complete == nil {
          if batchFailed {
            MediaNotice("读取失败，请重新选择范围", .error)
          } else {
            MediaLoading("正在读取完整集数")
          }
        }
        ForEach(batchRows, id: \.id) { item in
          Toggle(isOn: $model.selected.mediaChecked([item.id])) {
            VStack(alignment: .leading) {
              Text(verbatim: URL(fileURLWithPath: item.path).lastPathComponent)
              Text(verbatim: item.path).font(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            }
          }.toggleStyle(MediaCheckboxStyle())
        }
      }
      Toggle("同时删除关联订阅", isOn: $model.deleteSubscriptions)
      if model.deleteSubscriptions && clip.supportsEpisodes {
        Text("即使只删除一个版本，也会取消对应整季的订阅。")
          .font(.caption).foregroundStyle(.secondary)
      }
      Button("预览删除清单") { perform() }.buttonStyle(MediaButtonStyle())
        .disabled(!model.canPreview(batchRows))
    }
  }

  private func size(_ bytes: Int64) -> String {
    ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
  }

}
