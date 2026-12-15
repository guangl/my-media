import Foundation
import SwiftUI

private struct MovieSetPoster: View {
  let group: MovieSet
  let width: CGFloat?
  var body: some View {
    AsyncImage(url: MovieSet.artwork(group.poster)) { phase in
      if let image = phase.image {
        image.resizable().scaledToFit()
      } else {
        Color.indigo.opacity(0.18).overlay(Image(systemName: "film.stack").font(.title))
      }
    }.aspectRatio(2 / 3, contentMode: .fit).frame(width: width)
      .clipShape(.rect(cornerRadius: 8))

  }
}

struct MovieSetCard: View {
  let group: MovieSet
  var grid = false
  var body: some View {
    let layout =
      grid ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 14))
    layout {
      MovieSetPoster(group: group, width: grid ? nil : 64)
      VStack(alignment: .leading, spacing: 4) {
        Label(group.title, systemImage: "film.stack").font(.headline).lineLimit(2)
        Text(group.counts).font(.caption).foregroundStyle(.secondary)
      }
    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
  }
}

struct MovieSetDirectory: View {
  let client: PlaybackClient
  let groups: [MovieSet]
  var body: some View {
    List(groups) { group in
      NavigationLink {
        MovieSetView(client: client, group: group)
      } label: {
        MovieSetCard(group: group)
      }
    }.navigationTitle("电影合集")
  }
}

struct MovieSetView: View {
  let client: PlaybackClient
  let group: MovieSet
  @State private var clips: [String: Clip] = [:]
  @State private var failed = false
  @State private var retry = 0

  var body: some View {
    MovieSetContent(client: client, group: group, clips: clips, failed: failed) { retry += 1 }
      .task(id: retry) {
        failed = false
        do {
          let ids = group.items.flatMap(\.versions).filter(\.playable).map(\.id)
          let results = try await client.clips(ids)
          try Task.checkCancellation()
          clips = Dictionary(results.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
          failed = !ids.isEmpty && clips.isEmpty
        } catch {
          if !Task.isCancelled { failed = true }
        }
      }
  }
}

struct MovieSetContent: View {
  let client: PlaybackClient
  let group: MovieSet
  let clips: [String: Clip]
  let failed: Bool
  let retry: () -> Void
  @State private var choices = [String: String]()

  var body: some View {
    let queue = group.queue(clips, choices: choices)
    List {
      Section {
        if let backdrop = MovieSet.artwork(group.backdrop) {
          AsyncImage(url: backdrop) { image in
            image.resizable().scaledToFit().clipShape(.rect(cornerRadius: 10))
          } placeholder: {
            EmptyView()
          }
        }
        HStack(spacing: 16) {
          MovieSetPoster(group: group, width: 72)
          VStack(alignment: .leading, spacing: 6) {
            Text(group.title).font(.title2.bold())
            Text(group.counts).font(.subheadline).foregroundStyle(.secondary)
            if !group.summary.isEmpty { Text(group.summary) }
          }
        }.padding(.vertical, 8)
        if failed {
          Button("读取版本失败，重试", action: retry)
        } else if let first = queue.first {
          NavigationLink {
            PlayerScreen(
              client: client, clip: first, episodes: queue, mode: "auto", movieSet: true)
          } label: {
            Label("按顺序播放 \(queue.count) 部", systemImage: "play.fill")
          }
        } else if group.items.contains(where: { $0.selected(choices) != nil }) && clips.isEmpty {
          ProgressView("正在读取版本…")
        }
      }
      Section(group.custom ? "自定义顺序" : "上映顺序") {
        ForEach(group.items, id: \.key) { film in
          VStack(alignment: .leading, spacing: 6) {
            Text(film.title).font(.headline)
            Text([film.date, film.status].filter { !$0.isEmpty }.joined(separator: " · "))
              .font(.caption).foregroundStyle(.secondary)
            if let version = film.selected(choices) {
              if film.versions.count > 1 {
                Picker(
                  "播放版本",
                  selection: Binding(
                    get: { version.id }, set: { choices[film.key] = $0 })
                ) {
                  ForEach(film.versions) { copy in
                    Text(URL(fileURLWithPath: copy.path).lastPathComponent)
                      .tag(copy.id).disabled(!copy.playable)
                  }
                }
              }
              if let clip = clips[version.id] {
                NavigationLink {
                  ClipDetail(client: client, library: clip.libraryID, clip: clip)
                } label: {
                  HStack {
                    Text("影片详情")
                    Spacer()
                    ClipProgress(item: clip)
                  }
                }
              }
            }
          }
        }
      }
    }.navigationTitle(group.title)
  }
}

struct MovieSetMenu: View {
  let client: PlaybackClient
  let sets: MovieSets
  let key: String
  @Binding var override: Bool?
  @State private var directory = false

  var body: some View {
    let merged = override ?? sets.collapsed
    Menu("电影合集", systemImage: "film.stack") {
      Button("全部合集（\(sets.visible.count)）") { directory = true }
      Button(merged ? "独立显示影片" : "合并显示系列") {
        override = !merged
        UserDefaults.standard.set(!merged, forKey: key)
      }
      Button("跟随媒体库设置") {
        override = nil
        UserDefaults.standard.removeObject(forKey: key)
      }
    }.labelStyle(.iconOnly)
      .navigationDestination(isPresented: $directory) {
        MovieSetDirectory(client: client, groups: sets.visible)
      }
  }
}
