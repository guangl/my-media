import Foundation
import ImageIO

public struct SubtitleWindow: Sendable {
  public struct Cue: Sendable {
    public let range: Range<Double>
    public let text: String
    public let style: ScriptStyle?

    public init(range: Range<Double>, text: String, style: ScriptStyle? = nil) {
      self.range = range
      self.text = text
      self.style = style
    }
  }
  public let start: Int
  public let cues: [Cue]
  public let frames: [Data]
  public let fps: Int

  public init(start: Int, cues: [Cue], frames: [Data], fps: Int = 2) {
    self.start = start
    self.cues = cues
    self.frames = frames
    self.fps = min(240, max(1, fps))
  }

  public static func sidecar(_ data: Data, name: String) throws -> SubtitleWindow {
    guard let format = CaptionFormat(filename: name), format.isText,
      data.count <= format.fileLimit, let text = String(data: data, encoding: .utf8)
    else { throw URLError(.cannotDecodeContentData) }
    if format == .styled { return ScriptStyle.parse(text) }
    let cues = parse(text, format: format == .subRip ? .srt : .webVTT)
    return SubtitleWindow(start: 0, cues: cues, frames: [])
  }

  public enum Format { case webVTT, srt, ass }

  public static func parse(_ source: String, format: Format = .webVTT) -> [Cue] {
    func seconds(_ time: Substring) -> Double? {
      switch format {
      case .webVTT:
        guard time.wholeMatch(of: /(?:[0-9]{2,}:)?[0-9]{2}:[0-9]{2}\.[0-9]{3}/) != nil
        else { return nil }
      case .srt, .ass:
        guard time.wholeMatch(of: /(?:[0-9]+:)?[0-9]{2}:[0-9]{2}[.,][0-9]{1,3}/) != nil
        else { return nil }
      }
      let clock = time.replacingOccurrences(of: ",", with: ".")
      let fields = clock.split(separator: ":", omittingEmptySubsequences: false)
      guard (2...3).contains(fields.count),
        let hours = Int(fields.count == 3 ? fields[0] : "0"), hours >= 0,
        let minutes = Int(fields[fields.count - 2]), (0..<60).contains(minutes),
        let seconds = Double(fields[fields.count - 1]), (0..<60).contains(seconds)
      else { return nil }
      return Double(hours) * 3600 + Double(minutes) * 60 + seconds
    }
    let content = source.dropFirst(source.first == "\u{feff}" ? 1 : 0)
    let lines = content.split(omittingEmptySubsequences: false, whereSeparator: \.isNewline)
    return lines.split { $0.allSatisfy(\.isWhitespace) }.compactMap { block in
      if format == .webVTT, let first = block.first,
        first.split(whereSeparator: \.isWhitespace).first == "NOTE"
      {
        return nil
      }
      guard let index = block.firstIndex(where: { $0.contains("-->") }) else { return nil }
      let times = block[index].split(whereSeparator: \.isWhitespace)
      guard times.count >= 3, times[1] == "-->", !times.dropFirst(3).contains("-->"),
        let from = seconds(times[0]), let end = seconds(times[2]), from < end
      else { return nil }
      let text = block.suffix(from: index + 1).joined(separator: "\n")
        // Strip supported cue tags and inline timestamps, preserving comparisons and literal brackets.
        .replacingOccurrences(
          of: #"(?i)</?(?:(?:b|i|u|s|c|ruby|rt)(?:\.[^\s<>]+)?|"#
            + #"(?:font|v|lang)(?:\.[^\s<>]+)?(?:[ \t][^<>\r\n]*)?)>|"#
            + #"<(?:[0-9]{2,}:)?[0-9]{2}:[0-9]{2}\.[0-9]{3}>"#,
          with: "", options: .regularExpression
        )
        .replacingOccurrences(of: "&nbsp;", with: "\u{a0}")
        .replacingOccurrences(of: "&lrm;", with: "\u{200e}").replacingOccurrences(
          of: "&rlm;", with: "\u{200f}"
        )
        .replacingOccurrences(of: "&lt;", with: "<").replacingOccurrences(of: "&gt;", with: ">")
        .replacingOccurrences(of: "&amp;", with: "&")
      return Cue(range: from..<end, text: text)
    }
  }

  // PNG chunk lengths delimit frames. Never search for magic bytes inside IDAT.
  public static func splitPNG(_ data: Data, limit: Int = 32) throws -> [Data] {
    var frames: [Data] = []
    var offset = 0
    let invalid = URLError(.cannotDecodeContentData)
    while offset < data.count {
      let begin = offset
      guard frames.count < limit, data[offset...].starts(with: [137, 80, 78, 71, 13, 10, 26, 10])
      else { throw invalid }
      offset += 8
      while true {
        guard data.count - offset >= 12 else { throw invalid }
        let size = data[offset..<(offset + 4)].reduce(0) { $0 * 256 + Int($1) }
        guard size <= data.count - offset - 12 else { throw invalid }
        let end = data[(offset + 4)..<(offset + 8)].elementsEqual("IEND".utf8)
        offset += size + 12
        if end { break }
      }
      frames.append(data.subdata(in: begin..<offset))
    }
    return frames
  }

  public func text(at time: Double) -> String {
    let origin = Double(start)
    return cues.filter {
      origin + $0.range.lowerBound <= time && time < origin + $0.range.upperBound
    }.map(\.text).joined(separator: "\n")
  }

  public func image(at time: Double) -> CGImage? {
    let relative = time - Double(start)
    guard relative >= 0, relative < 16 else { return nil }
    let index = Int(relative * Double(fps))
    guard frames.indices.contains(index),
      let source = CGImageSourceCreateWithData(frames[index] as CFData, nil)
    else { return nil }
    return CGImageSourceCreateImageAtIndex(source, 0, nil)
  }
}
