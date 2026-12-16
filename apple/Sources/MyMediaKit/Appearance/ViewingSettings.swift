import SwiftUI

#if os(macOS)
  import AppKit
#endif

enum SkipRule: String, CaseIterable {
  case first = "首集保留"
  case automatic = "自动跳过"
  case manual = "手动跳过"
  case disabled = "不跳过"
}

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
        ViewingSettings(client: client)
          .frame(maxWidth: 750, maxHeight: 612)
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
  @Environment(\.colorScheme) private var scheme
  @Environment(\.themeStore) private var theme
  @State var page = ViewingPage.playback
  @State private var search = ""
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
  @AppStorage("skipSeconds") private var seek = 10
  @AppStorage("videoFill") private var fill = false
  @AppStorage("startFullscreen") private var fullscreen = false
  @AppStorage("skip.op") private var intro = SkipRule.first
  @AppStorage("skip.ed") private var ending = SkipRule.first
  @AppStorage("captionSize") private var size = CaptionAppearance.size
  @AppStorage("captionScript") private var script = CaptionScript.original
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

  @ViewBuilder private var pages: some View {
    #if os(macOS)
      HStack(spacing: 0) {
        ScrollView {
          VStack(alignment: .leading, spacing: 4) {
            Text("设置").foregroundStyle(sidebarInk).font(.title.bold()).padding(.horizontal, 10)
              .padding(.top, 16)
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
          }.padding(.horizontal, 10)
        }.frame(width: 200)
          .background(scheme == .dark ? Color(white: 0.10) : Color(white: 0.94))
        Divider()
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
        }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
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
        }
        Section("浏览") {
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
    Button {
      cached = true
    } label: {
      row("媒体资料缓存", "internaldrive", "")
    }.buttonStyle(.plain)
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
        Button("媒体资料缓存") { cached = true }
        NavigationLink("检测连接与查看扫描任务") { ConnectionView() }
      }.navigationTitle("关于与诊断")
    } label: {
      row("关于与诊断", "info.circle")
    }
  }

  @ViewBuilder private var playback: some View {
    Section("观看进度") {
      Stepper(back == 0 ? "继续播放时不回退" : "继续播放时回退 \(back) 秒", value: $back, in: 0...120)
      Toggle("自动播放下一集", isOn: $autoNext)
      Stepper("看完 \(percent)% 标记已看", value: $percent, in: 50...100)
    }
    Section {
      Toggle("看完后自动移除本地副本", isOn: $automaticRemoval)
    } header: {
      Text("下载")
    } footer: {
      Text("仅移除此设备上已看完的下载，保留服务器原片。")
    }
    Section("片头与片尾") {
      Picker("片头", selection: $intro) {
        ForEach(SkipRule.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      Picker("片尾", selection: $ending) {
        ForEach(SkipRule.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      Text("仅对有时间标记的影片生效。「首集保留」表示每季第 1 集手动跳过，后续集自动跳过。").font(.caption).foregroundStyle(.secondary)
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
    LanguageOptions()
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
