import Foundation
import MyMediaUI
import SwiftUI

private struct MovieSetPoster: View {
  let group: MovieSet
  let client: PlaybackClient
  let width: CGFloat?
  @Environment(\.cinemaStyle) private var style
  @State private var local: Clip?
  var body: some View {
    Rectangle().fill(.secondary.opacity(0.08))
      .aspectRatio(PosterLayout.aspect, contentMode: .fit)
      .overlay {
        let url = Clip.cachedArtwork(group.poster, server: client.address)
        MediaArtwork(url: url, pixels: 720) { phase in
          if let image = phase.image {
            image.resizable().scaledToFill()
          } else if let local {
            Thumbnail(client: client, clip: local, fill: true)
          } else {
            Text(group.title).font(.headline).multilineTextAlignment(.center).padding(8)
              .task(id: group.id) {
                guard url == nil || phase.error != nil else { return }
                guard let results = try? await client.clips(Array(group.coverIDs.prefix(8))),
                  !Task.isCancelled
                else { return }
                local = results.first { !$0.thumbnail.isEmpty }
              }.id(phase.error != nil)
          }
        }
      }.frame(width: width).clipShape(.rect(cornerRadius: CGFloat(style.radius)))
      .shadow(color: .black.opacity(0.14), radius: 5, y: 2)
  }
}

struct MovieSetCard: View {
  let group: MovieSet
  let client: PlaybackClient
  var grid = false
  var body: some View {
    let layout =
      grid ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 14))
    layout {
      MovieSetPoster(group: group, client: client, width: grid ? nil : 64)
        .overlay(alignment: .topTrailing) {
          if grid {
            MediaBadge("合集", symbol: "film.stack")
          }
        }
      VStack(alignment: .leading, spacing: 4) {
        Text(group.title).font(.subheadline.weight(.semibold)).lineLimit(1)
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
        MovieSetCard(group: group, client: client)
      }
    }.overlay {
      if groups.isEmpty { MediaEmptyState("暂无电影合集", systemImage: "film.stack") }
    }.mediaPage().navigationTitle("电影合集")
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
    ScrollView {
      VStack(alignment: .leading, spacing: 20) {
        HStack(spacing: 20) {
          MovieSetPoster(group: group, client: client, width: 116)
          VStack(alignment: .leading, spacing: 12) {
            MediaHeading(group.title)
            Text(group.counts).font(.subheadline).foregroundStyle(.secondary)
            if !group.summary.isEmpty { Text(group.summary).lineLimit(4) }
            if failed {
              MediaRetry("读取版本失败，重试", action: retry)
            } else if let first = queue.first {
              PlaybackLink {
                PlayerScreen(
                  client: client, clip: first, episodes: queue, mode: "auto", movieSet: true)
              } label: {
                Label("按顺序播放 \(queue.count) 部", systemImage: "play.fill")
              }
            } else if group.items.contains(where: { $0.selected(choices) != nil }) && clips.isEmpty
            {
              MediaLoading("正在读取版本…")
            }
          }.frame(maxWidth: .infinity, alignment: .leading).buttonStyle(MediaButtonStyle(.primary))
        }.mediaCard()
        Text(group.custom ? "自定义顺序" : "上映顺序").font(.title3.bold())
        ForEach(Array(group.items.enumerated()), id: \.element.key) { index, film in
          let version = film.selected(choices)
          let selected = version.flatMap { clips[$0.id] }
          let row = HStack(spacing: 16) {
            Text(String(format: "%02d", index + 1)).monospacedDigit().foregroundStyle(.secondary)
            if let clip = selected {
              PosterCover(client: client, clip: clip).frame(width: 48)
            } else {
              Image(systemName: "film").foregroundStyle(.secondary).frame(width: 48, height: 72)
                .background(.secondary.opacity(0.08), in: .rect(cornerRadius: 8))
            }
            VStack(alignment: .leading, spacing: 6) {
              Text(film.title).font(.headline)
              Text([film.date, film.status].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            if let selected {
              ClipProgress(item: selected)
              Image(systemName: "chevron.right").foregroundStyle(.secondary)
            }
          }.padding(12).contentShape(Rectangle())
          VStack(alignment: .leading, spacing: 4) {
            if let selected {
              NavigationLink {
                ClipDetail(client: client, library: selected.libraryID, clip: selected)
              } label: {
                row
              }.buttonStyle(MediaCardButtonStyle())
            } else {
              row
            }
            if let version, film.versions.count > 1 {
              Picker(
                "播放版本",
                selection: Binding(get: { version.id }, set: { choices[film.key] = $0 })
              ) {
                ForEach(film.versions) { copy in
                  Text(URL(fileURLWithPath: copy.path).lastPathComponent)
                    .tag(copy.id).disabled(!copy.playable)
                }
              }
              .padding([.horizontal, .bottom], 12)
            }
          }.background(.secondary.opacity(0.06), in: .rect(cornerRadius: 12))
        }
      }.frame(maxWidth: 960).padding(20).frame(maxWidth: .infinity)
    }.mediaPage().navigationTitle(group.title)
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

struct PrivateSeriesLink: View {
  let client: PlaybackClient
  let item: Clip
  @State private var group: MovieSet?

  var body: some View {
    let name = item.detail("movieSeries")
    Group {
      if let group {
        NavigationLink {
          MovieSetView(client: client, group: group)
        } label: {
          Label("系列 · " + group.title, systemImage: "film.stack")
        }.buttonStyle(MediaCardButtonStyle()).foregroundStyle(.tint)
      } else {
        Text("系列 · " + name).foregroundStyle(.secondary)
      }
    }.task(id: item.id) {
      group = nil
      let sets = try? await client.movieSets(item.libraryID)
      guard !Task.isCancelled else { return }
      group = sets?.visible.first { $0.id.hasPrefix("av:") && $0.coverIDs.contains(item.id) }
    }
  }
}
