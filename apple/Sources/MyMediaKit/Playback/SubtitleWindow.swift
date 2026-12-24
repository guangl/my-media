import AVFoundation
import Foundation
import ImageIO
import SwiftUI

struct SubtitleWindow: Sendable {
  struct Cue: Sendable {
    let range: Range<Double>
    let text: String
    var style: ScriptStyle?
  }
  let start: Int
  let cues: [Cue]
  let frames: [Data]
  var fps = 2

  static func supports(_ row: String) -> Bool {
    let fields = row.split(separator: " ")
    return fields.count >= 3
      && [
        "hdmv_pgs_subtitle", "dvd_subtitle", "sup", "idx", "subrip", "ass", "ssa",
        "webvtt", "text", "mov_text",
      ].contains(String(fields[2]))
  }

  static func load(url: URL, track: Int, start: Int) async throws -> Self {
    let resource = url.deletingLastPathComponent().appending(path: "sub-\(track)-\(start)")
    let (data, response) = try await URLSession.shared.data(from: resource)
    guard (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 8 * 1024 * 1024 else {
      throw URLError(.badServerResponse)
    }
    return try decode(data, mime: response.mimeType, start: start)
  }

  static func decode(_ data: Data, mime: String?, start: Int) throws -> Self {
    if mime == "text/vtt" {
      guard let text = String(data: data, encoding: .utf8) else {
        throw URLError(.cannotDecodeContentData)
      }
      return Self(start: start, cues: parse(text), frames: [])
    }
    if mime == "application/x-mymedia-ass-png" {
      let frames = try splitPNG(data, limit: 128)
      guard frames.count == 128 else { throw URLError(.cannotDecodeContentData) }
      return Self(start: start, cues: [], frames: frames, fps: 8)
    }
    guard mime == "application/octet-stream" else {
      throw URLError(.cannotDecodeContentData)
    }
    return Self(start: start, cues: [], frames: try splitPNG(data))
  }

  enum Format { case webVTT, srt, ass }

  static func parse(_ source: String, format: Format = .webVTT) -> [Cue] {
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
  static func splitPNG(_ data: Data, limit: Int = 32) throws -> [Data] {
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

  func text(at time: Double) -> String {
    let origin = Double(start)
    return cues.filter {
      origin + $0.range.lowerBound <= time && time < origin + $0.range.upperBound
    }.map(\.text).joined(separator: "\n")
  }

  func image(at time: Double) -> CGImage? {
    let relative = time - Double(start)
    guard relative >= 0, relative < 16 else { return nil }
    let index = Int(relative * Double(fps))
    guard frames.indices.contains(index),
      let source = CGImageSourceCreateWithData(frames[index] as CFData, nil)
    else { return nil }
    return CGImageSourceCreateImageAtIndex(source, 0, nil)
  }
}

struct SubtitleOverlay: View {
  let url: URL
  let track: Int
  let time: Double
  let native: AVPlayer
  let delay: Int
  let rate: Double
  @State private var windows: [Int: SubtitleWindow] = [:]
  @State private var failed = false

  var body: some View {
    // Start the next fetch four seconds before the previous window expires.
    let offset = max(0, Int(time) / 12 * 12)
    let window = windows[offset] ?? windows[offset - 12]
    ZStack(alignment: .bottom) {
      Color.clear
      if let window, !window.frames.isEmpty {
        TimelineView(.animation(minimumInterval: 1 / Double(window.fps))) { _ in
          let seconds = (native.currentTime().seconds - Double(delay) / 1000) * rate
          if let image = window.image(at: seconds.isFinite ? seconds : time) {
            Image(decorative: image, scale: 1).resizable().scaledToFit()
              .frame(maxWidth: .infinity, maxHeight: .infinity)
          }
        }
      } else if let text = window?.text(at: time), !text.isEmpty {
        CaptionLabel(text: text)
      } else if failed {
        Text("字幕读取失败").font(.caption).padding(6).background(.black.opacity(0.65))
      }
    }
    .allowsHitTesting(false)
    .task(id: offset) {
      windows = windows.filter { $0.key == offset || $0.key == offset - 12 }
      failed = false
      guard windows[offset] == nil else { return }
      for attempt in 0...1 {
        do {
          let value = try await SubtitleWindow.load(url: url, track: track, start: offset)
          guard !Task.isCancelled else { return }
          windows[offset] = value
          return
        } catch {
          if attempt == 0 { try? await Task.sleep(for: .seconds(1)) }
          guard !Task.isCancelled else { return }
        }
      }
      failed = true
    }
  }
}
