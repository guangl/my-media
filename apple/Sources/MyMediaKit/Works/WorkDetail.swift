import SwiftUI

struct WorkDetail: View {
  let client: PlaybackClient
  var item = ""
  var work = ""
  @State private var suggestions: [WorkPage.Suggestion] = []
  @State private var renaming = false
  @State private var selecting = false
  @State private var group: WorkGroup?
  @State private var clips: [String: Clip] = [:]
  @State private var editing: WorkGroup.Member?
  @State private var name = ""
  @State private var saving = false
  @State private var failed = false
  @State private var saveFailed = false
  @State private var refresh = 0

  var body: some View {
    Group {
      if failed {
        Button("作品读取失败，重试") { refresh += 1 }
      } else if let group {
        List {
          VStack(alignment: .leading, spacing: 8) {
            Text(group.display).font(.largeTitle.bold())
            Text(group.subtitle).font(.headline).foregroundStyle(.secondary)
          }.padding(.vertical, 10).listRowBackground(Color.clear)
          if group.items.isEmpty {
            Text("作品已保留。片源重新入库后可继续浏览。")
          }
          ForEach(group.kinds, id: \.self) { kind in
            Section(WorkGroup.labels[kind] ?? kind) {
              ForEach(group.items.filter { $0.kind == kind }) { member in
                HStack {
                  if let clip = clips[member.id] {
                    NavigationLink {
                      ClipDetail(client: client, library: clip.libraryID, clip: clip)
                    } label: {
                      HStack(spacing: 14) {
                        WorkArtwork(
                          client: client, clip: clip, title: member.year, kind: member.kind
                        )
                        .frame(width: 58, height: 84).clipShape(.rect(cornerRadius: 7))
                        VStack(alignment: .leading, spacing: 6) {
                          Text(member.title).font(.headline)
                          Text(
                            [member.year, member.basis ?? "", "\(member.files) 个文件"]
                              .filter { !$0.isEmpty }.joined(separator: " · ")
                          )
                          .font(.caption).foregroundStyle(.secondary)
                        }
                        if member.saved { Image(systemName: "heart.fill").foregroundStyle(.pink) }
                      }
                    }
                  } else {
                    Text(member.title + " · 暂不可用")
                  }
                  Spacer()
                  Menu("调整作品归属", systemImage: "ellipsis.circle") {
                    Button("归入自定义作品…") {
                      name = group.title
                      editing = member
                    }
                    if group.items.count > 1 {
                      Button("拆为独立作品") { change(member, "separate") }
                    }
                    if member.edited {
                      Button("恢复自动关联") { change(member, "reset") }
                    }
                  }.labelStyle(.iconOnly).menuStyle(.borderlessButton).fixedSize()
                }.padding(.vertical, 4)
              }
            }
          }
          if !suggestions.isEmpty {
            Section("名称相近 · 确认后才归入") {
              ForEach(suggestions) { candidate in
                HStack {
                  Text(
                    [candidate.title, WorkGroup.labels[candidate.kind] ?? "", candidate.year]
                      .filter { !$0.isEmpty }.joined(separator: " · "))
                  Spacer()
                  Button("归入本作品") { join(candidate.id, group.id) }.buttonStyle(.borderless)
                }
              }
            }
          }
        }
        .toolbar {
          Button(
            group.saved == true ? "取消收藏作品" : "收藏作品",
            systemImage: group.saved == true ? "heart.fill" : "heart"
          ) {
            update(group.id, group.saved == true ? "unsave" : "save")
          }
          Menu("作品管理", systemImage: "ellipsis.circle") {
            Button("添加影片或剧集…") { selecting = true }
            Button("修改作品名称…") {
              name = group.title
              renaming = true
            }
          }
        }
        .sheet(isPresented: $selecting) {
          WorkPicker(client: client, target: group) { id in join(id, group.id) }
        }
        .alert("修改作品名称", isPresented: $renaming) {
          TextField("作品名称", text: $name)
          Button("取消", role: .cancel) {}
          Button("保存") { update(group.id, "rename") }
            .disabled(
              !(1...160).contains(name.trimmingCharacters(in: .whitespacesAndNewlines).count))
        }
      } else {
        ProgressView()
      }
    }
    .navigationTitle("作品详情")
    .disabled(saving)
    .task(id: refresh) {
      failed = false
      do {
        let page = try await client.works(WorkQuery(item: item, work: work))
        guard let current = page.groups.first else { throw URLError(.resourceUnavailable) }
        let rows = try await client.clips(current.items.map(\.id))
        try Task.checkCancellation()
        clips = Dictionary(rows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        group = current
        suggestions = page.suggestions
      } catch {
        if !Task.isCancelled { failed = true }
      }
    }
    .alert(
      "归入指定作品",
      isPresented: Binding(
        get: { editing != nil }, set: { if !$0 { editing = nil } }
      ), presenting: editing
    ) { member in
      TextField("作品名称", text: $name)
      Button("取消", role: .cancel) {}
      Button("保存") { change(member, "assign") }
        .disabled(!(1...160).contains(name.trimmingCharacters(in: .whitespacesAndNewlines).count))
    } message: { member in
      Text("《\(member.title)》的全部分集和版本将按输入的名称建立或复用自定义分组。要加入已有作品，请从目标作品选择「添加影片或剧集」。不会移动文件或更改进度。")
    }
    .alert("未能保存作品归属，请重试", isPresented: $saveFailed) {}
  }

  private func change(_ member: WorkGroup.Member, _ action: String) {
    update(member.id, action)
  }

  private func join(_ id: String, _ workID: String) {
    selecting = false
    update(id, "join", target: workID)
  }

  private func update(_ id: String, _ action: String, target: String = "") {
    saving = true
    Task {
      defer { saving = false }
      do {
        try await client.editWork(id, action: action, name: name, work: target)
        refresh += 1
      } catch {
        saveFailed = true
      }
    }
  }
}

private struct WorkPicker: View {
  let client: PlaybackClient
  let target: WorkGroup
  let add: (String) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var term = ""
  @State private var results: [WorkGroup] = []
  @State private var message = ""
  @State private var offset = 0
  @State private var more = false

  var body: some View {
    NavigationStack {
      List {
        Text("选择要归入《\(target.title)》的影片或整剧。此操作会更改其原有归属。")
          .foregroundStyle(.secondary)
        if !message.isEmpty { Text(message) }
        ForEach(results) { group in
          Section(group.title) {
            ForEach(group.items) { member in
              Button {
                add(member.id)
              } label: {
                Label(
                  [member.title, WorkGroup.labels[member.kind] ?? "", member.year]
                    .filter { !$0.isEmpty }.joined(separator: " · "), systemImage: "plus.circle")
              }
            }
          }
        }
        if offset > 0 || more {
          HStack {
            Button("上一页") { offset -= 40 }.disabled(offset == 0)
            Button("下一页") { offset += 40 }.disabled(!more)
          }.buttonStyle(.borderless)
        }
      }.searchable(text: $term, prompt: "查找影片或剧集")
        .navigationTitle("添加到作品")
        .toolbar { Button("取消") { dismiss() } }
        .onChange(of: term) { offset = 0 }
        .task(id: WorkQuery(search: term, offset: offset)) {
          results = []
          message = "正在查找…"
          do {
            try await Task.sleep(for: .milliseconds(250))
            let page = try await client.works(WorkQuery(search: term, offset: offset))
            try Task.checkCancellation()
            results = page.groups.filter { $0.id != target.id && !$0.items.isEmpty }
            more = page.more
            message = results.isEmpty ? "本页没有其他影片或剧集" : ""
          } catch {
            if !Task.isCancelled { message = "查找失败，请稍后重试" }
          }
        }
    }
    #if os(macOS)
      .frame(minWidth: 480, minHeight: 420)
    #endif
  }
}
