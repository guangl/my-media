import MyMediaUI
import SwiftUI

extension CatalogBrowser {
  func card(_ clip: Clip) -> some View {
    VStack(alignment: .leading, spacing: 7) {
      if layout.above { caption(clip) }
      PosterCover(client: client, clip: clip).overlay(alignment: .topTrailing) {
        let summary = ViewingChanges.shared.summary(client.address, clip, summaries[clip.id])
        if showsStatus,
          let status = ViewingChanges.shared.status(client.address, clip, summary)
        {
          MediaBadge(
            status.badge(summary: summary),
            symbol: status == .finished ? "checkmark" : nil,
            color: status == .finished
              ? Color(red: 0.04, green: 0.36, blue: 0.30)
              : status == .watching
                ? Color(red: 0.24, green: 0.23, blue: 0.62) : .black.opacity(0.76))
        }
      }
      if !layout.above { caption(clip) }
    }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
  }

  @ViewBuilder private func quality(_ clip: Clip) -> some View {
    if layout.fields.contains(.technical), !clip.technical.isEmpty {
      let technical = clip.technical.uppercased()
      let badges = ["8K", "4K", "2160P", "1080P", "HDR", "DOLBY VISION"].filter {
        technical.contains($0)
      }
      if !badges.isEmpty {
        Text(badges.joined(separator: " · ")).font(.caption.bold()).padding(4)
          .background(.secondary.opacity(0.15), in: RoundedRectangle(cornerRadius: 5))
      }
    }
  }

  private func caption(_ clip: Clip) -> some View {
    VStack(alignment: .leading, spacing: 4) {
      if query.allLibraries { Text(clip.libraryName).font(.caption).foregroundStyle(.secondary) }
      if clip.favorite {
        Label("已收藏", systemImage: "heart.fill").font(.caption).foregroundStyle(.pink)
      }
      quality(clip)
      if layout.fields.contains(.title) {
        let workTitle =
          query.group == "work" || (query.search.isEmpty && ["anime", "series"].contains(kind))
        Text(workTitle && !clip.series.isEmpty ? clip.series : clip.display)
          .font(.body.weight(.semibold)).lineLimit(1)
      }
      if !embedded, layout.fields.contains(.episodes), let text = summaries[clip.id]?.posterCaption,
        !text.isEmpty
      {
        Text(text).font(.caption).foregroundStyle(.secondary).lineLimit(1)
      }
      let details = clip.matchDetails(query.group)
      if !details.isEmpty { Text(details).font(.caption).lineLimit(3) }
      let counts =
        embedded && layout.fields.contains(.episodes)
        ? summaries[clip.id]?.posterCaption : nil
      let extras = [layout.details(clip), counts ?? ""].filter { !$0.isEmpty }
        .joined(separator: " · ")
      if !extras.isEmpty {
        Text(extras).font(embedded ? .caption : .subheadline).foregroundStyle(.secondary).lineLimit(
          embedded ? 2 : 3)
      }
      if layout.fields.contains(.technical), !clip.technical.isEmpty {
        Text(clip.technical)
          .font(.caption).foregroundStyle(.secondary).lineLimit(2)
      }
    }
  }
}
