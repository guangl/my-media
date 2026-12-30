import AVFoundation

struct DecodedBatch: Sendable {
  var video: [VideoFrame] = []
  var audio: [AudioChunk] = []
  var ended = false
}

// A seek gets a fresh reader and codec state. The range cache and cue index
// survive seeks, but no partial packet or pre-roll frame can cross timelines.
actor MatroskaDecoder {
  let buffer: DirectBuffer
  let index: MatroskaIndex
  private let start: Double
  private var offset: Int
  private var cluster = EBML(Data())
  private var base = 0.0
  private var video: VideoDecoder?
  private var audio: AudioDecoder?
  private var audioTime: Double?
  private var keyframe = false
  private var videoTime: Double?
  private var packets = 0

  init(_ buffer: DirectBuffer, index: MatroskaIndex, start: Double) throws {
    self.buffer = buffer
    self.index = index
    self.start = start
    offset = try index.start(start)
  }

  private func advance() async throws -> Bool {
    for _ in 0..<32 {
      let bytes = try await buffer.read(at: offset, count: 12)
      guard !bytes.isEmpty else { return false }
      var reader = EBML(bytes)
      let header = try reader.header()
      guard header.payload.upperBound < 1 << 50 else { throw MKVError.malformed }
      let origin = offset
      offset += header.payload.upperBound
      guard header.id == 0x1F43_B675 else { continue }
      let payload = try await buffer.read(
        at: origin + header.payload.lowerBound, count: header.payload.count)
      guard payload.count == header.payload.count else { throw MKVError.malformed }
      let contents = EBML(payload)
      base = Double(try contents.number(0xE7)) * index.scale
      guard base < 1e8 else { throw MKVError.malformed }
      cluster = contents
      return true
    }
    throw MKVError.malformed
  }

  func next() async throws -> DecodedBatch {
    if video == nil { video = try VideoDecoder(track: index.video) }
    if audio == nil { audio = try AudioDecoder(track: index.audio) }
    var batch = DecodedBatch()
    while batch.video.count < 4 && batch.audio.count < 12 {
      try Task.checkCancellation()
      guard let child = try cluster.next() else {
        if !batch.video.isEmpty || !batch.audio.isEmpty { break }
        guard try await advance() else {
          batch.ended = true
          break
        }
        continue
      }
      if child.id == 0xA3 {
        try decode(child.body, simple: true, batch: &batch)
      } else if child.id == 0xA0 {
        let group = EBML(child.body)
        try decode(
          group.required(0xA1), simple: false, batch: &batch,
          reference: !group.children(0xFB).isEmpty)
      }
    }
    return batch
  }

  private func decode(
    _ data: Data, simple: Bool, batch: inout DecodedBatch, reference: Bool = false
  ) throws {
    var block = EBML(data)
    let track = try block.variable()
    guard track == index.video.number || track == index.audio.number else { return }
    let time = base + Double(Int16(truncatingIfNeeded: try block.integer(2))) * index.scale
    let flags = try block.integer(1)
    packets += 1
    guard packets <= 4096 || (videoTime != nil && audioTime != nil) else { throw MKVError.timeline }
    if track == index.video.number, let video {
      if !keyframe { keyframe = simple ? flags & 128 != 0 : !reference }
      guard keyframe else { return }
      guard flags & 6 == 0 else { throw MKVError.unsupported }
      if let frame = try video.decode(
        data[block.offset...], time: time, preroll: time + 0.0001 < start)
      {
        videoTime = time
        batch.video.append(frame)
      }
    } else if let audio {
      try decodeAudio(audio, packets: block.packets(flags: flags), time: time, batch: &batch)
    }
  }

  private func decodeAudio(
    _ audio: AudioDecoder, packets: [Data], time: Double, batch: inout DecodedBatch
  ) throws {
    for (number, packet) in packets.enumerated() {
      let stamp = time + Double(number) * audio.duration
      guard stamp >= start - 0.4 else { continue }
      let trim = max(0, Int(((start - stamp) * audio.output.sampleRate).rounded()))
      if let chunk = try audio.decode(packet, trim: trim) {
        let position = stamp + Double(trim) / audio.output.sampleRate
        let expected = audioTime ?? start
        guard abs(position - expected) < 0.08 else { throw MKVError.timeline }
        audioTime = expected + Double(chunk.pcm.frameLength) / audio.output.sampleRate
        batch.audio.append(chunk)
      }
    }
  }
}
