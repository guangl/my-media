import AVKit
import MyMediaUI
import SwiftUI

#if os(iOS)
  import AVFoundation
  import UIKit
#endif

extension PlayerScreen {
  func headphonesChanged(_ connected: Bool) {
    if !connected {
      reconnectPrompt = false
      if !player.paused { detachedID = revision }
      autoNext = nil
      resumeQueueID = nil
      player.pause(true)
    } else if detachedID == revision {
      reconnectPrompt = player.paused && !player.ended
      detachedID = nil
    }
  }

  @ViewBuilder var skipAction: some View {
    if !locked && !dragging && !playerPanelPresented {
      if let title = player.skipMarker?.title, player.jumpOrigin != nil {
        PlayerActionButton(title, icon: "forward.end.fill") { player.skipCurrentMarker() }
      } else if player.canUndoSkip {
        PlayerActionButton("撤回", icon: "arrow.uturn.backward") { player.undoSkip() }
      } else if let title = player.skipMarker?.title {
        PlayerActionButton(title, icon: "forward.end.fill") { player.skipCurrentMarker() }
      } else if visible, clip.supportsEpisodeSkips, !player.ended, player.error.isEmpty,
        player.reviewAt == nil, let info = player.info
      {
        let chapters = info.chapters.map(\.seconds)
        let opening = player.skips.manualOpening(
          at: player.current, duration: info.duration, chapters: chapters)
        if let end = opening
          ?? player.skips.manualEnding(
            at: player.current, duration: info.duration, chapters: chapters)
        {
          let title = opening != nil ? "跳过片头" : "跳过片尾"
          PlayerActionButton(title, icon: "forward.end.fill") {
            if opening != nil { player.skips.markOpeningSkipped() }
            player.seek(end, fromMarker: true)
          }
        }
      }
    }
  }

  @ViewBuilder var episodeDrawer: some View {
    if choosingEpisode { episodeOptions(queue) }
  }

  func episodeOptions(_ rows: [Clip]) -> PlayerDrawer<some View> {
    PlayerDrawer {
      choosingEpisode = false
    } content: {
      PlaybackQueueView(
        client: client, rows: rows, current: clip.id,
        source: paged ? clip : nil,
        select: { row in
          choosingEpisode = false
          if row.id != clip.id { select(row) }
        }
      )
    }
  }

  var playbackNotices: some View {
    ZStack {
      if !locked {
        if let next = autoNext {
          nextEpisodePreview(next)
        } else if showingEnd {
          PlayerDrawer(close: closePlayback) {
            PlayerOptionsList(title: "播放结束") {
              PlayerChoice(title: "重新播放本集", action: replay)
              PlayerChoice(title: "返回", action: closePlayback)
            }
          }
        } else if player.error.isEmpty && !playerPanelPresented {
          #if os(macOS)
            let showIntro = introTitle && resumedAt != nil
          #else
            let showIntro = introTitle
          #endif
          if showIntro && player.feedback.message.isEmpty && !dragging && !player.temporary {
            HStack {
              if let resumedAt {
                Text("已从 \(Self.playbackTime(resumedAt)) 继续播放")
                Button("从头播放") {
                  replay()
                  introTitle = false
                }
              } else {
                Text(clip.display).lineLimit(1)
              }
            }.padding(10).playerGlass().padding(.top, 74)
              .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
          }
          if !player.feedback.message.isEmpty {
            let amount = player.feedback.amount
            HStack {
              if amount != 0 {
                Image(systemName: amount > 0 ? "forward.fill" : "backward.fill")
                  .symbolEffect(.bounce, value: amount)
              }
              Text(player.feedback.message).monospacedDigit()
            }.playbackNotice().padding(.horizontal, 70).padding(.bottom, amount == 0 ? 0 : 122)
              .frame(
                maxWidth: .infinity,
                alignment: amount == 0 ? .center : amount > 0 ? .trailing : .leading
              )
              .allowsHitTesting(false)
          }
          if let sleep {
            TimelineView(.periodic(from: .now, by: 1)) { context in
              let seconds = Int(ceil(sleep.timeIntervalSince(context.date)))
              if (1...30).contains(seconds) {
                HStack {
                  Text("\(seconds) 秒后停止")
                  Button("延长 15 分钟") { self.sleep = sleep.addingTimeInterval(900) }
                  Button("取消") { self.sleep = nil }
                }.padding().playerGlass()
              }
            }
          } else if remainingEpisodes == 1, let info = player.info, info.duration > 0,
            info.duration - player.current <= 30
          {
            HStack {
              Text("本集结束后停止")
              Button("再看一集") { remainingEpisodes = 2 }
              Button("取消") { remainingEpisodes = nil }
            }.padding().playerGlass()
          }
        }
      }
    }.foregroundStyle(.white).buttonStyle(PlaybackActionStyle())
      .task(id: player.info == nil || player.waiting) {
        loading = false
        guard player.info == nil || player.waiting else { return }
        do { try await Task.sleep(for: .milliseconds(300)) } catch { return }
        loading = true
      }
  }

  private func cancelNext() {
    autoNext = nil
    showingEnd = true
  }

  func nextEpisodePreview(_ next: AutoNext) -> some View {
    PlayerDrawer(close: cancelNext) {
      PlayerOptionsList(title: "继续播放") {
        TimelineView(.periodic(from: .now, by: 0.2)) { _ in
          PlayerChoice(
            title: next.row.episodeCaption, selected: true,
            detail: "\(next.remaining()) 秒后播放"
          ) {
            playNext(next)
          }
        }
        PlayerMenuDivider()
        PlayerChoice(title: "立即播放") { playNext(next) }
        PlayerChoice(title: "重播本集", action: replay)
        PlayerChoice(title: "取消连播", action: cancelNext)
      }
    }
  }

  private func playNext(_ next: AutoNext) {
    guard autoNext?.row.id == next.row.id else { return }
    autoNext = nil
    select(next.row)
  }

  private func replay() {
    autoNext = nil
    showingEnd = false
    player.seek(0)
    player.pause(false)
  }
}

struct PlaybackInterruptions: ViewModifier {
  let screen: PlayerScreen
  func body(content: Content) -> some View {
    #if os(macOS)
      content.task { await AudioRoute.watchOutput(screen) }.onReceive(
        NotificationCenter.default.publisher(for: NSWindow.didMiniaturizeNotification)
      ) { event in
        if let window = event.object as? NSWindow, window === screen.playbackWindow {
          screen.autoNext = nil
          screen.player.pause(true)
        }
      }
    #else
      content
        .onReceive(
          NotificationCenter.default.publisher(for: AVAudioSession.didBecomeInactiveNotification)
        ) { _ in
          screen.autoNext = nil
          screen.interruptedID = screen.player.paused ? nil : screen.revision
          screen.player.pause(true)
        }
        .onReceive(
          NotificationCenter.default.publisher(
            for: AVAudioSession.resumptionRecommendationNotification)
        ) { event in
          let context =
            event.userInfo?[AVAudioSession.resumptionContextKey]
            as? AVAudioSession.ResumptionContext
          if screen.interruptedID == screen.revision && screen.detachedID == nil
            && context?.recommendation == .shouldResume
          {
            screen.player.pause(false)
          }
          screen.interruptedID = nil
        }
        .onChange(of: screen.autoPIP) { _, enabled in
          screen.player.floating?.canStartPictureInPictureAutomaticallyFromInline = enabled
        }
    #endif
  }
}
