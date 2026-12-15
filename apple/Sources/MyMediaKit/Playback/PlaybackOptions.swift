import SwiftUI

extension PlayerScreen {
  var options: some View {
    NavigationStack {
      Form {
        if let info = player.info {
          Section("定位") {
            HStack {
              TextField("秒数或时:分:秒", text: $jump)
              Button("跳转") {
                if player.jump(to: jump) { settings = false }
              }
            }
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
            ForEach(info.chapters.indices, id: \.self) { index in
              let chapter = info.chapters[index]
              Button(clockText(chapter.seconds) + "　" + chapter.title) {
                player.seek(chapter.seconds)
                settings = false
              }
            }
          }
          bookmarkOptions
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
          LanguageOptions(preferences: player.trackPreferences)
        }
        preferences
      }.formStyle(.grouped)
        .navigationTitle("播放设置").toolbar { Button("完成") { settings = false } }
    }.frame(minWidth: 300, minHeight: 360)
  }

  private var preferences: some View {
    Section("播放偏好") {
      Slider(value: $volume, in: 0...1) { Text("音量") }
      #if os(macOS)
        TextField("后退快捷键", text: $backKey).onChange(of: backKey) { _, value in
          backKey = String(value.lowercased().prefix(1))
        }
        TextField("前进快捷键", text: $forwardKey).onChange(of: forwardKey) { _, value in
          forwardKey = String(value.lowercased().prefix(1))
        }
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
      Stepper("快进与快退 \(skip) 秒", value: $skip, in: 1...120)
      Stepper("续播回退 \(back) 秒", value: $back, in: 0...120)
      Stepper("看完 \(percent)% 标记已看", value: $percent, in: 50...100)
      Stepper("缓存目标 \(limit) MiB", value: $limit, in: 32...1024, step: 32)
      if player.engine == "mpv" {
        Picker("缓存策略", selection: $cache) {
          Text("内存").tag("memory")
          Text("磁盘").tag("disk")
          Text("混合").tag("hybrid")
        }
      }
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
      if info.mode == "direct" && player.offline == nil {
        Button("测试直放速度") {
          measurement = "测速中"
          Task { measurement = await client.measure(info) }
        }
        if !measurement.isEmpty { Text(measurement) }
      }
      if player.waiting {
        Text(player.throughput < info.bitrate * player.actualSpeed ? "传输速度偏低" : "正在等待解码或网络响应")
      }
      trackPicker(info, "audio", "音轨", "aid").disabled(player.switchingAudio)
      if player.switchingAudio { ProgressView("正在切换音轨") }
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

  private func trackPicker(_ info: SessionInfo, _ type: String, _ title: String, _ key: String)
    -> some View
  {
    let rows = info.tracks.filter { $0.hasPrefix(type) }
    return Picker(
      title,
      selection: Binding(
        get: { key == "aid" ? player.audio : player.subtitle },
        set: { player.selectTrack(key, value: $0) })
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
