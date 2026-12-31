import Foundation
import MyMediaAPI

/// CUE boundaries are absolute milliseconds in the source file, with an exclusive end.
struct LocalMusicTimeline {
  let starts: [Int]
  let duration: Int

  init?(units: [Mymedia_V1_ContentUnit], seconds: Double) {
    guard let duration = Int(exactly: (seconds * 1000).rounded()), duration > 0,
      !units.isEmpty
    else { return nil }
    var markers: [Int] = []
    for unit in units {
      guard let start = Int(exactly: unit.startMs), start > (markers.last ?? -1), start < duration
      else { return nil }
      markers.append(start)
    }
    self.starts = markers
    self.duration = duration
  }

  func range(_ index: Int) -> Range<Int> {
    starts[index]..<(index + 1 < starts.count ? starts[index + 1] : duration)
  }

  func resume(index: Int, positionMs: Int) -> Int {
    guard starts.indices.contains(index) else { return starts[0] }
    return range(index).contains(positionMs) ? positionMs : starts[index]
  }

  func index(at milliseconds: Int) -> Int {
    var low = 0
    var high = starts.count
    while low + 1 < high {
      let middle = (low + high) / 2
      if starts[middle] <= milliseconds {
        low = middle
      } else {
        high = middle
      }
    }
    return low
  }

  func target(index: Int, fraction: Double) -> Int {
    let track = range(index)
    let progress = fraction.isFinite ? min(1, max(0, fraction)) : 0
    let offset = Int(exactly: (progress * Double(track.count)).rounded()) ?? (track.count - 1)
    return track.lowerBound + min(track.count - 1, offset)
  }

  enum Step: Equatable {
    case track(Int)
    case file
  }

  func step(to index: Int, adjacentFile: Bool, wrap: Bool) -> Step? {
    if starts.indices.contains(index) { return .track(index) }
    if adjacentFile { return .file }
    if wrap && starts.count > 1 { return .track(index < 0 ? starts.count - 1 : 0) }
    return nil
  }
}
