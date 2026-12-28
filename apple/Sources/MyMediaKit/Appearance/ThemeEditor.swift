import MyMediaUI
import SwiftUI
import UniformTypeIdentifiers

struct ThemeEditor: View {
  let store: ThemeStore
  @State private var draft: AppearanceSettings
  @State private var sync: Bool
  @State private var picking = false
  @State private var issue = ""
  @Environment(\.self) private var environment
  @Environment(\.dismiss) private var dismiss

  private let embedded: Bool

  init(store: ThemeStore, embedded: Bool = false) {
    self.embedded = embedded
    self.store = store
    _draft = State(initialValue: store.settings)
    _sync = State(initialValue: store.enabled)
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("配色与背景") {
          MediaAppearancePicker("外观", selection: $draft.appearance)
          tintPicker
          Toggle("详情页从海报提取主题色", isOn: $draft.posterTint)
          Button("选取背景图") { picking = true }.buttonStyle(MediaButtonStyle(.inline))
          if draft.wallpaper != nil {
            Wallpaper().mediaAppearance(draft).frame(height: 110).clipped()
            MediaSlider("模糊程度", value: $draft.blur, in: 0...30, unit: "pt", fractionDigits: 1)
            Button("移除背景图", role: .destructive) { draft.wallpaper = nil }.buttonStyle(
              MediaButtonStyle(.inline))
          }
          if !issue.isEmpty { Text(issue) }
        }
        typography
        syncSection
        Button {
          draft = AppearanceSettings()
        } label: {
          Text("恢复默认外观").foregroundStyle(.tint)
            .frame(maxWidth: .infinity, minHeight: 36).contentShape(Rectangle())
        }.buttonStyle(MediaCardButtonStyle())
      }.formStyle(.grouped).navigationTitle("外观与主题")
        .toggleStyle(MediaSwitchStyle())
        #if os(macOS)
          .onChange(of: draft) { applyChanges() }
          .onChange(of: sync) { applyChanges() }
          .onChange(of: store.settings) { draft = store.settings }
          .toolbar {
            if !embedded {
              Button("完成") { dismiss() }.keyboardShortcut(.cancelAction)
            }
          }
        #else
          .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
            ToolbarItem(placement: .confirmationAction) { saveButton }
          }
        #endif
        .fileImporter(isPresented: $picking, allowedContentTypes: [.image]) { result in
          do {
            draft.wallpaper = try AppearanceSettings.compress(result.get())
            issue = ""
          } catch { issue = "无法读取图片或压缩后超过 700 KB，请换一张图片。" }
        }
    }
    .environment(\.mediaTint, draft.tint)
    .environment(\.colorScheme, previewScheme)
    .tint(selectedTint)
    .frame(minWidth: 320, minHeight: embedded ? nil : 440)
  }

  private var previewScheme: ColorScheme { draft.appearance.scheme ?? environment.colorScheme }

  private var selectedTint: Color { MediaPalette.fill(draft.tint, scheme: previewScheme) }

  private var tintPicker: some View {
    MediaSettingRow("主题色") {
      HStack(spacing: 10) {
        if draft.tint == nil {
          Text("默认蓝").foregroundStyle(.secondary)
        } else {
          Button("恢复默认蓝") { draft.tint = nil }.buttonStyle(MediaButtonStyle(.inline))
        }
        ColorPicker(
          "主题色",
          selection: Binding(
            get: { selectedTint },
            set: {
              let color = $0.resolve(in: environment)
              draft.tint = [Double(color.red), Double(color.green), Double(color.blue)].map {
                min(1, max(0, $0))
              }
            }), supportsOpacity: false
        )
        .labelsHidden()
        .frame(width: 28, height: 28)
        .clipShape(Circle())
        .overlay {
          Circle().fill(selectedTint)
            .overlay(Circle().strokeBorder(.primary.opacity(0.16)))
            .allowsHitTesting(false)
        }
        .accessibilityLabel("选择主题色")
        .help("选择主题色")
      }
    }
  }

  #if os(macOS)
    private func applyChanges() {
      guard draft != store.settings || sync != store.enabled else { return }
      store.save(draft, enabled: sync)
      if sync { Task { await store.sync() } }
    }
  #else
    private var saveButton: some View {
      Button("保存") {
        store.save(draft, enabled: sync)
        if sync { Task { await store.sync() } }
        dismiss()
      }.disabled(store.busy || (sync && store.remote != nil))
    }

  #endif

  @ViewBuilder private var typography: some View {
    Section("文字与海报") {
      Picker("字体", selection: $draft.font) {
        ForEach(["系统", "衬线", "圆体", "等宽"], id: \.self) { Text($0).tag($0) }
      }
      SettingAmount("正文字号", $draft.size, 12...24, "pt", [12, 14, 16, 18, 20, 24])
      Picker("默认海报大小", selection: $draft.posterWidth) {
        Text("适应设备").tag(nil as Int?)
        Text("小").tag(100 as Int?)
        Text("中").tag(150 as Int?)
        Text("大").tag(220 as Int?)
      }
      SettingAmount("海报圆角", $draft.radius, 0...32, "pt", [0, 6, 12, 16, 24, 32])
      SettingAmount("海报间距", $draft.spacing, 4...36, "pt", [4, 8, 12, 16, 24, 36])
      Toggle("过渡动画与自动轮播", isOn: $draft.motion)
    }
    #if os(macOS)
      Section("侧边栏 · 拖动排序") {
        ForEach(draft.activeSidebar, id: \.self) { item in
          Toggle(
            item.rawValue,
            isOn: Binding(
              get: { !draft.hidden.contains(item) },
              set: { if $0 { draft.hidden.remove(item) } else { draft.hidden.insert(item) } }))
        }.onMove { source, destination in
          var items = draft.activeSidebar
          items.move(fromOffsets: source, toOffset: destination)
          draft.sidebar = items + draft.sidebar.filter { !items.contains($0) }
        }
      }
    #endif
  }

  private var syncSection: some View {
    Section {
      Toggle("通过 NAS 同步外观", isOn: $sync)
      if !store.status.isEmpty { Text(store.status).foregroundStyle(.secondary) }
      if sync, store.remote != nil {
        Button("采用 NAS 外观") {
          store.resolve(useLocal: false)
          draft = store.settings
        }.buttonStyle(MediaButtonStyle(.inline))
        Button("保留本机外观并上传") { store.resolve(useLocal: true) }.buttonStyle(MediaButtonStyle(.inline))
      }
    } footer: {
      Text("启用后，背景图与外观设置会保存在此服务器，其他可访问服务器的设备也能读取。首页栏目仍由本机保存。")
    }
  }
}

struct Wallpaper: View {
  @Environment(\.cinemaStyle) private var style
  @Environment(\.colorScheme) private var scheme
  @State private var image: CGImage?
  var body: some View {
    Cinema.surface(scheme).overlay {
      if let image {
        Image(decorative: image, scale: 1).resizable().scaledToFill().blur(radius: style.blur)
          .opacity(0.27)
      }
    }.clipped().ignoresSafeArea()
      .task(id: style.wallpaper) { image = style.wallpaper.flatMap(MirrorImage.decode) }
  }
}
