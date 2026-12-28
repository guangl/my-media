import SwiftUI

@MainActor @Observable
final class GalleryPlayback {
  var panel: PlayerMenuPanel?
  var position = 42.0
  var previous: Double? = 12
  var episode = 2
  var speed = 1.0
  var minutes: Int?
  var episodes: Int?

  var rateChoices: PlaybackRateChoices {
    PlaybackRateChoices(current: speed) { rate in
      self.speed = rate
      self.panel = nil
    }
  }
}

struct GalleryPlayer: View {
  let playback: GalleryPlayback
  @State private var playing = false
  @State private var dragging = false
  private let duration = 120.0

  var body: some View {
    VStack(spacing: 10) {
      HStack {
        HStack(spacing: 0) {
          PlayerMenuButtons(
            panel: playback.panel, hasEpisodes: true,
            timerActive: playback.minutes != nil || playback.episodes != nil,
            choices: playback.rateChoices
          ) { panel in
            playback.panel = playback.panel == panel ? nil : panel
          }
        }.labelStyle(.iconOnly).playerGlass().playerBarAnchor()
        Spacer()
        Button("重置", systemImage: "arrow.counterclockwise") {
          playing = false
          playback.position = 42
          playback.previous = 12
        }.labelStyle(.iconOnly).frame(width: 44, height: 44).playerGlass()
      }
      Button(playing ? "暂停" : "播放", systemImage: playing ? "pause.fill" : "play.fill") {
        if playback.position >= duration { playback.position = 0 }
        playing.toggle()
      }.font(.title).labelStyle(.iconOnly).shadow(radius: 3)
      HStack {
        Spacer()
        if let previous = playback.previous {
          PlayerActionButton("撤销跳转", icon: "arrow.uturn.backward") {
            playback.position = previous
            playback.previous = nil
          }
        } else {
          PlayerActionButton("跳过片头", icon: "forward.end.fill") { seek(playback.position + 20) }
        }
      }
      timeline
    }
    .padding(.horizontal, 16).padding(.top, 12).padding(.bottom, 4)
    .background { GalleryLandscape() }.clipShape(.rect(cornerRadius: MediaMetrics.radius))
    .foregroundStyle(.white).tint(.white)
    #if os(macOS)
      .buttonStyle(TransportStyle())
    #else
      .buttonStyle(PhonePlayerButtonStyle())
    #endif
    .task(id: playing) {
      while playing && !Task.isCancelled {
        do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
        if !dragging { playback.position = min(duration, playback.position + 0.1 * playback.speed) }
        if playback.position >= duration { playing = false }
      }
    }
  }

  private func seek(_ value: Double) {
    playback.previous = playback.position
    playback.position = min(duration, max(0, value))
  }

  private var timeline: some View {
    HStack(spacing: 10) {
      Text(String(format: "%02d:%02d", Int(playback.position) / 60, Int(playback.position) % 60))
      GeometryReader { proxy in
        let width = max(1, proxy.size.width)
        PhoneTimelineTrack(progress: width * playback.position / duration, dragging: dragging)
          .frame(height: 44).contentShape(Rectangle())
          .gesture(
            DragGesture(minimumDistance: 0).onChanged { value in
              if !dragging { playback.previous = playback.position }
              dragging = true
              playback.position = duration * min(1, max(0, value.location.x / width))
            }.onEnded { _ in dragging = false })
      }.frame(height: 44)
      Text("02:00")
    }.font(.caption.monospacedDigit())
      .accessibilityElement(children: .ignore).accessibilityLabel("播放进度")
      .accessibilityValue("\(Int(playback.position)) 秒")
      .accessibilityAdjustableAction { direction in
        seek(playback.position + (direction == .increment ? 10 : -10))
      }
  }
}

struct GalleryPlayerMenu: View {
  let playback: GalleryPlayback
  let panel: PlayerMenuPanel

  var body: some View {
    PlayerOptionsList(title: panel.rawValue, initialAnchor: panel == .timer ? .bottom : .top) {
      switch panel {
      case .episodes:
        let names = [
          "启程", "回信", "海雾散去后，远处的灯塔亮了", "旧照片", "潮汐", "渡口", "风向", "远山", "夜航", "重逢", "黎明", "返航",
        ]
        ForEach(1...names.count, id: \.self) { number in
          let title = PlayerChoice.episodeTitle(number: String(number), name: names[number - 1])
          PlayerChoice(title: title, selected: playback.episode == number, titleLines: 1) {
            playback.episode = number
            playback.position = 0
            playback.previous = nil
            playback.panel = nil
          }
        }
      case .speed:
        playback.rateChoices
      case .timer:
        PlayerTimerChoices(
          minutes: playback.minutes, episodes: playback.episodes,
          active: playback.minutes != nil || playback.episodes != nil
        ) {
          playback.minutes = $0
          playback.episodes = $1
          playback.panel = nil
        }
      }
    }
    .accessibilityAction(.escape) { playback.panel = nil }
  }
}
