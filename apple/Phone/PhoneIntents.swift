import AppIntents
import MyMediaKit

struct SearchLibraryIntent: AppIntent {
  static let title: LocalizedStringResource = "搜索媒体库"
  static let supportedModes: IntentModes = .foreground
  @Parameter(title: "片名或关键词") var query: String
  static var parameterSummary: some ParameterSummary { Summary("在媒体库搜索\(\.$query)") }

  @MainActor func perform() async throws -> some IntentResult {
    PhoneActions.shared.open(.search(query))
    return .result()
  }
}

struct ShowDownloadsIntent: AppIntent {
  static let title: LocalizedStringResource = "查看下载"
  static let supportedModes: IntentModes = .foreground
  @MainActor func perform() async throws -> some IntentResult {
    PhoneActions.shared.open(.downloads)
    return .result()
  }
}

struct MediaShortcuts: AppShortcutsProvider {
  static var appShortcuts: [AppShortcut] {
    AppShortcut(
      intent: ResumeMediaIntent(), phrases: ["在\(.applicationName)继续观看"], shortTitle: "继续观看",
      systemImageName: "play.fill")
    AppShortcut(
      intent: SearchLibraryIntent(), phrases: ["搜索\(.applicationName)媒体库"], shortTitle: "搜索媒体库",
      systemImageName: "magnifyingglass")
    AppShortcut(
      intent: ShowDownloadsIntent(), phrases: ["查看\(.applicationName)下载"], shortTitle: "查看下载",
      systemImageName: "arrow.down.circle")
  }
}
