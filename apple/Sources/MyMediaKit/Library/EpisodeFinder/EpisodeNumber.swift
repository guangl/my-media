import Foundation

struct EpisodeNumber {
  let season: Int?
  let episode: Int

  private init?(season digits: Substring?, episode value: Substring?) {
    guard let value, let episode = Int(value) else { return nil }
    if let digits {
      guard let season = Int(digits) else { return nil }
      self.season = season
    } else {
      season = nil
    }
    self.episode = episode
  }

  init?(_ text: String) {
    let terms = Self.terms(in: text)
    guard terms.count == 1, let number = terms[0].number else { return nil }
    self = number
  }

  // Keep displayed labels such as “第 12 集” and “S2 E12” intact alongside title words.
  static func terms(in text: String) -> [(word: String, number: Self?)] {
    let key = text.folding(options: [.caseInsensitive, .widthInsensitive], locale: nil)
    let token = #/(?:s\s*([0-9]+)\s*e\s*|[e第]\s*)?([0-9]+)(?:\s*集)?(?=\s|$)|\S+/#
    return key.matches(of: token).map { match in
      (String(match.0), Self(season: match.1, episode: match.2))
    }
  }
}
