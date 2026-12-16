import SwiftUI

#if os(macOS)
  enum PlaybackPanel: String {
    case diagnostics = "播放诊断"
    case picture = "画面调整"
    case details = "影片资料"
    case bookmarks = "我的书签"
  }

  extension PlayerScreen {
    func desktopControls(_ info: SessionInfo, showing panel: PlaybackPanel?) -> some View {
      VStack(spacing: 8) {
        HStack {
          Text(clip.display).font(.headline).lineLimit(1)
          Spacer()
          Text(transportLabel(info)).font(.callout).foregroundStyle(.secondary).lineLimit(1)
        }.padding(.horizontal, 20).frame(height: 46).background(.black.opacity(0.8))
        if let panel {
          inspector(panel, info).padding(.trailing, 16)
            .frame(maxWidth: .infinity, alignment: .trailing)
        } else {
          Spacer(minLength: 0)
        }
        VStack(spacing: 2) {
          timeline(info).tint(Cinema.accent)
          ViewThatFits(in: .horizontal) {
            HStack(spacing: 14) {
              desktopTransport
              Spacer()
              if !player.paused {
                let end = Date().addingTimeInterval(
                  max(0, info.duration - player.current) / player.actualSpeed)
                Text("预计 " + end.formatted(date: .omitted, time: .shortened) + " 结束")
                  .font(.caption).monospacedDigit().foregroundStyle(.secondary)
              }
              desktopTools(info)
            }
            HStack {
              desktopTransport
              Spacer()
              desktopTools(info)
            }
            VStack {
              desktopTransport
              desktopTools(info)
            }
          }.buttonStyle(.plain).font(.system(size: 16))
        }.padding(.horizontal, 20).padding(.vertical, 8)
          .background(.black.opacity(0.86))
          .onHover {
            hoveringControls = $0
            interaction = Date()
          }
          .onDisappear { hoveringControls = false }
      }.foregroundStyle(.white)
    }

    private func seekIcon(_ forward: Bool) -> some View {
      Image(systemName: forward ? "goforward" : "gobackward")
        .font(.system(size: 28)).overlay {
          Text(String(skip)).font(.system(size: 10, weight: .bold)).offset(y: 2)
        }
        .frame(width: 50, height: 50).background(.black.opacity(0.58), in: Circle())
        .accessibilityLabel((forward ? "前进" : "后退") + String(skip) + "秒")
    }

    private var desktopTransport: some View {
      HStack(spacing: 12) {
        if queue.count > 1 {
          Button(movieSet ? "上一部" : "上一集", systemImage: "backward.end") {
            if let row = neighbor(-1) { select(row) }
          }.disabled(neighbor(-1) == nil)
        }
        Button {
          player.seek(player.current - Double(skip))
        } label: {
          seekIcon(false).scaleEffect(0.72).frame(width: 30, height: 32)
        }
        Button(player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill")
        {
          player.pause(!player.paused)
        }.font(.title).frame(width: 30, height: 32)
        Button {
          player.seek(player.current + Double(skip))
        } label: {
          seekIcon(true).scaleEffect(0.72).frame(width: 30, height: 32)
        }
        if queue.count > 1 {
          Button(movieSet ? "下一部" : "下一集", systemImage: "forward.end") {
            if let row = neighbor(1) { select(row) }
          }.disabled(neighbor(1) == nil)
        }
        Button(
          volume == 0 ? "恢复音量" : "静音", systemImage: volume == 0 ? "speaker.slash" : "speaker.wave.2"
        ) {
          if volume == 0 {
            volume = previousVolume
          } else {
            previousVolume = volume
            volume = 0
          }
        }
        Slider(value: $volume, in: 0...1).frame(width: 86).tint(Cinema.accent).accessibilityLabel(
          "音量")
      }.labelStyle(.iconOnly)
    }

    private func desktopTools(_ info: SessionInfo) -> some View {
      HStack(spacing: 14) {
        speedMenu.fixedSize()
        Menu("选集", systemImage: "list.bullet") {
          if canPickEpisode { Button("快速选集") { quickEpisodes = true } }
          Button("上一帧") { player.step(-1) }
          Button("下一帧") { player.step(1) }
          if queue.count > 1 && !canPickEpisode {
            Section("播放列表") {
              ForEach(queue, id: \.id) { row in
                Button(row.display) { select(row) }.disabled(row.id == clip.id)
              }
            }
          }
        }
        panelButton(.bookmarks, "bookmark")
        if info.hasSubtitles {
          Menu("字幕", systemImage: "captions.bubble") {
            trackPicker(info, "subtitle", "字幕", "sid").pickerStyle(.inline)
          }
        }
        Menu("音轨", systemImage: "waveform") {
          trackPicker(info, "audio", "音轨", "aid").pickerStyle(.inline)
        }.disabled(player.switchingAudio)
        panelButton(.picture, "display")
        panelButton(.diagnostics, "waveform.path.ecg")
        Button("播放设置", systemImage: "ellipsis") {
          panel = nil
          settings = true
        }.help("播放设置")
      }.labelStyle(.iconOnly).menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
    }

    private func panelButton(_ target: PlaybackPanel, _ icon: String) -> some View {
      Button(target.rawValue, systemImage: icon) {
        panel = panel == target ? nil : target
      }.foregroundStyle(panel == target ? Cinema.accent : .white).help(target.rawValue)
    }

    private func inspector(_ target: PlaybackPanel, _ info: SessionInfo) -> some View {
      VStack(alignment: .leading, spacing: 10) {
        HStack {
          Text(target.rawValue).font(.title3.bold())
          Spacer()
          Button("关闭", systemImage: "xmark") { panel = nil }
            .buttonStyle(.plain).labelStyle(.iconOnly)
        }
        if target == .diagnostics {
          ScrollView {
            VStack(alignment: .leading, spacing: 10) {
              Text(clip.technical).foregroundStyle(.secondary)
              diagnosticRow("播放方式", playbackMode(info))
              if !info.reason.isEmpty { diagnosticRow("选择原因", info.reason) }
              diagnosticRow("播放引擎", player.engine == "mpv" ? "libmpv" : "AVPlayer")
              if info.bitrate > 0 {
                diagnosticRow("原片码率", String(format: "%.1f Mbps", info.bitrate / 1e6))
              }
              if player.offline == nil {
                diagnosticRow("传输速度", String(format: "%.1f Mbps", player.throughput / 1e6))
                diagnosticRow("协商耗时", String(format: "%.0f ms", player.latency))
              }
              diagnosticRow("已缓冲", String(format: "%.1f 秒", player.buffer))
              PlaybackMetrics(player: player, info: info)
              Divider()
              PlaybackDiagnostics(player: player, info: info)
              Button("查看影片资料") { panel = .details }
            }.monospacedDigit().textSelection(.enabled)
          }
        } else {
          Form {
            switch target {
            case .picture: PictureControls(settings: $picture, player: player)
            case .bookmarks: bookmarkOptions
            case .details:
              Text(clip.display)
              Text(clip.technical)
              ClipInfo(item: clip)
              Button("返回播放诊断") { panel = .diagnostics }
            case .diagnostics: EmptyView()
            }
          }.formStyle(.grouped).scrollContentBackground(.hidden)
        }
      }.padding(18).frame(width: target == .diagnostics ? 316 : 410)
        .background(Color(white: 0.13).opacity(0.97), in: .rect(cornerRadius: 16))
    }

    private func diagnosticRow(_ name: String, _ value: String) -> some View {
      VStack(spacing: 8) {
        Divider()
        HStack(alignment: .firstTextBaseline) {
          Text(name).foregroundStyle(.secondary).fixedSize()
          Spacer()
          Text(value).multilineTextAlignment(.trailing)
        }
      }
    }
  }
#endif
