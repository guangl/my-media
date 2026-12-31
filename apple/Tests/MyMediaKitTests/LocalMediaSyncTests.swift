import Foundation
import MyMediaAPI
import Testing

@testable import MyMediaKit

private actor ProgressServer {
  var progress = LocalMediaProgress()
  var offline = false
  var loseReply = false

  func loseNextReply() { loseReply = true }
  var requests: [LocalMediaProgress] = []

  func disconnect(_ value: Bool) { offline = value }

  func send(_ request: URLRequest) async throws -> (Data, URLResponse) {
    guard !offline else { throw URLError(.notConnectedToInternet) }
    let url = try #require(request.url)
    var status = 200
    if request.httpMethod == "PUT" {
      let body = try #require(request.httpBody)
      let update = try JSONDecoder().decode(LocalMediaProgress.self, from: body)
      requests.append(update)
      if progress.version == update.version {
        progress = LocalMediaProgress(version: update.version + 1, position: update.position)
        if loseReply {
          loseReply = false
          throw URLError(.timedOut)
        }
      } else {
        status = 409
      }
    }
    let response = try #require(
      HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil))
    return (try JSONEncoder().encode(progress), response)
  }
}

@MainActor
struct LocalMediaSyncTests {
  private let key = LocalMediaKey(
    address: "https://test.invalid/proxy/", id: UUID().uuidString, revision: "19")

  @Test func rejectsInvalidURLsAndMalformedProgress() async throws {
    for invalid in ["-1", "2/3", "..", "1?x"] {
      #expect(throws: URLError.self) {
        try LocalMediaClient(key: .init(address: key.address, id: key.id, revision: invalid))
      }
    }
    let client = try LocalMediaClient(key: key) { request in
      let url = try #require(request.url)
      #expect(url.path.hasSuffix("/19/progress"))
      #expect(request.cachePolicy == .reloadIgnoringLocalCacheData)
      let response = try #require(
        HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
      let body = #"{"version":1,"index":0,"positionMs":-12,"fraction":0}"#
      return (Data(body.utf8), response)
    }
    #expect(
      client.audioURL.absoluteString == key.address + "api/local-media/" + key.id + "/19/audio")
    await #expect(throws: URLError.self) { try await client.progress() }
  }

  @Test func staleSessionCannotUndoAnotherDeviceOrSeekBack() async throws {
    let server = ProgressServer()
    let client = try LocalMediaClient(key: key, send: server.send)
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    let journal = LocalProgressJournal(storage: storage)
    let mac = journal.session(client)
    let phone = journal.session(client)
    try await mac.refresh()
    try await phone.refresh()
    mac.report(.init(index: 3, fraction: 0.43))
    await mac.flush()
    phone.report(.init(index: 8))
    await phone.flush()
    #expect(phone.blocked && !phone.dirty && phone.warning != nil)
    phone.report(.init(index: 9))
    #expect(await server.requests.count == 2)
    try await phone.refresh()
    #expect(phone.current.position == LocalMediaPosition(index: 3, fraction: 0.43))
    phone.report(.init(index: 1, fraction: 0.25))
    await phone.flush()
    try await mac.refresh()
    #expect(mac.current.version == 2)
    #expect(mac.current.position == LocalMediaPosition(index: 1, fraction: 0.25))
    mac.report(mac.current.position)
    #expect(!mac.dirty)
  }

  @Test func coalescesSeeksAndReplaysPendingPositionAfterRelaunch() async throws {
    let server = ProgressServer()
    let client = try LocalMediaClient(key: key, send: server.send)
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    let first = LocalProgressJournal(storage: storage).session(client)
    for number in 1...40 { first.report(.init(index: 1, positionMs: 3000 + number)) }
    await first.flush()
    #expect(await server.requests.count == 1)
    #expect(first.current.positionMs == 3040 && first.current.version == 1)
    await server.disconnect(true)
    first.report(.init(index: 3, positionMs: 9000))
    await first.flush()
    #expect(first.dirty && first.warning != nil)
    let relaunch = LocalProgressJournal(storage: storage)
    let next = relaunch.session(client)
    #expect(next.current.positionMs == 9000 && next.dirty)
    await server.disconnect(false)
    try await next.refresh()
    #expect(next.current.version == 2 && !next.dirty)
    #expect(await server.progress.positionMs == 9000)
    #expect(!LocalProgressJournal(storage: storage).session(client).dirty)
  }

  @Test func losesReplyAndKeepsTheLaterActionAfterReopening() async throws {
    let server = ProgressServer()
    let client = try LocalMediaClient(key: key, send: server.send)
    let suite = UUID().uuidString
    let storage = try #require(UserDefaults(suiteName: suite))
    defer { storage.removePersistentDomain(forName: suite) }
    let first = LocalProgressJournal(storage: storage).session(client)
    await server.loseNextReply()
    first.report(.init(index: 5))
    await first.flush()
    #expect(first.dirty && first.warning != nil)
    let second = LocalProgressJournal(storage: storage).session(client)
    second.report(.init(index: 7))
    await second.flush()
    #expect(!second.blocked && !second.dirty)
    #expect(await server.progress.index == 7)
    #expect(second.current.version == 2)
    await server.disconnect(true)
    let other = LocalProgressJournal(storage: storage).session(client)
    try await other.refresh(fallback: second.current)
    #expect(other.current == second.current && other.warning != nil)
    #expect(!other.dirty)
  }

  @Test func directoryLoadsAllUnitsButOnlyFirstPageOfComics() async throws {
    let client = CatalogClient { request in
      #expect(request.libraryID == "library" && request.contentsID == "file")
      return CatalogClient.Page.with { page in
        page.total = 101
        page.contents = (Int(request.offset)..<min(Int(request.offset) + 100, 101)).map { number in
          Mymedia_V1_ContentUnit.with { $0.title = String(number) }
        }
      }
    }
    let item = Clip.with { $0.id = "file" }
    let comics = try await LocalMediaDirectory.load(
      client, library: "library", item: item, comic: true)
    let book = try await LocalMediaDirectory.load(
      client, library: "library", item: item, comic: false)
    #expect(comics.total == 101 && comics.units.count == 100)
    #expect(book.units.count == 101 && book.units.last?.title == "100")
    var changed = comics
    #expect(throws: LocalMediaError.self) { try changed.append(CatalogClient.Page()) }
  }

  @Test func queueRetainsOrderAndDropsOtherLibrariesAndUnusableItems() {
    func clip(_ id: String, _ library: String = "a", _ state: String = "indexed") -> Clip {
      Clip.with {
        $0.id = id
        $0.libraryKind = "music"
        $0.libraryID = library
        $0.state = state
      }
    }
    let files = LocalMediaLaunch.queue(
      from: clip("3"), library: "a",
      items: [
        clip("2"), clip("1", "b"), clip("2"), clip("3"), clip("0", "a", "missing"), clip("9"),
      ])
    #expect(files.map(\.id) == ["3", "9", "2"])
  }
}
