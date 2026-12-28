import Foundation
import SwiftProtobuf
import Testing

@testable import MyMediaKit

@Test @MainActor func downloadedBitmapPairAndCompanionsStayInTheCopy() throws {
  let directory = URL.temporaryDirectory.appending(path: UUID().uuidString)
  defer { try? FileManager.default.removeItem(at: directory) }
  let store = try DownloadStore(directory: directory)
  let client = PlaybackClient(address: "http://127.0.0.1:1")
  var clip = Clip()
  clip.id = "bitmap"
  clip.path = "movie.mp4"
  let row = try store.entry(client.address, clip: clip)
  var info = SessionInfo()
  info.duration = 120
  info.session = "download"
  info.sidecars = ["../../movie.idx", "movie.sup", "movie.mks"]
  info.externalAudio = ["../movie.flac"]
  row.playback = try info.serializedData()
  row.size = 3
  row.received = 3
  let index = store.sidecar(row, index: 0)
  let paired = index.appendingPathExtension("sub")
  let audio = store.localAudio(row, index: 0)
  let files = [
    try row.file(in: directory), index, paired, audio, store.sidecar(row, index: 1),
    store.sidecar(row, index: 2),
  ]
  for file in files { try Data([1, 2, 3]).write(to: file) }
  let local = try #require(OfflinePlayback(store: store, client: client, clip: clip, native: false))
  #expect(local.companionAudio == [audio])
  #expect(try local.graphicFile(0, paired: true) == paired)
  #expect(try local.graphicFile(2) == files.last)
  try FileManager.default.removeItem(at: paired)
  #expect(throws: URLError.self) { try local.graphicFile(0, paired: true) }
  try FileManager.default.createSymbolicLink(at: paired, withDestinationURL: audio)
  #expect(throws: URLError.self) { try local.graphicFile(0, paired: true) }
  local.finish()
  try store.remove(row)
  #expect(files.allSatisfy { !FileManager.default.fileExists(atPath: $0.path) })
}

@Test @MainActor func downloadedPosterCaptionSeparatesEpisodeFromTitle() {
  var episode = Clip()
  episode.series = "长篇剧名"
  episode.season = "1"
  episode.episode = "11"
  let copy = OfflineCopy(server: "home", clip: episode)
  copy.received = 390_300_000
  let size = ByteCountFormatter.string(fromByteCount: copy.received, countStyle: .file)
  #expect(copy.downloadCaption == "S1 E11 · " + size)
  let movie = OfflineCopy(server: "home", clip: Clip())
  movie.received = copy.received
  #expect(movie.downloadCaption == size)
}
