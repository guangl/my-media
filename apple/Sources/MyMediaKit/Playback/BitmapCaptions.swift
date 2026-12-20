import CoreGraphics
import Foundation

// Index display sets once. Keep only the current decoded image, including when
// seeking backwards. An empty PGS composition clears the preceding display.
struct BitmapCaptions: Sendable {
  struct Cue {
    let time: Double
    let width, height: Int
    let bytes: Data
  }
  private var cues: [Cue] = []
  private var index: String?
  private var cached = -1
  private var expiry = 0.0
  private var image: CGImage?
  private let invalid = URLError(.cannotDecodeContentData)

  static func load(file: URL, pair: URL?) async throws -> BitmapCaptions {
    let captions = try await Task.detached(priority: .userInitiated) {
      try BitmapCaptions(file: file, pair: pair)
    }.value
    try Task.checkCancellation()
    return captions
  }

  init(file: URL, pair: URL? = nil) throws {
    let bytes = try Data(contentsOf: file, options: .mappedIfSafe)
    guard bytes.count <= 128 << 20 else { throw invalid }
    if let pair {
      guard bytes.count <= 8 << 20, let idx = String(data: bytes, encoding: .utf8) else {
        throw invalid
      }
      let stream = try Data(contentsOf: pair, options: .mappedIfSafe)
      guard stream.count <= 128 << 20 else { throw invalid }
      try dvd(idx, stream)
    } else {
      try pgs(bytes)
    }
    guard !cues.isEmpty else { throw invalid }
  }

  private mutating func pgs(_ data: Data) throws {
    var packet = Data()
    var offset = 0
    var width = 0
    var height = 0
    var time = 0.0
    while offset < data.count {
      guard data.count - offset >= 13, data.word(offset) == 0x5047 else { throw invalid }
      let type = data[offset + 10]
      let size = data.word(offset + 11)
      let end = offset + 13 + size
      guard end <= data.count, packet.count + size + 3 <= 8 << 20 else { throw invalid }
      if type == 22 {
        guard size >= 11 else { throw invalid }
        width = data.word(offset + 13)
        height = data.word(offset + 15)
        time = Double(data.word(offset + 2) * 65536 + data.word(offset + 4)) / 90000
      }
      packet.append(data[offset + 10..<end])
      if type == 128 {
        try append(time, width, height, packet)
        packet = Data()
      }
      offset = end
    }
    guard packet.isEmpty else { throw invalid }
  }

  private mutating func append(_ time: Double, _ width: Int, _ height: Int, _ bytes: Data) throws {
    guard time.isFinite, time >= (cues.last?.time ?? 0), cues.count < 100000,
      width > 0, height > 0, width <= 8192, height <= 4320, width * height <= 8_294_400
    else { throw invalid }
    cues.append(Cue(time: time, width: width, height: height, bytes: bytes))
  }

  private mutating func dvd(_ idx: String, _ data: Data) throws {
    var width = 720
    var height = 480
    var language: UInt8 = 0x20
    var header = ""
    var nextOffset = 0
    for line in idx.components(separatedBy: .newlines) {
      if line.hasPrefix("size:") {
        let size = line.dropFirst(5).trimmingCharacters(in: .whitespaces).split(separator: "x")
        guard size.count == 2, let canvasWidth = Int(size[0]), let canvasHeight = Int(size[1])
        else { throw invalid }
        width = canvasWidth
        height = canvasHeight
      }
      if line.hasPrefix("palette:") || line.hasPrefix("size:") {
        guard line.utf8.count < 1024, header.utf8.count < 4096 else { throw invalid }
        header += line + "\n"
      }
      if line.hasPrefix("id:") {
        if !cues.isEmpty { break }
        guard
          let id = UInt8(
            line.components(separatedBy: "index:").last?.trimmingCharacters(in: .whitespaces) ?? ""),
          id < 32
        else { throw invalid }
        language = 0x20 + id
      }
      guard line.hasPrefix("timestamp:") else { continue }
      let (seconds, offset) = try timestamp(line, nextOffset: nextOffset, limit: data.count)
      let packet = try spu(data, offset, language, nextOffset: &nextOffset)
      try append(seconds, width, height, packet)
    }
    index = header
  }

  private func timestamp(_ line: String, nextOffset: Int, limit: Int) throws -> (Double, Int) {
    let parts = line.components(separatedBy: ",")
    guard parts.count == 2,
      let offset = Int(
        parts[1].trimmingCharacters(in: .whitespaces).dropFirst(8).trimmingCharacters(
          in: .whitespaces), radix: 16),
      offset >= nextOffset, offset < limit
    else { throw invalid }
    let partsOfTime = parts[0].dropFirst(10).trimmingCharacters(in: .whitespaces).split(
      separator: ":"
    )
    .compactMap { Double($0) }
    guard partsOfTime.count == 4, partsOfTime.allSatisfy({ $0.isFinite && $0 >= 0 }) else {
      throw invalid
    }
    let seconds =
      partsOfTime[0] * 3600 + partsOfTime[1] * 60 + partsOfTime[2] + partsOfTime[3] / 1000
    return (seconds, offset)
  }

  // Each DVD private-stream PES packet contributes one fragment of an SPU.
  private func spu(_ data: Data, _ offset: Int, _ language: UInt8, nextOffset: inout Int) throws
    -> Data
  {
    var packet = Data()
    var pos = offset
    while pos + 9 <= data.count && pos - offset < 262144 {
      guard data.word(pos) == 0, data.word(pos + 2) == 0x1bd else {
        pos += 1
        continue
      }
      let end = pos + 6 + data.word(pos + 4)
      let id = pos + 9 + Int(data[pos + 8])
      guard id < end, end <= data.count else { throw invalid }
      if data[id] == language {
        packet.append(data[id + 1..<end])
        if packet.count >= 2 {
          let size = packet.word(0)
          guard size >= 4 else { throw invalid }
          if packet.count >= size {
            nextOffset = end
            return packet.prefix(size)
          }
        }
      }
      pos = end
    }
    throw invalid
  }

  static func paint(_ bytes: inout Data, at start: Int, count: Int, color: UInt32) {
    guard color & 255 != 0 else { return }
    bytes.withUnsafeMutableBytes { raw in
      let output = raw.bindMemory(to: UInt32.self)
      for cursor in start..<start + count { output[cursor] = color.bigEndian }
    }
  }

  mutating func frame(at time: Double) -> CGImage? {
    guard time.isFinite, time >= cues[0].time else { return nil }
    var cursor = 0
    var end = cues.count
    while cursor + 1 < end {
      let mid = (cursor + end) / 2
      if cues[mid].time <= time { cursor = mid } else { end = mid }
    }
    let cue = cues[cursor]
    if cached != cursor {
      cached = cursor
      image = nil
      var pixels = Data(count: cue.width * cue.height * 4)
      var duration: UInt32 = 0
      let decoded =
        if let index { decodeDVD(cue, header: index, pixels: &pixels, duration: &duration) } else {
          decodePGS(cue, pixels: &pixels)
        }
      guard decoded, let source = CGDataProvider(data: pixels as CFData) else { return nil }
      expiry = duration > 0 && duration != .max ? cue.time + Double(duration) / 1000 : .infinity
      image = CGImage(
        width: cue.width, height: cue.height, bitsPerComponent: 8, bitsPerPixel: 32,
        bytesPerRow: cue.width * 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue), provider: source,
        decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
    return time < expiry ? image : nil
  }
}

extension Data {
  func word(_ pos: Int) -> Int { Int(self[pos]) * 256 + Int(self[pos + 1]) }
}

@MainActor final class BitmapRenderer {
  private var captions: BitmapCaptions
  init(_ captions: BitmapCaptions) { self.captions = captions }
  func frame(at time: Double) -> CGImage? { captions.frame(at: time) }
}
