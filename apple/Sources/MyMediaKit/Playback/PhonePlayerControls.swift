import MyMediaUI
import SwiftUI

struct PhoneTransportTap {
  private var last: ContinuousClock.Instant?

  mutating func accept(at now: ContinuousClock.Instant = .now) -> Bool {
    if let last, last.duration(to: now) < .milliseconds(320) { return false }
    last = now
    return true
  }
}

extension PlayerScreen {
  var playerPanelPresented: Bool {
    !locked
      && (phonePanel != nil || showingSpeed || choosingEpisode || autoNext != nil || showingEnd)
  }

  var showsPhoneControls: Bool {
    locked || visible || dragging || keepControls || player.info == nil
  }

  func phoneControls(showBars: Bool) -> some View {
    phoneControls(showBars: showBars) { skipAction }
  }

  @ViewBuilder func phoneControls<Control: View>(
    showBars: Bool, @ViewBuilder skipControl: @escaping () -> Control
  ) -> some View {
    if !playerPanelPresented && !player.temporary {
      GeometryReader { proxy in
        let inset = PhoneHeaderLayout.margin
        ZStack {
          if showBars && !locked {
            LinearGradient(
              stops: [
                .init(color: .black.opacity(0.48), location: 0),
                .init(color: .clear, location: 0.32),
                .init(color: .clear, location: 0.57),
                .init(color: .black.opacity(0.38), location: 1),
              ], startPoint: .top, endPoint: .bottom
            ).ignoresSafeArea().allowsHitTesting(false)
            VStack(spacing: 0) {
              phoneHeader
              Spacer(minLength: 0)
              if let info = player.info {
                phoneTimeline(info)
                  .onGeometryChange(for: CGFloat.self) {
                    $0.size.height
                  } action: {
                    phoneFooterHeight = $0
                  }
              }
            }.padding(.horizontal, inset).padding(.top, inset)
            if !dragging && player.info != nil && !player.waiting && player.error.isEmpty {
              playbackTransport
                .offset(
                  y: -CaptionAppearance.phoneTransportLift(
                    height: proxy.size.height, footer: phoneFooterHeight))
            }
          }
          if locked {
            screenLock
              .padding(.leading, inset)
              .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
          } else if player.info != nil {
            // Reserve the transport row even when the controls fade out.
            skipControl()
              .padding(.trailing, 20)
              .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
              .offset(y: proxy.size.width < 600 ? 72 : 0)
          }
        }
      }
      .buttonStyle(PhonePlayerButtonStyle()).labelStyle(.iconOnly).tint(.white).foregroundStyle(
        .white
      )
      .font(.system(size: 19, weight: .medium))
      .transition(.opacity)
    }
  }

  var headerTitle: String {
    guard !clip.series.isEmpty else { return clip.title }
    let season = clip.season.isEmpty ? "" : "第 \(clip.season) 季"
    return [season, clip.episode.isEmpty ? "" : clip.episodeCaption, clip.series]
      .filter { !$0.isEmpty }.joined(separator: " · ")
  }

  private var phoneHeader: some View {
    HStack(spacing: 8) {
      Button("关闭", systemImage: "xmark") { dismiss() }.playerGlass()
      Text(headerTitle)
        .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading).allowsHitTesting(false)
      if player.info != nil { playbackTools }
    }.font(.system(size: 16, weight: .semibold)).shadow(radius: 3)
  }

  var playbackTools: some View {
    HStack(spacing: 0) {
      if hasQueueChoices {
        Button("选集", systemImage: "list.bullet") { choosingEpisode = true }.help("选集")
      }
      rateButton
      sleepButton.help("定时关闭")
    }.playerGlass()
      .labelStyle(.iconOnly)
      #if os(macOS)
        .buttonStyle(TransportStyle()).padding(.horizontal, 2)
      #endif
  }

  @ViewBuilder private func phoneStep(_ step: Step?, forward: Bool) -> some View {
    if let step {
      Button(step.label, systemImage: forward ? "forward.end.fill" : "backward.end.fill") {
        guard transportTap.accept() else { return }
        interaction = Date()
        select(step.row)
      }
      .font(.system(size: 25, weight: .semibold))
      .buttonStyle(PhonePlayerButtonStyle(size: 56))
      .accessibilityHint(step.row.episodeCaption)
    } else {
      Color.clear.frame(width: 56, height: 56).allowsHitTesting(false)
    }
  }

  var playbackTransport: some View {
    HStack(spacing: 32) {
      phoneStep(step(-1), forward: false)
      playPauseButton
      phoneStep(step(1), forward: true)
    }
    .labelStyle(.iconOnly)
    .shadow(color: .black.opacity(0.5), radius: 4, y: 1)
  }

  private var playPauseButton: some View {
    Button(player.paused ? "播放" : "暂停", systemImage: player.paused ? "play.fill" : "pause.fill") {
      guard transportTap.accept() else { return }
      visible = true
      interaction = Date()
      player.pause(!player.paused)
    }.font(.system(size: 36, weight: .semibold))
      .labelStyle(.iconOnly)
      #if os(macOS)
        .buttonStyle(PlayerButtonStyle()).frame(width: 64, height: 64)
      #else
        .buttonStyle(PhonePlayerButtonStyle(size: 64))
      #endif
  }

  private func phoneTimeline(_ info: SessionInfo) -> some View {
    let duration = max(1, info.duration)
    let position = min(duration, max(0, scrub.position(current: player.current)))
    // Keep the track below bottom-aligned subtitles rendered into the video.
    return HStack(spacing: 12) {
      Text(Self.playbackTime(position)).fixedSize()
      GeometryReader { proxy in
        let width = max(0, proxy.size.width)
        let progress = width * (position / duration)
        PhoneTimelineTrack(progress: progress, dragging: dragging) {
          TimelineMarks(model: player)
        }
        .frame(height: PlaybackDrag.timelineHeight).contentShape(Rectangle())
        .gesture(
          DragGesture(minimumDistance: 0)
            .updating($touchingTimeline) { _, touching, _ in touching = true }
            .onChanged { value in
              scrub.move(
                to: PlayerScrub.precise(value, width: width, duration: duration))
            }
            .onEnded { value in
              if let target = scrub.release(
                at: PlayerScrub.adjusted(
                  start: value.startLocation.x, position: value.location.x,
                  vertical: value.translation.height),
                width: width, duration: duration)
              {
                player.jumpTo(target)
              }
              interaction = Date()
            })
      }.frame(height: PlaybackDrag.timelineHeight)
        .onChange(of: touchingTimeline) { _, touching in
          // An interrupted gesture has no onEnded and must not leave a frozen preview.
          if !touching && dragging { scrub = PlayerScrub() }
        }
        .accessibilityElement(children: .ignore).accessibilityLabel("播放进度")
        .accessibilityValue(Self.playbackTime(position))
        .accessibilityAdjustableAction { direction in
          player.jumpTo(position + Double(direction == .increment ? skip : -(rewind ?? skip)))
          interaction = Date()
        }
      timeButton(info)
    }.font(.system(size: 13, weight: .medium).monospacedDigit())
      .task(id: previewPosition.map { Int($0) }) { await loadPreview(info) }
  }

  var sleepButton: some View {
    Button(
      "定时关闭", systemImage: sleep == nil && remainingEpisodes == nil ? "timer" : "timer.circle.fill"
    ) {
      phonePanel = .timer
    }
  }

  @ViewBuilder var phoneOptions: some View {
    if let panel = showingSpeed ? PhonePanel.speed : phonePanel {
      optionsDrawer(panel)
    }
  }

  func optionsDrawer(_ panel: PhonePanel) -> PlayerDrawer<some View> {
    let close = {
      showingSpeed = false
      phonePanel = nil
    }
    return PlayerDrawer(close: close) {
      PlayerOptionsList(title: panel.rawValue, initialAnchor: panel == .timer ? .bottom : .top) {
        switch panel {
        case .speed:
          if player.canPrepareBoost {
            if let copy = player.boostCopy {
              PlayerChoice(title: copy.source == nil ? "正在准备有声 3×" : "有声 3× 已就绪") {}
                .disabled(true)
            } else {
              PlayerChoice(title: "准备有声 3×") {
                close()
                player.prepareBoost()
              }
            }
          }
          rateChoices
        case .timer:
          PlayerTimerChoices(
            minutes: sleep == nil ? nil : timerMinutes, episodes: remainingEpisodes,
            active: sleep != nil || remainingEpisodes != nil, select: setTimer)
        }
      }.id(panel)
    }
  }

  func setTimer(minutes: Int? = nil, episodes: Int? = nil) {
    timerMinutes = minutes
    sleep = minutes.map { Date().addingTimeInterval(Double($0 * 60)) }
    remainingEpisodes = episodes
    phonePanel = nil
  }

}

enum PhonePanel: String {
  case speed = "播放速度"
  case timer = "定时关闭"
}
