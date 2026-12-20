import SwiftUI

#if os(iOS)
  import AVKit
#endif

extension PlayerScreen {
  @ViewBuilder var phoneControls: some View {
    if locked || visible || player.paused || dragging || keepControls || player.info == nil {
      GeometryReader { proxy in
        let inset = max(48, min(80, proxy.size.width * 0.088))
        ZStack {
          LinearGradient(
            stops: [
              .init(color: .clear, location: 0.57),
              .init(color: .black.opacity(0.38), location: 1),
            ], startPoint: .top, endPoint: .bottom
          ).allowsHitTesting(false)
          VStack(spacing: 0) {
            phoneHeader
            Spacer(minLength: 0)
            if !locked, let info = player.info {
              phoneDetails(info)
              phoneTimeline(info)
            }
          }.padding(.horizontal, inset).padding(.vertical, min(26, proxy.size.height * 0.06))
          if !locked && !dragging && player.info != nil && !player.waiting && player.error.isEmpty {
            phoneTransport
          }
        }
      }
      .buttonStyle(.plain).labelStyle(.iconOnly).tint(.white).foregroundStyle(.white)
      .font(.system(size: 19, weight: .medium))
      .transition(.opacity)
    }
  }

  private var phoneHeader: some View {
    HStack(spacing: 8) {
      Button("关闭", systemImage: "xmark") { dismiss() }
        .frame(width: 44, height: 44).playerGlass()
      if !locked {
        HStack(spacing: 0) {
          Button(
            picture.fill ? "适应屏幕" : "填充屏幕",
            systemImage: picture.fill ? "rectangle.inset.filled" : "rectangle"
          ) {
            picture.fill.toggle()
          }.frame(width: 44, height: 44)
          Button("画中画", systemImage: "pip.enter") { player.toggleWindow() }
            .frame(width: 44, height: 44)
            #if os(iOS)
              .disabled(
                player.mpv == nil
                  ? player.floating == nil
                  : player.image == nil
                    || !AVPictureInPictureController.isPictureInPictureSupported())
            #endif
        }.playerGlass()
      }
      Spacer(minLength: 0)
      if !locked, let info = player.info {
        TimelineView(.everyMinute) { clock in
          VStack(spacing: 2) {
            Text(clock.date, style: .time)
            if !player.paused && info.duration > player.current {
              let end = clock.date.addingTimeInterval(
                (info.duration - player.current) / max(0.1, player.actualSpeed))
              Text("预计 \(end.formatted(date: .omitted, time: .shortened)) 结束")
            }
          }.font(.caption.monospacedDigit()).shadow(radius: 2)
        }
        Spacer(minLength: 0)
      }
      if locked {
        Button("解锁", systemImage: "lock.fill") {
          locked = false
          visible = true
          interaction = Date()
        }.frame(width: 44, height: 44).playerGlass()
      } else {
        HStack(spacing: 0) {
          Text(volume.formatted(.percent.precision(.fractionLength(0))))
            .font(.system(size: 16).monospacedDigit()).frame(width: 56)
          GeometryReader { proxy in
            let width = proxy.size.width
            ZStack(alignment: .leading) {
              Capsule().fill(.white.opacity(0.24)).frame(height: 5)
              Capsule().fill(.white).frame(width: width * volume, height: 5)
              Circle().fill(.white).frame(width: 10, height: 10).shadow(radius: 1)
                .offset(x: (width - 10) * volume)
            }.frame(height: 44).contentShape(Rectangle())
              .gesture(
                DragGesture(minimumDistance: 0).onChanged { value in
                  volume = min(1, max(0, value.location.x / max(1, width)))
                  interaction = Date()
                })
          }.frame(width: 108, height: 44)
            .accessibilityElement().accessibilityLabel("音量").accessibilityValue(
              volume.formatted(.percent)
            )
            .accessibilityAdjustableAction { direction in
              volume = min(1, max(0, volume + (direction == .increment ? 0.05 : -0.05)))
            }
          Button(
            volume == 0 ? "恢复音量" : "静音",
            systemImage: volume == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill"
          ) {
            SessionControls.toggleMute(volume: &volume, previous: &previousVolume)
          }.frame(width: 44, height: 44)
        }.playerGlass()
      }
    }
  }

  private var phoneTransport: some View {
    HStack(spacing: 32) {
      let previous = neighbor(-1)
      let next = neighbor(1)
      Button("上一集", systemImage: "backward.end.fill") {
        if let previous { select(previous) }
      }.frame(width: 48, height: 48).disabled(previous == nil)
      Button(player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill") {
        player.pause(!player.paused)
        interaction = Date()
      }.font(.system(size: 36, weight: .semibold)).frame(width: 64, height: 64)
      Button("下一集", systemImage: "forward.end.fill") {
        if let next { select(next) }
      }.frame(width: 48, height: 48).disabled(next == nil)
    }.shadow(color: .black.opacity(0.4), radius: 4, y: 1)
  }

  private func phoneDetails(_ info: SessionInfo) -> some View {
    HStack(alignment: .bottom, spacing: 16) {
      VStack(alignment: .leading, spacing: 5) {
        if !clip.episode.isEmpty {
          let season = clip.season.isEmpty ? "" : "第 \(clip.season) 季"
          Text(
            [season, "第 \(clip.episode) 集", clip.detail("episodeTitle")]
              .filter { !$0.isEmpty }.joined(separator: " · ")
          )
          .font(.system(size: 12, weight: .semibold))
        }
        Text(clip.series.isEmpty ? clip.title : clip.series)
          .font(.system(size: 19, weight: .bold))
      }.lineLimit(1).shadow(color: .black.opacity(0.55), radius: 3, y: 1)
      Spacer(minLength: 0)
      HStack(spacing: 0) {
        if episodes.count > 1 {
          Button("选集", systemImage: "list.bullet") { choosingEpisode = true }.frame(
            width: 44, height: 44)
        }
        phonePanel(info)
        #if os(iOS)
          PlayerRoutePicker().frame(width: 44, height: 44)
        #endif
      }.playerGlass()
    }
  }

  private func phoneTimeline(_ info: SessionInfo) -> some View {
    let duration = max(1, info.duration)
    let position = min(duration, max(0, scrub.position(current: player.current)))
    return VStack(spacing: -10) {
      GeometryReader { proxy in
        let width = proxy.size.width
        let progress = width * (position / duration)
        ZStack(alignment: .leading) {
          Capsule().fill(.white.opacity(0.42)).frame(height: dragging ? 9 : 6)
          Capsule().fill(.white).frame(width: progress, height: dragging ? 9 : 6)
          if dragging {
            Circle().fill(.white).frame(width: 15, height: 15).offset(x: progress - 7.5)
          }
        }.frame(height: 44).contentShape(Rectangle())
          .gesture(
            DragGesture(minimumDistance: 0)
              .onChanged { value in
                scrub.move(
                  to: PlayerScrub.seconds(at: value.location.x, width: width, duration: duration))
              }
              .onEnded { _ in
                if let target = scrub.edit(false, current: player.current) { player.seek(target) }
                interaction = Date()
              })
      }.frame(height: 44)
        .accessibilityElement(children: .ignore).accessibilityLabel("播放进度")
        .accessibilityValue(Self.playbackTime(position))
        .accessibilityAdjustableAction { direction in
          player.seek(position + Double(direction == .increment ? skip : -(rewind ?? skip)))
          interaction = Date()
        }
      HStack {
        Text(Self.playbackTime(position))
        Spacer()
        Text("−" + Self.playbackTime(duration - position))
      }.foregroundStyle(.white.opacity(0.78)).allowsHitTesting(false)
    }.font(.system(size: 13, weight: .medium).monospacedDigit())
      .task(id: dragging ? Int(scrub.target) : -1) {
        if let file = player.offline?.file {
          guard dragging else { return }
          do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
          let frame = await LocalPreview.shared.frame(file, at: scrub.target)
          guard !Task.isCancelled, dragging else { return }
          scrub.localFrame = frame
        } else if let url = await scrub.previewURL(client: client, info: info), !Task.isCancelled {
          scrub.preview = url
        }
      }
  }

  func phonePanel(_ info: SessionInfo) -> some View {
    Menu {
      Section {
        Menu("字幕", systemImage: "captions.bubble") {
          trackPicker(info, "subtitle", "字幕", "sid").pickerStyle(.inline)
        }.disabled(!info.hasSubtitles)
        Menu("播放速度", systemImage: "speedometer") {
          Picker(
            "播放速度",
            selection: Binding(
              get: { player.actualSpeed },
              set: { rate in
                sessionControls.chooseRate(rate, for: player)
              })
          ) {
            ForEach([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2], id: \.self) { rate in
              Text(rate.formatted() + "×").tag(rate)
            }
          }.pickerStyle(.inline)
        }
      }
      Section {
        Menu(
          sleep.map { "退出于 " + $0.formatted(date: .omitted, time: .shortened) } ?? "定时关闭",
          systemImage: "timer"
        ) {
          ForEach([15, 30, 45, 60], id: \.self) { minutes in
            Button("\(minutes) 分钟") { sleep = Date().addingTimeInterval(Double(minutes * 60)) }
          }
          if sleep != nil { Button("取消定时") { sleep = nil } }
        }
        Button("锁定屏幕", systemImage: "lock") { locked = true }
        Button("播放设置", systemImage: "info.circle") { settings = true }
      }
    } label: {
      Image(systemName: "gearshape.fill").frame(width: 44, height: 44)
        .contentShape(Rectangle()).accessibilityLabel("播放控制")
    }.menuOrder(.fixed)
  }
}

extension View {
  @ViewBuilder fileprivate func playerGlass() -> some View {
    #if os(iOS)
      glassEffect(.regular, in: Capsule())
    #else
      background(.ultraThinMaterial, in: Capsule())
    #endif
  }
}

#if os(iOS)
  private struct PlayerRoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
      let picker = AVRoutePickerView()
      picker.prioritizesVideoDevices = true
      picker.tintColor = .white
      picker.activeTintColor = .systemBlue
      return picker
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {}
  }
#endif
