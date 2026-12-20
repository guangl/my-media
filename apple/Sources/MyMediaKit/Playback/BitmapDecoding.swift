import Foundation

extension BitmapCaptions {
  private struct DisplaySet {
    var colors = [UInt32](repeating: 0, count: 256)
    var positions: [Int: (Int, Int)] = [:]
    var objects: [Int: Data] = [:]
    var sizes: [Int: (Int, Int)] = [:]

    mutating func palette(_ packet: Data, _ pos: Int, _ end: Int) {
      var cursor = pos + 2
      while cursor + 5 <= end {
        let luma = (Double(packet[cursor + 1]) - 16) * 1.164
        let chromaRed = Double(packet[cursor + 2]) - 128
        let chromaBlue = Double(packet[cursor + 3]) - 128
        func channel(_ value: Double) -> UInt32 { UInt32(UInt8(clamping: Int(value.rounded()))) }
        let red = channel(luma + 1.793 * chromaRed)
        let green = channel(luma - 0.213 * chromaBlue - 0.533 * chromaRed)
        colors[Int(packet[cursor])] =
          red << 24 | green << 16 | channel(luma + 2.112 * chromaBlue) << 8
          | UInt32(packet[cursor + 4])
        cursor += 5
      }

    }
    mutating func placement(_ packet: Data, _ pos: Int, _ end: Int) -> Bool {
      guard end - pos >= 11 else { return false }
      var cursor = pos + 11
      for _ in 0..<Int(packet[pos + 10]) {
        guard cursor + 8 <= end else { return false }
        positions[packet.word(cursor)] = (packet.word(cursor + 4), packet.word(cursor + 6))
        cursor += packet[cursor + 3] & 128 == 0 ? 8 : 16
      }
      return true
    }
    mutating func parse(_ packet: Data) -> Bool {
      var pos = 0
      while pos + 3 <= packet.count {
        let kind = packet[pos]
        let size = packet.word(pos + 1)
        pos += 3
        let end = pos + size
        guard end <= packet.count else { return false }
        switch kind {
        case 22:
          guard placement(packet, pos, end) else { return false }
        case 20:
          palette(packet, pos, end)
        case 21:
          guard size >= 4 else { return false }
          let id = packet.word(pos)
          var start = pos + 4
          if packet[pos + 3] & 128 != 0 {
            guard size >= 11 else { return false }
            sizes[id] = (packet.word(pos + 7), packet.word(pos + 9))
            objects[id] = Data()
            start = pos + 11
          }
          objects[id]?.append(packet[start..<end])
        default: break
        }
        pos = end
      }
      return pos == packet.count
    }
  }
  func decodePGS(_ cue: Cue, pixels: inout Data) -> Bool {
    var display = DisplaySet()
    guard display.parse(cue.bytes) else { return false }
    var drawn = false
    for (id, (left, top)) in display.positions {
      guard let bytes = display.objects[id], let (width, height) = display.sizes[id],
        width > 0, height > 0, left + width <= cue.width, top + height <= cue.height
      else { return false }
      var cursor = 0
      var column = 0
      var row = 0
      while cursor < bytes.count && row < height {
        guard let (count, color) = run(bytes, &cursor) else { return false }
        if count == 0 {
          column = 0
          row += 1
          continue
        }
        guard count > 0, column + count <= width else { return false }
        Self.paint(
          &pixels, at: (top + row) * cue.width + left + column, count: count,
          color: display.colors[color])
        column += count
        drawn = true
      }
    }
    return drawn
  }

  private func run(_ bytes: Data, _ cursor: inout Int) -> (Int, Int)? {
    var color = Int(bytes[cursor])
    var count = 1
    cursor += 1
    if color == 0 {
      guard cursor < bytes.count else { return nil }
      let flags = Int(bytes[cursor])
      cursor += 1
      if flags == 0 {
        return (0, 0)
      }
      count = flags & 63
      if flags & 64 != 0 {
        guard cursor < bytes.count else { return nil }
        count = count * 256 + Int(bytes[cursor])
        cursor += 1
      }
      if flags & 128 != 0 {
        guard cursor < bytes.count else { return nil }
        color = Int(bytes[cursor])
        cursor += 1
      }
    }
    guard count > 0 else { return nil }
    return (count, color)
  }
  private struct DVDControl {
    var duration: UInt32 = 0
    var colors = 0x3210
    var opacity = 0xfff0
    var left = 0
    var top = 0
    var width = 0
    var height = 0
    var offsets = [0, 0]

    mutating func command(_ code: UInt8, packet bytes: Data, start: Int, cursor offset: inout Int)
      -> Bool
    {
      switch code {
      case 0, 1: break
      case 2: duration = UInt32(bytes.word(start)) * 1024 / 90
      case 3, 4:
        guard offset + 2 <= bytes.count else { return false }
        if code == 3 { colors = bytes.word(offset) } else { opacity = bytes.word(offset) }
        offset += 2
      case 5:
        guard offset + 6 <= bytes.count else { return false }
        left = bytes.word(offset) >> 4
        width = (bytes.word(offset + 1) & 4095) - left + 1
        top = bytes.word(offset + 3) >> 4
        height = (bytes.word(offset + 4) & 4095) - top + 1
        offset += 6
      case 6:
        guard offset + 4 <= bytes.count else { return false }
        offsets = [bytes.word(offset), bytes.word(offset + 2)]
        offset += 4
      default: return false
      }
      return true
    }
    mutating func parse(_ bytes: Data, control: Int) -> Bool {
      var next = control
      // DVD control blocks link forward. The last block points to itself.
      while next + 4 <= bytes.count {
        let start = next
        next = bytes.word(start + 2)
        var offset = start + 4
        commands: while offset < bytes.count {
          let code = bytes[offset]
          offset += 1
          if code == 255 { break commands }
          guard command(code, packet: bytes, start: start, cursor: &offset) else { return false }
        }
        if next == start { break }
        guard next >= offset else { return false }
      }
      return true
    }
  }
  func decodeDVD(_ cue: Cue, header: String, pixels: inout Data, duration: inout UInt32)
    -> Bool
  {
    let bytes = cue.bytes
    guard bytes.count >= 8 else { return false }
    let control = bytes.word(2)
    var settings = DVDControl()
    guard settings.parse(bytes, control: control) else { return false }
    duration = settings.duration
    let (left, top) = (settings.left, settings.top)
    let (width, height) = (settings.width, settings.height)
    var offsets = settings.offsets
    let (colors, opacity) = (settings.colors, settings.opacity)
    var palette = [UInt32](repeating: 0xffffff, count: 16)
    if let line = header.split(separator: "\n").first(where: { $0.hasPrefix("palette:") }) {
      for (slot, hex) in line.dropFirst(8).split(separator: ",").prefix(16).enumerated() {
        palette[slot] = UInt32(hex.trimmingCharacters(in: .whitespaces), radix: 16) ?? 0xffffff
      }
    }
    guard control <= bytes.count, width > 0, height > 0, left + width <= cue.width,
      top + height <= cue.height
    else { return false }
    for row in 0..<height {
      var bit = offsets[row % 2] * 2
      var column = 0
      while column < width {
        guard let code = dvdRun(bytes, control, &bit) else { return false }
        let count = code < 4 ? width - column : code >> 2
        guard count <= width - column else { return false }
        let shift = (code & 3) * 4
        let color = palette[(colors >> shift) & 15] << 8 | UInt32(((opacity >> shift) & 15) * 17)
        Self.paint(&pixels, at: (top + row) * cue.width + left + column, count: count, color: color)
        column += count
      }
      offsets[row % 2] = (bit + 1) / 2
    }
    return true
  }

  private func dvdRun(_ bytes: Data, _ control: Int, _ bit: inout Int) -> Int? {
    var code = 0
    for minimum in [4, 16, 64, 0] {
      guard bit / 2 < control else { return nil }
      let nibble = Int(bytes[bit / 2]) >> (bit % 2 == 0 ? 4 : 0) & 15
      bit += 1
      code = code * 16 + nibble
      if code >= minimum { break }
    }
    return code
  }
}
