@preconcurrency import AVKit
import CoreImage
import SwiftUI

#if os(iOS)
  import UIKit
#endif

#if os(macOS)
  import AppKit

  private struct MiniPlayer: View {
    let model: PlayerModel
    @State private var hovering = false
    var body: some View {
      ZStack {
        Color.black
        if let image = model.image {
          Image(decorative: image, scale: 1).resizable().scaledToFit()
        }
        if !model.pipCaption.isEmpty {
          VStack {
            Spacer()
            CaptionLabel(text: model.pipCaption, preview: true)
          }.padding(8)
        }
        if hovering || model.paused {
          Button {
            model.pause(!model.paused)
          } label: {
            Image(systemName: model.paused ? "play.fill" : "pause.fill")
              .foregroundStyle(.white).frame(width: 44, height: 44)
              .background(.black.opacity(0.55), in: Circle())
          }.buttonStyle(.plain).accessibilityLabel(model.paused ? "播放" : "暂停")
        }
      }.onHover { hovering = $0 }
    }
  }
#endif

#if os(iOS)
  final class PlaybackSurface: UIView {
    override static var layerClass: AnyClass { AVPlayerLayer.self }
    var video: AVPlayerLayer? { layer as? AVPlayerLayer }
  }

  struct InlinePlayer: UIViewRepresentable {
    let model: PlayerModel
    var standardRange = false
    func makeUIView(context: Context) -> PlaybackSurface {
      let view = PlaybackSurface()
      view.video?.preferredDynamicRange = standardRange ? .standard : .high
      view.video?.player = model.native
      if let layer = view.video, AVPictureInPictureController.isPictureInPictureSupported() {
        let controller = AVPictureInPictureController(playerLayer: layer)
        Task { @MainActor in model.floating = controller }
      }
      return view
    }
    func updateUIView(_ view: PlaybackSurface, context: Context) {
      view.video?.preferredDynamicRange = standardRange ? .standard : .high
      view.video?.player = model.native
    }
  }

#else
  final class PlaybackSurface: NSView {
    let video = AVPlayerLayer()
    init(player: AVPlayer, standardRange: Bool) {
      super.init(frame: .zero)
      video.videoGravity = .resizeAspect
      video.preferredDynamicRange = standardRange ? .standard : .high
      video.player = player
      #if os(macOS)
        layer = video
        wantsLayer = true
      #else
        layer.addSublayer(video)
        isUserInteractionEnabled = false
      #endif
    }
    required init?(coder: NSCoder) { nil }
    #if os(macOS)
      override func hitTest(_ point: NSPoint) -> NSView? { nil }
    #else
      override func layoutSubviews() {
        super.layoutSubviews()
        video.frame = bounds
      }
    #endif
  }

  struct InlinePlayer: NSViewRepresentable {
    let model: PlayerModel
    var standardRange: Bool
    func makeNSView(context: Context) -> PlaybackSurface {
      let view = PlaybackSurface(player: model.native, standardRange: standardRange)
      if AVPictureInPictureController.isPictureInPictureSupported(),
        let controller = AVPictureInPictureController(playerLayer: view.video)
      {
        Task { @MainActor [weak view] in
          guard view?.video.player === model.native else { return }
          model.floating = controller
        }
      }
      return view
    }
    func updateNSView(_ view: PlaybackSurface, context: Context) {
      view.video.preferredDynamicRange = standardRange ? .standard : .high
    }
    static func dismantleNSView(_ view: PlaybackSurface, coordinator: ()) {
      view.video.player = nil
    }
  }
#endif

extension PlayerModel {
  func toggleWindow() {
    #if os(macOS)
      if mpv != nil {
        if miniWindow?.isVisible == true {
          toggleMiniWindow()
          return
        }
        if let pip = softwarePip, pip.toggle() { return }
        toggleMiniWindow()
        return
      }
    #else
      if mpv != nil {
        if softwarePip?.toggle() != true { trackError = "画中画暂不可用，请在画面加载后重试。" }
        return
      }
    #endif
    guard let floating else { return }
    if floating.isPictureInPictureActive {
      floating.stopPictureInPicture()
    } else if floating.isPictureInPicturePossible {
      floating.startPictureInPicture()
    }
  }
  #if os(macOS)
    func toggleMiniWindow() {
      if let miniWindow, miniWindow.isVisible {
        closeWindow()
        return
      }
      let panel = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 400, height: 225),
        styleMask: [.titled, .closable, .resizable, .fullSizeContentView, .nonactivatingPanel],
        backing: .buffered, defer: true)
      panel.isReleasedWhenClosed = false
      panel.isMovableByWindowBackground = true
      panel.hidesOnDeactivate = false
      panel.level = .floating
      panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
      panel.titlebarAppearsTransparent = true
      panel.titleVisibility = .hidden
      panel.contentView = NSHostingView(rootView: MiniPlayer(model: self))
      panel.minSize = NSSize(width: 240, height: 135)
      if let frame = NSApp.keyWindow?.screen?.visibleFrame {
        panel.setFrameOrigin(NSPoint(x: frame.maxX - 420, y: frame.minY + 20))
      }
      panel.orderFrontRegardless()
      miniWindow = panel
    }
  #endif
  func closeWindow() {
    softwarePip?.stop()
    #if os(macOS)
      miniWindow?.contentView = nil
      miniWindow?.close()
      miniWindow = nil
    #endif
    floating?.stopPictureInPicture()
    floating = nil
  }
}

#if os(macOS)
  struct SoftwarePipSurface: NSViewRepresentable {
    let model: PlayerModel
    func makeNSView(context: Context) -> SoftwarePip { SoftwarePip(model: model) }
    func updateNSView(_ view: SoftwarePip, context: Context) {
      view.update(paused: model.paused, caption: model.pipCaption)
    }
    static func dismantleNSView(_ view: SoftwarePip, coordinator: ()) { view.stop() }
  }

  typealias PipView = NSView
  private typealias PipFont = NSFont
  private typealias PipColor = NSColor
#else
  typealias PipView = UIView
  private typealias PipFont = UIFont
  private typealias PipColor = UIColor
  struct SoftwarePipSurface: UIViewRepresentable {
    let model: PlayerModel
    func makeUIView(context: Context) -> SoftwarePip { SoftwarePip(model: model) }
    func updateUIView(_ view: SoftwarePip, context: Context) {
      view.update(paused: model.paused, caption: model.pipCaption)
    }
    static func dismantleUIView(_ view: SoftwarePip, coordinator: ()) { view.stop() }
  }
#endif

@MainActor
final class SoftwarePip: PipView, @preconcurrency AVPictureInPictureSampleBufferPlaybackDelegate,
  @preconcurrency AVPictureInPictureControllerDelegate
{
  private weak var model: PlayerModel?
  private let video = AVSampleBufferDisplayLayer()
  private var controller: AVPictureInPictureController?
  private var paused = false
  private var caption = ""
  private var pending = false
  private var drawing = false
  private var lastFrame = Date.distantPast
  private lazy var renderer = PipRenderer()
  private let synchronizer = AVSampleBufferRenderSynchronizer()
  private lazy var receiver = synchronizer.sampleBufferReceiver(
    adding: video.sampleBufferRenderer)
  init(model: PlayerModel) {
    self.model = model
    super.init(frame: .zero)
    #if os(macOS)
      layer = video
      wantsLayer = true
    #else
      layer.addSublayer(video)
      isUserInteractionEnabled = false
    #endif
    _ = receiver
    synchronizer.setRate(1, time: CMClockGetTime(CMClockGetHostTimeClock()))
    model.softwarePip = self
    if AVPictureInPictureController.isPictureInPictureSupported() {
      controller = AVPictureInPictureController(
        contentSource: .init(sampleBufferDisplayLayer: video, playbackDelegate: self))
      controller?.delegate = self
    }
  }
  required init?(coder: NSCoder) { nil }
  #if os(macOS)
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
  #else
    override func layoutSubviews() {
      super.layoutSubviews()
      video.frame = bounds
    }
  #endif
  func update(paused: Bool, caption: String) {
    guard self.paused != paused || self.caption != caption else { return }
    self.paused = paused
    self.caption = caption
    controller?.invalidatePlaybackState()
    if paused, let frame = model?.image { submit(frame, force: true) }
  }
  func toggle() -> Bool {
    guard let controller, let frame = model?.image else { return false }
    if controller.isPictureInPictureActive {
      controller.stopPictureInPicture()
      return true
    }
    guard !pending else { return true }
    pending = true
    submit(frame, force: true)
    Task { [weak self] in
      for _ in 0..<30 {
        try? await Task.sleep(for: .milliseconds(25))
        guard let self, self.pending else { return }
        if controller.isPictureInPicturePossible {
          controller.startPictureInPicture()
          return
        }
      }
      self?.fallback()
    }
    return true
  }
  private func fallback() {
    guard pending else { return }
    pending = false
    receiver.flush()
    #if os(macOS)
      model?.toggleMiniWindow()
    #else
      model?.trackError = "无法启动画中画，请稍后重试。"
    #endif
  }
  func submit(_ frame: CGImage, force: Bool = false) {
    guard pending || controller?.isPictureInPictureActive == true, !drawing,
      force || Date().timeIntervalSince(lastFrame) >= 1.0 / 32
    else { return }
    lastFrame = Date()
    drawing = true
    let caption = self.caption
    Task { [weak self, renderer] in
      let output = await renderer.render(frame, caption: caption)
      guard let self else { return }
      self.drawing = false
      if let output, self.pending || self.controller?.isPictureInPictureActive == true {
        _ = self.receiver.enqueueImmediately(output)
      }
    }
  }
  func stop() {
    pending = false
    controller?.stopPictureInPicture()
    controller?.delegate = nil
    controller = nil
    receiver.flush()
    if model?.softwarePip === self { model?.softwarePip = nil }
  }
  func pictureInPictureControllerDidStartPictureInPicture(
    _ controller: AVPictureInPictureController
  ) { pending = false }
  func pictureInPictureController(
    _ controller: AVPictureInPictureController,
    failedToStartPictureInPictureWithError error: Error
  ) { fallback() }
  func pictureInPictureControllerDidStopPictureInPicture(
    _ controller: AVPictureInPictureController
  ) { receiver.flush() }
  func pictureInPictureController(
    _ controller: AVPictureInPictureController, setPlaying playing: Bool
  ) { model?.pause(!playing) }
  func pictureInPictureControllerIsPlaybackPaused(_ controller: AVPictureInPictureController)
    -> Bool
  { model?.paused ?? true }
  func pictureInPictureControllerTimeRangeForPlayback(_ controller: AVPictureInPictureController)
    -> CMTimeRange
  {
    CMTimeRange(start: .zero, duration: .positiveInfinity)
  }
  func pictureInPictureController(
    _ controller: AVPictureInPictureController, didTransitionToRenderSize size: CMVideoDimensions
  ) {}
  func pictureInPictureController(
    _ controller: AVPictureInPictureController, skipByInterval interval: CMTime
  ) async {
    if let model, interval.isNumeric { model.seek(model.current + interval.seconds) }
  }
}

// A fully populated, read-only sample is transferred once to AVKit.
typealias PipSample = CMReadySampleBuffer<CMSampleBuffer.DynamicContent>

actor PipRenderer {
  private let context = CIContext(options: [.cacheIntermediates: false])
  private var text = ""
  private var overlay: CIImage?
  func render(_ frame: CGImage, caption: String) -> PipSample? {
    let scale = min(1, 960 / Double(frame.width), 540 / Double(frame.height))
    let width = max(1, Int(Double(frame.width) * scale))
    let height = max(1, Int(Double(frame.height) * scale))
    var buffer: CVPixelBuffer?
    let options = [kCVPixelBufferIOSurfacePropertiesKey: [:] as [String: Any]] as CFDictionary
    guard
      CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_32BGRA, options, &buffer) == 0,
      let buffer
    else { return nil }
    var image = CIImage(cgImage: frame).transformed(by: .init(scaleX: scale, y: scale))
    if text != caption {
      text = caption
      let style = NSMutableParagraphStyle()
      style.alignment = .center
      let label = NSAttributedString(
        string: caption,
        attributes: [
          .font: PipFont.boldSystemFont(ofSize: 26), .foregroundColor: PipColor.white,
          .strokeColor: PipColor.black, .strokeWidth: -4, .paragraphStyle: style,
        ])
      overlay =
        text.isEmpty
        ? nil
        : CIFilter(name: "CIAttributedTextImageGenerator", parameters: ["inputText": label])?
          .outputImage
    }
    if let overlay, overlay.extent.width > 0 {
      let ratio = min(1, CGFloat(width) * 0.94 / overlay.extent.width)
      let scaled = overlay.transformed(by: .init(scaleX: ratio, y: ratio))
      image = scaled.transformed(
        by: .init(
          translationX: CGFloat(width) / 2 - scaled.extent.midX,
          y: CGFloat(height) * 0.07 - scaled.extent.minY)
      ).composited(over: image)
    }
    context.render(image, to: buffer)
    var format: CMVideoFormatDescription?
    guard
      CMVideoFormatDescriptionCreateForImageBuffer(
        allocator: nil, imageBuffer: buffer, formatDescriptionOut: &format) == 0, let format
    else { return nil }
    var timing = CMSampleTimingInfo(
      duration: .invalid, presentationTimeStamp: CMClockGetTime(CMClockGetHostTimeClock()),
      decodeTimeStamp: .invalid)
    var sample: CMSampleBuffer?
    guard
      CMSampleBufferCreateReadyWithImageBuffer(
        allocator: nil, imageBuffer: buffer, formatDescription: format, sampleTiming: &timing,
        sampleBufferOut: &sample) == 0, let sample
    else { return nil }
    return PipSample(unsafeBuffer: sample)
  }
}
