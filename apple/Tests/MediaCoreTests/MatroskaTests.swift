import Foundation
import Testing

@testable import MediaPlayerCore

@Test func matroskaPacketLacingPreservesEverySample() throws {
  let payload: [UInt8] = [11, 12, 13, 21, 22, 31, 32, 33, 34]
  let expected = [Data([11, 12, 13]), Data([21, 22]), Data([31, 32, 33, 34])]
  var ebml = EBML(Data([2, 0x83, 0xBE] + payload))
  var xiph = EBML(Data([2, 3, 2] + payload))
  var fixed = EBML(Data([2] + payload))
  var single = EBML(Data(payload))
  #expect(try ebml.packets(flags: 0x86) == expected)
  #expect(try xiph.packets(flags: 2) == expected)
  #expect(try fixed.packets(flags: 4).map(\.count) == [3, 3, 3])
  #expect(try single.packets(flags: 0x80) == [Data(payload)])
}

@Test func matroskaBoundsRejectBrokenSizesBeforeSlicing() {
  for data: [UInt8] in [[0], [0x81], [0x81, 0x85, 0], [0x81, 0, 1]] {
    var reader = EBML(Data(data))
    #expect(throws: MKVError.self) { try reader.next() }
  }
  for (flags, bytes) in [(6, [2, 0x81, 0xBE, 1, 2, 3]), (2, [1, 255]), (4, [2, 1, 2])] {
    var reader = EBML(Data(bytes.map(UInt8.init)))
    #expect(throws: MKVError.self) { try reader.packets(flags: flags) }
  }
}

private func element(_ id: [UInt8], _ bytes: [UInt8]) -> [UInt8] {
  id + [0x80 + UInt8(bytes.count)] + bytes
}

private func testIndex(codec: String = "A_AAC", track: Int = 0, times: [UInt8] = [0, 30, 70])
  throws -> MatroskaIndex
{
  let video =
    element([0x83], [1]) + element([0xD7], [1]) + element([0x86], Array("V_MPEG4/ISO/AVC".utf8))
  let sound = element([0x83], [2]) + element([0xD7], [2]) + element([0x86], Array(codec.utf8))
  let image = video + element([0x63, 0xA2], [1]) + element([0xE0], [])
  let audio = sound + element([0x63, 0xA2], [0x11, 0x90]) + element([0xE1], [])
  let tracks = element([0x16, 0x54, 0xAE, 0x6B], element([0xAE], image) + element([0xAE], audio))
  let info = element(
    [0x15, 0x49, 0xA9, 0x66], element([0x2A, 0xD7, 0xB1], [0x3B, 0x9A, 0xCA, 0x00]))
  var cues = Data()
  for time in times {
    let position = element([0xB7], element([0xF7], [1]) + element([0xF1], [time + 1]))
    cues.append(contentsOf: element([0xBB], element([0xB3], [time]) + position))
  }
  return try MatroskaIndex(
    header: EBML(Data(info + tracks)), base: 52, index: EBML(cues), audioIndex: track)
}

@Test func matroskaSeekUsesPriorKeyframeAndRejectsUnsupportedSources() throws {
  let index = try testIndex()
  #expect(try index.start(0) == 53)
  #expect(try index.start(30) == 53)
  #expect(try index.start(30.3) == 83)
  #expect(try index.start(90) == 123)
  #expect(throws: MKVError.self) { try testIndex(codec: "A_DTS") }
  #expect(throws: MKVError.self) { try testIndex(track: 1) }
  #expect(throws: MKVError.self) { try testIndex(times: []) }
  #expect(throws: MKVError.self) { try testIndex(times: [0, 70, 30]) }
}
