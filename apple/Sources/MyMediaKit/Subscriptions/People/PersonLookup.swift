import Foundation
import Observation

struct PerformerCredit: Decodable, Sendable {
  var title: String?
  var date: String?
  var poster: String?
  var performerCount: Int?
  var solo: Bool?
  var upcoming: Bool?

  var label: String {
    [
      upcoming == true ? "待发行" : nil, date ?? "发行日期待确认",
      performerCount.map { "\($0) 人出演" } ?? "人数待确认",
    ]
    .compactMap { $0 }.joined(separator: " · ")
  }

  func cover(at address: String) -> URL? {
    SubscriptionThumbnail.localURL(poster, at: address)
  }
}

/// Only explicit taps start a lookup. Never repeat a private search when the
/// view reappears, or apply an old result to a different person or role.
@MainActor @Observable final class PersonLookup {
  private(set) var pending: Task<Void, Never>?
  private(set) var matches = [SubscriptionPerson]()
  private(set) var selected: SubscriptionPerson?
  private(set) var works = [SubscriptionCandidate]()
  private(set) var credits = [SubscriptionID: PerformerCredit]()

  func visibleWorks(includeAll: Bool, includeFC2: Bool = false) -> [SubscriptionCandidate] {
    works.filter { row in
      guard includeFC2 || !row.show.isFC2Credit, let credit = credits[row.id] else { return false }
      return includeAll || credit.solo == true
    }
  }
  private(set) var noMatches = false
  var message = ""

  func reset() {
    back()
    matches = []
  }

  func cancel() {
    pending?.cancel()
    pending = nil
  }

  func back() {
    cancel()
    selected = nil
    works = []
    credits = [:]
    noMatches = false
    message = ""
  }

  func search(_ input: String, scope: PersonScope, service: SubscriptionService) {
    guard pending == nil, let request = scope.search(input) else { return }
    reset()
    read(request, service: service) { bytes in
      let people = try JSONDecoder().decode([SubscriptionPerson].self, from: bytes)
      var seen = Set<String>()
      self.matches = people.filter {
        !$0.ref.isEmpty && !$0.name.isEmpty && seen.insert($0.ref).inserted
      }
      self.noMatches = self.matches.isEmpty
    }
  }

  func select(
    _ person: SubscriptionPerson, scope: PersonScope, service: SubscriptionService,
    prepare: Bool = false, includeFC2: Bool = false
  ) {
    guard pending == nil else { return }
    back()
    read(scope.works(person, includeFC2: includeFC2), service: service) { bytes in
      let shows = try JSONDecoder().decode([SubscriptionShow].self, from: bytes)
      self.works = scope.candidates(shows).filter { includeFC2 || !$0.show.isFC2Credit }
      self.selected = person
      if scope.kind == .avCode {
        if prepare {
          await self.loadCredits(service)
        } else {
          for row in self.works {
            self.credits[row.id] = PerformerCredit(
              date: row.show.releaseDate, upcoming: row.show.upcoming)
          }
        }
      }
    }
  }

  private func loadCredits(_ service: SubscriptionService) async {
    var queue = works.makeIterator()
    await withTaskGroup(of: (SubscriptionID, PerformerCredit).self) { group in
      func enqueue(_ row: SubscriptionCandidate) {
        group.addTask {
          let request = SubscriptionRequest(kind: "av", ref: row.show.ref)
          let data = try? await service.send("details", request)
          let value = data.flatMap { try? JSONDecoder().decode(PerformerCredit.self, from: $0) }
          var credit = value ?? PerformerCredit()
          if let day = row.show.releaseDate,
            credit.upcoming != true || day >= (credit.date ?? "")
          {
            credit.date = day
            credit.upcoming = row.show.upcoming
          }
          return (row.id, credit)
        }
      }
      for _ in 0..<2 { if let row = queue.next() { enqueue(row) } }
      while let (id, credit) = await group.next() {
        if Task.isCancelled { return }
        credits[id] = credit
        if let next = queue.next() { enqueue(next) }
      }
    }
  }

  private func read(
    _ request: SubscriptionRequest, service: SubscriptionService,
    receive: @escaping (Data) async throws -> Void
  ) {
    pending = Task {
      do {
        try Task.checkCancellation()
        let bytes = try await service.send("people", request)
        try Task.checkCancellation()
        try await receive(bytes)
        try Task.checkCancellation()
      } catch {
        guard !Task.isCancelled else { return }
        message = error.localizedDescription
      }
      pending = nil
    }
  }
}
