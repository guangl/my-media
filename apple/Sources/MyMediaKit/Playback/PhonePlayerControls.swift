import SwiftUI

extension PlayerScreen {
  @ViewBuilder var phoneControls: some View {
    if locked || visible || player.paused || dragging || keepControls || player.info == nil {
      VStack {
        HStack {
          Button("关闭", systemImage: "xmark") { dismiss() }
            .frame(width: 44, height: 44).background(.ultraThinMaterial, in: Circle())
          HStack(spacing: 0) {
            if !locked {
              Menu("画面比例", systemImage: "rectangle") {
                Button(picture.fill ? "适应屏幕" : "填充屏幕") { picture.fill.toggle() }
                Button("画中画", systemImage: "pip") { player.toggleWindow() }.disabled(
                  player.info == nil)
              }.frame(width: 44, height: 44)
            }
            Button(locked ? "解锁" : "锁定", systemImage: locked ? "lock.fill" : "lock.open") {
              locked.toggle()
              visible = true
              interaction = Date()
            }.frame(width: 44, height: 44)
          }.background(.ultraThinMaterial, in: Capsule())
          Spacer()
          if !locked {
            HStack {
              Text(volume.formatted(.percent.precision(.fractionLength(0)))).font(
                .callout.monospacedDigit())
              Slider(value: $volume, in: 0...1).frame(width: 100).accessibilityLabel("音量")
              Button(
                volume == 0 ? "恢复音量" : "静音",
                systemImage: volume == 0 ? "speaker.slash" : "speaker.wave.2.fill"
              ) {
                if volume == 0 {
                  volume = previousVolume
                } else {
                  previousVolume = volume
                  volume = 0
                }
              }.frame(width: 40, height: 44)
            }.padding(.leading, 14).background(.ultraThinMaterial, in: Capsule())
          }
        }.labelStyle(.iconOnly)
        Spacer()
        if !locked, let info = player.info {
          HStack {
            VStack(alignment: .leading, spacing: 5) {
              if !clip.episode.isEmpty {
                let season = clip.season.isEmpty ? "" : "第 " + clip.season + " 季"
                Text(
                  [season, "第 " + clip.episode + " 集", clip.detail("episodeTitle")].filter {
                    !$0.isEmpty
                  }.joined(separator: " · ")
                ).font(.caption.bold())
              }
              Text(clip.series.isEmpty ? clip.title : clip.series).font(.headline)
            }.lineLimit(1).shadow(radius: 4)
            Spacer()
            HStack(spacing: 0) {
              Button("播放控制", systemImage: "gearshape") { controlPanel = true }.frame(
                width: 44, height: 44)
              Button("添加书签", systemImage: "bookmark") { addBookmark(player) }.disabled(
                player.marks.saving
              ).frame(width: 44, height: 44)
              if canPickEpisode {
                Button("快速选集", systemImage: "list.bullet") { quickEpisodes = true }.frame(
                  width: 44, height: 44)
              }
            }.labelStyle(.iconOnly).background(.ultraThinMaterial, in: Capsule())
          }
          timeline(info)
        }
      }.padding(.horizontal, 54).padding(.vertical, 18).buttonStyle(.plain).tint(.white)
        .foregroundStyle(.white)
      if !locked && !dragging && player.info != nil && !player.waiting && player.error.isEmpty {
        let previous = neighbor(-1)
        let next = neighbor(1)
        HStack(spacing: 30) {
          Button("上一集", systemImage: "backward.end.fill") {
            if let previous { select(previous) }
          }.frame(width: 44, height: 44).opacity(previous == nil ? 0 : 1).disabled(
            previous == nil)
          Button(
            player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill"
          ) {
            player.pause(!player.paused)
          }.font(.largeTitle).frame(width: 56, height: 56)
          Button("下一集", systemImage: "forward.end.fill") {
            if let next { select(next) }
          }.frame(width: 44, height: 44).opacity(next == nil ? 0 : 1).disabled(
            next == nil)
        }.buttonStyle(.plain).labelStyle(.iconOnly).foregroundStyle(.white).shadow(radius: 3)
      }
      if controlPanel, let info = player.info {
        Color.black.opacity(0.5).onTapGesture { controlPanel = false }
        phonePanel(info).padding(12).frame(
          maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
      }
    }
  }

  func phonePanel(_ info: SessionInfo) -> some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack {
        Text("播放控制").font(.title3.bold())
        Spacer()
        Button("关闭", systemImage: "xmark") { controlPanel = false }.labelStyle(.iconOnly)
          .frame(width: 40, height: 40).background(.thinMaterial, in: Circle())
      }
      ScrollView {
        VStack(spacing: 8) {
          trackMenus(info)
          if !player.trackError.isEmpty { Text(player.trackError).foregroundStyle(.red) }
          Menu {
            ForEach(player.marks.rows, id: \.id) { mark in
              Button(Self.playbackTime(mark.start) + " " + mark.name) {
                player.seekToBookmark(mark)
                controlPanel = false
              }
            }
            Button("管理书签与片段") { settings = true }
          } label: {
            panelRow("我的书签", "bookmark")
          }
          Divider()
          Menu {
            ForEach([15, 30, 45, 60], id: \.self) { minutes in
              Button("\(minutes) 分钟") { sleep = Date().addingTimeInterval(Double(minutes * 60)) }
            }
            Button("取消定时") { sleep = nil }
          } label: {
            panelRow(
              sleep.map { "暂停于 " + $0.formatted(date: .omitted, time: .shortened) } ?? "定时关闭",
              "timer")
          }
          Divider()
          Button {
            settings = true
          } label: {
            panelRow("播放信息", "info.circle")
          }
        }
      }
    }.padding(16).frame(width: 360).frame(maxHeight: 280)
      .background(Color(white: 0.065), in: .rect(cornerRadius: 24)).tint(.white)
      .onDisappear { interaction = Date() }
  }

  private func panelRow(_ title: String, _ icon: String) -> some View {
    HStack {
      Label(title, systemImage: icon)
      Spacer()
      Image(systemName: "chevron.right").foregroundStyle(.secondary)
    }.frame(minHeight: 40).contentShape(Rectangle())
  }

  private func trackMenus(_ info: SessionInfo) -> some View {
    HStack {
      speedMenu
      Menu("字幕", systemImage: "captions.bubble") {
        trackPicker(info, "subtitle", "字幕", "sid").pickerStyle(.inline)
      }.disabled(!info.hasSubtitles)
      Menu("音轨", systemImage: "waveform") {
        trackPicker(info, "audio", "音轨", "aid").pickerStyle(.inline)
      }.disabled(player.switchingAudio)
    }.buttonStyle(.bordered)
  }
}
