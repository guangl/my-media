import MyMediaUI
import SwiftUI

#if os(macOS)
  import AppKit
#endif

enum ViewingPage: String, CaseIterable, Identifiable {
  case theme = "外观与主题"
  case home = "首页与媒体库"
  case playback = "播放"
  case tracks = "字幕与音频"
  case devices = "设备与连接"
  case controls = "操作与快捷键"
  var id: Self { self }
  func matches(_ query: String) -> Bool {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    return term.isEmpty || rawValue.localizedCaseInsensitiveContains(term)
  }
  var icon: String {
    switch self {
    case .theme: "paintpalette"
    case .home: "square.grid.2x2"
    case .playback: "play.circle"
    case .tracks: "captions.bubble"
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
  @AppStorage("resumeBack") private var back = 0
  @AppStorage("removeWatchedDownloads") private var automaticRemoval = false
  @AppStorage("autoNext") private var autoNext = true
  @AppStorage("defaultRate") private var rate = 1.0
  @AppStorage("holdRate") private var hold = 2.0
  @AppStorage("rewindSeconds") private var rewind: Int?
  @AppStorage("indexSpotlight") private var indexSpotlight = true
  @AppStorage("liveActivities") private var live = true
  @AppStorage("hideLiveTitles") private var hideTitles = false
  @AppStorage("smartDownloadCount") private var ahead = 0
  @AppStorage("skipSeconds") private var seek = 10
  @AppStorage("videoFill") private var fill = false
  @AppStorage("startFullscreen") private var fullscreen = false
  @AppStorage("matchCinemaDisplay") private var matchCinemaDisplay = false

  @AppStorage("language.sid") private var language = "自动"
  private var key: String { "MyMedia.home." + client.address }

  var body: some View {
    pages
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
          .background(.primary.opacity(0.06), in: .rect(cornerRadius: 8))
          .padding(.horizontal, 8).padding(.vertical, 6)
          if !ViewingPage.allCases.contains(where: { $0.matches(search) }) {
            Text("没有匹配的设置分类").foregroundStyle(.secondary).padding(8)
          }
          group("界面", [.theme, .home])
          group("观看", [.playback, .tracks])
          group("设备", [.devices, .controls])
        }.padding(10)
      }.frame(width: 200)
        .background(scheme == .dark ? Color(white: 0.10) : Color(white: 0.94))
    }
  #endif

  @ViewBuilder private var pages: some View {
    #if os(macOS)
      VStack(spacing: 0) {
        HStack(spacing: 12) {
          Text("设置").font(.title2.bold())
          Divider().frame(height: 16)
          if compact {
            Picker("设置分类", selection: $page) {
              ForEach(ViewingPage.allCases) { Text($0.rawValue).tag($0) }
            }.labelsHidden().fixedSize()
          } else {
            Text(page.rawValue).font(.headline).foregroundStyle(.secondary)
          }
          Spacer()
          if let closeSettings {
            Button(action: closeSettings) {
              Image(systemName: "xmark").font(.system(size: 12, weight: .semibold))
                .frame(width: 28, height: 28).background(.primary.opacity(0.07), in: Circle())
                .contentShape(Circle())
            }.buttonStyle(.plain).keyboardShortcut(.cancelAction)
              .accessibilityLabel("关闭设置").help("关闭设置")
          }
        }.padding(.leading, 20).padding(.trailing, 14).frame(height: 54)
        Divider()
        HStack(spacing: 0) {
          if !compact {
            settingsSidebar
            Divider()
          }
          Group {
            if page == .theme, let theme {
              ThemeEditor(store: theme, embedded: true)
            } else {
              NavigationStack {
                Form {
                  switch page {
                  case .playback: playback
                  case .tracks: tracks
                  case .controls: controls
                  case .home:
                    homeButton
                    library
                  case .theme: Text("外观设置暂不可用")
                  case .devices: ConnectionView(embedded: true)
                  }
                }.formStyle(.grouped)
              }.id(page)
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
            row("手势与控制", "hand.tap", "快退 \(rewind ?? seek) 秒 · 快进 \(seek) 秒")
          }
          NavigationLink {
            Form { playback }.navigationTitle("播放")
          } label: {
            row("播放", "play.circle", rate.formatted() + "× · " + (autoNext ? "自动连播" : "播完停止"))
          }
          NavigationLink {
            Form { tracks }.navigationTitle("字幕与音频")
          } label: {
            row("字幕与音频", "captions.bubble", language)
          }
        }
        Section("浏览") {
          Toggle("在 Spotlight 中搜索片库", isOn: $indexSpotlight)
          themeButton
        }
        Section("设备") { devices }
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
        }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
  }

}

extension ViewingSettings {
  private func row(_ name: String, _ icon: String, _ value: String = "") -> some View {
    HStack {
      Label(name, systemImage: icon).foregroundStyle(.primary, .tint)
      Spacer()
      Text(value).font(.subheadline).foregroundStyle(.secondary)
    }.frame(minHeight: 38).contentShape(Rectangle())
  }

  var themeButton: some View {
    Button {
      editingTheme = true
    } label: {
      row("外观与主题", "paintpalette", theme?.settings.appearance.rawValue ?? "")
    }.buttonStyle(.plain)
  }

  private var homeButton: some View {
    Button {
      editingHome = true
    } label: {
      row("首页栏目", "square.grid.2x2", "显示 " + rows.filter(\.enabled).count.formatted() + " 项")
    }.buttonStyle(.plain)
  }

  @ViewBuilder private var library: some View {
    Button {
      cached = true
    } label: {
      row("媒体资料缓存", "internaldrive", "")
    }.buttonStyle(.plain)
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
      Section("锁屏与灵动岛") {
        Toggle("播放和下载实时活动", isOn: $live)
        Toggle("隐藏片名", isOn: $hideTitles).disabled(!live)
      }
    #endif
    #if os(iOS)
      Section {
        SkipModePicker(title: "片头", key: "op")
        SkipModePicker(title: "片尾", key: "ed")
      } header: {
        Text("跳过片段")
      } footer: {
        Text("从下次播放生效。仅自动跳过服务器确认安全的片段，其余可手动跳过。")
      }
    #endif
    Section("观看进度") {
      SettingAmount("续播回退", $back, 0...120, "秒", [0, 5, 10, 15, 30])
      Toggle("自动播放下一集", isOn: $autoNext)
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
      Picker("画面比例", selection: $fill) {
        Text("保持原比例").tag(false)
        Text("填满屏幕").tag(true)
      }
      #if os(macOS)
        Toggle("全屏启动", isOn: $fullscreen)
        Toggle("全屏时匹配影片刷新率", isOn: $matchCinemaDisplay).help("仅切换同分辨率的兼容刷新率，退出后还原。切换时屏幕可能短暂变黑。")
      #endif
    }
  }

  @ViewBuilder private var tracks: some View {
    LanguageOptions()
    #if os(macOS)
      LocalOutputControls()
    #endif
    CaptionSettings()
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
      Text("双击画面左侧快退，右侧快进。")
    }
    #if os(macOS)
      ShortcutSettings().fields
    #endif
  }
}

private func ratePicker(_ label: String, _ value: Binding<Double>)
  -> some View
{
  Picker(label, selection: value) {
    ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { speed in
      Text(speed.formatted() + "×").tag(speed)
    }
  }
}

struct SettingAmount: View {
  let title: String
  @Binding var value: Int
  let range: ClosedRange<Int>
  let unit: String
  let choices: [Int]

  init(
    _ title: String, _ value: Binding<Int>, _ range: ClosedRange<Int>, _ unit: String,
    _ choices: [Int]
  ) {
    self.title = title
    _value = value
    self.range = range
    self.unit = unit
    self.choices = choices
  }

  private func adjust(_ delta: Int) -> some View {
    let next = value + delta
    return Button {
      value = next
    } label: {
      Image(systemName: delta > 0 ? "plus" : "minus")
        .font(.body.weight(.medium)).frame(width: 30, height: 28)
        .background(.tint.opacity(0.08), in: .rect(cornerRadius: 8))
        .contentShape(Rectangle())
    }.disabled(!range.contains(next))
      .accessibilityLabel((delta > 0 ? "增加" : "减少") + title)
  }

  var body: some View {
    MediaSettingRow(title) {
      HStack(alignment: .center, spacing: 6) {
        adjust(-1)
        Menu {
          ForEach(choices, id: \.self) { amount in
            Button("\(amount) \(unit)") { value = amount }
          }
        } label: {
          Text("\(value) \(unit)").monospacedDigit().frame(minWidth: 54)
            .padding(.horizontal, 17).frame(height: 28)
            .overlay(alignment: .trailing) {
              Image(systemName: "chevron.down").font(.caption2.bold()).padding(.trailing, 4)
            }.contentShape(Rectangle())
        }.menuIndicator(.hidden).fixedSize().accessibilityLabel(title + "常用值").accessibilityValue(
          "\(value) \(unit)")
        adjust(1)
      }.buttonStyle(.plain).foregroundStyle(.tint)
    }
  }
}

#if os(iOS)
  private struct SkipModePicker: View {
    let title: String
    @AppStorage private var mode: String
    init(title: String, key: String) {
      self.title = title
      _mode = AppStorage(wrappedValue: "server", "skipMode." + key)
    }
    var body: some View {
      Picker(title, selection: $mode) {
        Text("跟随媒体库").tag("server")
        Text("关闭").tag("off")
        Text("手动跳过").tag("manual")
        Text("自动跳过").tag("auto")
        Text("首集保留").tag("first")
      }
    }
  }
#endif
