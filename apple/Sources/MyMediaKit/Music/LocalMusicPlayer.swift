import MyMediaAPI
import MyMediaUI
import SwiftUI

#if os(iOS)
  import AVFoundation
#endif

struct LocalMusicPlayer: View {
  let context: LocalMediaContext

  var body: some View {
    LocalMusicScreen(context: context).id(context.audioURL)
  }
}

private struct LocalMusicScreen: View {
  @Environment(\.scenePhase) private var scenePhase
  @State private var session: LocalMusicSession
  @State private var attempt = 0
  #if os(macOS)
    @SceneStorage("localMusicVolume") private var volume = 1.0
  #endif

  init(context: LocalMediaContext) {
    _session = State(initialValue: LocalMusicSession(context: context))
  }

  private var units: [Mymedia_V1_ContentUnit] { session.context.units }

  var body: some View {
    GeometryReader { geometry in
      let wide = geometry.size.width >= 740 && units.count > 1
      let size = min(wide ? 290.0 : 210.0, max(100, geometry.size.height * 0.28))
      HStack(spacing: 0) {
        ScrollView {
          VStack(spacing: 24) {
            deck(size: size).frame(maxWidth: 420)
            if !wide && units.count > 1 { tracks }
          }
          .padding(20)
          .frame(maxWidth: .infinity, minHeight: geometry.size.height)
        }
        if wide {
          Divider()
          ScrollViewReader { proxy in
            ScrollView {
              tracks.padding(20)
            }
            .onChange(of: session.index, initial: true) { _, index in
              proxy.scrollTo(index, anchor: .center)
            }
          }
        }
      }
    }
    .background(
      LinearGradient(
        colors: [Color.accentColor.opacity(0.12), .clear], startPoint: .topLeading,
        endPoint: .bottom)
    )
    .task(id: attempt) {
      #if os(macOS)
        session.volume = volume
      #endif
      await session.run()
    }
    .onDisappear { session.close() }
    .onChange(of: scenePhase) { _, phase in
      if phase == .background { session.sample(force: true) }
    }
    #if os(iOS)
      .onReceive(
        NotificationCenter.default.publisher(for: AVAudioSession.didBecomeInactiveNotification)
      ) { _ in session.pause() }
      .onReceive(
        NotificationCenter.default.publisher(for: AVAudioSession.routeChangeNotification)
      ) { change in
        if let reason = change.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
          reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
        {
          session.pause()
        }
      }
    #endif
  }

  private func deck(size: CGFloat) -> some View {
    VStack(spacing: 18) {
      record.frame(width: size, height: size)
      if !session.error.isEmpty {
        MediaNotice(session.error, .error) {
          MediaRetry { attempt += 1 }
        }
      } else if session.ready {
        VStack(spacing: 6) {
          Text(status).font(.subheadline).foregroundStyle(.secondary)
          Text(title(session.index)).font(.title2.bold()).multilineTextAlignment(.center)
            .lineLimit(3)
        }
        MusicProgressSlider(session: session)
        transport
        HStack(spacing: 16) {
          Menu {
            Picker("播放模式", selection: $session.mode) {
              ForEach(LocalMusicSession.Mode.allCases, id: \.self) { mode in
                Label(mode.rawValue, systemImage: mode.icon).tag(mode)
              }
            }
          } label: {
            Label(session.mode.rawValue, systemImage: session.mode.icon)
          }.menuStyle(.button).buttonStyle(MediaButtonStyle(.inline))
          #if os(macOS)
            HStack(spacing: 6) {
              Image(systemName: volume == 0 ? "speaker.slash.fill" : "speaker.wave.2.fill")
              Slider(value: $volume, in: 0...1) { Text("播放器音量") }
                .labelsHidden().frame(maxWidth: 120)
                .onChange(of: volume) { _, level in session.volume = level }
            }
          #endif
        }
      } else {
        MediaLoading("正在打开音频")
      }
    }
  }

  private var record: some View {
    Circle()
      .fill(AngularGradient(colors: [.black, .indigo, .black, .blue, .black], center: .center))
      .overlay {
        ForEach(1...8, id: \.self) { ring in
          Circle().stroke(.white.opacity(0.14)).scaleEffect(0.5 + 0.055 * Double(ring))
        }
        Circle().fill(.tint).scaleEffect(0.46)
        Image(systemName: "music.note").resizable().scaledToFit().scaleEffect(0.20)
          .foregroundStyle(.white)
      }
      .shadow(color: .black.opacity(0.16), radius: 14, y: 8)
      .accessibilityHidden(true)
  }

  private var status: String {
    let state = session.waiting ? "缓冲中" : session.playing ? "正在播放" : "已暂停"
    return units.count > 1 ? "\(state) · \(session.index + 1) / \(units.count)" : state
  }

  private var transport: some View {
    HStack(spacing: 28) {
      Button("上一首", systemImage: "backward.end.fill") { session.step(forward: false) }
        .disabled(session.previous == nil)
      Button(action: session.toggle) {
        Image(systemName: session.playing ? "pause.fill" : "play.fill")
          .font(.title).frame(width: 62, height: 62)
          .foregroundStyle(.white).background(.tint, in: .circle)
          .accessibilityLabel(session.playing ? "暂停" : "播放")
      }.buttonStyle(.plain)
      Button("下一首", systemImage: "forward.end.fill") { session.step(forward: true) }
        .disabled(session.next == nil)
    }
    .buttonStyle(MediaButtonStyle(.icon))
  }

  private func title(_ index: Int) -> String {
    let name = units[index].title
    return name.isEmpty ? "曲目 \(index + 1)" : name
  }

  private var tracks: some View {
    LazyVStack(spacing: 4) {
      HStack {
        Text("曲目列表").font(.headline)
        Spacer()
        Text("\(units.count) 首").foregroundStyle(.secondary)
      }.padding(.bottom, 8)
      ForEach(units.indices, id: \.self) { index in
        let active = session.index == index
        Button {
          session.select(index)
        } label: {
          HStack(spacing: 10) {
            Group {
              if active {
                Image(systemName: "waveform").foregroundStyle(.tint)
              } else {
                Text("\(index + 1)").foregroundStyle(.secondary)
              }
            }.frame(minWidth: 24)
            Text(title(index)).fontWeight(active ? .semibold : .regular)
              .lineLimit(2).multilineTextAlignment(.leading)
            Spacer(minLength: 4)
            if let timeline = session.timeline {
              Text(clockText((Double(timeline.range(index).count) / 1000).rounded(.up)))
                .font(.caption).foregroundStyle(.secondary)
            }
          }
          .monospacedDigit().padding(.horizontal, 10).padding(.vertical, 6)
          .frame(minHeight: 46).contentShape(Rectangle())
          .background(Color.accentColor.opacity(active ? 0.13 : 0), in: .rect(cornerRadius: 10))
        }
        .buttonStyle(.plain).disabled(!session.ready).id(index)
        .accessibilityAddTraits(active ? .isSelected : [])
      }
    }
  }
}

private struct MusicProgressSlider: View {
  let session: LocalMusicSession
  @State private var draft: Double?
  @State private var resume = false

  var body: some View {
    let seconds = Double(session.track.count) / 1000
    let elapsed = (draft ?? session.fraction) * seconds
    let progress = Binding(
      get: { draft ?? session.fraction },
      set: { value in
        if draft == nil {
          session.scrub(value, play: session.playing)
        } else {
          draft = value
        }
      })
    VStack(spacing: 2) {
      Slider(value: progress, in: 0...1) {
        Text("曲目进度")
      } onEditingChanged: { editing in
        if editing {
          resume = session.playing
          session.pause()
          draft = session.fraction
        } else if let target = draft {
          draft = nil
          session.scrub(target, play: resume)
        }
      }
      .labelsHidden().accessibilityValue(clockText(elapsed))
      HStack {
        Text(clockText(elapsed))
        Spacer()
        Text(clockText(seconds.rounded(.up)))
      }
      .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
    }
  }
}
