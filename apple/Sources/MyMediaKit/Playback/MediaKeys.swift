import Foundation
import MediaPlayer

#if os(iOS)
  import UIKit
#endif

@MainActor
final class MediaKeys {
  private static weak var owner: MediaKeys?
  private var targets: [(MPRemoteCommand, Any)] = []

  init(_ model: PlayerModel, skip: Int) {
    Self.owner?.stop()
    Self.owner = self
    let center = MPRemoteCommandCenter.shared()
    func bind(_ command: MPRemoteCommand, _ apply: @escaping @MainActor (PlayerModel) -> Void) {
      command.isEnabled = true
      let token = command.addTarget { @Sendable [weak model] _ in
        Task { @MainActor in
          if let model, model === Self.owner?.model { apply(model) }
        }
        return .success
      }
      targets.append((command, token))
    }
    self.model = model
    bind(center.playCommand) { $0.pause(false, remote: true) }
    bind(center.pauseCommand) { $0.pause(true) }
    bind(center.togglePlayPauseCommand) { $0.pause(!$0.paused, remote: true) }
    center.skipForwardCommand.preferredIntervals = [NSNumber(value: skip)]
    center.skipBackwardCommand.preferredIntervals = [NSNumber(value: skip)]
    bind(center.skipForwardCommand) { $0.skipBy(skip) }
    bind(center.skipBackwardCommand) { $0.skipBy(-skip) }
    let position = center.changePlaybackPositionCommand
    position.isEnabled = true
    let token = position.addTarget { @Sendable [weak model] event in
      guard let seconds = (event as? MPChangePlaybackPositionCommandEvent)?.positionTime,
        seconds.isFinite, seconds >= 0
      else { return .commandFailed }
      Task { @MainActor in
        guard let model, model === Self.owner?.model, !model.finished else { return }
        model.jumpTo(seconds)
      }
      return .success
    }
    targets.append((position, token))
  }

  private weak var model: PlayerModel?
  private var artwork: MPMediaItemArtwork?
  #if os(iOS)
    private var source: LivePoster?
    private var loading: Task<Void, Never>?

    private func loadArtwork(_ poster: LivePoster?) {
      guard source != poster else { return }
      loading?.cancel()
      artwork = nil
      source = poster
      guard let poster else { return }
      loading = Task { [weak self] in
        guard let cover = await poster.cover(), !Task.isCancelled, let self,
          Self.owner === self, !UserDefaults.standard.bool(forKey: "hideLiveTitles")
        else { return }
        let image = UIImage(cgImage: cover)
        artwork = MPMediaItemArtwork(boundsSize: image.size) { @Sendable _ in image }
      }
    }
  #endif

  func update(_ clip: Clip) {
    guard Self.owner === self, let model, let info = model.info else { return }
    #if os(iOS)
      let hidden = UserDefaults.standard.bool(forKey: "hideLiveTitles")
      loadArtwork(
        hidden
          ? nil
          : LivePoster(
            clip: clip, server: model.client.address, local: model.offline?.copy.poster))
    #else
      let hidden = false
    #endif
    let center = MPNowPlayingInfoCenter.default()
    center.nowPlayingInfo = Self.metadata(
      title: clip.display, hidden: hidden, duration: info.duration, position: model.current,
      rate: Double(model.effectiveRate), artwork: artwork)
    #if os(macOS)
      center.playbackState = model.paused ? .paused : .playing
    #endif
  }

  static func metadata(
    title: String, hidden: Bool, duration: Double, position: Double, rate: Double,
    artwork: MPMediaItemArtwork? = nil
  ) -> [String: Any] {
    var info: [String: Any] = [
      MPMediaItemPropertyTitle: hidden ? "正在观看" : title,
      MPMediaItemPropertyPlaybackDuration: duration,
      MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.video.rawValue,
      MPNowPlayingInfoPropertyElapsedPlaybackTime: position,
      MPNowPlayingInfoPropertyPlaybackRate: rate,
    ]
    if !hidden { info[MPMediaItemPropertyArtwork] = artwork }
    return info
  }

  func stop() {
    #if os(iOS)
      loadArtwork(nil)
    #endif
    for (command, token) in targets { command.removeTarget(token) }
    targets.removeAll()
    if Self.owner === self {
      Self.owner = nil
      #if os(macOS)
        MPNowPlayingInfoCenter.default().playbackState = .stopped
      #endif
      MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }
  }
}
