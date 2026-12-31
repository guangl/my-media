import MyMediaUI
import SwiftUI

extension CatalogBrowser {
  var needsSummaries: Bool {
    if phoneSearch { return query.group != "episode" }
    if workWall { return true }
    return !query.allLibraries
      && (layout.fields.contains(.episodes) || (showsStatus && kind != "movie"))
  }

  var usesPosterGrid: Bool {
    expanded && (phoneSearch || !["music", "novel", "comic"].contains(kind))
  }

  var workWall: Bool { expanded && !phoneSearch && ["anime", "series"].contains(kind) }

  var showsSets: Bool {
    kind == "movie" && !query.allLibraries && query.search.isEmpty && query.filter.isEmpty
      && query.rules.values.isEmpty
  }

  var catalogPlaceholder: some View {
    ScrollView {
      LazyVGrid(columns: columns, spacing: CGFloat(style.spacing)) {
        ForEach(0..<18, id: \.self) { _ in
          VStack(alignment: .leading, spacing: 8) {
            RoundedRectangle(cornerRadius: CGFloat(style.radius))
              .aspectRatio(PosterLayout.aspect, contentMode: .fit)
            Capsule().frame(height: 11).padding(.trailing, 22)
            Capsule().frame(width: 48, height: 9)
          }.foregroundStyle(.primary.opacity(0.085))
        }
      }.padding().modifier(LoadingPulse(enabled: style.motion))
    }.accessibilityElement(children: .ignore).accessibilityLabel("正在加载媒体库")
  }

  @ViewBuilder var profileResults: some View {

    let profiles = Favorite.matches(query.search, group: query.group, clips: pages.items)
    if !profiles.isEmpty {
      ScrollView(.horizontal) {
        HStack {
          ForEach(profiles, id: \.self) { person in
            NavigationLink {
              CreditProfile(store: ShelfStore.shared(client), person: person)
            } label: {
              Label(
                person.displayName,
                systemImage: person.kind == "person" ? "person.crop.circle" : "theatermasks")
            }.buttonStyle(MediaButtonStyle())
          }
        }.padding(.horizontal)
      }
    }
  }
  @ViewBuilder func results(_ wall: MovieSets.Wall) -> some View {
    profileResults
    if wall.count == 0, let sets {
      NavigationLink("查看全部合集") {
        MovieSetDirectory(client: client, groups: sets.visible)
      }.padding()
    }
    LazyVGrid(
      columns: columns,
      spacing: CGFloat(style.spacing)
    ) {
      ForEach(wall.groups) { group in
        NavigationLink {
          MovieSetView(client: client, group: group)
        } label: {
          MovieSetCard(group: group, client: client, grid: true)
        }.buttonStyle(MediaCardButtonStyle())
      }
      ForEach(wall.clips, id: \.id) { clip in
        NavigationLink {
          let source = clip.libraryID.isEmpty ? query.library : clip.libraryID
          let type = clip.libraryKind.isEmpty ? kind : clip.libraryKind
          if ["music", "novel", "comic"].contains(type) {
            LocalIndex(client: client, library: source, item: clip, kind: type, related: wall.clips)
          } else {
            ClipDetail(
              client: client, library: source, clip: clip,
              entry: query.group == "episode" ? .exact : .work)
          }
        } label: {
          if phoneSearch
            && !["music", "novel", "comic"].contains(
              clip.libraryKind.isEmpty ? kind : clip.libraryKind)
          {
            searchPoster(clip)
          } else {
            card(clip)
          }
        }.buttonStyle(MediaCardButtonStyle())
      }
    }.padding(.horizontal, compact ? 16 : Cinema.inset).padding(
      .vertical, embedded ? 0 : 6)
  }

  private func searchPoster(_ clip: Clip) -> some View {
    var item = clip
    if !item.series.isEmpty { item.title = item.series }
    let summary = ViewingChanges.shared.summary(client.address, item, summaries[item.id])
    return HomeTile(
      item: item, client: client, resume: false, libraryWork: query.group != "episode",
      summary: summary, status: ViewingChanges.shared.status(client.address, item, summary),
      saved: item.favorite)
  }

}

extension CatalogBrowser {
  var embedded: Bool {
    #if os(macOS)
      false
    #else
      phoneRules != nil
    #endif
  }
  var showsStatus: Bool {
    layout.fields.contains(.progress) && ["movie", "anime", "series"].contains(kind)
  }
  var columns: [GridItem] {
    (phoneSearch ? PosterLayout() : layout).columns(
      grid: true, spacing: CGFloat(style.spacing), themeWidth: style.posterWidth, compact: compact)
  }
}
