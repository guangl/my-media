import SwiftUI

// ASS script coordinates are relative to the video, including during a seek.
// Keep styling per cue so local downloads and online sidecars use the same clock.
struct ScriptStyle: Sendable {
  var size = 22.0
  var alignment = 2
  var bold = false
  var italic = false
  var color = UInt32(0xffffff)
  var canvas = CGSize(width: 384, height: 288)
  var motion: [Double] = []

  mutating func setColor(_ text: String) {
    let hex = text.trimmingCharacters(in: CharacterSet(charactersIn: "&Hh "))
    if let value = UInt32(hex, radix: 16) { color = value }
  }

  mutating func apply(_ tag: Substring) {
    if tag.hasPrefix("an"), let value = Int(tag.dropFirst(2)), (1...9).contains(value) {
      alignment = value
    } else if tag.hasPrefix("fs"), let value = Double(tag.dropFirst(2)), (1...1000).contains(value)
    {
      size = value
    } else if tag.hasPrefix("c&") || tag.hasPrefix("1c&") {
      setColor(String(tag.drop(while: { $0 != "&" })))
    } else if tag.hasPrefix("pos(") || tag.hasPrefix("move(") {
      let raw = tag.drop(while: { $0 != "(" }).dropFirst().prefix(while: { $0 != ")" })
      let values = raw.split(separator: ",").compactMap {
        Double($0.trimmingCharacters(in: .whitespaces))
      }
      if [2, 4, 6].contains(values.count), values.allSatisfy({ $0.isFinite && abs($0) < 1e7 }) {
        motion = values
      }
    } else if tag == "b1" || tag == "b0" {
      bold = tag == "b1"
    } else if tag == "i1" || tag == "i0" {
      italic = tag == "i1"
    }
  }

  func point(at elapsed: Double, duration: Double) -> CGPoint {
    guard motion.count >= 2 else {
      return CGPoint(
        x: canvas.width * [0.04, 0.5, 0.96][(alignment - 1) % 3],
        y: canvas.height * [0.94, 0.5, 0.06][(alignment - 1) / 3])
    }
    guard motion.count >= 4 else { return CGPoint(x: motion[0], y: motion[1]) }
    let begin = motion.count == 6 ? motion[4] / 1000 : 0
    let end = motion.count == 6 && motion[5] > motion[4] ? motion[5] / 1000 : duration
    let fraction = max(0, min(1, (elapsed - begin) / max(0.001, end - begin)))
    return CGPoint(
      x: motion[0] + fraction * (motion[2] - motion[0]),
      y: motion[1] + fraction * (motion[3] - motion[1]))
  }

  private static func readStyle(_ fields: [String], _ row: [Substring]) -> ScriptStyle {
    var style = ScriptStyle()
    for (field, entry) in zip(fields, row) {
      switch field {
      case "fontsize": if let size = Double(entry), (1...1000).contains(size) { style.size = size }
      case "primarycolour": style.setColor(String(entry))
      case "alignment":
        if let alignment = Int(entry), (1...9).contains(alignment) { style.alignment = alignment }
      case "bold": style.bold = entry != "0"
      case "italic": style.italic = entry != "0"
      default: break
      }
    }
    return style
  }
  private mutating func dialogue(_ source: Substring) -> String {
    var body = ""
    var tags = false
    var drawing = false
    var token = ""
    for character in source {
      if character == "{" {
        tags = true
        token = ""
      } else if tags && character == "}" {
        for tag in token.split(separator: "\\") {
          if tag.first == "p", let mode = Int(tag.dropFirst()) { drawing = mode > 0 }
          apply(tag)
        }
        tags = false
      } else if tags {
        token.append(character)
      } else if !drawing {
        body.append(character)
      }
    }
    body = body.replacingOccurrences(of: "\\N", with: "\n").replacingOccurrences(
      of: "\\n", with: "\n")
    return body
  }
  static func parse(_ script: String) -> SubtitleWindow {
    var canvas = CGSize(width: 384, height: 288)
    var styles: [String: ScriptStyle] = [:]
    var fields: [String] = []
    var cues: [SubtitleWindow.Cue] = []
    for raw in script.split(whereSeparator: { $0.isNewline }) {
      guard let colon = raw.firstIndex(of: ":") else { continue }
      let key = raw[..<colon].lowercased()
      let value = raw[raw.index(after: colon)...].trimmingCharacters(in: .whitespaces)
      if key == "playresx" || key == "playresy" {
        guard let entry = Double(value), (1...65536).contains(entry) else { continue }
        canvas =
          key == "playresx"
          ? CGSize(width: entry, height: canvas.height) : CGSize(width: canvas.width, height: entry)
      } else if key == "format" {
        fields = value.lowercased().split(separator: ",").map {
          $0.trimmingCharacters(in: .whitespaces)
        }
      } else if key == "style" {
        let row = value.split(separator: ",", omittingEmptySubsequences: false)
        guard row.count == fields.count, let name = row.first else { continue }
        let style = Self.readStyle(fields, row)
        styles[String(name)] = style
      } else if key == "dialogue" {
        let parts = value.split(separator: ",", maxSplits: 9, omittingEmptySubsequences: false)
        guard parts.count == 10 else { continue }
        var style = styles[String(parts[3])] ?? ScriptStyle()
        style.canvas = canvas
        let body = style.dialogue(parts[9])
        if let cue = SubtitleWindow.parse(
          "\(parts[1]) --> \(parts[2])\n\(body)", format: .ass
        ).first,
          !cue.text.isEmpty
        {
          cues.append(.init(range: cue.range, text: cue.text, style: style))
        }
      }
    }
    return SubtitleWindow(start: 0, cues: cues, frames: [])
  }
}

struct ScriptCaptions: View {
  let window: SubtitleWindow
  let time: Double
  let video: CGSize
  var body: some View {
    Canvas { context, size in
      guard size.width > 0, size.height > 0 else { return }
      for cue in window.cues where cue.range.contains(time) {
        guard let style = cue.style else { continue }
        let aspect =
          video.width > 0 && video.height > 0
          ? video.width / video.height : style.canvas.width / style.canvas.height
        let width = min(size.width, size.height * aspect)
        let height = width / aspect
        let positionInScript = style.point(
          at: time - cue.range.lowerBound, duration: cue.range.upperBound - cue.range.lowerBound)
        let position = CGPoint(
          x: (size.width - width) / 2 + positionInScript.x * width / style.canvas.width,
          y: (size.height - height) / 2 + positionInScript.y * height / style.canvas.height)
        let anchor = UnitPoint(
          x: Double((style.alignment - 1) % 3) / 2, y: 1 - Double((style.alignment - 1) / 3) / 2)
        let color = Color(
          red: Double(style.color & 255) / 255, green: Double(style.color >> 8 & 255) / 255,
          blue: Double(style.color >> 16 & 255) / 255)
        let text = Text(verbatim: cue.text).font(
          .system(
            size: min(240, max(8, height * style.size / style.canvas.height)),
            weight: style.bold ? .bold : .regular)
        ).italic(style.italic)
        for deltaX in [-1.0, 1.0] {
          for deltaY in [-1.0, 1.0] {
            context.draw(
              text.foregroundColor(.black),
              at: CGPoint(x: position.x + deltaX, y: position.y + deltaY),
              anchor: anchor)
          }
        }
        context.draw(text.foregroundColor(color), at: position, anchor: anchor)
      }
    }.allowsHitTesting(false)
  }
}
