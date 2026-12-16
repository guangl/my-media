import Foundation
import ImageIO
import Observation
import SwiftUI
import UniformTypeIdentifiers

enum SidebarItem: String, Codable, CaseIterable {
  case library = "媒体库"
  case favorites = "收藏"
  case downloads = "下载"
  case history = "观看历史"

  var route: MediaRoute {
    switch self {
    case .library: .library
    case .favorites: .favorites
    case .downloads: .downloads
    case .history: .personal
    }
  }

  var symbol: String {
    switch self {
    case .library: "books.vertical"
    case .favorites: "heart"
    case .downloads: "arrow.down.circle"
    case .history: "clock.arrow.circlepath"
    }
  }
}

struct AppearanceSettings: Codable, Equatable {
  var appearance = CinemaAppearance.dark
  var tint: [Double]?
  var posterTint = false
  var wallpaper: Data?
  var blur = 8.0
  var font = "系统"
  var size = 16
  var radius = 12
  var spacing = 16
  var posterWidth: Int?
  var layout = "网格"
  // Keep older synced theme payloads decodable, including their retired history slot.
  var sidebar = SidebarItem.allCases
  var activeSidebar: [SidebarItem] { sidebar.filter { $0 != .history && $0 != .library } }
  var hidden = Set<SidebarItem>()
  var motion = true

  var valid: Bool {
    let rgb = tint ?? [0, 0, 0]
    return rgb.count == 3 && rgb.allSatisfy { (0...1).contains($0) }
      && (0...30).contains(blur) && (12...24).contains(size)
      && (90...260).contains(posterWidth ?? 150)
      && (0...32).contains(radius) && (4...36).contains(spacing)
      && ["网格", "列表", "详情"].contains(layout)
      && ["系统", "衬线", "圆体", "等宽"].contains(font)
      && sidebar.count == SidebarItem.allCases.count && Set(sidebar) == Set(SidebarItem.allCases)
      && (wallpaper?.count ?? 0) <= 700_000
  }

  var accent: Color? {
    guard let tint, tint.count == 3 else { return nil }
    return Color(red: tint[0], green: tint[1], blue: tint[2])
  }

  var bodyFont: Font {
    let designs: [String: Font.Design] = ["衬线": .serif, "圆体": .rounded, "等宽": .monospaced]
    if font == "系统", size == 16 { return .body }
    return .system(size: CGFloat(size), design: designs[font] ?? .default)
  }

  static func compress(_ url: URL) throws -> Data {
    let access = url.startAccessingSecurityScopedResource()
    defer { if access { url.stopAccessingSecurityScopedResource() } }
    let data = NSMutableData()
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true,
      kCGImageSourceThumbnailMaxPixelSize: 1280,
    ]
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
      let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary),
      let destination = CGImageDestinationCreateWithData(
        data, UTType.jpeg.identifier as CFString, 1, nil)
    else { throw URLError(.cannotDecodeContentData) }
    CGImageDestinationAddImage(
      destination, image, [kCGImageDestinationLossyCompressionQuality: 0.74] as CFDictionary)
    guard CGImageDestinationFinalize(destination), data.length <= 700_000
    else { throw URLError(.dataLengthExceedsMaximum) }
    return data as Data
  }
}

struct ThemeRevision: Codable, Equatable {
  var revision = 0
  var settings: AppearanceSettings?
}

private struct SavedTheme: Codable, Equatable {
  var settings = AppearanceSettings()
  var revision = 0
  var enabled = false
  var pending = false
}

@MainActor @Observable
final class ThemeStore {
  private let storage: UserDefaults
  private let key: String
  private let address: String
  private var saved: SavedTheme
  private(set) var remote: ThemeRevision?
  private(set) var busy = false
  private(set) var status = ""
  var settings: AppearanceSettings { saved.settings }
  var enabled: Bool { saved.enabled }

  init(_ address: String, storage: UserDefaults = .standard) {
    self.storage = storage
    self.address = address
    key = "MyMedia.theme." + address
    if let bytes = storage.data(forKey: key),
      let local = try? JSONDecoder().decode(SavedTheme.self, from: bytes), local.settings.valid
    {
      saved = local
    } else {
      var local = SavedTheme()
      local.settings.appearance =
        CinemaAppearance(rawValue: storage.string(forKey: "cinemaAppearance") ?? "") ?? .dark
      if storage.object(forKey: "catalogGrid") as? Bool == false { local.settings.layout = "列表" }
      saved = local
    }
  }

  private func persist() {
    storage.set(try? JSONEncoder().encode(saved), forKey: key)
  }

  func save(_ settings: AppearanceSettings, enabled: Bool) {
    guard settings.valid else { return }
    saved.pending = enabled && (saved.pending || !saved.enabled || settings != saved.settings)
    saved.enabled = enabled
    saved.settings = settings
    if !enabled { remote = nil }
    status = enabled ? "等待同步" : "仅保存在本机"
    persist()
  }

  func resolve(useLocal: Bool) {
    guard let remote, let value = remote.settings else { return }
    saved.revision = remote.revision
    if !useLocal { saved.settings = value }
    saved.pending = useLocal
    self.remote = nil
    status = useLocal ? "等待上传" : "已使用 NAS 外观"
    persist()
  }

  private func exchange(_ update: ThemeRevision?) async throws -> ThemeRevision {
    guard let base = URL(string: address) else { throw URLError(.badURL) }
    var request = URLRequest(
      url: base.appending(path: "api/appearance"), cachePolicy: .reloadIgnoringLocalCacheData,
      timeoutInterval: 8)
    if let update {
      request.httpMethod = "POST"
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
      request.httpBody = try JSONEncoder().encode(update)
    }
    let (data, response) = try await URLSession.shared.data(for: request)
    let status = (response as? HTTPURLResponse)?.statusCode
    if status == 409 { throw URLError(.resourceUnavailable) }
    guard status == 200, data.count <= 1_100_000 else { throw URLError(.badServerResponse) }
    return try JSONDecoder().decode(ThemeRevision.self, from: data)
  }

  func sync(using transport: (@MainActor (ThemeRevision?) async throws -> ThemeRevision)? = nil)
    async
  {
    guard enabled, !busy, remote == nil else { return }
    busy = true
    defer { busy = false }
    let snapshot = saved
    let call = transport ?? exchange
    do {
      var result = try await call(nil)
      guard saved == snapshot else { return }
      guard result.settings?.valid != false, result.revision >= 0 else {
        throw URLError(.badServerResponse)
      }
      if result.settings != saved.settings && result.settings != nil && saved.pending
        && result.revision != saved.revision
      {
        remote = result
        status = "NAS 上有另一套外观，请选择保留哪一套。"
        return
      }
      if result.settings == nil || (saved.pending && result.settings != saved.settings) {
        result = try await call(ThemeRevision(revision: result.revision, settings: saved.settings))
      }
      guard saved == snapshot else { return }
      guard let settings = result.settings, settings.valid, result.revision >= 0 else {
        throw URLError(.badServerResponse)
      }
      saved.settings = settings
      saved.revision = result.revision
      saved.pending = false
      status = "已同步 · 版本 \(result.revision)"
      persist()
    } catch {
      if saved == snapshot { status = "同步未完成，已保留本机外观，稍后自动重试。" }
    }
  }
}

extension EnvironmentValues {
  @Entry var cinemaStyle = AppearanceSettings()
  @Entry var themeStore: ThemeStore?
}

extension AppearanceSettings {
  static func posterColor(_ data: Data) -> Color? {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil),
      let image = CGImageSourceCreateThumbnailAtIndex(
        source, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceThumbnailMaxPixelSize: 64,
        ] as CFDictionary)
    else { return nil }
    var sample = [UInt8](repeating: 0, count: 4)
    let success = sample.withUnsafeMutableBytes { bytes in
      guard
        let context = CGContext(
          data: bytes.baseAddress, width: 1, height: 1,
          bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      else { return false }
      context.interpolationQuality = .high
      context.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
      return true
    }
    guard success, sample[3] > 0 else { return nil }
    return Color(
      red: Double(sample[0]) / 255, green: Double(sample[1]) / 255, blue: Double(sample[2]) / 255)
  }
}
