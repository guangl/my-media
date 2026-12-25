import Foundation
import MediaPlayerCore
import Observation

extension SubtitleWindow {
  static func read(_ url: URL) async throws -> Data {
    guard url.isFileURL else { throw URLError(.unsupportedURL) }
    let accessed = url.startAccessingSecurityScopedResource()
    defer { if accessed { url.stopAccessingSecurityScopedResource() } }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    guard let data = try file.read(upToCount: (8 << 20) + 1), data.count <= 8 << 20 else {
      throw URLError(.cannotDecodeContentData)
    }
    return data
  }

  static func imported(from url: URL) async throws -> SubtitleWindow {
    guard url.isFileURL, CaptionFormat(filename: url.lastPathComponent)?.isText == true
    else {
      throw URLError(.unsupportedURL)
    }
    let data = try await read(url)
    let parsed = try SubtitleWindow.sidecar(data, name: url.lastPathComponent)
    guard !parsed.cues.isEmpty else { throw URLError(.cannotDecodeContentData) }
    return parsed
  }
}

@MainActor @Observable
final class CaptionImport {
  private(set) var archive: CaptionArchive?
  private(set) var failure = ""
  private var generation = 0

  func open(_ url: URL, in model: PlayerModel) async {
    generation += 1
    let token = generation
    archive = nil
    failure = ""
    do {
      if url.pathExtension.lowercased() == "zip" {
        let result = try await CaptionArchive(data: SubtitleWindow.read(url))
        if token == generation { archive = result }
      } else {
        let window = try await SubtitleWindow.imported(from: url)
        if token == generation { install(window, in: model) }
      }
    } catch {
      if token == generation { failure = "无法加载，请选择 8 MiB 以内的 UTF-8 字幕文件。" }
    }
  }

  func select(_ entry: CaptionArchive.Entry, in model: PlayerModel) async {
    guard let archive else { return }
    generation += 1
    let token = generation
    do {
      let window = try await archive.load(entry)
      if token == generation { install(window, in: model) }
    } catch {
      if token == generation { failure = "无法读取该字幕，请检查文件编码和压缩方式。" }
    }
  }

  private func install(_ window: SubtitleWindow, in model: PlayerModel) {
    model.track("sid", value: "no")
    model.importedCaptions = window
    failure = ""
  }
}
