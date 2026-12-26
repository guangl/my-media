#if os(macOS)
  import Foundation
  import MyMediaAPI
  import Testing

  @testable import MyMediaKit

  @MainActor
  struct LibraryViewRegressionActions {
    private let client = PlaybackClient(address: "file:///offline-" + UUID().uuidString)

    private func episode(_ number: Int = 1) -> Clip {
      .with {
        $0.id = UUID().uuidString
        $0.libraryID = UUID().uuidString
        $0.libraryKind = "series"
        $0.title = "Episode \(number)"
        $0.path = "/offline/episode-\(number).mkv"
        $0.series = "远行"
        $0.episode = String(number)
        $0.revision = "3"
      }
    }

    @Test func incompleteSeasonCannotFallBackToDeletingTheVisiblePage() async throws {
      let clip = episode()
      let flow = DeletionFlow()
      flow.begin(clip)
      flow.scope = "batch"
      let panel = SourceDeletion(
        client: client, clip: clip, episodes: [clip],
        finished: { Issue.record("An incomplete catalog must not authorize deletion") }, model: flow
      )
      try await render(panel)
      #expect(flow.canPreview([clip]))
      panel.perform()
      let deadline = ContinuousClock.now.advanced(by: .seconds(3))
      while flow.message.isEmpty && ContinuousClock.now < deadline {
        try await Task.sleep(for: .milliseconds(10))
      }
      #expect(flow.message == "所选版本已变化，请重新选择。")
      #expect(flow.plan == nil)
      #expect(flow.selected == [clip.id])
      #expect(flow.shown && !flow.busy && !flow.needsReview)
    }

    @Test func deletionRequiresAConfirmedWorkAndCurrentSource() async throws {
      var clip = episode()
      let flow = DeletionFlow()
      flow.begin(clip)
      flow.scope = "work"
      func preview(_ item: Clip) async -> String {
        await flow.perform(client: client, clip: item, episodes: [item]) {
          Issue.record("A preview must not execute the deletion")
        }
        #expect(flow.plan == nil)
        #expect(flow.shown && !flow.busy && !flow.needsReview)
        return flow.message
      }
      #expect(await preview(clip) == "无法确认作品分组，请刷新媒体库后重试。")
      clip.workKey = "series:travel"
      #expect(await preview(clip) == "无法预览，请检查连接和文件状态。")
      clip.libraryKind = "movie"
      #expect(await preview(clip) == "当前源文件已变化，请刷新媒体库后重新核对。")
      flow.scope = "episode"
      #expect(await preview(clip) == "无法预览，请检查连接和文件状态。")
    }

    @Test func unverifiedReceiptBlocksAutomaticRetryUntilANewPreview() async {
      let clip = episode()
      let plan = DeletePlan(
        token: UUID().uuidString,
        files: [.init(path: clip.path, links: 1, bytes: 100, item: clip.id)],
        action: "delete", reclaimable: 100)
      #expect(plan.matches([clip]))
      #expect(!plan.matches([clip, clip]))
      let flow = DeletionFlow()
      flow.begin(clip)
      flow.plan = plan
      flow.phrase = DeletePlan.phrase
      let revision = ViewingChanges.shared.revision(client.address)
      for _ in 0..<2 {
        await flow.perform(client: client, clip: clip, episodes: [clip]) {
          Issue.record("A failed confirmation must leave the catalog intact")
        }
        #expect(flow.plan == nil && flow.phrase.isEmpty)
        #expect(flow.shown && flow.needsReview && !flow.busy)
        #expect(flow.message.contains("勿直接重试"))
        #expect(flow.message.hasSuffix(plan.token))
        #expect(ViewingChanges.shared.revision(client.address) == revision)
      }
      flow.begin(clip)
      #expect(!flow.needsReview && flow.message.isEmpty)
      #expect(flow.scope == "version" && flow.selected == [clip.id])
    }

    @Test func prioritizationKeepsPausedAndActiveDownloadsInPlace() throws {
      let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: directory) }
      let store = try DownloadStore(directory: directory)
      let server = client.address
      let first = try store.entry(server, clip: episode())
      let next = try store.entry(server, clip: episode(2))
      store.retryLater(server)
      store.prioritize(next)
      #expect(!next.queued && next.priority == 0)
      first.queued = true
      next.queued = true
      store.active = first.key
      store.prioritize(first)
      #expect(first.priority == 0)
      store.active = nil
      #expect(try store.rows(server).map(\.key) == [first.key, next.key])
      store.prioritize(next)
      #expect(next.priority > 0)
      #expect(try store.rows(server).map(\.key) == [next.key, first.key])
      #expect(store.active == nil && next.queued && first.queued)
      let reopened = try DownloadStore(directory: directory)
      #expect(try reopened.allCopies(server).map(\.key) == [next.key, first.key])
    }

    @Test func clearingAConvertedDownloadOnlyRemovesItsOwnContainers() throws {
      let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: directory) }
      let store = try DownloadStore(directory: directory)
      let clip = episode()
      let copy = try store.entry(client.address, clip: clip)
      let other = try store.entry(client.address + "-other", clip: clip)
      let original = try copy.file(in: directory)
      let isolated = try other.file(in: directory)
      copy.suffix = "mp4"
      let converted = try copy.file(in: directory)
      for file in [original, converted, isolated] { try Data([1, 2]).write(to: file) }
      store.playing[copy.key] = 1
      #expect(throws: URLError.self) { try store.remove(copy) }
      #expect(try Data(contentsOf: original) == Data([1, 2]))
      #expect(try Data(contentsOf: converted) == Data([1, 2]))
      store.playing[copy.key] = nil
      try store.remove(copy)
      #expect(!FileManager.default.fileExists(atPath: original.path))
      #expect(!FileManager.default.fileExists(atPath: converted.path))
      #expect(try store.lookup(client.address, item: clip.id) == nil)
      #expect(try Data(contentsOf: isolated) == Data([1, 2]))
      #expect(try store.lookup(other.server, item: clip.id)?.key == other.key)
    }
  }
#endif
