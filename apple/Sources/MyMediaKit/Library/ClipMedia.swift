import Foundation
import MyMediaAPI

enum MediaProperties {
  static func seconds(_ part: String) -> Double? {
    guard part.hasSuffix("秒") || part.hasSuffix("s") else { return nil }
    return Double(part.dropLast().trimmingCharacters(in: .whitespaces))
  }

  static func parts(_ text: String, path: String, measuredSeconds: Double? = nil) -> [String] {
    text.components(separatedBy: "·").compactMap { component in
      let part = component.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !part.isEmpty else { return nil }
      if let raw = seconds(part) {
        // Version rows omit the runtime already shown in the detail header.
        guard let measuredSeconds else { return nil }
        let duration = measuredSeconds.isFinite && measuredSeconds > 0 ? measuredSeconds : raw
        return duration.isFinite && duration > 0 ? clockText(duration) : nil
      }
      if part.contains(","), !path.isEmpty, !part.contains(" ") {
        let ext = URL(fileURLWithPath: path).pathExtension
        if !ext.isEmpty { return ext.uppercased() }
      }
      return part.uppercased()
    }
  }
}

extension Clip {
  var technicalSummary: String {
    MediaProperties.parts(technical, path: path, measuredSeconds: measuredSeconds)
      .joined(separator: " · ")
  }

  // Older servers and local snapshots can have only a free-form summary.
  var qualityBadges: [String] {
    if !videoResolution.isEmpty || !dynamicRange.isEmpty || !videoCodec.isEmpty {
      return [videoResolution.uppercased(), dynamicRange.uppercased()].filter { !$0.isEmpty }
    }
    let legacy = technical.uppercased()
    return ["8K", "4K", "2160P", "1080P", "HDR", "DOLBY VISION"].filter {
      legacy.contains($0)
    }
  }

  var shelfQuality: String {
    var tags = [String]()
    switch detailResolution.lowercased() {
    case "2160p", "4k": tags.append("4K")
    case "1080p": tags.append("HD")
    default: break
    }
    let range =
      dynamicRange.isEmpty && videoCodec.isEmpty
      ? technical.uppercased() : dynamicRange.uppercased()
    if range.contains("DOLBY VISION") {
      tags.append("DV")
    } else if range.contains("HDR") || range.contains("HLG") || range.contains("PQ") {
      tags.append("HDR")
    }
    return tags.joined(separator: " ")
  }

  var detailResolution: String {
    if !videoResolution.isEmpty {
      return ["4k", "sd"].contains(videoResolution) ? videoResolution.uppercased() : videoResolution
    }
    let text = (detail("resolution") + " " + technical).lowercased()
    let tokens = Set(text.components(separatedBy: CharacterSet.alphanumerics.inverted))
    for value in ["4320p", "2160p", "4k", "1440p", "1080p", "720p", "576p", "480p", "sd"]
    where tokens.contains(value) {
      return value == "4k" || value == "sd" ? value.uppercased() : value
    }
    let compact = text.replacingOccurrences(of: " ", with: "").replacingOccurrences(
      of: "×", with: "x")
    for height in [4320, 2160, 1440, 1080, 720, 576, 480]
    where compact.contains("x" + String(height)) {
      return "\(height)p"
    }
    return ""
  }

  var episodeDuration: String { durationLabel ?? "时长未知" }

  var durationLabel: String? {
    if measuredSeconds.isFinite, measuredSeconds > 0 {
      return String(max(1, Int((min(measuredSeconds, 31_536_000) / 60).rounded()))) + " 分钟"
    }
    let fields = technical.split(separator: " ")
    var seconds = progress.duration
    if let index = fields.firstIndex(of: "秒"), index > 0,
      let measured = Double(fields[index - 1]), measured.isFinite, measured > 0
    {
      seconds = measured
    }
    guard seconds > 0, seconds.isFinite else { return nil }
    return String(max(1, Int((min(seconds, 31_536_000) / 60).rounded()))) + " 分钟"
  }
}
