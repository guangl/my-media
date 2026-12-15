import Foundation
import zlib

// Read only the selected member in memory. Never materialize archive paths.
struct CaptionArchive: Sendable {
  struct Entry: Sendable, Identifiable {
    let name: String
    let id: Int
    let method: Int
    let compressed: Int
    let size: Int
    let checksum: Int
  }

  private static let invalid = URLError(.cannotDecodeContentData)
  private let data: Data
  let entries: [Entry]

  init(data: Data) throws {
    guard data.count >= 22, data.count <= 8 << 20 else { throw Self.invalid }
    let end = try Self.directory(in: data)
    let count = try data.integer(end + 10)
    var position = try data.integer(end + 16, bytes: 4)
    guard count <= 512, try data.integer(end + 8) == count,
      try data.integer(end + 4, bytes: 4) == 0,
      try data.integer(end + 12, bytes: 4) == end - position
    else { throw Self.invalid }
    var rows = [Entry]()
    for _ in 0..<count {
      guard try data.integer(position, bytes: 4) == 0x0201_4b50 else { throw Self.invalid }
      let length = try data.integer(position + 28)
      let start = position + 46
      let next = try start + length + data.integer(position + 30) + data.integer(position + 32)
      guard next <= end else { throw Self.invalid }
      defer { position = next }
      if let entry = try Self.entry(in: data, at: position, name: start..<(start + length)) {
        rows.append(entry)
      }
    }
    guard !rows.isEmpty, position == end else { throw Self.invalid }
    self.data = data
    entries = rows
  }

  private static func directory(in data: Data) throws -> Int {
    for end in stride(from: data.count - 22, through: max(0, data.count - 65557), by: -1)
    where data[end] == 0x50 {
      if try data.integer(end, bytes: 4) == 0x0605_4b50
        && data.integer(end + 20) == data.count - end - 22
      {
        return end
      }
    }
    throw invalid
  }

  private static func entry(in data: Data, at pos: Int, name range: Range<Int>) throws -> Entry? {
    let method = try data.integer(pos + 10)
    let size = try data.integer(pos + 24, bytes: 4)
    guard let name = String(data: data[range], encoding: .utf8),
      !name.hasPrefix("__MACOSX/"), !name.contains("/._"),
      ["srt", "ass", "ssa", "vtt"].contains((name as NSString).pathExtension.lowercased()),
      [0, 8].contains(method), try data.integer(pos + 8) & 1 == 0,
      size > 0, size <= 8 << 20
    else { return nil }
    return try Entry(
      name: name, id: pos, method: method, compressed: data.integer(pos + 20, bytes: 4),
      size: size, checksum: data.integer(pos + 16, bytes: 4))
  }

  func load(_ entry: Entry) async throws -> SubtitleWindow {
    let local = try data.integer(entry.id + 42, bytes: 4)
    guard try data.integer(local, bytes: 4) == 0x0403_4b50,
      try data.integer(local + 8) == entry.method
    else { throw Self.invalid }
    let start = try local + 30 + data.integer(local + 26) + data.integer(local + 28)
    guard start + entry.compressed <= entry.id else { throw Self.invalid }
    let bytes = data.subdata(in: start..<(start + entry.compressed))
    let output = try entry.method == 0 ? bytes : Self.decompress(bytes, size: entry.size)
    let checksum = output.withUnsafeBytes { buffer in
      crc32(0, buffer.bindMemory(to: UInt8.self).baseAddress, uInt(buffer.count))
    }
    guard output.count == entry.size, checksum == entry.checksum else { throw Self.invalid }
    let parsed = try OfflinePlayback.decode(output, name: entry.name)
    guard !parsed.cues.isEmpty else { throw Self.invalid }
    return parsed
  }

  private static func decompress(_ input: Data, size: Int) throws -> Data {
    var stream = z_stream()
    guard
      inflateInit2_(&stream, -MAX_WBITS, ZLIB_VERSION, Int32(MemoryLayout<z_stream>.size)) == Z_OK
    else { throw invalid }
    defer { inflateEnd(&stream) }
    var result = Data(count: size + 1)
    let status = result.withUnsafeMutableBytes { dst in
      input.withUnsafeBytes { src in
        stream.next_in = UnsafeMutablePointer(mutating: src.bindMemory(to: UInt8.self).baseAddress)
        stream.next_out = dst.bindMemory(to: UInt8.self).baseAddress
        stream.avail_in = uInt(src.count)
        stream.avail_out = uInt(dst.count)
        return inflate(&stream, Z_FINISH)
      }
    }
    guard status == Z_STREAM_END, stream.total_out == size, stream.avail_in == 0 else {
      throw invalid
    }
    result.removeLast()
    return result
  }
}

extension Data {
  fileprivate func integer(_ offset: Int, bytes: Int = 2) throws -> Int {
    guard offset >= startIndex, offset + bytes <= endIndex else {
      throw URLError(.cannotDecodeContentData)
    }
    return self[offset..<(offset + bytes)].reversed().reduce(0) { ($0 << 8) | Int($1) }
  }
}
