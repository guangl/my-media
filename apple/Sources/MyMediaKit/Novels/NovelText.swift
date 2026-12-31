import Foundation
import MyMediaAPI

enum NovelText {
  // Match Web's UTF-16 windows so chapter-relative progress also works for
  // an unchaptered TXT. Prefer a nearby line break and preserve CRLF and emoji.
  static func split(_ text: String) async throws -> [String] {
    var parts: [String] = []
    let input = text.utf16
    var start = input.startIndex
    while let boundary = input.index(start, offsetBy: 32_768, limitedBy: input.endIndex),
      boundary != input.endIndex
    {
      try Task.checkCancellation()
      let tail = input.index(boundary, offsetBy: -4096)
      let last = input.index(before: boundary)
      var end = boundary
      if let newline = input[tail..<boundary].lastIndex(of: 10) {
        end = input.index(after: newline)
      } else if input[last] == 13 || (0xD800...0xDBFF).contains(input[last]) {
        end = last
      }
      parts.append(String(decoding: input[start..<end], as: UTF16.self))
      start = end
    }
    try Task.checkCancellation()
    if start != input.endIndex {
      parts.append(parts.isEmpty ? text : String(decoding: input[start...], as: UTF16.self))
    }
    return parts
  }

  static func matches(_ units: [Mymedia_V1_ContentUnit], query: String) async throws -> [Int] {
    let terms = query.precomposedStringWithCompatibilityMapping.lowercased()
      .split(whereSeparator: \.isWhitespace)
    guard !terms.isEmpty else { return Array(units.indices) }
    return try units.indices.filter { index in
      try Task.checkCancellation()
      let unit = units[index]
      let label = (unit.group + " " + unit.title)
        .precomposedStringWithCompatibilityMapping.lowercased()
      return terms.allSatisfy { label.contains($0) || $0 == String(index + 1) }
    }
  }
}

struct NovelLocation: Equatable {
  let part: Int
  let offset: Double

  init(part: Int, offset: Double = 0) {
    self.part = part
    self.offset = offset
  }

  init(fraction: Double, count: Int) {
    let value = fraction.isFinite ? min(1, max(0, fraction)) : 0
    let scaled = value * Double(max(0, count))
    // A stored page boundary can be slightly below the original integer.
    let aligned = abs(scaled - scaled.rounded()) < 1e-9 ? scaled.rounded() : scaled
    part = min(Int(aligned), max(0, count - 1))
    offset = aligned - Double(part)
  }

  func fraction(count: Int) -> Double {
    guard count > 0 else { return 0 }
    return min(1, max(0, (Double(part) + offset) / Double(count)))
  }
}
