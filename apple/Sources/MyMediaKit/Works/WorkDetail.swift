import SwiftUI

struct WorkDetail: View {
  let client: PlaybackClient
  let item: String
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
                            [member.year, clip.libraryName, "\(member.files) 个文件"]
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
                    Button("归入指定作品…") {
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
        let page = try await client.works(WorkQuery(item: item))
        guard let current = page.groups.first else { throw URLError(.resourceUnavailable) }
        let rows = try await client.clips(current.items.map(\.id))
        try Task.checkCancellation()
        clips = Dictionary(rows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        group = current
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
      Text("《\(member.title)》的全部分集和版本将归入同名作品。不会移动文件或更改进度。")
    }
    .alert("未能保存作品归属，请重试", isPresented: $saveFailed) {}
  }

  private func change(_ member: WorkGroup.Member, _ action: String) {
    saving = true
    Task {
      defer { saving = false }
      do {
        try await client.editWork(member.id, action: action, name: name)
        refresh += 1
      } catch {
        saveFailed = true
      }
    }
  }
}
