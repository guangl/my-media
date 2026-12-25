import Foundation
import MyMediaAPI
import SwiftData
import SwiftProtobuf

typealias LibraryDelta = Mymedia_V1_LibraryChangesResponse

@Model final class MirroredItem {
  #Index<MirroredItem>([\.server, \.item], [\.server, \.title])
  var server: String
  var item: String
  var title: String
  var terms: String
  var payload: Data
  init(_ server: String, _ clip: Clip, bytes: Data) {
    self.server = server
    item = clip.id
    title = clip.display
    terms =
      ([clip.display, clip.series, clip.libraryName, clip.path, clip.externalID]
      + clip.fields.map(\.value)).joined(separator: "\n")
    payload = bytes
  }
  var size: Int { terms.utf8.count + title.utf8.count + payload.count }
}

@Model final class MirrorCheckpoint {
  @Attribute(.unique) var server: String
  var cursor = ""
  var imageBytes = 0
  var imageCount = 0
  var indexedImages = false
  var count = 0
  var size = 0
  init(_ server: String) { self.server = server }
}

struct MirrorStatus: Equatable, Sendable {
  let cursor: String
  let count: Int
  let size: Int
  let imageBytes: Int
  let imageCount: Int
}
