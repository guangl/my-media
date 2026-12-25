import AVFoundation
import Foundation
import MediaPlayerCore
import SwiftUI

extension SubtitleWindow {
  static func format(of row: String) -> CaptionFormat? {
    let fields = row.split(separator: " ")
    guard fields.count >= 3, fields[0] == "subtitle" else { return nil }
    return CaptionFormat(codec: String(fields[2]))
  }

  static func supports(_ row: String) -> Bool { format(of: row) != nil }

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
}

struct SubtitleOverlay: View {
  let url: URL
  let track: Int
  let time: Double
  let native: AVPlayer
  let delay: Int
  let rate: Double
  let duration: Double
  @State private var windows: [Int: SubtitleWindow] = [:]
  @State private var failures = Set<Int>()

  static func requests(offset: Int, ready: Bool, duration: Double) -> [Int] {
    guard ready, Double(offset + 12) < duration else { return [offset] }
    return [offset, offset + 12]
  }

  var body: some View {
    // Keep the next task alive across the boundary, even on a slow connection.
    let offset = max(0, Int(time) / 12 * 12)
    let window = windows[offset] ?? (time < Double(offset + 4) ? windows[offset - 12] : nil)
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
      } else if failures.contains(offset) {
        Text("字幕读取失败").font(.caption).padding(6).background(.black.opacity(0.65))
      }
    }
    .allowsHitTesting(false)
    .background {
      ForEach(
        Self.requests(offset: offset, ready: windows[offset] != nil, duration: duration),
        id: \.self
      ) { start in
        Color.clear.task { await load(start) }
      }
    }
    .onChange(of: offset) { _, current in
      windows = windows.filter { abs($0.key - current) <= 12 }
      failures = failures.filter { abs($0 - current) <= 12 }
    }
    .task(id: offset) {
      // A failed speculative request gets a fresh attempt when it becomes current.
      if failures.contains(offset) { await load(offset) }
    }
  }

  private func load(_ start: Int) async {
    guard windows[start] == nil else { return }
    failures.remove(start)
    for attempt in 0...1 {
      do {
        let value = try await SubtitleWindow.load(url: url, track: track, start: start)
        guard !Task.isCancelled else { return }
        windows[start] = value
        return
      } catch {
        guard !Task.isCancelled else { return }
        if attempt == 0 { try? await Task.sleep(for: .seconds(1)) }
        guard !Task.isCancelled else { return }
      }
    }
    failures.insert(start)
  }
}
