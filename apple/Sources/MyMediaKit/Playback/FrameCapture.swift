import CoreGraphics
import Foundation
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

struct CapturedFrame: FileDocument {
  static let readableContentTypes: [UTType] = [.png, .jpeg, .heic]
  let data: Data
  let name: String
  let type: UTType

  init(configuration: ReadConfiguration) throws {
    guard let bytes = configuration.file.regularFileContents else {
      throw CocoaError(.fileReadCorruptFile)
    }
    data = bytes
    name = configuration.file.filename ?? "截图"
    type = configuration.contentType
  }

  init(data: Data, name: String, type: UTType) {
    self.data = data
    self.name = name
    self.type = type
  }

  func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
    FileWrapper(regularFileWithContents: data)
  }
}

enum FrameCapture {
  static func name(_ title: String, time: Double) -> String {
    let safe = title.components(
      separatedBy: CharacterSet(charactersIn: "/:\\").union(.controlCharacters)
    ).joined(separator: "-")
    return String(safe.prefix(42)) + "-" + clockText(time).replacingOccurrences(of: ":", with: "-")
      + String(format: "-%03d", milliseconds(time) % 1000)
  }

  static func milliseconds(_ time: Double) -> Int {
    Int(min(31_536_000, max(0, time.isFinite ? time : 0)) * 1000)
  }

  @concurrent static func fetch(_ url: URL, time: Double) async throws -> CGImage {
    let target = url.deletingLastPathComponent().appending(path: "frame-\(milliseconds(time)).png")
    let (bytes, response) = try await URLSession.shared.data(from: target)
    guard (response as? HTTPURLResponse)?.statusCode == 200, response.mimeType == "image/png",
      bytes.count <= 128 << 20
    else { throw URLError(.badServerResponse) }
    return try decode(bytes)
  }

  static func decode(_ data: Data) throws -> CGImage {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil),
      let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any],
      let width = properties[kCGImagePropertyPixelWidth as String] as? Int,
      let height = properties[kCGImagePropertyPixelHeight as String] as? Int,
      (1...8192).contains(width), (1...16384).contains(height), width * height <= 36_000_000,
      let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw URLError(.cannotDecodeContentData) }
    return image
  }

  @MainActor static func overlay(_ window: SubtitleWindow, time: Double, frame: CGImage) -> CGImage?
  {
    if let bitmap = window.image(at: time) { return bitmap }
    let text = window.text(at: time)
    guard !text.isEmpty else { return nil }
    let width = CGFloat(frame.width)
    let height = CGFloat(frame.height)
    let caption = Text(text).font(.system(size: max(10, height * 0.047), weight: .semibold))
      .multilineTextAlignment(.center).foregroundStyle(.white)
      .padding(4).background(.black.opacity(0.65)).padding(.bottom, height * 0.05)
      .frame(width: width, height: height, alignment: .bottom)
    return ImageRenderer(content: caption).cgImage
  }

  @concurrent static func compose(_ images: [CGImage], overlay: CGImage? = nil) async throws
    -> CGImage
  {
    guard let first = images.first else { throw CocoaError(.fileReadCorruptFile) }
    if images.count == 1 && overlay == nil { return first }
    let width = first.width
    let height = first.height
    let strip = max(1, height / 4)
    let total = height + strip * (images.count - 1)
    guard total <= 16384, width * total <= 36_000_000,
      let context = CGContext(
        data: nil, width: width, height: total, bitsPerComponent: 8,
        bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    else { throw CocoaError(.fileReadTooLarge) }
    let bounds = CGRect(x: 0, y: total - height, width: width, height: height)
    context.draw(first, in: bounds)
    if let overlay { context.draw(overlay, in: bounds) }
    for (index, image) in images.dropFirst().enumerated() {
      try Task.checkCancellation()
      guard image.width == width, image.height == height,
        let part = image.cropping(to: CGRect(x: 0, y: height - strip, width: width, height: strip))
      else { throw CocoaError(.fileReadCorruptFile) }
      context.draw(
        part, in: CGRect(x: 0, y: total - height - (index + 1) * strip, width: width, height: strip)
      )
    }
    guard let result = context.makeImage() else { throw CocoaError(.fileReadCorruptFile) }
    return result
  }

  @concurrent static func encode(_ image: CGImage, type: UTType) async throws -> Data {
    let data = NSMutableData()
    guard CapturedFrame.readableContentTypes.contains(type),
      let destination = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil)
    else { throw CocoaError(.fileWriteUnsupportedScheme) }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else { throw CocoaError(.fileWriteUnknown) }
    return data as Data
  }
}
