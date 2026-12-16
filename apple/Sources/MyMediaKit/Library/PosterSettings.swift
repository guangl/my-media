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
    case .technical: return clip.technical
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

struct PosterSettings: View {
  @Binding var layout: PosterLayout
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      Form {
        Section("布局") {
          Picker("每行数量", selection: $layout.count) {
            Text("自动").tag(0)
            ForEach(1...8, id: \.self) { Text(String($0)).tag($0) }
          }
          if layout.count == 0 {
            Picker("海报大小", selection: $layout.width) {
              Text("跟随外观").tag(0)
              Text("小").tag(100)
              Text("中").tag(150)
              Text("大").tag(220)
            }
          }
          Picker("网格文字位置", selection: $layout.above) {
            Text("上方").tag(true)
            Text("下方").tag(false)
          }
        }
        Section("显示字段") {
          ForEach(PosterField.allCases, id: \.self) { field in
            Toggle(
              field.rawValue,
              isOn: Binding(
                get: { layout.fields.contains(field) },
                set: { layout.set(field, enabled: $0) }))
          }
          Button("恢复默认") { layout = PosterLayout() }
        }
      }.formStyle(.grouped).navigationTitle("本库海报墙")
        .toolbar { Button("完成") { dismiss() } }
    }
    #if os(macOS)
      .frame(minWidth: 400, minHeight: 500)
    #endif
  }
}
