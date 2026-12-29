import Foundation
import MyMediaUI
import SwiftUI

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
