import AVKit
import MyMediaUI
import SwiftUI

#if os(iOS)
  import AVFoundation
  import UIKit
#endif

extension PlayerScreen {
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
          showDesktopControls || player.info == nil || !player.error.isEmpty
        HStack(spacing: 12) {
          HStack(spacing: 12) {
            if showChrome {
              MediaReturnButton { returnFromPlayer() }
                .frame(width: 84, height: 40)
                .background(.black.opacity(hoveringBack ? 0.84 : 0.54), in: Capsule())
                .overlay(
                  Capsule().strokeBorder(.white.opacity(hoveringBack ? 0.6 : 0.24))
                    .allowsHitTesting(
                      false)
                )
                .overlay {
                  Label("返回", systemImage: "chevron.backward")
                    .font(.system(size: 14, weight: .semibold))
                    .labelStyle(.titleAndIcon).foregroundStyle(.white)
                    .allowsHitTesting(false).accessibilityHidden(true)
                }
                .help("返回")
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
          skipAction.fixedSize()
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .trailing)
        }
        .buttonStyle(.plain).foregroundStyle(.white)
        .padding(.horizontal, 22).padding(.top, 18).padding(.bottom, 34)
        .background {
          if showChrome {
            LinearGradient(
              colors: [.black.opacity(0.65), .clear], startPoint: .top, endPoint: .bottom
            )
            .allowsHitTesting(false)
          }
        }
        .frame(maxHeight: .infinity, alignment: .top).zIndex(2)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: showChrome)
      #else
        skipAction.buttonStyle(.plain).foregroundStyle(.white)
          .padding(.top, 166).padding(.trailing, 60)
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
      #endif
      #if os(macOS)
        if let info = player.info, !locked && showDesktopControls {
          desktopControls(info)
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
          .environment(\.captionClearance, showsPhoneControls && !locked ? phoneFooterHeight : 0)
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
      .padding(12).background(.black.opacity(0.7), in: Capsule()).foregroundStyle(.white)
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
    .background(Color(white: 0.12).opacity(0.88), in: .rect(cornerRadius: 4))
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
