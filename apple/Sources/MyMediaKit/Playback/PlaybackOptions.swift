import SwiftUI

extension PlayerScreen {
  var options: some View {
    NavigationStack {
      Form {
        if let info = player.info {
          Section("逐帧查看") {
            HStack {
              Button("上一帧") {
                player.step(-1)
                settings = false
              }
              Button("下一帧") {
                player.step(1)
                settings = false
              }
            }.buttonStyle(.borderless)
          }
          segmentOptions
          Section("当前播放") {
            Text(clip.display)
            Text(clip.technical)
            Text("剩余 " + clockText(info.duration - player.current))
            if !player.paused {
              Text(
                "预计结束 "
                  + Date().addingTimeInterval((info.duration - player.current) / player.actualSpeed)
                  .formatted(date: .omitted, time: .shortened))
            }
            if queue.count > 1 {
              Menu("选集") {
                ForEach(queue, id: \.id) { row in
                  Button(row.display) {
                    settings = false
                    select(row)
                  }
                }
              }
            }
          }
          diagnostics(info)
          #if os(macOS)
            if player.engine == "mpv" { LocalOutputControls(player: player) }
          #endif
          PictureControls(settings: $picture, player: player)
          CaptionControls(model: player)
          if player.offline == nil { CaptionJobs(client: client, clip: clip).id(clip.id) }
        }
        preferences
      }.formStyle(.grouped)
        .navigationTitle("播放设置").toolbar { Button("完成") { settings = false } }
    }.frame(minWidth: 300, minHeight: 360)
  }

  private var preferences: some View {
    Section("播放偏好") {
      Toggle("强制软件解码（下次直放生效）", isOn: $forceSoftwareDecode)
      if forceSoftwareDecode { Text("软件解码使用更多电量，动态 HDR 可能回退到基础画面。").font(.caption) }
      Slider(value: $volume, in: 0...1) { Text("音量") }
      #if os(macOS)
        NavigationLink("自定义快捷键") { shortcutEditor }
      #endif
      Picker("片尾操作", selection: $repeatMode) {
        Text("连续播放").tag("next")
        Text("播完暂停").tag("stop")
        Text("单集循环").tag("one")
        Text("列表循环").tag("loop")
        Text("随机播放").tag("shuffle")
      }
      Menu(sleep.map { "暂停于 " + $0.formatted(date: .omitted, time: .shortened) } ?? "定时暂停") {
        ForEach([15, 30, 45, 60], id: \.self) { minutes in
          Button("\(minutes) 分钟") { sleep = Date().addingTimeInterval(Double(minutes * 60)) }
        }
        Button("取消定时") { sleep = nil }
      }
      Stepper("缓存目标 \(limit) MiB", value: $limit, in: 32...1024, step: 32)
      if player.engine == "mpv" {
        Picker("缓存策略", selection: $cache) {
          Text("内存").tag("memory")
          Text("磁盘").tag("disk")
          Text("混合").tag("hybrid")
        }
      }
      Text("退出播放时自动释放缓冲，下载的副本会保留。").font(.caption)
      Button("清空播放缓冲并重新加载") {
        player.resetBuffer(limit: limit, cache: cache)
        settings = false
      }
    }
  }

  private func diagnostics(_ info: SessionInfo) -> some View {
    Section("播放信息") {
      Text(transportLabel(info))
      Text("引擎　" + (player.engine == "mpv" ? "libmpv" : "AVPlayer"))
      Text(
        String(format: "原片 %.1f Mbps · 传输 %.1f Mbps", info.bitrate / 1e6, player.throughput / 1e6))
      Text(String(format: "协商耗时 %.0f 毫秒 · 已缓冲 %.1f 秒", player.latency, player.buffer))
      PlaybackMetrics(player: player, info: info)
      PlaybackDiagnostics(player: player, info: info)
      trackPicker(info, "audio", "音轨", "aid").disabled(player.switchingAudio)
      if !info.discTitles.isEmpty && player.offline == nil {
        Picker("原盘标题", selection: Binding(get: { info.discTitle }, set: player.switchTitle)) {
          Text("主片").tag("")
          ForEach(info.discTitles, id: \.self) { title in Text(verbatim: title).tag(title) }
        }.disabled(player.switchingAudio)
      }
      if info.discAngles > 1 && player.offline == nil {
        Picker("原盘角度", selection: Binding(get: { player.discAngle }, set: player.switchAngle)) {
          Text("自动").tag(UInt32(0))
          ForEach(1...Int(min(info.discAngles, 255)), id: \.self) { number in
            Text("角度 \(number)").tag(UInt32(number))
          }
        }.disabled(player.switchingAudio)
      }
      if player.switchingAudio { ProgressView("正在切换播放轨道") }
      if !player.trackError.isEmpty { Text(player.trackError).foregroundStyle(.red) }
      if info.hasSubtitles {
        trackPicker(info, "subtitle", "字幕", "sid")
      }
      timingControls(info)
      ForEach(info.tracks.indices, id: \.self) { index in Text(info.tracks[index]).font(.caption) }
    }
  }
  @ViewBuilder private func timingControls(_ info: SessionInfo) -> some View {
    @Bindable var model = player
    if player.engine == "mpv" {
      Stepper("音频延迟 \(model.audioDelay) 毫秒", value: $model.audioDelay, in: -5000...5000, step: 50)
    }
    if info.hasSubtitles || model.importedCaptions != nil {
      Stepper(
        "字幕延迟 \(model.subtitleDelay) 毫秒", value: $model.subtitleDelay, in: -30000...30000, step: 100
      )
    }
    if model.audioDelay != 0 || model.subtitleDelay != 0 {
      Button("重置本集同步偏移") {
        model.resetTiming()
      }
    }
  }

  func trackPicker(_ info: SessionInfo, _ type: String, _ title: String, _ key: String)
    -> some View
  {
    let rows =
      info.tracks.filter { $0.hasPrefix(type) }
      + (key == "aid" ? info.externalAudio : [])
    return Picker(
      title,
      selection: Binding(
        get: { key == "aid" ? player.audio : player.subtitle },
        set: { value in
          sessionControls.tracks[key] = SessionTrack(
            key, value: value, info: info, offline: player.offline != nil)
          player.endPreload()
          player.track(key, value: value)
        })
    ) {
      Text(key == "sid" && player.engine == "apple" ? "默认（关闭）" : "自动").tag("auto")
      Text("关闭").tag("no")
      if key == "sid", player.offline == nil {
        ForEach(info.sidecars.indices, id: \.self) { index in
          Text("外挂 · " + info.sidecars[index]).tag(info.sidecarKey(index))
        }
      }
      ForEach(rows.indices, id: \.self) { index in
        Text("\(index+1) · " + rows[index]).tag(String(index + 1))
          .disabled(
            key == "sid" && player.engine == "apple" && !SubtitleWindow.supports(rows[index]))
      }
    }
  }
}

extension PlayerModel {
  func jump(to input: String) -> Bool {
    let parts = input.trimmingCharacters(in: .whitespaces).split(
      separator: ":", omittingEmptySubsequences: false)
    guard !parts.isEmpty, parts.count <= 3 else { return false }
    var seconds = 0.0
    for (index, text) in parts.enumerated() {
      guard let value = Double(text), value.isFinite, value >= 0, index == 0 || value < 60,
        index == parts.count - 1 || value.rounded() == value
      else { return false }
      seconds = seconds * 60 + value
    }
    guard seconds.isFinite, info != nil else { return false }
    seek(seconds)
    return true
  }

  func resetBuffer(limit: Int, cache: String) {
    endPreload()
    self.limit = limit
    self.cache = cache
    reload()
  }

  func resetTiming() {
    audioDelay = 0
    subtitleDelay = 0
  }
}

struct PlaybackDiagnostics: View {
  let player: PlayerModel
  let info: SessionInfo
  @State private var measurement = ""
  @State private var elapsed: Double?
  @State private var reachable: Bool?
  @State private var test = ""

  var body: some View {
    if player.offline == nil {
      Group {
        if let elapsed {
          Text(String(format: "播放服务往返 %.0f 毫秒", elapsed * 1000))
        } else if reachable == false {
          Text("播放服务探测失败")
        } else {
          Text("正在测量服务延迟")
        }
      }.task(id: info.session) {
        measurement = ""
        elapsed = nil
        reachable = nil
        while !Task.isCancelled {
          let sample = try? await player.client.probe(info, head: true)
          guard !Task.isCancelled else { return }
          elapsed = sample?.seconds
          reachable = sample != nil
          do { try await Task.sleep(for: .seconds(5)) } catch { return }
        }
      }
      HStack {
        Button("局域网测速") { test = "network" }
        if info.mode == "direct" { Button("测试直放速度") { test = "direct" } }
      }.buttonStyle(.borderless).disabled(!test.isEmpty)
        .task(id: [test, info.session]) {
          guard !test.isEmpty else { return }
          measurement = "测速中"
          let result =
            test == "direct"
            ? await player.client.measure(info) : await player.client.measureNetwork(info)
          guard !Task.isCancelled else { return }
          measurement = result
          test = ""
        }
      if !measurement.isEmpty { Text(measurement) }
    }
    if let reason = player.policy.diagnosis(
      waiting: player.waiting, offline: player.offline != nil, buffer: player.buffer,
      reachable: reachable)
    {
      Text(reason)
    }
  }
}

// Match a temporary selection by description or language when the next file reorders its tracks.
struct SessionTrack {
  private let value: String
  private let label: String?

  init(_ kind: String, value: String, info: SessionInfo, offline: Bool) {
    self.value = value
    label = Self.tracks(kind, info, offline).first { $0.0 == value }?.1
  }

  private static func tracks(_ kind: String, _ info: SessionInfo, _ offline: Bool) -> [(
    String, String
  )] {
    let type = kind == "sid" ? "subtitle" : "audio"
    let rows = info.tracks.filter { $0.hasPrefix(type) } + (kind == "aid" ? info.externalAudio : [])
    var result = rows.enumerated().map { (String($0.offset + 1), $0.element) }
    if kind == "sid", !offline {
      result += info.sidecars.indices.map { (info.sidecarKey($0), info.sidecars[$0]) }
    }
    return result
  }

  func resolve(_ kind: String, info: SessionInfo, offline: Bool, native: Bool) -> String? {
    if value == "no" || value == "auto" { return value }
    guard let label else { return nil }
    let tracks = Self.tracks(kind, info, offline).filter { key, row in
      kind != "sid" || !native || Int(key) == nil || SubtitleWindow.supports(row)
    }
    if let match = tracks.first(where: { $0.1 == label }) { return match.0 }
    guard let language = TrackPreferences.language(label) else { return nil }
    return tracks.first { TrackPreferences.language($0.1) == language }?.0
  }
}

struct PlaybackPoint {
  var itemID = ""
  var title = ""
  var start = 0.0
  var end = 0.0
}

struct SegmentLoop {
  private(set) var start: Double?
  private(set) var end: Double?

  mutating func begin(_ seconds: Double) {
    guard seconds.isFinite, seconds >= 0 else { return }
    start = seconds
    end = nil
  }

  mutating func finish(_ seconds: Double) {
    guard let start, seconds.isFinite, seconds >= start + 0.5 else { return }
    end = seconds
  }

  func rewind(at position: Double, ended: Bool) -> Double? {
    guard let end, ended || position >= end else { return nil }
    return start
  }
}

extension PlayerScreen {
  var segmentOptions: some View {
    Section("片段循环") {
      let model = player
      HStack {
        Button("设为 A 点") { model.loop.begin(model.current) }
        Button("设为 B 点") {
          model.loop.finish(model.current)
          model.endPreload()
          if let start = model.loop.start { model.seek(start) }
        }.disabled(model.loop.start.map { model.current < $0 + 0.5 } ?? true)
        Button("清除") { model.loop = SegmentLoop() }.disabled(model.loop.start == nil)
      }.buttonStyle(.borderless)
      if let start = model.loop.start {
        Text("A " + clockText(start) + "　B " + (model.loop.end.map(clockText) ?? "待设置"))
          .monospacedDigit()
      }
    }
  }
}

extension PlayerModel {
  func seekToPoint(_ mark: PlaybackPoint) {
    loop = SegmentLoop()
    if mark.end > mark.start {
      loop.begin(mark.start)
      loop.finish(mark.end)
    }
    seek(mark.start)
  }
}
