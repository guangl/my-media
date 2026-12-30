import Foundation
import MyMediaTransport
import Testing

@testable import MyMediaKit

@Test @MainActor func homeRestoresOnlyVisibleCardsWhileRefreshingAfterRestart() async throws {
  let address = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: address))
  let root = FileManager.default.temporaryDirectory.appending(path: address)
  defer {
    defaults.removePersistentDomain(forName: address)
    try? FileManager.default.removeItem(at: root)
  }
  let mirror = try LibraryMirror(directory: root)
  let batch = mirrorBatch(0..<6, cursor: "first", reset: true)
  try await mirror.apply(batch, server: address, limit: 1 << 20)
  try await mirror.apply(mirrorBatch(6..<7, cursor: "other"), server: "other", limit: 1 << 20)
  let client = PlaybackClient(address: address)
  let first = ShelfStore(client: client, storage: defaults) { _ in
    .with {
      $0.updated = ["item-1", "item-0"]
      $0.continuing = ["item-1", "item-6"]
      $0.recent = ["item-2", "item-3"]
      $0.unwatched = ["item-4"]
      $0.favorites = [.work(batch.items[5])]
    }
  }
  await first.loadHome()
  let restored = ShelfStore(client: client, storage: defaults) { _ in
    Issue.record("Restoring the preview should not need a server request")
    return ShelfData()
  }
  var recent = HomeRow(.recent)
  recent.limit = 1
  var hidden = HomeRow(.unwatched)
  hidden.enabled = false
  let rows = [HomeRow(.continuing), recent, hidden, HomeRow(.favorites)]
  #expect(
    HomeRow.clipIDs(rows, data: restored.data) == [
      "item-1", "item-0", "item-6", "item-2", "item-5",
    ])
  let cached = await restored.mirroredHome(rows: rows, mirror: mirror)
  let cards = try #require(cached)
  #expect(Set(cards.keys) == ["item-0", "item-1", "item-2", "item-5"])
  #expect(
    HomeRow(.featured).visible(restored.data, clips: cards).map(\.id) == ["item-1", "item-0"])
  ViewingChanges.shared.sourcesDeleted(address)
  #expect(await restored.mirroredHome(rows: rows, mirror: mirror) == nil)
}

@Test @MainActor func homeRecoversAfterAnInitialConnectionFailure() async throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  var calls = 0
  let client = PlaybackClient(address: "file:///offline")
  let store = ShelfStore(client: client, storage: defaults) { request in
    #expect(request.action == "home")
    calls += 1
    if calls <= 2 { throw URLError(.notConnectedToInternet) }
    return ShelfData.with { $0.recent = ["new"] }
  }
  await store.sync(home: true)
  #expect(calls == 2)
  #expect(store.syncFailed)
  #expect(!store.message.contains("正在显示本机记录"))
  await store.sync(home: true)
  #expect(!store.syncFailed && store.message.isEmpty)
  #expect(store.data.recent == ["new"])
}

@Test @MainActor func remountedHomeReusesSuccessAndManualRefreshStillFetches() async throws {
  let suite = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: suite))
  defer { defaults.removePersistentDomain(forName: suite) }
  var calls = 0
  let start = ContinuousClock.now
  let store = ShelfStore(
    client: PlaybackClient(address: "file:///home"), storage: defaults
  ) { _ in
    calls += 1
    return ShelfData()
  }
  store.now = { start }
  async let first: Void = store.loadHome()
  async let second: Void = store.loadHome()
  _ = await (first, second)
  await store.loadHome()
  #expect(calls == 1)
  await store.loadHome(force: true)
  #expect(calls == 2)
}

@Test @MainActor func launchCardsAreBoundedAndIsolatedFromFreshPlaybackAndOtherServers() throws {
  let address = UUID().uuidString
  let defaults = try #require(UserDefaults(suiteName: address))
  defer { defaults.removePersistentDomain(forName: address) }
  let client = PlaybackClient(address: address)
  let first = ShelfStore(client: client, storage: defaults)
  let page = mirrorBatch(0..<30, cursor: "page").items
  let revision = ViewingChanges.shared.revision(address)
  first.rememberHome(page, revision: revision)
  #expect(first.homeCards.count == 30)
  let restored = ShelfStore(client: client, storage: defaults)
  #expect(restored.preview == nil)
  #expect(restored.homeCards.count == 24)
  #expect(restored.homeCards[page[0].id] == page[0])
  let other = ShelfStore(client: PlaybackClient(address: address + "-other"), storage: defaults)
  #expect(other.homeCards.isEmpty)
  restored.clearHomeCards()
  #expect(ShelfStore(client: client, storage: defaults).homeCards.isEmpty)
  defaults.set(true, forKey: "MyMedia.pauseMirror." + address)
  restored.rememberHome(page, revision: revision)
  #expect(ShelfStore(client: client, storage: defaults).homeCards.isEmpty)
}

@Test @MainActor func playbackRetainsHomeCardsButDeletionRejectsLateResults() {
  let address = UUID().uuidString
  let client = PlaybackClient(address: address)
  let store = ShelfStore.shared(client)
  defer { store.clearHomeCards() }
  let page = mirrorBatch(0..<3, cursor: "page").items
  let revision = ViewingChanges.shared.revision(address)
  store.rememberHome(page, revision: revision)
  store.preview = HomePreview(libraries: [], counts: nil, clips: store.homeCards)
  ViewingChanges.shared.playbackSaved(address)
  #expect(store.preview == nil)
  #expect(store.homeCards[page[0].id] == page[0])
  let beforeDeletion = ViewingChanges.shared.revision(address)
  ViewingChanges.shared.sourcesDeleted(address)
  store.rememberHome(page, revision: beforeDeletion)
  #expect(store.homeCards.isEmpty)
  #expect(ShelfStore(client: client).homeCards.isEmpty)
}

@Test @MainActor func homeRetriesOneTransientReadWithoutFlashingAnError() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  var actions = [String]()
  let store = ShelfStore(client: PlaybackClient(address: name), storage: storage) { request in
    actions.append(request.action)
    if actions.count == 1 { throw ConnectError(code: .unavailable, message: nil) }
    return ShelfData.with { $0.updated = ["new"] }
  }
  // Deliberately let the one-second preview window expire before a waiter resumes.
  var time = ContinuousClock.now
  store.now = {
    defer { time = time.advanced(by: .seconds(2)) }
    return time
  }
  let first = Task.immediate { await store.loadHome() }
  await store.loadHome()
  await first.value
  #expect(actions == ["home", "home"])
  #expect(!store.syncFailed && store.message.isEmpty)
  #expect(store.data.updated == ["new"])
}

@Test @MainActor func homeReadersShareTheSameOfflineFailureAndRecoverOnNextRefresh() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  var calls = 0
  let store = ShelfStore(client: PlaybackClient(address: name), storage: storage) { _ in
    calls += 1
    if calls <= 2 { throw URLError(.networkConnectionLost) }
    return ShelfData.with { $0.updated = ["recovered"] }
  }
  let first = Task.immediate { await store.loadHome() }
  await store.loadHome()
  await first.value
  #expect(calls == 2 && store.syncFailed)
  await store.loadHome()
  #expect(calls == 3 && !store.syncFailed)
  #expect(store.data.updated == ["recovered"])
}

@Test @MainActor func homeDoesNotImmediatelyReplayFailedWritesOrInvalidRequests() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  var attempts = 0
  let store = ShelfStore(client: PlaybackClient(address: name), storage: storage) { request in
    attempts += 1
    #expect(request.action == "dismiss")
    throw URLError(.networkConnectionLost)
  }
  store.enqueue(ShelfCall.with { $0.action = "dismiss" })
  await store.loadHome()
  #expect(attempts == 1 && store.pending.count == 1 && store.syncFailed)
  await #expect(throws: ConnectError.self) {
    try await HomeRefresh.read {
      attempts += 1
      throw ConnectError(code: .invalidArgument, message: "invalid")
    }
  }
  #expect(attempts == 2)
}

@Test @MainActor func homeWaitsForAListReadOnTheSameStore() async throws {
  let name = UUID().uuidString
  let storage = try #require(UserDefaults(suiteName: name))
  defer { storage.removePersistentDomain(forName: name) }
  var actions = [String]()
  let store = ShelfStore(client: PlaybackClient(address: name), storage: storage) { request in
    actions.append(request.action)
    if request.action == "list" { try await Task.sleep(for: .milliseconds(80)) }
    return ShelfData.with { $0.updated = [request.action] }
  }
  let list = Task.immediate { await store.sync() }
  #expect(store.busy)
  await store.loadHome()
  await list.value
  #expect(actions == ["list", "home"])
  #expect(store.data.updated == ["home"])
}
