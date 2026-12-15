import Foundation
import SwiftData
import Testing

@testable import MyMediaKit

private let mediaServer = "http://localhost"

private func sampleImage() throws -> Data {
  try #require(
    Data(
      base64Encoded:
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    ))
}

private func artworkBatch(_ range: Range<Int>) -> LibraryDelta {
  var page = LibraryDelta()
  page.cursor = "through-\(range.upperBound)"
  page.reset = range.lowerBound == 0
  page.items = range.map { index in
    var film = Clip()
    film.id = "film-\(index)"
    film.path = "film-\(index).mp4"
    film.thumbnail = "/images/posters/\(index).png"
    return film
  }
  return page
}

@Test func mirrorImageLimitTrimsOldestAndRestoresReferences() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let pixel = try sampleImage()
  let limit = 1 << 20
  let first = artworkBatch(0..<10)
  let last = artworkBatch(10..<12)
  let server = mediaServer
  do {
    let cache = try LibraryMirror(directory: root)
    for batch in [first, last] {
      try await cache.apply(batch, server: server, limit: limit)
      try await cache.fillImages(server, limit: limit) { _ in pixel }
    }
    try await cache.progress(server, item: "film-0", watched: false, position: 4800)
    try await cache.apply(artworkBatch(0..<1), server: "other", limit: limit)
    try await cache.fillImages("other", limit: limit) { _ in pixel }
    try await cache.trimImages(limit: 2 * pixel.count)
    #expect(try await cache.status("other").imageBytes == pixel.count)
  }
  let cache = try LibraryMirror(directory: root)
  let after = try await cache.status(server)
  #expect(after.cursor == last.cursor && after.count == 12)
  #expect(after.imageCount == 2 && after.imageBytes == 2 * pixel.count)
  let films = try await cache.page(server, query: "", offset: 0)
  #expect(films.first { $0.id == "film-0" }?.progress.position == 4800)
  for film in first.items { #expect(try await cache.image(server, path: film.thumbnail) == nil) }
  for film in last.items { #expect(try await cache.image(server, path: film.thumbnail) == pixel) }
  try await cache.fillImages(server, limit: limit) { _ in pixel }
  #expect(try await cache.status(server).imageCount == 12)
  var removal = LibraryDelta()
  removal.cursor = "removed"
  removal.removed = first.items.map(\.id)
  try await cache.apply(removal, server: server, limit: limit)
  #expect(try await cache.status(server).imageCount == 2)
}

@Test @MainActor func mirrorImageResizeProtectsPendingProgressAndDownloads() async throws {
  let name = UUID().uuidString
  let root = FileManager.default.temporaryDirectory.appending(path: name)
  let storage = try #require(UserDefaults(suiteName: name))
  defer {
    try? FileManager.default.removeItem(at: root)
    storage.removePersistentDomain(forName: name)
  }
  let cache = try LibraryMirror(directory: root.appending(path: "mirror"))
  let store = try DownloadStore(directory: root.appending(path: "downloads"))
  let batch = artworkBatch(0..<2)
  let pixel = try sampleImage()
  let film = batch.items[0]
  let row = try store.entry(mediaServer, clip: film)
  try Data([1, 2]).write(to: row.file(in: store.directory))
  row.size = 2
  row.received = 2
  store.persist()
  let journal = ProgressJournal(storage: storage)
  var request = WatchRequest()
  request.itemID = film.id
  request.session = "offline"
  request.position = 4800
  journal.record(request, for: mediaServer)
  try await cache.apply(batch, server: mediaServer, limit: 1 << 20)
  try await cache.fillImages(mediaServer, limit: pixel.count) { _ in pixel }
  try await cache.fillImages(mediaServer, limit: pixel.count * 2) { _ in
    try await cache.trimImages(limit: 0)
    return pixel
  }
  #expect(try await cache.status(mediaServer).imageCount == 0)
  #expect(try await cache.status(mediaServer).imageBytes == 0)
  #expect(try await cache.status(mediaServer).count == 2)
  let file = try #require(store.localFile(row))
  #expect(try Data(contentsOf: file) == Data([1, 2]))
  #expect(ProgressJournal(storage: storage).pending(mediaServer)["offline"] != nil)
}

private enum LegacyArtwork {
  @Model final class MirrorImage {
    #Index<MirrorImage>([\.server, \.path], [\.server, \.retry])
    var server: String
    var path: String
    var references: Int
    var retry: Date
    @Attribute(.externalStorage) var bytes: Data?

    init(server: String, path: String, bytes: Data) {
      self.server = server
      self.path = path
      references = 1
      retry = .distantFuture
      self.bytes = bytes
    }
  }

  static func write(_ root: URL, pixel: Data) throws {
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    let config = ModelConfiguration(
      url: root.appending(path: "catalog.store"), cloudKitDatabase: .none)
    let container = try ModelContainer(
      for: MirroredItem.self, MirrorCheckpoint.self, MirrorImage.self, configurations: config)
    let context = ModelContext(container)
    let state = MirrorCheckpoint(mediaServer)
    state.cursor = "old-cursor"
    state.imageBytes = pixel.count
    state.imageCount = 1
    context.insert(state)
    context.insert(MirrorImage(server: mediaServer, path: "/images/legacy", bytes: pixel))
    try context.save()
  }
}

@Test func mirrorImageLimitMigratesLegacyExternalData() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let pixel = try sampleImage()
  try LegacyArtwork.write(root, pixel: pixel)
  let mirror = try LibraryMirror(directory: root)
  #expect(try await mirror.image(mediaServer, path: "/images/legacy") == pixel)
  try await mirror.trimImages(limit: 0)
  let status = try await mirror.status(mediaServer)
  #expect(status.cursor == "old-cursor" && status.imageBytes == 0 && status.imageCount == 0)
}

@Test(.enabled(if: ProcessInfo.processInfo.environment["MYMEDIA_IMAGE_LIMIT_BENCH"] != nil))
func mirrorImageLimitMeasuresLargeBlobs() async throws {
  let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: root) }
  let pixel = try sampleImage()
  let padded = pixel + Data(repeating: 1, count: (4 << 20) - pixel.count)
  let directory = root.appending(path: "mirror")
  let mirror = try LibraryMirror(directory: directory)
  try await mirror.apply(artworkBatch(0..<24), server: mediaServer, limit: 1 << 20)
  try await mirror.fillImages(mediaServer, limit: 128 << 20) { _ in padded }
  let before = try await mirror.status(mediaServer)
  let disk = await mirror.allocatedBytes()
  let start = ContinuousClock.now
  try await mirror.trimImages(limit: 64 << 20)
  let duration = start.duration(to: .now)
  let after = try await mirror.status(mediaServer)
  #expect(before.imageBytes == 96 << 20 && after.imageBytes == 64 << 20)
  #expect(after.imageCount == 16 && after.count == 24)
  let trimmed = await mirror.allocatedBytes()
  let reopened = try LibraryMirror(directory: directory)
  var retained = 0
  for film in artworkBatch(0..<24).items {
    if let data = try await reopened.image(mediaServer, path: film.thumbnail) {
      #expect(data == padded)
      retained += 1
    }
  }
  #expect(retained == 16)
  print("Image trim", duration, "disk", disk, trimmed)
}
