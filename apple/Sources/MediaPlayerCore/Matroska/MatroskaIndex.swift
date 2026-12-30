import Foundation

struct MatroskaIndex: Sendable {
  struct Track: Sendable {
    let number: Int
    let codec: String
    let config: Data
    let settings: Data

    init(_ entry: EBML, video: Bool) throws {
      guard try entry.children(0x6D80).isEmpty else { throw MKVError.unsupported }
      number = try entry.number(0xD7)
      guard let name = try String(bytes: entry.required(0x86), encoding: .utf8) else {
        throw MKVError.malformed
      }
      codec = name
      config = try Data(entry.required(0x63A2))
      settings = try entry.required(video ? 0xE0 : 0xE1)
    }
  }

  struct Cue: Sendable {
    let time: Double
    let offset: Int
  }

  let video: Track
  let audio: Track
  let scale: Double
  let cues: [Cue]

  static func open(_ buffer: DirectBuffer, audio: Int) async throws -> Self {
    var reader = EBML(try await buffer.read(at: 0, count: 1 << 20))
    guard try reader.next()?.id == 0x1A45_DFA3, try reader.header().id == 0x1853_8067
    else { throw MKVError.unsupported }
    let base = reader.offset
    let seek = try EBML(reader.required(0x114D_9B74))
    var location: Int?
    for item in try seek.children(0x4DBB, limit: 256) {
      let entry = EBML(item)
      if try entry.number(0x53AB) == 0x1C53_BB6B {
        location = try entry.number(0x53AC)
        break
      }
    }
    guard let location, location < 1 << 50 else { throw MKVError.unsupported }
    let cueOffset = base + location
    var cueHeader = EBML(try await buffer.read(at: cueOffset, count: 12))
    let cues = try cueHeader.header()
    guard cues.id == 0x1C53_BB6B, cues.payload.count <= 4 << 20 else { throw MKVError.unsupported }
    let bytes = try await buffer.read(
      at: cueOffset + cues.payload.lowerBound, count: cues.payload.count)
    guard bytes.count == cues.payload.count else { throw MKVError.malformed }
    return try Self(header: reader, base: base, index: EBML(bytes), audioIndex: audio)
  }

  init(header: EBML, base: Int, index: EBML, audioIndex: Int) throws {
    let info = try EBML(header.required(0x1549_A966))
    scale = Double((try? info.number(0x2AD7B1)) ?? 1_000_000) / 1e9
    let tracks = try EBML(header.required(0x1654_AE6B)).children(0xAE, limit: 256).map(EBML.init)
    let sounds = try tracks.filter { try $0.number(0x83) == 2 }
    guard scale > 0, scale <= 1, sounds.indices.contains(audioIndex),
      let image = try tracks.first(where: { try $0.number(0x83) == 1 })
    else { throw MKVError.unsupported }
    video = try Track(image, video: true)
    audio = try Track(sounds[audioIndex], video: false)
    guard video.codec == "V_MPEG4/ISO/AVC", audio.codec == "A_AAC",
      video.number != audio.number
    else { throw MKVError.unsupported }
    var entries = [Cue]()
    var reader = index
    while let point = try reader.next() {
      guard point.id == 0xBB else { continue }
      let value = EBML(point.body)
      let time = Double(try value.number(0xB3)) * scale
      for position in try value.children(0xB7, limit: 128) {
        let record = EBML(position)
        guard try record.number(0xF7) == video.number else { continue }
        let relative = try record.number(0xF1)
        guard relative < 1 << 50, time >= entries.last?.time ?? 0, entries.count < 100_000
        else { throw MKVError.malformed }
        entries.append(Cue(time: time, offset: base + relative))
        break
      }
    }
    guard let first = entries.first, first.time < 1 else { throw MKVError.unsupported }
    cues = entries
  }

  func start(_ target: Double) throws -> Int {
    guard let cue = cues.last(where: { $0.time <= max(0, target - 0.15) }) ?? cues.first
    else { throw MKVError.unsupported }
    return cue.offset
  }
}
