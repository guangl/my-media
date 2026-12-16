import CoreGraphics
import Foundation

struct BlackBars: Equatable {
  var horizontal = 0
  var vertical = 0

  // Ignore dark scenes and require both sides to be black. Keep a small
  // safety margin for compression noise at the boundary.
  static func measure(_ data: Data, width: Int, height: Int, wide: Bool = false) -> BlackBars? {
    guard (64...8192).contains(width), (64...8192).contains(height),
      data.count == width * height * (wide ? 8 : 4)
    else { return nil }
    return data.withUnsafeBytes { bytes -> BlackBars? in
      let pixels = bytes.bindMemory(to: UInt8.self)
      func bright(_ column: Int, _ row: Int) -> Bool {
        if wide {
          let start = 8 * (row * width + column)
          return pixels[start + 1] > 24 || pixels[start + 3] > 24 || pixels[start + 5] > 24
        }
        let pos = 4 * (row * width + column)
        return pixels[pos] > 24 || pixels[pos + 1] > 24 || pixels[pos + 2] > 24
      }
      var lights = 0
      for row in stride(from: height / 4, to: height * 3 / 4, by: max(1, height / 32)) {
        for column in stride(from: width / 4, to: width * 3 / 4, by: max(1, width / 32))
        where bright(column, row) { lights += 1 }
      }
      guard lights >= 32 else { return nil }
      func depth(_ size: Int, length: Int, test: (Int, Int) -> Bool) -> Int {
        for edge in 0..<(size / 4) {
          for point in stride(from: 0, to: length, by: max(1, length / 96))
          where test(edge, point) || test(size - 1 - edge, point) {
            return edge > size / 50 ? edge - 2 : 0
          }
        }
        return 0
      }
      return BlackBars(
        horizontal: depth(width, length: height, test: bright),
        vertical: depth(height, length: width) { bright($1, $0) })
    }
  }

  func crop(_ image: CGImage) -> CGImage {
    guard self != BlackBars() else { return image }
    return image.cropping(
      to: CGRect(
        x: horizontal, y: vertical,
        width: image.width - 2 * horizontal, height: image.height - 2 * vertical)) ?? image
  }
}

struct BarDetector {
  private var previous: BlackBars?
  private(set) var bars = BlackBars()

  mutating func update(_ next: BlackBars?) {
    guard let next else { return }
    if previous == next || next == BlackBars() { bars = next }
    previous = next
  }
}
