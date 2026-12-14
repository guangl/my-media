import SwiftUI
import UniformTypeIdentifiers

#if os(iOS)
  import Photos
  import UIKit
#else
  import AppKit
#endif

@Observable @MainActor
final class CaptureAlbum {
  var frames: [CapturedFrame] = []
  var status = ""
  var busy = false
  var format: UTType = .png
  var captions = false
  var count = 1
  var interval = 2
  var delay = 0
  var selected: CapturedFrame?
  var exporting = false
  private var job: Task<Void, Never>?

  func stop() {
    job?.cancel()
  }

  func append(_ frame: CapturedFrame) throws {
    guard frames.count < 12,
      frames.reduce(frame.data.count, { $0 + $1.data.count }) <= 128 << 20
    else { throw CocoaError(.fileReadTooLarge) }
    frames.append(frame)
    status = "已截取 \(frames.count) 张，请在播放设置中保存。"
  }

  func start(_ model: PlayerModel, title: String, timed: Bool = false) {
    guard !busy else { return }
    busy = true
    let repeatCount = timed ? count : 1
    let seconds = timed ? delay : 0
    let spacing = interval
    status = "正在准备截图"
    job = Task { [weak model] in
      defer { busy = false }
      do {
        if seconds > 0 { try await Task.sleep(for: .seconds(seconds)) }
        for index in 0..<repeatCount {
          if index > 0 { try await Task.sleep(for: .seconds(spacing)) }
          guard let model, let info = model.info else { throw CancellationError() }
          let url = try model.client.mediaURL(info)
          try await capture(url, title: title, time: model.current, subtitle: model.subtitle)
        }
      } catch {
        status = Task.isCancelled ? "截图已停止" : "截图失败，请检查字幕轨道、图片格式或清空已保存的截图。"
      }
    }
  }

  func capture(_ url: URL, title: String, time: Double, subtitle: String) async throws {
    let type = format
    let track = captions ? Int(subtitle) : nil
    if captions && (track ?? 0) <= 0 { throw URLError(.badURL) }
    let image = try await FrameCapture.fetch(url, time: time)
    var overlay: CGImage?
    if let track {
      let window = try await SubtitleWindow.load(
        url: url, track: track - 1, start: FrameCapture.milliseconds(time) / 12000 * 12)
      overlay = FrameCapture.overlay(window, time: time, frame: image)
    }
    let result = try await FrameCapture.compose([image], overlay: overlay)
    let bytes = try await FrameCapture.encode(result, type: type)
    try Task.checkCancellation()
    try append(CapturedFrame(data: bytes, name: FrameCapture.name(title, time: time), type: type))
  }

  func stitch() async {
    guard !busy, let first = frames.first, frames.count >= 2 else { return }
    busy = true
    defer { busy = false }
    do {
      let result = try await FrameCapture.compose(frames.map { try FrameCapture.decode($0.data) })
      let bytes = try await FrameCapture.encode(result, type: format)
      try append(CapturedFrame(data: bytes, name: first.name + "-台词", type: format))
    } catch {
      status = "拼接失败，请减少张数，并选择相同尺寸的截图。"
    }
  }

  func copy(_ frame: CapturedFrame) {
    #if os(iOS)
      UIPasteboard.general.setData(frame.data, forPasteboardType: frame.type.identifier)
    #else
      NSPasteboard.general.clearContents()
      NSPasteboard.general.setData(frame.data, forType: .init(frame.type.identifier))
    #endif
    status = "已复制截图"
  }

  #if os(iOS)
    func saveToPhotos(_ frame: CapturedFrame) async {
      guard await PHPhotoLibrary.requestAuthorization(for: .addOnly) == .authorized else {
        status = "请允许添加照片，或选择保存到文件。"
        return
      }
      do {
        try await PHPhotoLibrary.shared().performChanges {
          let options = PHAssetResourceCreationOptions()
          options.originalFilename =
            frame.name + "." + (frame.type.preferredFilenameExtension ?? "png")
          PHAssetCreationRequest.forAsset().addResource(
            with: .photo, data: frame.data, options: options)
        }
        status = "已保存至相册"
      } catch { status = "无法写入相册" }
    }
  #endif
}

struct CaptureOptions: View {
  let model: PlayerModel
  let title: String

  var body: some View {
    @Bindable var album = model.album
    Section("原画截图") {
      Picker("格式", selection: $album.format) {
        Text("PNG").tag(UTType.png)
        Text("JPEG").tag(UTType.jpeg)
        Text("HEIF").tag(UTType.heic)
      }
      Toggle("叠加手动选中的字幕轨道", isOn: $album.captions)
      Stepper("延时 \(album.delay) 秒", value: $album.delay, in: 0...60)
      Stepper("连续截取 \(album.count) 张", value: $album.count, in: 1...12)
      if album.count > 1 {
        Stepper("间隔 \(album.interval) 秒", value: $album.interval, in: 1...60)
      }
      if album.busy {
        Button("停止截图") { album.stop() }
      } else {
        Button("开始截图") { album.start(model, title: title, timed: true) }
      }
      Text("截图暂存至切换影片或退出播放。台词长图保留首张全图和后续图片底部四分之一。")
        .font(.caption)
      if !album.status.isEmpty { Text(album.status) }
      ForEach(album.frames.indices, id: \.self) { index in
        let frame = album.frames[index]
        Menu("\(index + 1) · " + frame.name) {
          Button("保存到文件") {
            album.selected = frame
            album.exporting = true
          }
          Button("复制") { album.copy(frame) }
          #if os(iOS)
            Button("保存至相册") { Task { await album.saveToPhotos(frame) } }
          #endif
          Button("移除", role: .destructive) {
            if album.frames.indices.contains(index) { album.frames.remove(at: index) }
          }.disabled(album.busy)
        }
      }
      if album.frames.count > 1 {
        Button("按顺序拼接台词长图") { Task { await album.stitch() } }.disabled(album.busy)
      }
    }
    .fileExporter(
      isPresented: $album.exporting, document: album.selected,
      contentType: album.selected?.type ?? .png, defaultFilename: album.selected?.name
    ) { result in
      switch result {
      case .success: album.status = "已保存截图"
      case .failure: album.status = "未能写入文件"
      }
      album.selected = nil
    }
  }
}
