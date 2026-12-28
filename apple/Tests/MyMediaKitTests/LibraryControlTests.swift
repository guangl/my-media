import SwiftUI
import Testing

@testable import MyMediaKit
@testable import MyMediaUI

@MainActor
struct LibraryControlTests {
  @Test func compactDownloadScopesKeepTheExistingEligibilityRules() {
    var clip = Clip()
    clip.id = "current"
    clip.playable = true
    let movie = DownloadSelection(clip: clip, episodes: []) { _ in }
    #expect(movie.compactScopes.map(\.value) == [.current])
    #expect(movie.compactScopes.first?.title == "当前电影")

    clip.episode = "1"
    let single = DownloadSelection(clip: clip, episodes: []) { _ in }
    #expect(single.compactScopes.map(\.value) == [.current])
    #expect(single.compactScopes.first?.title == "当前集")
    var next = clip
    next.id = "next"
    next.episode = "2"
    let series = DownloadSelection(clip: clip, episodes: [clip, next]) { _ in }
    #expect(series.compactScopes.map(\.value) == [.current, .season, .series, .custom])
    next.playable = false
    let unavailable = DownloadSelection(clip: clip, episodes: [clip, next]) { _ in }
    #expect(unavailable.compactScopes.map(\.value) == [.current, .season, .series])
  }

  @Test func clearingAChipRemovesOnlyItsOwnCatalogCriterion() {
    var rules = CatalogRules(values: ["favorite": "yes", "status": "ended"], order: "rating_desc")
    let draft = Binding(get: { rules }, set: { rules = $0 })
    let all = MediaOption("", "全部")
    let ongoing = MediaOption("ongoing", "连载中")
    let chips = MediaFilterChips("播出状态", selection: draft["status"], options: [all, ongoing])
    chips.choose(ongoing)
    #expect(rules["status"] == "ongoing")
    chips.choose(all)
    #expect(rules.values == ["favorite": "yes"])
    #expect(rules.order == "rating_desc")
  }

  @Test func playlistCheckboxOnlyRemovesTheMarkedItems() {
    var playlist = Playlist.new(["first", "second", "third"])
    playlist.currentID = "second"
    playlist.coverID = "first"
    var clips = playlist.items.map { id in
      var clip = Clip()
      clip.id = id
      return clip
    }
    var marked: Set<String> = ["first", "third"]
    let selection = Binding(get: { marked }, set: { marked = $0 })
    selection.mediaChecked(["first"]).wrappedValue = false
    selection.mediaChecked(["second"]).wrappedValue = true
    playlist.removeSelection(&marked, clips: &clips)
    #expect(marked.isEmpty)
    #expect(playlist.items == ["first"])
    #expect(clips.map(\.id) == playlist.items)
    #expect(playlist.currentID.isEmpty)
    #expect(playlist.coverID == "first")
  }
}
