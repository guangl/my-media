import Foundation
import Observation

/// Only explicit taps start a lookup. Never repeat a private search when the
/// view reappears, or apply an old result to a different person or role.
@MainActor @Observable final class PersonLookup {
  private(set) var pending: Task<Void, Never>?
  private(set) var matches = [SubscriptionPerson]()
  private(set) var selected: SubscriptionPerson?
  private(set) var works = [SubscriptionCandidate]()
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

  func select(_ person: SubscriptionPerson, scope: PersonScope, service: SubscriptionService) {
    guard pending == nil else { return }
    back()
    read(scope.works(person), service: service) { bytes in
      let shows = try JSONDecoder().decode([SubscriptionShow].self, from: bytes)
      self.works = scope.candidates(shows)
      self.selected = person
    }
  }

  private func read(
    _ request: SubscriptionRequest, service: SubscriptionService,
    receive: @escaping (Data) throws -> Void
  ) {
    pending = Task {
      do {
        try Task.checkCancellation()
        let bytes = try await service.send("people", request)
        try Task.checkCancellation()
        try receive(bytes)
      } catch {
        guard !Task.isCancelled else { return }
        message = error.localizedDescription
      }
      pending = nil
    }
  }
}
