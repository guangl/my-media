import AVKit
import MyMediaUI
import SwiftUI

#if os(iOS)
  import AVFoundation
  import UIKit
#endif

extension PlayerScreen {
  var screenLock: some View {
    Button {
      locked.toggle()
      visible = true
      interaction = Date()
    } label: {
      Label(locked ? "解锁" : "锁定屏幕", systemImage: locked ? "lock.fill" : "lock.open.fill")
        .frame(width: 44, height: 44).contentShape(Circle())
    }
    #if os(macOS)
      .buttonStyle(PlayerButtonStyle())
    #else
      .buttonStyle(PhonePlayerButtonStyle())
    #endif
    .labelStyle(.iconOnly).foregroundStyle(.white)
    .font(.system(size: 19, weight: .medium)).playerGlass()
  }

  var playbackSurface: some View {
    ZStack {
      screen
        .overlay(alignment: dragging ? .bottom : .top) {
          overlay.padding(dragging ? .bottom : .top, dragging ? 96 : 20)
            .allowsHitTesting(false)
        }
        .contentShape(Rectangle())
        .modifier(
          PlaybackGestures(
            model: player, locked: locked, seconds: skip, backward: rewind, volume: $volume,
            dimming: $dimming, visible: $visible, interaction: $interaction))
      #if os(macOS)
        let showChrome =
          !locked && (showDesktopControls || player.info == nil || !player.error.isEmpty)
        HStack(spacing: 12) {
          HStack(spacing: 12) {
            if showChrome {
              Label("返回", systemImage: "chevron.backward")
                .font(.system(size: 14, weight: .semibold))
                .labelStyle(.titleAndIcon).foregroundStyle(.white)
                .frame(width: 84, height: 40)
                .playerGlass()
                .accessibilityHidden(true)
                .overlay { MediaReturnButton { returnFromPlayer() } }
                .modifier(PlayerButtonFeedback())
                .onHover {
                  hoveringBack = $0
                  interaction = Date()
                }
                .onDisappear { hoveringBack = false }
              Text(clip.display).font(.system(size: 15, weight: .semibold))
                .lineLimit(1).truncationMode(.middle).shadow(color: .black.opacity(0.5), radius: 3)
            }
            Spacer(minLength: 8)
          }
          .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
          skipAction.buttonStyle(PlayerButtonStyle(bright: true)).fixedSize()
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .trailing)
        }
        .buttonStyle(.plain).foregroundStyle(.white)
        .frame(height: 52)
        // Leave the top edge free for the auto-revealing macOS fullscreen toolbar.
        .padding(.top, fullscreen ? 64 : 0)
        .padding(.horizontal, 16).padding(.bottom, 34)
        .background {
          if showChrome {
            LinearGradient(
              colors: [.black.opacity(0.65), .clear], startPoint: .top, endPoint: .bottom
            )
            .allowsHitTesting(false)
          }
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .zIndex(2)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: showChrome)
      #else
        skipAction.buttonStyle(PhonePlayerButtonStyle()).foregroundStyle(.white)
          .padding(.top, 166).padding(.trailing, 60)
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
      #endif
      #if os(macOS)
        if let info = player.info, !locked && showDesktopControls {
          desktopControls(info)
        }
        if locked
          || (showDesktopControls && !dragging && player.info != nil && player.error.isEmpty)
        {
          screenLock
            .help(locked ? "解锁" : "锁定屏幕")
            .padding(.leading, 16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        }
      #endif
      #if os(iOS)
        phoneControls.animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: visible)
      #endif
    }
  }

  @ViewBuilder var screen: some View {
    ZStack {
      Color.black
      #if os(macOS)
        let limitRange = standardRange || displaySDR
      #else
        let limitRange = standardRange
      #endif
      VideoSurface(player: player, standardRange: limitRange, revision: revision)
        .modifier(PictureEffect(settings: picture, player: player))
      captions
        #if os(iOS)
          .environment(
            \.captionClearance,
            CaptionAppearance.phoneClearance(
              footer: showsPhoneControls && !locked ? phoneFooterHeight : 0)
          )
        #else
          .environment(\.captionClearance, showDesktopControls && !locked ? desktopClearance : 0)
        #endif
        .onPreferenceChange(PlayingCaption.self) { player.pipCaption = $0 }
      if !player.error.isEmpty {
        VStack {
          Text(player.error)
          Button("重新连接") { select(clip) }
          if let store = DownloadStore.shared {
            if let alternate = store.preferredLocal(client.address, for: clip),
              alternate.id != clip.id
            {
              Button("播放同剪辑本机副本") { select(alternate) }
            } else {
              Button("查看下载") { showDownloads = true }
            }
          }
        }
      } else if player.info == nil || player.waiting {
        ProgressView(player.waiting ? "缓冲中，正在恢复播放" : "正在打开影片")
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  @ViewBuilder var overlay: some View {
    if dragging {
      scrub.feedback
    } else if player.scanDirection != 0 {
      Label(
        player.scanDirection < 0 ? "2× 快退" : "2× 快进",
        systemImage: player.scanDirection < 0 ? "backward.fill" : "forward.fill"
      )
      .padding(12).playerGlass().foregroundStyle(.white)
    } else if player.temporary {
      PlaybackSpeedIndicator()
    }
  }
}

struct PlaybackSpeedIndicator: View {
  var animated = true
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    HStack(spacing: 8) {
      if reduceMotion || !animated {
        arrows(0)
      } else {
        PhaseAnimator([0, 1, 2]) { phase in
          arrows(phase)
        } animation: { _ in
          .easeInOut(duration: 0.32)
        }
      }
      Text("倍速播放中").font(.system(size: 12)).fixedSize()
    }
    .foregroundStyle(.white)
    .padding(.horizontal, 16).frame(height: 34)
    .playerGlass(in: .rect(cornerRadius: 4))
    .allowsHitTesting(false)
  }

  private func arrows(_ phase: Int) -> some View {
    HStack(spacing: 1.5) {
      ForEach(0..<3) { index in
        Image(systemName: "play.fill").resizable().frame(width: 9, height: 10)
          .opacity([0.62, 0.38, 0.24][(index - phase + 3) % 3])
      }
    }.accessibilityHidden(true)
  }
}

#if os(macOS)
  @MainActor final class PlaybackScan {
    let model: PlayerModel
    private var timer: Task<Void, Never>?
    private var direction = 0
    private var wasPaused = false
    init(_ model: PlayerModel) { self.model = model }

    private var pressedAt = 0.0
    private static let threshold = 0.32

    func press(_ sign: Int, at timestamp: Double) {
      guard direction != sign else { return }
      cancel()
      direction = sign
      pressedAt = timestamp
      let delay = max(0, timestamp + Self.threshold - ProcessInfo.processInfo.systemUptime)
      timer = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(delay)) } catch { return }
        self?.begin()
      }
    }

    func begin() {
      guard direction != 0, model.scanDirection == 0, !model.finished, !model.ended else { return }
      timer?.cancel()
      wasPaused = model.paused
      model.scanDirection = direction
      if direction > 0 {
        model.pause(false)
      } else {
        if !wasPaused { model.pause(true) }
        // Reverse playback isn't supported by every stream. Use wall time to avoid drift.
        let origin = model.current
        let start = pressedAt + Self.threshold
        timer = Task { [weak model] in
          while !Task.isCancelled, let model, !model.finished {
            let target = origin - 2 * max(0, ProcessInfo.processInfo.systemUptime - start)
            model.seek(max(0, target))
            if target <= 0 { break }
            do { try await Task.sleep(for: .milliseconds(125)) } catch { return }
          }
        }
      }
    }

    func release(_ sign: Int, seconds: Int, at timestamp: Double) {
      guard direction == sign else { return }
      if model.scanDirection == 0 && !model.finished {
        let held = timestamp - pressedAt
        let distance = held < Self.threshold ? Double(seconds) : 2 * (held - Self.threshold)
        model.seek(model.current + Double(sign) * distance)
      }
      cancel()
    }

    func cancel() {
      timer?.cancel()
      timer = nil
      direction = 0
      guard model.scanDirection != 0 else { return }
      model.scanDirection = 0
      if !model.finished && !model.ended { model.pause(wasPaused) }
    }
  }

  struct PlaybackArrowKeys: NSViewRepresentable {
    let model: PlayerModel
    let seconds: Int
    let onSeek: () -> Void

    final class Monitor: NSView {
      var token: Any?
      var scan: PlaybackScan?
      var seconds = 10
      var onSeek: (() -> Void)?
      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        stop()
        guard let window else { return }
        NotificationCenter.default.addObserver(
          self, selector: #selector(cancelScan),
          name: NSWindow.didResignKeyNotification, object: window)
        let events: NSEvent.EventTypeMask = [.keyDown, .keyUp]
        token = NSEvent.addLocalMonitorForEvents(matching: events) { [weak self] event in
          guard let self, let window = self.window, event.window === window,
            window.isKeyWindow, event.keyCode == 123 || event.keyCode == 124
          else { return event }
          let sign = event.keyCode == 123 ? -1 : 1
          if event.type == .keyUp {
            self.scan?.release(sign, seconds: self.seconds, at: event.timestamp)
            return event
          }
          guard event.modifierFlags.isDisjoint(with: [.command, .control, .option, .shift]),
            !(window.firstResponder is NSTextView)
          else { return event }
          if !event.isARepeat {
            self.onSeek?()
            self.scan?.press(sign, at: event.timestamp)
          }
          return nil
        }
      }
      @objc func cancelScan() { scan?.cancel() }
      func stop() {
        cancelScan()
        NotificationCenter.default.removeObserver(
          self, name: NSWindow.didResignKeyNotification, object: nil)
        if let token { NSEvent.removeMonitor(token) }
        token = nil
      }
    }
    func makeNSView(context: Context) -> Monitor {
      let view = Monitor()
      view.scan = PlaybackScan(model)
      return view
    }
    func updateNSView(_ view: Monitor, context: Context) {
      view.seconds = seconds
      view.onSeek = onSeek
    }
    static func dismantleNSView(_ view: Monitor, coordinator: ()) { view.stop() }
  }
#endif
