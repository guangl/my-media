import Foundation

// One bit per item in each hashed character bucket. Cap at 16 MiB per
// active mirror and fall back to the original query for broad matches.
struct MirrorSearchIndex {
  let server: String
  private let locale = Locale.current
  private var ids = [String]()
  private var bits = [UInt64]()
  private let width: Int

  init(server: String, count: Int = 0) {
    self.server = server
    let blocks = max(1, (count + 63) / 64)
    var size = 8192
    while size > 1 && size > (16 << 20) / 8 / blocks { size /= 2 }
    width = size
    bits.reserveCapacity(blocks * size)
    ids.reserveCapacity(count)
  }

  private static func grams(_ text: String, locale: Locale, visit: (Int) -> Void) {
    let normalized = text.folding(
      options: [.caseInsensitive, .widthInsensitive, .diacriticInsensitive], locale: locale)
    var previousPair: UInt32?
    var last: UInt32?
    for scalar in normalized.unicodeScalars {
      if let last {
        let pair = (last &* 16_777_619) ^ scalar.value
        visit(Int(pair))
        if let previousPair { visit(Int((previousPair &* 16_777_619) ^ scalar.value)) }
        previousPair = pair
      }
      last = scalar.value
    }
  }

  mutating func append(_ id: String, terms: String) {
    let bit = ids.count % 64
    if bit == 0 { bits.append(contentsOf: repeatElement(0, count: width)) }
    let base = bits.count - width
    let mask = UInt64(1) << bit
    let bucketMask = width - 1
    Self.grams(terms, locale: locale) { bits[base + ($0 & bucketMask)] |= mask }
    ids.append(id)
  }

  func candidates(server: String, query: String) -> [String]? {
    guard self.server == server, !query.isEmpty, locale == .current else { return nil }
    var buckets = Set<Int>()
    Self.grams(query, locale: locale) { buckets.insert($0 & (width - 1)) }
    guard !buckets.isEmpty else { return nil }
    var matches = [String]()
    for base in stride(from: 0, to: bits.count, by: width) {
      var mask = UInt64.max
      for bucket in buckets {
        mask &= bits[base + bucket]
        if mask == 0 { break }
      }
      while mask != 0 {
        matches.append(ids[base / width * 64 + mask.trailingZeroBitCount])
        if matches.count > 400 { return nil }
        mask &= mask - 1
      }
    }
    return matches
  }
}
