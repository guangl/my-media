import CryptoKit
import Foundation

struct NovelList: Decodable, Sendable {
  struct Book: Decodable, Identifiable, Sendable {
    let id, title, latest, error: String
    let count, revision, checked, next: Int
    let enabled, finished, checking: Bool
    var active: Bool { enabled && !finished }

    var status: String {
      if finished { return "已完结" }
      if !enabled { return "已暂停" }
      if checking { return "同步中" }
      if !error.isEmpty { return "待重试" }
      return checked == 0 ? "等待同步" : "追更中"
    }
  }
  let books: [Book]
}

struct NovelCopy: Identifiable, Decodable, Sendable {
  let id, title: String
  let revision: Int
  let chapters: [Chapter]

  struct Chapter: Identifiable, Decodable, Sendable {
    let id, title, body: String
  }

  func position(for lastChapter: String?) -> Int {
    chapters.firstIndex { $0.id == lastChapter } ?? 0
  }
}

struct LocalNovel: Decodable, Identifiable, Sendable {
  let id, title: String
  let revision: Int
}

/// Keep offline copies independent of subscription removal and network state.
actor NovelStore {
  private let directory: URL

  init(address: String, root: URL = .applicationSupportDirectory) {
    let scope = SHA256.hash(data: Data(address.utf8)).map { String(format: "%02x", $0) }.joined()
    directory = root.appending(path: "MyMedia/Novels").appending(path: scope)
  }

  private func file(_ id: String) throws -> URL {
    guard let key = UUID(uuidString: id) else { throw URLError(.badURL) }
    return directory.appending(path: key.uuidString + ".json")
  }

  func list() throws -> [LocalNovel] {
    let manager = FileManager.default
    try manager.createDirectory(at: directory, withIntermediateDirectories: true)
    let files = try manager.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
    return files.compactMap { url -> LocalNovel? in
      guard url.pathExtension == "json",
        let row = try? JSONDecoder().decode(LocalNovel.self, from: Data(contentsOf: url)),
        (try? file(row.id).lastPathComponent) == url.lastPathComponent
      else { return nil }
      return row
    }.sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
  }

  private func decode(_ data: Data, id: String) throws -> NovelCopy {
    let book = try JSONDecoder().decode(NovelCopy.self, from: data)
    guard book.id == id, !book.title.isEmpty, book.revision > 0,
      !book.chapters.isEmpty, Set(book.chapters.map(\.id)).count == book.chapters.count,
      book.chapters.allSatisfy({ !$0.id.isEmpty && !$0.title.isEmpty && !$0.body.isEmpty })
    else { throw URLError(.cannotParseResponse) }
    return book
  }

  func read(_ id: String) throws -> NovelCopy {
    try decode(Data(contentsOf: file(id)), id: id)
  }

  func save(_ data: Data, id: String) throws {
    let book = try decode(data, id: id)
    let url = try file(id)
    if let old = try? read(id) {
      guard old.revision <= book.revision,
        Set(old.chapters.map(\.id)).isSubset(of: Set(book.chapters.map(\.id)))
      else { throw URLError(.cannotParseResponse) }
    }
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    try data.write(to: url, options: .atomic)
  }

  func remove(_ id: String) throws {
    try FileManager.default.removeItem(at: file(id))
  }
}
