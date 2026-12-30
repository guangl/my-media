import AVKit
import MediaPlayerCore

@MainActor
final class MatroskaPictureInPicture: NSObject,
  @preconcurrency AVPictureInPictureSampleBufferPlaybackDelegate
{
  weak var model: PlayerModel?

  func attach(_ player: MatroskaPlayer, to model: PlayerModel) {
    guard AVPictureInPictureController.isPictureInPictureSupported() else { return }
    self.model = model
    let source = AVPictureInPictureController.ContentSource(
      sampleBufferDisplayLayer: player.display, playbackDelegate: self)
    let controller = AVPictureInPictureController(contentSource: source)
    #if os(iOS)
      controller.canStartPictureInPictureAutomaticallyFromInline =
        UserDefaults.standard.object(forKey: "autoPIP") as? Bool ?? true
    #endif
    model.floating = controller
  }

  func pictureInPictureController(
    _ controller: AVPictureInPictureController, setPlaying playing: Bool
  ) {
    model?.pause(!playing, remote: true)
  }

  func pictureInPictureControllerTimeRangeForPlayback(_ controller: AVPictureInPictureController)
    -> CMTimeRange
  {
    guard let model, let player = model.matroska, let info = model.info else { return .invalid }
    // Display-immediate samples are anchored to the renderer's zero time.
    return CMTimeRange(
      start: CMTime(seconds: -player.current, preferredTimescale: 600),
      duration: CMTime(seconds: info.duration, preferredTimescale: 600))
  }

  func pictureInPictureControllerIsPlaybackPaused(_ controller: AVPictureInPictureController)
    -> Bool
  {
    model?.paused ?? true
  }

  func pictureInPictureController(
    _ controller: AVPictureInPictureController,
    didTransitionToRenderSize size: CMVideoDimensions
  ) {}

  func pictureInPictureController(
    _ controller: AVPictureInPictureController,
    skipByInterval interval: CMTime, completion: @escaping @Sendable () -> Void
  ) {
    if let model, interval.isNumeric { model.seek(model.current + interval.seconds) }
    completion()
  }
}
