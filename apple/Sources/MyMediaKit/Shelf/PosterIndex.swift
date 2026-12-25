import Foundation

// Keep only IDs and titles here. Updated progress and artwork still come from the live page.
actor PosterIndexCache {
  static let shared = PosterIndexCache()
  private var recent: [(titles: [PosterIndex.Title], index: PosterIndex)] = []

  func index(for titles: [PosterIndex.Title]) async -> PosterIndex {
    if let hit = recent.first(where: { $0.titles == titles }) { return hit.index }
    guard !Task.isCancelled else { return PosterIndex([]) }
    let result: PosterIndex
    if titles.count < 256 {
      result = PosterIndex(titles: titles)
    } else {
      // Keep conversion bounded and assemble chunks in input order for equal titles.
      let size = (titles.count + 3) / 4
      let names = await withTaskGroup(of: (Int, [String]).self) { group in
        for start in stride(from: 0, to: titles.count, by: size) {
          group.addTask {
            (start, PosterIndex.transliterate(titles[start..<min(start + size, titles.count)]))
          }
        }
        var chunks = [[String]](repeating: [], count: 4)
        for await (start, values) in group { chunks[start / size] = values }
        return chunks.flatMap { $0 }
      }
      guard !Task.isCancelled else { return PosterIndex([]) }
      result = PosterIndex(titles: titles, names: names)
    }
    if titles.count <= 5000 {
      if recent.count == 3 { recent.removeFirst() }
      recent.append((titles, result))
    }
    return result
  }
}

struct PosterIndex: Sendable {
  struct Title: Equatable, Sendable {
    let id: String
    let text: String

    init(_ clip: Clip) {
      id = clip.id
      text = clip.title.isEmpty ? clip.series : clip.title
    }
  }

  let ids: [String]
  let keys: [String]
  let first: [String: String]

  init(_ clips: [Clip]) {
    self.init(titles: clips.map(Title.init))
  }

  static func transliterate(_ titles: ArraySlice<Title>) -> [String] {
    // Amortize ICU setup while keeping each title's word boundaries intact.
    let texts = titles.map(\.text)
    let converted = texts.joined(separator: "\n").applyingTransform(.toLatin, reverse: false)?
      .components(separatedBy: "\n")
    if let converted, converted.count == titles.count {
      return converted
    } else {
      return texts.map { $0.applyingTransform(.toLatin, reverse: false) ?? $0 }
    }
  }

  init(titles: [Title], names: [String]? = nil) {
    let entries = zip(titles, names ?? Self.transliterate(titles[...])).map { clip, latin in
      let name = latin.folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
        .uppercased().drop(while: { !$0.isLetter && !$0.isNumber })
      let key = name.first.flatMap { $0.isASCII && $0.isLetter ? String($0) : nil } ?? "#"
      return (id: clip.id, key: key, name: String(name))
    }.sorted { left, right in
      if left.key != right.key { return left.key < right.key }
      return left.name.localizedStandardCompare(right.name) == .orderedAscending
    }
    ids = entries.map(\.id)
    var starts: [String: String] = [:]
    for entry in entries where starts[entry.key] == nil { starts[entry.key] = entry.id }
    first = starts
    keys = starts.keys.sorted()
  }

  static func previewOffset(index: Int, count: Int, height: CGFloat, available: CGFloat) -> CGFloat
  {
    guard count > 0 else { return 0 }
    let center = (CGFloat(index) + 0.5) * height / CGFloat(count) - height / 2
    let limit = max(0, (available - 124) / 2)
    return min(limit, max(-limit, center))
  }

  static func offset(y position: CGFloat, height: CGFloat, count: Int) -> Int? {
    guard count > 0, height > 0 else { return nil }
    return min(count - 1, max(0, Int(position / height * CGFloat(count))))
  }
}
