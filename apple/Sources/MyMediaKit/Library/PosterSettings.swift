import SwiftUI

enum PosterField: String, CaseIterable, Codable {
  case title = "名称"
  case original = "原名"
  case year = "年份"
  case country = "国家或地区"
  case genres = "类型"
  case rating = "来源评分"
  case status = "播出状态"
  case progress = "观看进度"
  case episodes = "季集、缺集与版本统计"
  case technical = "技术信息"

  @MainActor func text(_ clip: Clip) -> String {
    switch self {
    case .title: return clip.display
    case .original: return clip.detail("original")
    case .year: return String(clip.detail("date").prefix(4))
    case .country: return clip.detail("country")
    case .genres: return clip.detail("genres")
    case .status: return clip.detail("status")
    case .episodes: return ""
    case .technical: return clip.technicalSummary
    case .progress: return ClipProgress(item: clip).label
    case .rating:
      let score = clip.detail("rating")
      return score.isEmpty
        ? "" : [clip.provider.uppercased(), score].filter { !$0.isEmpty }.joined(separator: " ")
    }
  }
}

struct PosterLayout: Codable, Equatable {
  var fields: Set<PosterField> = [.title, .year, .progress, .episodes]
  var width = 0

  func preferredWidth(_ theme: Int?) -> Int {
    if [100, 150, 220].contains(width) { return width }
    #if os(macOS)
      return theme ?? 158
    #else
      return theme ?? 108
    #endif
  }
  var count = 0
  var above = false

  @MainActor func details(_ clip: Clip) -> String {
    [PosterField.original, .year, .country, .genres, .rating, .status]
      .filter { fields.contains($0) }
      .map { $0.text(clip) }.filter { !$0.isEmpty }.joined(separator: " · ")
  }

  static let aspect: CGFloat = 2.0 / 3.0

  func columns(
    grid: Bool, spacing: CGFloat = 16, themeWidth: Int? = nil, compact: Bool = false
  ) -> [GridItem] {
    if !grid { return [GridItem(.flexible())] }
    let fixed = compact && count == 0 && width == 0 && themeWidth == nil ? 3 : count
    if (1...8).contains(fixed) {
      return Array(
        repeating: GridItem(.flexible(), spacing: spacing, alignment: .top), count: fixed)
    }
    return [
      GridItem(
        .adaptive(minimum: CGFloat(preferredWidth(themeWidth))), spacing: spacing, alignment: .top)
    ]
  }

  // The favorites preview and the full filmography share three columns on iPhone.
  static func favoriteColumns(compact: Bool, spacing: CGFloat, minimumWidth: Int?) -> [GridItem] {
    PosterLayout(count: compact ? 3 : 0).columns(
      grid: true, spacing: spacing, themeWidth: minimumWidth)
  }

  static func key(_ address: String, library: String) -> String {
    "MyMedia.posters." + address + "/" + library
  }

  static func read(_ key: String, from storage: UserDefaults = .standard) -> Self {
    guard let data = storage.data(forKey: key),
      let layout = try? JSONDecoder().decode(Self.self, from: data)
    else { return Self() }
    var restored = layout
    if [108, 158].contains(layout.width) { restored.width = 0 }
    return restored
  }

  func write(_ key: String, to storage: UserDefaults = .standard) {
    if let data = try? JSONEncoder().encode(self) { storage.set(data, forKey: key) }
  }

  mutating func set(_ field: PosterField, enabled: Bool) {
    if enabled { fields.insert(field) } else { fields.remove(field) }
  }
}
