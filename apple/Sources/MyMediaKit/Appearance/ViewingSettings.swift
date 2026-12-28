import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit
#endif

enum ViewingPage: String, CaseIterable, Identifiable {
  case gallery = "组件展示中心"
  static var showsGallery: Bool {
    #if DEBUG
      true
    #else
      Bundle.main.object(forInfoDictionaryKey: "MyMediaComponentGallery") as? String == "YES"
    #endif
  }
  static var available: [Self] { allCases.filter { $0 != .gallery || showsGallery } }
  case theme = "外观与主题"
  case home = "首页与媒体库"
  case playback = "播放"
  case subscriptions = "订阅"
  case devices = "设备与连接"
  case controls = "操作与快捷键"
  var id: Self { self }
  func matches(_ query: String) -> Bool {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    return term.isEmpty || rawValue.localizedCaseInsensitiveContains(term)
  }
  var icon: String {
    switch self {
    case .gallery: "square.grid.2x2.fill"
    case .theme: "paintpalette"
    case .home: "square.grid.2x2"
    case .playback: "play.circle"
    case .subscriptions: "calendar"
    case .devices: "server.rack"
    case .controls: "keyboard"
    }
  }
}

#if os(macOS)
  private struct SettingsBackdrop: NSViewRepresentable {
    let close: () -> Void
    final class Backdrop: NSView {
      var close: (() -> Void)?
      override func mouseDown(with event: NSEvent) { close?() }
    }
    func makeNSView(context: Context) -> Backdrop { Backdrop() }
    func updateNSView(_ view: Backdrop, context: Context) { view.close = close }
  }

  struct SettingsOverlay: View {
    let client: PlaybackClient
    let close: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
      ZStack {
        SettingsBackdrop(close: close).background(.black.opacity(0.32))
          .ignoresSafeArea().accessibilityHidden(true)
        ViewingSettings(client: client, closeSettings: close)
          .frame(maxWidth: 880, maxHeight: 680)
          .background(Cinema.surface(scheme))
          .clipShape(.rect(cornerRadius: 18))
          .contentShape(.rect)
          .shadow(color: .black.opacity(0.24), radius: 24, y: 8)
          .padding(16)
          .accessibilityAddTraits(.isModal)
          .accessibilityAction(.escape, close)
      }
      .onExitCommand(perform: close)
    }
  }
#endif

struct ViewingSettings: View {
  let client: PlaybackClient
  #if os(macOS)
    var closeSettings: (() -> Void)?
    @State private var compact = false
  #endif
  @Environment(\.colorScheme) private var scheme
  @Environment(\.themeStore) private var theme
  @State var page = ViewingPage.playback
  @State var search = ""
  @State private var editingTheme = false
  @State private var editingHome = false
  @State private var cached = false
  @State private var rows = HomeRow.standard
  @AppStorage("completePercent") private var percent = 90
  @AppStorage("resumeBack") private var back = 5
  @AppStorage("removeWatchedDownloads") private var automaticRemoval = false
  @AppStorage("defaultRate") private var rate = 1.0
  @AppStorage("holdRate") private var hold = 2.0
  @AppStorage("rewindSeconds") private var rewind: Int?
  @AppStorage("indexSpotlight") private var indexSpotlight = true
  @AppStorage("playbackLiveActivity") private var playbackLive = false
  @AppStorage("liveActivities") private var live = true
  @AppStorage("hideLiveTitles") private var hideTitles = false
  @AppStorage("smartDownloadCount") private var ahead = 0
  @AppStorage("skipSeconds") private var seek = 10
  @AppStorage("videoFill") private var fill = false
  @AppStorage("startFullscreen") private var fullscreen = true
  @AppStorage("matchCinemaDisplay") private var matchCinemaDisplay = false

  private var key: String { "MyMedia.home." + client.address }

  var body: some View {
    pages
      .toggleStyle(MediaSwitchStyle())
      #if os(macOS)
        .onAppear { rows = HomeRow.restore(UserDefaults.standard.data(forKey: key) ?? Data()) }
        .sheet(isPresented: $editingHome) {
          HomeLayout(rows: $rows)
          .onChange(of: rows) {
            UserDefaults.standard.set(try? JSONEncoder().encode(rows), forKey: key)
          }
        }
      #endif
      .sheet(isPresented: $editingTheme) { if let theme { ThemeEditor(store: theme) } }
      .sheet(isPresented: $cached) {
        LibraryPanel.cached(.shared).content(client)
      }
  }

  private var sidebarInk: Color { scheme == .dark ? .white : .black }

  #if os(macOS)
    private var settingsSidebar: some View {
      ScrollView {
        VStack(alignment: .leading, spacing: 4) {
          HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("搜索设置分类", text: $search)
              .textFieldStyle(.plain).focusEffectDisabled()
          }
          .padding(.horizontal, 9).frame(height: 30)
          .mediaFieldSurface(radius: 8)
          .padding(.horizontal, 8).padding(.vertical, 6)
          if !ViewingPage.available.contains(where: { $0.matches(search) }) {
            MediaInlineState("没有匹配的设置分类", icon: "magnifyingglass").foregroundStyle(.secondary)
              .padding(8)
          }
          group("界面", [.theme, .home])
          if ViewingPage.showsGallery { group("开发", [.gallery]) }
          group("观看", [.playback, .subscriptions])
          group("设备", [.devices, .controls])
        }.padding(10)
      }.frame(width: 200)
        .background(scheme == .dark ? Color(white: 0.10) : Color(white: 0.94))
    }
  #endif

  #if os(macOS)
    private func settingsForm(@ViewBuilder content: () -> some View) -> some View {
      let form = Form { content() }.formStyle(.grouped)
      return NavigationStack { form }
    }
  #endif

  var seekSummary: String {
    let back = rewind ?? seek
    return back == seek ? "快退与快进 \(seek) 秒" : "快退 \(back) 秒 · 快进 \(seek) 秒"
  }

  var gallery: some View { ComponentGallery() }

  @ViewBuilder private var pages: some View {
    #if os(macOS)
      VStack(spacing: 0) {
        HStack(spacing: 12) {
          MediaHeading("设置")
          Divider().frame(height: 16)
          if compact {
            Picker("设置分类", selection: $page) {
              ForEach(ViewingPage.available) { Text($0.rawValue).tag($0) }
            }.labelsHidden().fixedSize()
          } else {
            Text(page.rawValue).font(.headline).foregroundStyle(.secondary)
          }
          Spacer()
          if let closeSettings {
            PanelCloseButton(title: "关闭设置", close: closeSettings)
          }
        }.padding(.leading, 20).padding(.trailing, 14).frame(height: 54)
        Divider()
        HStack(spacing: 0) {
          if !compact {
            settingsSidebar
            Divider()
          }
          Group {
            switch page {
            case .gallery: gallery
            case .theme:
              if let theme {
                ThemeEditor(store: theme, embedded: true)
              } else {
                MediaInlineState("外观设置暂不可用", icon: "exclamationmark.circle")
              }
            case .playback: settingsForm { playback }
            case .subscriptions: settingsForm { SubscriptionSettings(address: client.address) }
            case .controls: settingsForm { controls }
            case .home:
              settingsForm {
                homeButton
                library
              }
            case .devices: settingsForm { ConnectionView(embedded: true) }
            }
          }.id(page).mediaPage().frame(
            maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
      }.onGeometryChange(for: Bool.self) {
        $0.size.width < 660
      } action: {
        compact = $0
      }
    #else
      List {
        Section("观看") {
          NavigationLink {
            Form { controls }.navigationTitle("手势与控制")
          } label: {
            row("手势与控制", "hand.tap", seekSummary)
          }
          NavigationLink {
            Form { playback }.navigationTitle("播放")
          } label: {
            row("播放", "play.circle", rate.formatted() + "×")
          }
        }
        Section("浏览") {
          NavigationLink {
            Form { SubscriptionSettings(address: client.address) }.navigationTitle("订阅")
          } label: {
            row(ViewingPage.subscriptions.rawValue, ViewingPage.subscriptions.icon)
          }
          Toggle("在 Spotlight 中搜索片库", isOn: $indexSpotlight)
          themeButton
        }
        Section("设备") { devices }
        if ViewingPage.showsGallery {
          Section("开发") {
            NavigationLink {
              gallery.navigationTitle(ViewingPage.gallery.rawValue)
            } label: {
              row(ViewingPage.gallery.rawValue, ViewingPage.gallery.icon)
            }
          }
        }
      }.navigationTitle("设置").navigationBarTitleDisplayMode(.inline)
    #endif
  }

  @ViewBuilder private func group(_ title: String, _ pages: [ViewingPage]) -> some View {
    let matches = pages.filter { $0.matches(search) }
    if !matches.isEmpty {
      Text(title).font(.caption.bold()).foregroundStyle(sidebarInk.opacity(0.65)).padding(
        .leading, 10
      ).padding(
        .top, 18)
      ForEach(matches) { item in
        let selected = page == item
        let tint = theme?.settings.accent ?? Cinema.tint(scheme)
        Button {
          page = item
        } label: {
          MediaNavigationLabel(item.rawValue, icon: item.icon, selected: selected, tint: tint)
        }.buttonStyle(MediaCardButtonStyle()).accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
  }

}

extension ViewingSettings {
  private func row(_ name: String, _ icon: String, _ value: String = "") -> some View {
    MediaLinkLabel(name, icon: icon, value: value)
  }

  var themeButton: some View {
    Button {
      editingTheme = true
    } label: {
      row("外观与主题", "paintpalette", theme?.settings.appearance.rawValue ?? "")
    }.buttonStyle(MediaCardButtonStyle())
  }

  private var homeButton: some View {
    Button {
      editingHome = true
    } label: {
      row("首页栏目", "square.grid.2x2", "显示 " + rows.filter(\.enabled).count.formatted() + " 项")
    }.buttonStyle(MediaCardButtonStyle())
  }

  @ViewBuilder private var library: some View {
    Button {
      cached = true
    } label: {
      row("媒体资料缓存", "internaldrive", "")
    }.buttonStyle(MediaCardButtonStyle())
  }

  @ViewBuilder var devices: some View {
    NavigationLink {
      ConnectionView().navigationTitle("家庭媒体库")
    } label: {
      row("家庭媒体库", "server.rack", URL(string: client.address)?.host() ?? "")
    }
    NavigationLink {
      Form {
        LabeledContent(
          "版本",
          value: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
            ?? "开发版")
        LabeledContent("服务器", value: client.address)
        Button("媒体资料缓存") { cached = true }
        NavigationLink("检测连接与查看扫描任务") { ConnectionView() }
      }.navigationTitle("关于与诊断")
    } label: {
      row("关于与诊断", "info.circle")
    }
  }

  @ViewBuilder private var playback: some View {
    #if os(iOS)
      Section {
        Toggle("下载实时活动", isOn: $live)
        Toggle("额外显示播放实时活动", isOn: $playbackLive)
        Toggle("隐藏片名和海报", isOn: $hideTitles)
      } header: {
        Text("锁屏与灵动岛")
      } footer: {
        Text("锁屏和控制中心使用系统“正在播放”。开启播放实时活动后，锁屏会多显示一张进度卡片。")
      }
    #endif
    Section("观看进度") {
      SettingAmount("续播回退", $back, 0...120, "秒", [0, 5, 10, 15, 30])
      SettingAmount("标记为已看", $percent, 50...100, "%", [75, 80, 90, 95, 100])
    }
    Section {
      Picker("看完后自动下载", selection: $ahead) {
        Text("关闭").tag(0)
        ForEach([1, 2, 3, 5], id: \.self) { Text("后续 \($0) 集").tag($0) }
      }
      Toggle("看完后自动移除本地副本", isOn: $automaticRemoval)
    } header: {
      Text("下载")
    } footer: {
      Text("仅移除此设备上已看完的下载，保留服务器原片。")
    }
    Section("播放控制") {
      ratePicker("默认倍速", $rate)
      MediaSettingRow("画面比例") {
        MediaRadioGroup(
          "画面比例", selection: $fill,
          options: [.init(false, "保持原比例"), .init(true, "填满屏幕")])
      }
      #if os(macOS)
        Toggle("全屏启动", isOn: $fullscreen)
        Toggle("全屏时匹配影片刷新率", isOn: $matchCinemaDisplay).help("仅切换同分辨率的兼容刷新率，退出后还原。切换时屏幕可能短暂变黑。")
      #endif
    }
  }

  @ViewBuilder private var controls: some View {
    Section {
      #if os(iOS)
        SettingAmount(
          "快退", Binding(get: { rewind ?? seek }, set: { rewind = $0 }), 1...120, "秒",
          [5, 10, 15, 30, 60])
        SettingAmount(
          "快进",
          Binding(
            get: { seek },
            set: {
              rewind = rewind ?? seek
              seek = $0
            }), 1...120, "秒", [5, 10, 15, 30, 60])
      #else
        SettingAmount("快进与快退", $seek, 1...120, "秒", [5, 10, 15, 30, 60])
      #endif
      ratePicker("长按倍速", $hold)
    } header: {
      Text("播放操作")
    } footer: {
      #if os(iOS)
        Text("双击暂停或继续。按住画面或黑边临时加速，松手恢复。当前已是 2× 时，按住以 3× 播放。")
      #else
        Text("使用播放栏或下方快捷键控制播放。")
      #endif
    }
    #if os(macOS)
      ShortcutSettings().fields
    #endif
  }
}
