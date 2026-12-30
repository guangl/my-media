import Foundation

enum MKVError: Error {
  case malformed, unsupported, decoder, timeline
}

// Keep offsets in the original Data. Limit traversal to the current element,
// including when a size field ends right at the parent's boundary.
struct EBML {
  struct Element {
    let id: Int
    let payload: Range<Int>
  }

  let data: Data
  var offset: Int

  init(_ data: Data) {
    self.data = data
    offset = data.startIndex
  }

  mutating func integer(_ length: Int) throws -> Int {
    guard (1...8).contains(length), length <= data.endIndex - offset,
      length < 8 || data[offset] < 128
    else { throw MKVError.malformed }
    var result = 0
    for _ in 0..<length {
      result = (result << 8) | Int(data[offset])
      offset += 1
    }
    return result
  }

  mutating func variable(id: Bool = false, signed: Bool = false) throws -> Int {
    guard offset < data.endIndex else { throw MKVError.malformed }
    let length = data[offset].leadingZeroBitCount + 1
    guard length <= (id ? 4 : 8) else { throw MKVError.malformed }
    let bits = try integer(length)
    if id { return bits }
    let value = bits - (1 << (7 * length))
    return signed ? value - ((1 << (7 * length - 1)) - 1) : value
  }

  // The containing Segment or Cluster can extend beyond the range read so far.
  mutating func header() throws -> Element {
    let id = try variable(id: true)
    let count = try variable()
    return Element(id: id, payload: offset..<(offset + count))
  }

  mutating func next() throws -> (id: Int, body: Data)? {
    guard offset < data.endIndex else { return nil }
    let child = try header()
    guard child.payload.upperBound <= data.endIndex else { throw MKVError.malformed }
    offset = child.payload.upperBound
    return (child.id, data[child.payload])
  }

  func children(_ id: Int, limit: Int = 1) throws -> [Data] {
    var reader = self
    var result: [Data] = []
    while let child = try reader.next() {
      if child.id == id {
        result.append(child.body)
        if result.count == limit { break }
      }
    }
    return result
  }

  func required(_ id: Int) throws -> Data {
    guard let body = try children(id).first else { throw MKVError.malformed }
    return body
  }

  func number(_ id: Int) throws -> Int {
    var field = try EBML(required(id))
    return try field.integer(field.data.count)
  }

  // Matroska lacing stores the final size implicitly. EBML laces use
  // signed deltas after the first length, Xiph laces use runs of 255.
  mutating func packets(flags: Int) throws -> [Data] {
    let lace = flags & 6
    guard lace != 0 else { return [data[offset...]] }
    let count = try integer(1) + 1
    guard count > 1 else { throw MKVError.malformed }
    var sizes = [Int]()
    var total = 0
    for index in 1..<count {
      var size = 0
      switch lace {
      case 2:
        var part = 255
        while part == 255 {
          part = try integer(1)
          size += part
        }
      case 4:
        guard (data.endIndex - offset).isMultiple(of: count) else { throw MKVError.malformed }
        size = (data.endIndex - offset) / count
      default:
        size = try index == 1 ? variable() : sizes[index - 2] + variable(signed: true)
      }
      guard size > 0, size < data.endIndex - offset - total else { throw MKVError.malformed }
      sizes.append(size)
      total += size
    }
    sizes.append(data.endIndex - offset - total)
    return sizes.map { size in
      defer { offset += size }
      return data[offset..<(offset + size)]
    }
  }
}
