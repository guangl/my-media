import Foundation

extension LibraryLists {
  mutating func rename(_ title: String, to name: String) -> Bool {
    let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, !trimmed.contains("\0"), saved[trimmed] == nil,
      let rules = saved.removeValue(forKey: title)
    else { return false }
    saved[trimmed] = rules
    return true
  }

  // Apply only the update the user saw in the confirmation dialog.
  mutating func replace(_ title: String, matching previous: CatalogRules, with rules: CatalogRules)
    -> Bool
  {
    guard saved[title] == previous, rules.valid else { return false }
    saved[title] = rules
    current = rules
    return true
  }
}

// Use the same labels and ordering for the form and for saved criteria.
struct CatalogFacet: Identifiable {
  let id: String
  let title: String
  let options: [(String, String)]

  init(_ key: String, _ title: String, _ options: [(String, String)]) {
    id = key
    self.title = title
    self.options = options
  }

  static let viewing = [
    CatalogFacet("favorite", "作品收藏", [("yes", "已收藏"), ("no", "未收藏")]),
    CatalogFacet("watch", "观看状态", [("new", "未观看"), ("progress", "观看中"), ("watched", "已观看")]),
    CatalogFacet("status", "播出状态", [("ended", "已完结"), ("ongoing", "连载中")]),
    CatalogFacet("gaps", "缺集", [("yes", "有已播缺集"), ("no", "无已知缺集")]),
    CatalogFacet(
      "chinese", "中文字幕",
      [("yes", "有中文字幕"), ("track", "可切换"), ("hard", "仅硬字幕"), ("no", "确认缺中文"), ("unknown", "待核实")]),
    CatalogFacet(
      "provider", "资料来源",
      ["bangumi", "tmdb", "tvmaze", "wikidata", "local"].map { ($0, $0) }),
  ]
  static let resolution = CatalogFacet(
    "resolution", "分辨率", [("4k", "4K 及以上"), ("1080p", "1080p"), ("720p", "720p"), ("sd", "标清")])
  static let versions = [
    ("versions", "多个画质版本"), ("hdr", "HDR"), ("sidecar", "外挂字幕"), ("mandarin", "普通话音轨"),
  ]
}

extension CatalogRules {
  private static let labels = [
    "video": "视频编码", "audio": "音频编码", "minRating": "最低评分", "maxRating": "最高评分",
    "year": "年份", "decade": "年代", "country": "国家或地区", "language": "原始语言",
    "genres": "类型", "tags": "标签", "companies": "制作公司", "distributors": "发行公司",
    "actors": "演员", "directors": "导演", "voices": "声优", "technical": "技术信息",
  ]

  var smartListSummary: String {
    var parts = [String]()
    var remaining = values
    if !state.isEmpty { parts.append("状态 " + state) }
    for facet in CatalogFacet.viewing + [CatalogFacet.resolution] {
      guard let value = remaining[facet.id],
        let label = facet.options.first(where: { $0.0 == value })?.1
      else { continue }
      remaining[facet.id] = nil
      parts.append(facet.id == "chinese" && value != "yes" ? "中文字幕 " + label : label)
    }
    for (key, label) in CatalogFacet.versions {
      guard let value = remaining[key], value == "yes" || value == "no" else { continue }
      remaining[key] = nil
      parts.append((value == "yes" ? "有" : "无") + label)
    }
    for key in remaining.keys.sorted() {
      parts.append((Self.labels[key] ?? key) + " " + self[key])
    }
    if order == "random" {
      parts.append("随机排序")
    } else if let field = Self.fields.first(where: { $0.0 == sortField }) {
      parts.append(field.1 + (ascending ? "升序" : "降序"))
    } else if !order.isEmpty {
      parts.append("排序 " + order)
    }
    return parts.isEmpty ? "全部作品 · 默认排序" : parts.joined(separator: " · ")
  }
}
