import SwiftUI

enum SkipRule: String, CaseIterable {
  case first = "首集保留"
  case automatic = "自动跳过"
  case manual = "手动跳过"
  case disabled = "不跳过"
}

private enum ViewingPage: String, CaseIterable, Identifiable {
  case theme = "外观与主题"
  case home = "首页与媒体库"
  case playback = "播放"
  case tracks = "字幕与音频"
  case devices = "设备与连接"
  case controls = "操作与快捷键"
  var id: Self { self }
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

struct ViewingSettings: View {
  let client: PlaybackClient
  @Environment(\.colorScheme) private var scheme
  @Environment(\.dismiss) private var dismiss
  @Environment(\.themeStore) private var theme
  @State private var page = ViewingPage.playback
  @State private var search = ""
  @State private var editingTheme = false
  @State private var editingHome = false
  @State private var cached = false
  @State private var rows = HomeRow.standard
  @AppStorage("completePercent") private var percent = 90
  @AppStorage("resumeBack") private var back = 0
  @AppStorage("autoNext") private var autoNext = true
  @AppStorage("defaultRate") private var rate = 1.0
  @AppStorage("holdRate") private var hold = 2.0
  @AppStorage("skipSeconds") private var seek = 10
  @AppStorage("videoFill") private var fill = false
  @AppStorage("startFullscreen") private var fullscreen = false
  @AppStorage("skip.op") private var intro = SkipRule.first
  @AppStorage("skip.ed") private var ending = SkipRule.first
  @AppStorage("captionSize") private var size = 20.0
  @AppStorage("captionScript") private var script = CaptionScript.original
  @AppStorage("language.sid") private var language = "自动"
  private var key: String { "MyMedia.home." + client.address }

  var body: some View {
    pages
      .onAppear { rows = HomeRow.restore(UserDefaults.standard.data(forKey: key) ?? Data()) }
      .sheet(isPresented: $editingTheme) { if let theme { ThemeEditor(store: theme) } }
      .sheet(isPresented: $editingHome) {
        HomeLayout(rows: $rows, playlists: ShelfStore.shared(client).data.playlists)
          .onChange(of: rows) {
            UserDefaults.standard.set(try? JSONEncoder().encode(rows), forKey: key)
          }
      }
      .sheet(isPresented: $cached) {
        if let mirror = LibraryMirror.shared {
          CachedLibrary(client: client, mirror: mirror)
        } else {
          Text("无法打开离线片库")
        }
      }
  }

  private var sidebarInk: Color { scheme == .dark ? .white : .black }

  @ViewBuilder private var pages: some View {
    #if os(macOS)
      NavigationSplitView {
        ScrollView {
          VStack(alignment: .leading, spacing: 4) {
            Text("设置").foregroundStyle(sidebarInk).font(.title.bold()).padding(.horizontal, 10)
              .padding(.top, 16)
            group("界面", [.theme, .home])
            group("观看", [.playback, .tracks])
            group("设备", [.devices, .controls])
          }.padding(.horizontal, 10)
        }.navigationSplitViewColumnWidth(200)
          .background(scheme == .dark ? Color(white: 0.10) : Color(white: 0.94))
          .safeAreaInset(edge: .bottom) {
            Button("返回 MyMedia", systemImage: "chevron.left") { dismiss() }
              .buttonStyle(.plain).foregroundStyle(sidebarInk).keyboardShortcut(.cancelAction)
              .padding()
          }
      } detail: {
        NavigationStack {
          Form {
            switch page {
            case .playback: playback
            case .tracks: tracks
            case .controls: controls
            case .home:
              homeButton
              library
            case .theme: themeButton
            case .devices: devices
            }
          }.formStyle(.grouped).navigationTitle(page.rawValue)
            .searchable(text: $search, prompt: "搜索设置分类")
        }.id(page)
      }
    #else
      List {
        Section("观看") {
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
          NavigationLink {
            Form { controls }.navigationTitle("手势与控制")
          } label: {
            row("手势与控制", "slider.horizontal.3", "长按 " + hold.formatted() + "×")
          }
        }
        Section("浏览") {
          themeButton
          homeButton
          NavigationLink {
            Form { library }.navigationTitle("媒体库设置")
          } label: {
            row("媒体库设置", "books.vertical", theme?.settings.layout ?? "")
          }
        }
        Section("设备") { devices }
      }.navigationTitle("设置").navigationBarTitleDisplayMode(.inline)
    #endif
  }

  @ViewBuilder private func group(_ title: String, _ pages: [ViewingPage]) -> some View {
    let matches = pages.filter {
      search.isEmpty || $0.rawValue.localizedCaseInsensitiveContains(search)
    }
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
          Label(item.rawValue, systemImage: item.icon)
            .frame(maxWidth: .infinity, minHeight: 34, alignment: .leading)
            .padding(.horizontal, 10)
            .foregroundStyle(selected ? tint : sidebarInk)
            .background(tint.opacity(selected ? 0.15 : 0), in: .rect(cornerRadius: 9))
            .contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
  }

  private func row(_ name: String, _ icon: String, _ value: String = "") -> some View {
    HStack {
      Label(name, systemImage: icon).foregroundStyle(.primary, .tint)
      Spacer()
      Text(value).font(.subheadline).foregroundStyle(.secondary)
    }.frame(minHeight: 38).contentShape(Rectangle())
  }

  private var themeButton: some View {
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
    if let theme {
      Picker(
        "默认布局",
        selection: Binding(
          get: { theme.settings.layout },
          set: { value in
            var settings = theme.settings
            settings.layout = value
            theme.save(settings, enabled: theme.enabled)
          })
      ) {
        ForEach(["网格", "列表", "详情"], id: \.self) { Text($0) }
      }
    }
    Button("离线片库与缓存", systemImage: "internaldrive") { cached = true }
  }

  @ViewBuilder private var devices: some View {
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
        Button("离线片库与缓存") { cached = true }
        NavigationLink("检测连接与查看扫描任务") { ConnectionView() }
      }.navigationTitle("关于与诊断")
    } label: {
      row("关于与诊断", "info.circle")
    }
  }

  @ViewBuilder private var playback: some View {
    Section("观看进度") {
      Stepper(back == 0 ? "续播回退 · 关闭" : "续播回退 \(back) 秒", value: $back, in: 0...120)
      Toggle("自动播放下一集", isOn: $autoNext)
      Stepper("看完 \(percent)% 标记已看", value: $percent, in: 50...100)
    }
    Section("片头与片尾") {
      Picker("片头", selection: $intro) {
        ForEach(SkipRule.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      Picker("片尾", selection: $ending) {
        ForEach(SkipRule.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      Text("仅对有时间标记的影片生效。首集保留时，每季第一集可手动跳过。").font(.caption).foregroundStyle(.secondary)
    }
    Section("播放控制") {
      ratePicker("默认倍速", $rate)
      Stepper("快进与快退 \(seek) 秒", value: $seek, in: 1...120)
      Picker("画面比例", selection: $fill) {
        Text("保持原比例").tag(false)
        Text("填满屏幕").tag(true)
      }
      #if os(macOS)
        Toggle("全屏启动", isOn: $fullscreen)
      #endif
    }
  }

  @ViewBuilder private var tracks: some View {
    LanguageOptions(preferences: nil)
    Section("字幕外观") {
      CaptionLabel(text: "精彩画面 · 字幕預覽").frame(maxWidth: .infinity).background(.gray)
      Stepper("字号 \(Int(size))", value: $size, in: 12...48)
      Picker("简繁转换", selection: $script) {
        ForEach(CaptionScript.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
    }
  }

  @ViewBuilder private var controls: some View {
    Stepper("双击快进与快退 \(seek) 秒", value: $seek, in: 1...120)
    ratePicker("长按倍速", $hold)
    #if os(macOS)
      NavigationLink("自定义快捷键") { ShortcutSettings() }
    #endif
  }
}

private func ratePicker(_ label: String, _ value: Binding<Double>, inherited: Bool = false)
  -> some View
{
  Picker(label, selection: value) {
    if inherited { Text("跟随全局").tag(0.0) }
    ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { speed in
      Text(speed.formatted() + "×").tag(speed)
    }
  }
}

struct WorkPlaybackSettings: View {
  let preferences: TrackPreferences
  @Environment(\.dismiss) private var dismiss
  @AppStorage private var rate: Double
  @AppStorage private var audio: String
  @AppStorage private var subtitle: String
  @AppStorage private var intro: String
  @AppStorage private var ending: String

  init(scope: String, preferences: TrackPreferences) {
    self.preferences = preferences
    _rate = AppStorage(wrappedValue: 0, "rate." + scope, store: preferences.defaults)
    _audio = AppStorage(wrappedValue: "", "track.aid." + scope, store: preferences.defaults)
    _subtitle = AppStorage(wrappedValue: "", "track.sid." + scope, store: preferences.defaults)
    _intro = AppStorage(wrappedValue: "", "skip.op." + scope, store: preferences.defaults)
    _ending = AppStorage(wrappedValue: "", "skip.ed." + scope, store: preferences.defaults)
  }

  var body: some View {
    NavigationStack {
      Form {
        ratePicker("倍速", $rate, inherited: true)
        language("音轨", $audio)
        language("字幕", $subtitle)
        rule("片头", $intro)
        rule("片尾", $ending)
        Button("恢复全局默认") {
          rate = 0
          audio = ""
          subtitle = ""
          intro = ""
          ending = ""
        }
      }.formStyle(.grouped).navigationTitle("作品播放偏好")
        .toolbar { Button("完成") { dismiss() } }
    }.frame(minWidth: 300, minHeight: 380)
  }

  private func language(_ name: String, _ value: Binding<String>) -> some View {
    Picker(name, selection: value) {
      Text("跟随全局").tag("")
      ForEach(["中文", "粤语", "日语", "英语", "韩语"], id: \.self) { Text($0) }
      Text("关闭").tag("no")
    }
  }

  private func rule(_ name: String, _ value: Binding<String>) -> some View {
    Picker(name, selection: value) {
      Text("跟随全局").tag("")
      ForEach(SkipRule.allCases, id: \.self) { Text($0.rawValue).tag($0.rawValue) }
    }
  }
}
